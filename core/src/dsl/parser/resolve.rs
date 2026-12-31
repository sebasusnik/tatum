//! The last pass of the parser, over the whole song: what a line may leave
//! out is filled in here, from wherever in the file it is said. Everything
//! that reads a `Song` -- the compiler, the lints, the live diff, the tools --
//! then reads it as if it had been written in full.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::dsl::ast::*;
use crate::dsl::compiler::{resolve_note, scale_context, transform::MAX_VARIANTS};
use crate::dsl::error::ParseError;

/// `inline` is the notes written inside tracks.
pub(super) fn resolve(song: &mut Song, inline: Vec<PatternDef>) -> Vec<ParseError> {
    let mut errors = Vec::new();
    song.patterns.extend(inline);
    plain_instruments(song, &mut errors);
    inherit_in_scenes(song);
    fill_holes(song, &mut errors);
    drop_unplayed_inline(song);
    errors
}

/// A track with no `using` plays the instrument of its own name. One that
/// writes its notes in place and has no such instrument gets a plain module of
/// that name, `beats` for drum lanes and `keys` for notes, so a track is a
/// sound from its first line; and because it has the name, `lead cutoff` is
/// there for a lane or a knob, and `module keys lead { ... }` later is the
/// same sound with something to say. A track that plays a pattern by name does
/// not: there, a missing `using` or a misspelt track is more likely.
fn plain_instruments(song: &mut Song, errors: &mut Vec<ParseError>) {
    for track in song.tracks.iter_mut().filter(|t| t.using_instrument.is_empty()) {
        let named = song.module_defs.iter().any(|m| m.name == track.name)
            || song.instruments.iter().any(|i| i.name == track.name);
        if !named {
            let Some(notes) = song.patterns.iter().find(|p| p.name == track.play && PatternDef::is_inline(&p.name))
            else {
                continue;
            };
            let kind = if !notes.lane_labels.is_empty() {
                "beats"
            } else if notes.rows.iter().flatten().any(|s| matches!(s, Step::DrumHit(_))) {
                errors.push(ParseError {
                    line: track.play_line.0,
                    col: 1,
                    message: format!(
                        "track '{}': these hits do not say which drum they are. Write the lane, `play {{ kick: x - - - }}`, or give the track an instrument with `using`",
                        track.name
                    ),
                });
                continue;
            } else {
                "keys"
            };
            song.module_defs.push(ModuleDef {
                module_type: String::from(kind),
                name: track.name.clone(),
                params: Vec::new(),
                op_envelopes: Vec::new(),
            });
            song.plain_tracks.push(track.name.clone());
        }
        track.using_instrument = track.name.clone();
    }
}

fn has_hole(pattern: &PatternDef) -> bool {
    let hole = |n: &NoteStep| matches!(n.note, NoteRef::Hole(_));
    pattern.rows.iter().flatten().any(|step| match step {
        Step::Note(n) => hole(n),
        Step::Chord(c) => c.notes.iter().any(hole),
        Step::Subdiv(notes) => notes.iter().any(hole),
        _ => false,
    })
}

