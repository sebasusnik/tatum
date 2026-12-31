//! The last pass of the parser, over the whole song: what a line may leave
//! out is filled in here, from wherever in the file it is said. Everything
//! that reads a `Song` -- the compiler, the lints, the live diff, the tools --
//! then reads it as if it had been written in full.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::dsl::ast::*;
use crate::dsl::error::ParseError;

/// `inline` is the notes written inside tracks.
pub(super) fn resolve(song: &mut Song, inline: Vec<PatternDef>) -> Vec<ParseError> {
    let mut errors = Vec::new();
    song.patterns.extend(inline);
    plain_instruments(song, &mut errors);
    inherit_in_scenes(song);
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
