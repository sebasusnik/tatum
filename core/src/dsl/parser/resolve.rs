//! The last pass of the parser, over the whole song: what a line may leave
//! out is filled in here, from wherever in the file it is said. Everything
//! that reads a `Song` -- the compiler, the lints, the live diff, the tools --
//! then reads it as if it had been written in full.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::dsl::ast::*;
use crate::dsl::compiler::{resolve_note, scale_context};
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
            if item.on.is_empty() {
                fail(
                    line,
                    format!(
                        "track '{}': `{}` has a `_` and nothing says which note it is, like `play {} on A2 C3`",
                        track.name, shown, shown
                    ),
                );
            }
            filled.push(&base.name);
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
}

/// The rows of `pattern` with what `on` gives in every `_`.
fn fill(pattern: &PatternDef, on: &Root, scale: &[u8], root: u8) -> Result<Vec<Vec<Step>>, String> {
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
    let step = |step: &Step| -> Result<Step, String> {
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
    };
    pattern.rows.iter().map(|row| row.iter().map(step).collect()).collect()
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