/// `play riff on A2 C3` is `play a, c` of two patterns nobody had to write:
/// `riff` with its `_` an A2, and with its `_` a C3. Made here, they are
/// patterns like any other, and the line is a list like any other.
///
/// The names say what they hold, so two tracks that play the same share them,
/// and a chord changed in a live edit is one pattern changed.
fn fill_holes(song: &mut Song, errors: &mut Vec<ParseError>) {
    let (scale, root) = scale_context(song);
    let chords = core::mem::take(&mut song.chords);
    let bar = (song.globals.meter.0 as usize * 16 / (song.globals.meter.1 as usize).max(1)).max(1);
    let voicing = Voicing::of(song);
    let Song { patterns, tracks, scenes, midi, .. } = song;
    let mut fail = |line: usize, message: String| {
        // A scene that inherits a line inherits its mistake: told once.
        if !errors.iter().any(|e| e.line == line && e.message == message) {
            errors.push(ParseError { line, col: 1, message });
        }
    };
    let holed: Vec<PatternDef> = patterns.iter().filter(|p| has_hole(p)).cloned().collect();
    let mut filled: Vec<&str> = Vec::new();
    for track in tracks.iter_mut().chain(scenes.iter_mut().flat_map(|s| s.tracks.iter_mut())) {
        let line = track.play_line.0;
        let mut names = Vec::new();
        // The loops of a figure with no `on`, for `chords` to fill.
        let mut follow: Vec<(usize, &PatternDef)> = Vec::new();
        for item in &track.written {
            let shown = if PatternDef::is_inline(&item.pattern) { "{...}" } else { &item.pattern };
            let Some(base) = holed.iter().find(|p| p.name == item.pattern) else {
                // A pattern that is not there is the compiler's error.
                if !item.on.is_empty() && patterns.iter().any(|p| p.name == item.pattern) {
                    fail(
                        line,
                        format!(
                            "track '{}': `{}` has no `_` for `on` to fill. Write `_` where its note goes, `_+12` for an octave over it",
                            track.name, shown
                        ),
                    );
                }
                names.push(item.pattern.clone());
                continue;
            };
            filled.push(&base.name);
            if item.on.is_empty() {
                if chords.is_empty() {
                    fail(
                        line,
                        format!(
                            "track '{}': `{}` has a `_` and nothing says which note it is, like `play {} on A2 C3` or a `chords 1'9 4'9` line for the song",
                            track.name, shown, shown
                        ),
                    );
                }
                follow.push((names.len(), base));
                names.push(item.pattern.clone());
            }
            for on in &item.on {
                let name = format!("{{{} on {}}}", base.name, on.text);
                if !patterns.iter().any(|p| p.name == name) {
                    match fill(base, on, &scale, root) {
                        Ok(rows) => patterns.push(PatternDef { name: name.clone(), rows, lane_labels: Vec::new() }),
                        Err(why) => fail(line, format!("track '{}': `{} on {}`: {}", track.name, shown, on.text, why)),
                    }
                }
                names.push(name);
            }
        }
        if !chords.is_empty() && !follow.is_empty() {
            let takes = voicing.takes(track);
            let sung: Vec<Root> = chords.iter().map(|c| takes.voice(c, &scale, root)).collect();
            let plain: Vec<Root> = chords.iter().map(|c| takes.one(c, &scale, root)).collect();
            match follow_chords(track, &names, &follow, patterns, &sung, &plain, bar, &scale, root) {
                Ok((all, made)) => {
                    names = all;
                    for p in made {
                        if !patterns.iter().any(|q| q.name == p.name) {
                            patterns.push(p);
                        }
                    }
                }
                Err(why) => fail(line, format!("track '{}': {}", track.name, why)),
            }
        }
        let mut names = names.into_iter();
        track.play = names.next().unwrap_or_default();
        track.play_also = names.collect();
    }
    // A pad has a track play a pattern as it is.
    for line in midi.iter() {
        let Some(v) = &line.variant else { continue };
        if let Some(p) = v.play.iter().chain(v.play_also.iter()).find(|p| holed.iter().any(|h| h.name == **p)) {
            fail(
                line.line,
                format!("midi: pattern '{}' has a `_`, and a pad has no `on` to fill it: give the pad a pattern with its notes written", p),
            );
        }
    }
    // What was only a mould is not something to compile, or to call unused.
    patterns.retain(|p| !filled.contains(&p.name.as_str()));
    song.chords = chords;
}

/// What a track makes of the song's `chords`.
#[derive(Clone, Copy, PartialEq)]
enum Takes {
    /// Every note of them.
    Chord,
    /// The root: it has one voice.
    Root,
    /// The root an octave under the chord: a `bass` module, and what has
    /// `bass` in its name, which is all that tells an `instrument` for one.
    Under,
}

impl Takes {
    fn voice(self, chord: &Root, scale: &[u8], root: u8) -> Root {
        if self == Takes::Chord {
            chord.clone()
        } else {
            self.one(chord, scale, root)
        }
    }

    /// The root of `chord` alone, called as `on` would write it.
    fn one(self, chord: &Root, scale: &[u8], root: u8) -> Root {
        const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        let first = match &chord.step {
            Step::Note(n) => Some(n),
            Step::Chord(c) => c.notes.first(),
            _ => None,
        };
        let midi = first.map_or(60, |n| resolve_note(&n.note, scale, root));
        let midi = if self == Takes::Under { midi.saturating_sub(12) } else { midi };
        let note = NoteStep { note: NoteRef::Midi(midi), velocity: None, plock: PLock::default(), slide: false };
        Root { text: format!("{}{}", NAMES[midi as usize % 12], midi as i32 / 12 - 1), step: Step::Note(note) }
    }
}

/// What each instrument takes, and the tracks with an arpeggiator: that one
/// walks the whole chord, on one voice too.
struct Voicing {
    instruments: Vec<(String, Takes)>,
    arps: Vec<String>,
}

impl Voicing {
    fn of(song: &Song) -> Voicing {
        let takes = |m: &ModuleDef| match m.module_type.as_str() {
            "bass" => Takes::Under,
            // `poly` is 0; every other voice mode is one note on several voices.
            "keys" if m.params.iter().any(|p| p.name == "voice_mode" && p.value >= 0.01) => Takes::Root,
            _ => Takes::Chord,
        };
        Voicing {
            instruments: song.module_defs.iter().map(|m| (m.name.clone(), takes(m))).collect(),
            arps: song.tracks.iter().filter(|t| arpeggiates(t) == Some(true)).map(|t| t.name.clone()).collect(),
        }
    }

    fn takes(&self, track: &TrackDef) -> Takes {
        if arpeggiates(track).unwrap_or_else(|| self.arps.contains(&track.name)) {
            return Takes::Chord;
        }
        if track.name.contains("bass") || track.using_instrument.contains("bass") {
            return Takes::Under;
        }
        self.instruments.iter().find(|(n, _)| *n == track.using_instrument).map_or(Takes::Chord, |(_, t)| *t)
    }
}

fn arpeggiates(track: &TrackDef) -> Option<bool> {
    track.arp.as_ref().map(|a| a.mode != "off")
}

/// Whether a figure moves its note -- `_+12`, `~_`, `[_ _+7]` -- so that a
/// chord cannot fill it.
fn is_a_line(pattern: &PatternDef) -> bool {
    let hole = |n: &NoteStep| matches!(n.note, NoteRef::Hole(_));
    pattern.rows.iter().flatten().any(|step| match step {
        Step::Note(n) => hole(n) && (n.note != NoteRef::Hole(0) || n.slide),
        Step::Chord(c) => c.notes.iter().any(hole),
        Step::Subdiv(notes) => notes.iter().any(hole),
        _ => false,
    })
}

/// The loops of a track that follows the song's `chords`, a bar each, and the
/// patterns they need. A chord goes with the bar and not with the loop, so a
/// figure of four steps plays it four times and one of two bars has two of
/// them, and tracks whose figures differ in length stay on the same chord.
#[allow(clippy::too_many_arguments)]
fn follow_chords(
    track: &TrackDef,
    names: &[String],
    follow: &[(usize, &PatternDef)],
    patterns: &[PatternDef],
    sung: &[Root],
    plain: &[Root],
    bar: usize,
    scale: &[u8],
    root: u8,
) -> Result<(Vec<String>, Vec<PatternDef>), String> {
    let slow: usize =
        track.transforms.iter().map(|t| if let Transform::Slow(n) = t { *n as usize } else { 1 }).product();
    let steps = |p: &PatternDef| -> usize {
        if p.lane_labels.is_empty() {
            p.rows.iter().map(Vec::len).sum()
        } else {
            p.rows.iter().map(Vec::len).max().unwrap_or(0)
        }
    };
    let song = bar * sung.len();
    let (mut all, mut made, mut at) = (Vec::new(), Vec::<PatternDef>::new(), 0);
    loop {
        for (i, name) in names.iter().enumerate() {
            let Some((_, base)) = follow.iter().find(|(slot, _)| *slot == i) else {
                at += slow * patterns.iter().find(|p| p.name == *name).map_or(bar, steps);
                all.push(name.clone());
                continue;
            };
            let from = if is_a_line(base) { plain } else { sung };
            let chord = |step: usize| &from[(at + step * slow) / bar % from.len()];
            let mut rows = Vec::with_capacity(base.rows.len());
            let mut said: Vec<String> = Vec::new();
            let mut step = 0;
            for row in &base.rows {
                if !base.lane_labels.is_empty() {
                    step = 0;
                }
                let mut out = Vec::with_capacity(row.len());
                for s in row {
                    let on = chord(step);
                    if said.is_empty() || !core::ptr::eq(on, chord(step.saturating_sub(1))) {
                        said.push(if step == 0 { on.text.clone() } else { format!("{}@{}", on.text, step) });
                    }
                    out.push(fill_step(s, on, scale, root)?);
                    step += 1;
                }
                rows.push(out);
            }
            let name = format!("{{{} on {}}}", base.name, said.join(" "));
            if !made.iter().any(|p| p.name == name) {
                made.push(PatternDef { name: name.clone(), rows, lane_labels: base.lane_labels.clone() });
            }
            all.push(name);
            at += slow * steps(base);
        }
        if at % song == 0 {
            break;
        }
        if all.len() >= MAX_VARIANTS {
            return Err(format!(
                "its figure never comes round with the {} bars of `chords`: {} loops and still not. Give it a length that fits the bar, or its own `on`",
                sung.len(),
                all.len()
            ));
        }
    }
    // One chord all along is one pattern.
    if all.iter().all(|n| *n == all[0]) {
        all.truncate(1);
    }
    Ok((all, made))
}

/// The rows of `pattern` with what `on` gives in every `_`.
fn fill(pattern: &PatternDef, on: &Root, scale: &[u8], root: u8) -> Result<Vec<Vec<Step>>, String> {
    pattern.rows.iter().map(|row| row.iter().map(|step| fill_step(step, on, scale, root)).collect()).collect()
}

/// One step, with what `on` gives in its `_`.
fn fill_step(step: &Step, on: &Root, scale: &[u8], root: u8) -> Result<Step, String> {
    let note = |up: i8| -> Result<NoteRef, String> {
        let Step::Note(given) = &on.step else {
            return Err(String::from("a chord fills a `_` that stands alone, not one inside `[ ]` or `< >`"));
        };
        if up == 0 {
            return Ok(given.note.clone());
        }
        let midi = resolve_note(&given.note, scale, root) as i16 + up as i16;
        if !(0..=127).contains(&midi) {
            return Err(format!("`_{:+}` is outside what MIDI can play (C-1 to G9)", up));
        }
        Ok(NoteRef::Midi(midi as u8))
    };
    let within = |notes: &[NoteStep]| -> Result<Vec<NoteStep>, String> {
        notes
            .iter()
            .map(|n| match n.note {
                NoteRef::Hole(up) => Ok(NoteStep { note: note(up)?, ..n.clone() }),
                _ => Ok(n.clone()),
            })
            .collect()
    };
    Ok(match (step, &on.step) {
        (Step::Note(n), Step::Chord(chord)) if matches!(n.note, NoteRef::Hole(_)) => {
            if n.note != NoteRef::Hole(0) {
                return Err(String::from(
                    "`_+N` moves one note, and this is a chord; write the chord an octave up, like `Am/4`",
                ));
            }
            if n.slide {
                return Err(String::from("`~_` slides into one note, and this is a chord"));
            }
            Step::Chord(ChordStep { velocity: n.velocity, plock: n.plock.clone(), ..chord.clone() })
        }
        (Step::Note(n), _) => Step::Note(within(core::slice::from_ref(n))?.remove(0)),
        (Step::Chord(c), _) => Step::Chord(ChordStep { notes: within(&c.notes)?, ..c.clone() }),
        (Step::Subdiv(notes), _) => Step::Subdiv(within(notes)?),
        _ => step.clone(),
    })
}

/// Notes a later definition of the track replaced: nobody can play them, and
/// nobody could name them in a warning.
fn drop_unplayed_inline(song: &mut Song) {
    let Song { patterns, tracks, scenes, .. } = song;
    let plays = |name: &String| {
        tracks
            .iter()
            .chain(scenes.iter().flat_map(|s| s.tracks.iter()))
            .any(|t| t.play == *name || t.play_also.contains(name))
    };
    patterns.retain(|p| !PatternDef::is_inline(&p.name) || plays(&p.name));
}

/// A scene's track plays what its top-level track does, on the same
/// instrument, where it says nothing about it. Its level, pan, gate, sends and
/// arp come the same way, in the compiler.
fn inherit_in_scenes(song: &mut Song) {
    for track in song.scenes.iter_mut().flat_map(|s| s.tracks.iter_mut()) {
        // A track the top level does not have is the compiler's error.
        let Some(top) = song.tracks.iter().find(|t| t.name == track.name) else { continue };
        track.inherit_play(top);
        if track.using_instrument.is_empty() {
            track.using_instrument = top.using_instrument.clone();
        }
    }
}
