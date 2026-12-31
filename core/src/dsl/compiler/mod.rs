//! Compiling a parsed song into what the engine plays: one stage per file,
//! called in order from [`compile`]. Instruments are built into graph
//! templates or module presets, patterns into steps, tracks and scenes into
//! their compiled form, and the `midi { }` and `auto` lines are checked
//! against all of it, so a name that points at nothing is an error here and
//! not a control that silently does nothing.
extern crate alloc;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::*;
use crate::dsl::error::{CompileError, CompileResult};
use crate::params::ModuleKind;

mod chains;
mod compiled;
mod graph;
mod module;
pub mod notes;
mod params;
mod pattern;
pub mod reach;
mod track;
pub mod transform;
mod validate;

pub use compiled::{
    Reach, ReachPlace, ArpConfig, ChordNote, CompiledAutomation, CompiledBus, CompiledGroove, CompiledGrooveLane,
    CompiledInstrumentKind, CompiledLane, CompiledMaster, CompiledPattern, CompiledScene, CompiledSong, CompiledStep,
    CompiledTrack, CompiledVariant, FmPreset, ModulePreset, StepPLock, SubNote, MAX_CHORD_NOTES, MAX_SUBDIV, PlayPlan,
    LoopCondition,
};
pub use graph::{kick_spec, tom_spec};
pub use notes::{drum_note, note_in_midi_range, note_name_to_midi, resolve_note, scale_context};
pub use validate::{chain_node_takes, master_auto_node_kinds, MASTER_AUTO_PARAMS};

use chains::{compile_fx_chain, compile_scene, without_limiter};
use graph::compile_instrument;
use module::compile_module_def;
use notes::drum_name_to_midi;
use pattern::compile_pattern;
use track::compile_track;
pub use track::variant_key;
use validate::{validate_automations, validate_midi, validate_perform, validate_scale};

/// Whether `instrument` is a `module input`: a live signal, not notes.
pub fn plays_input(song: &Song, instrument: &str) -> bool {
    song.module_defs.iter().any(|m| m.name == instrument && m.module_type == ModuleKind::Input.as_str())
}

// ── Compiler ──

pub fn compile(song: &Song) -> CompileResult<CompiledSong> {
    let mut errors = Vec::new();

    // A `capture` window is sized in samples at compile time so the buffer can
    // be allocated when the chain is built. Use the slowest tempo the song ever
    // reaches, since a scene can override it and a slower bar is a longer one.
    let slowest_tempo = song.scenes.iter().filter_map(|s| s.tempo).fold(song.globals.tempo, f32::min).max(20.0);
    let samples_per_bar = crate::SAMPLE_RATE * 60.0 / slowest_tempo * song.globals.meter.0 as f32;

    // 1. Compile graph instruments
    let mut instruments: Vec<CompiledInstrumentKind> = Vec::new();
    let mut instrument_names = Vec::new();
    for inst_def in &song.instruments {
        match compile_instrument(inst_def, samples_per_bar) {
            Ok(template) => {
                instruments.push(CompiledInstrumentKind::Graph(Box::new(template)));
                instrument_names.push(inst_def.name.clone());
            }
            Err(e) => {
                errors.push(e);
                // Keep the name, as for modules below: one broken instrument
                // is one error, not one more for every track that plays it.
                instruments.push(CompiledInstrumentKind::Bass(ModulePreset::default()));
                instrument_names.push(inst_def.name.clone());
            }
        }
    }

    // 1b. Compile module instruments
    for mod_def in &song.module_defs {
        match compile_module_def(mod_def) {
            Ok(kind) => {
                instruments.push(kind);
                instrument_names.push(mod_def.name.clone());
            }
            Err(errs) => {
                errors.extend(errs);
                // Keep the name registered so tracks and scenes that reference
                // this module do not produce a cascade of "unknown instrument" errors.
                instruments.push(CompiledInstrumentKind::Bass(ModulePreset::default()));
                instrument_names.push(mod_def.name.clone());
            }
        }
    }

    // 1c. Validate automation targets against the registry
    errors.extend(validate_automations(song));
    errors.extend(validate_midi(song));
    errors.extend(validate_scale(song));
    errors.extend(validate_perform(song));

    // 2. Compile patterns (with scale context for degree resolution)
    let (intervals, root_pc) = scale_context(song);
    let mut patterns = Vec::new();
    for pat_def in &song.patterns {
        match compile_pattern(pat_def, &intervals, root_pc) {
            Ok(p) => patterns.push(p),
            Err(e) => errors.push(e),
        }
    }

    // 3. Compile buses
    let mut buses = Vec::new();
    for bus_def in &song.buses {
        let chain = match song.bus_chains.iter().find(|bc| bc.bus_name == bus_def.name) {
            Some(bc) => match compile_fx_chain(&format!("bus '{}'", bus_def.name), &bc.chain, samples_per_bar) {
                Ok(c) => c,
                Err(e) => {
                    errors.push(e);
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        buses.push(CompiledBus { name: bus_def.name.clone(), fx_chain: chain });
    }

    // 3b. Return chains on the global sends, and chains that belong to nothing
    let mut reverb_return = Vec::new();
    let mut delay_return = Vec::new();
    for bc in &song.bus_chains {
        match bc.bus_name.as_str() {
            "reverb_return" => match compile_fx_chain("reverb_return", &bc.chain, samples_per_bar) {
                Ok(c) => reverb_return = c,
                Err(e) => errors.push(e),
            },
            "delay_return" => match compile_fx_chain("delay_return", &bc.chain, samples_per_bar) {
                Ok(c) => delay_return = c,
                Err(e) => errors.push(e),
            },
            name if !song.buses.iter().any(|b| b.name == name) => errors.push(CompileError::new(format!(
                "chain '{}' has no `bus {}` declaration (or use reverb_return / delay_return for the global sends)",
                name, name
            ))),
            // Names that do match a declared bus were already compiled in step 3.
            _ => {}
        }
    }

    // 3c. A track on a `module input` plays what comes in, so it needs no
    // `play`: it is given a bar of rests, under the empty name the parser
    // leaves. Only a song with such a track gets one.
    let unplayed: Vec<&TrackDef> = song
        .tracks
        .iter()
        .chain(song.scenes.iter().flat_map(|s| s.tracks.iter()))
        .filter(|t| t.play.is_empty())
        .collect();
    if unplayed.iter().any(|t| plays_input(song, &t.using_instrument)) {
        patterns.push(CompiledPattern {
            name: String::new(),
            steps: vec![CompiledStep::Rest; 16],
            steps_per_row: 16,
            lanes: Vec::new(),
        });
        // The rests are for the live tracks alone.
        for t in unplayed.iter().filter(|t| !plays_input(song, &t.using_instrument)) {
            errors.push(CompileError::new(format!(
                "track '{}': no `play <pattern>`; only a track using a `module input` goes without",
                t.name
            )));
        }
    }

    // 4. Compile tracks. A `play` line that transforms its pattern adds the
    // transformed versions to `patterns`, and a plan to `plays` when loops
    // differ.
    let ctx = transform::Ctx { intervals: &intervals, root: root_pc };
    let mut plays = Vec::new();
    let mut tracks = Vec::new();
    for track_def in &song.tracks {
        match compile_track(
            track_def,
            &instrument_names,
            &mut patterns,
            &mut plays,
            &ctx,
            &buses,
            None,
            samples_per_bar,
        ) {
            Ok(t) => tracks.push(t),
            Err(e) => errors.push(e),
        }
    }

    // 4b. A sidechain source has to name something that exists, and a track
    // cannot duck against itself. Getting this wrong used to be impossible
    // because there was nothing to get wrong: everything ducked the kick.
    {
        let known =
            |name: &str| song.tracks.iter().any(|t| t.name == name) || instrument_names.iter().any(|n| n == name);
        let mut check = |amount: Option<f32>, source: &Option<String>, owner: &str| {
            let Some(name) = source else { return };
            if !known(name) {
                errors
                    .push(CompileError::new(format!("{}: sidechain from='{}' names no track or module", owner, name)));
            } else if owner == name {
                errors.push(CompileError::new(format!(
                    "{}: sidechain from='{}' would duck the track against itself",
                    owner, name
                )));
            } else if amount.unwrap_or(song.globals.sidechain) <= 0.0 {
                errors.push(CompileError::new(format!(
                    "{}: sidechain from='{}' has no amount, so it does nothing. Write `sidechain 0.4 from={}`",
                    owner, name, name
                )));
            }
        };
        check(Some(song.globals.sidechain), &song.globals.sidechain_source, "song");
        for t in &song.tracks {
            check(t.sidechain, &t.sidechain_source, &t.name);
        }
        for scene in &song.scenes {
            for t in &scene.tracks {
                check(t.sidechain, &t.sidechain_source, &t.name);
            }
        }
    }

    // 4c. `choke <track>` names a track of the song, and both ends play an
    // `instrument`: a kit's open hat is already cut by its closed one, and
    // the other modules have nothing that fades a voice where it is.
    for t in &song.tracks {
        let Some(target) = &t.choke else { continue };
        let Some(other) = song.tracks.iter().find(|o| &o.name == target) else {
            errors.push(CompileError::new(format!(
                "track '{}': choke '{}' names no track (tracks: {})",
                t.name,
                target,
                song.tracks.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(", ")
            )));
            continue;
        };
        for end in [t, other] {
            let graph = instrument_names
                .iter()
                .position(|n| n == &end.using_instrument)
                .is_none_or(|i| instruments[i].as_graph().is_some());
            if !graph {
                errors.push(CompileError::new(format!(
                    "track '{}': choke '{}' needs both tracks to play an `instrument`, and '{}' plays the module '{}'. A `beats` kit needs none: its `hat` already cuts its `openhat`",
                    t.name, target, end.name, end.using_instrument
                )));
                break;
            }
        }
    }

    // 5. Compile master. A `limiter` in it is left out: the engine's output
    // stage limits every song on its true peak, after it and after the gain
    // that levels the song, so one here could only limit a level that is
    // about to change.
    let master = match &song.master {
        Some(m) => {
            let chain = without_limiter(&m.chain);
            let labels = chain.iter().map(|n| n.label.clone()).collect();
            match compile_fx_chain("master", &chain, samples_per_bar) {
                Ok(c) => CompiledMaster { fx_chain: c, labels },
                Err(e) => {
                    errors.push(e);
                    CompiledMaster { fx_chain: Vec::new(), labels: Vec::new() }
                }
            }
        }
        None => CompiledMaster { fx_chain: Vec::new(), labels: Vec::new() },
    };

    // 6. Compile scenes
    let mut scenes = Vec::new();
    for scene_def in &song.scenes {
        match compile_scene(
            song,
            scene_def,
            &instrument_names,
            &mut patterns,
            &mut plays,
            &ctx,
            &buses,
            &tracks,
            samples_per_bar,
        ) {
            Ok(s) => scenes.push(s),
            Err(e) => errors.push(e),
        }
    }

    // 6b. What the variant pads can have a track play. After everything
    // else that adds patterns, so a song with none of them compiles to what
    // it always has.
    let variants = track::compile_variants(song, &mut patterns, &mut plays, &ctx, &mut errors);

    // 7. Compile arrangement
    let scene_names: Vec<&str> = scenes.iter().map(|s| s.name.as_str()).collect();
    let mut arrangement = Vec::new();
    for entry in &song.arrangement {
        if let Some(idx) = scene_names.iter().position(|&n| n == entry.scene_name) {
            arrangement.push((idx, entry.repeat));
        } else {
            errors.push(CompileError {
                line: 0,
                message: format!("unknown scene '{}' in arrangement", entry.scene_name),
            });
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    // Compile groove blocks
    let grooves: Vec<CompiledGroove> = song
        .grooves
        .iter()
        .map(|g| {
            let lanes = g
                .lanes
                .iter()
                .map(|l| CompiledGrooveLane {
                    midi_note: drum_name_to_midi(&l.drum_name),
                    swing_override: l.swing,
                    nudge: l.nudge.unwrap_or(0.0),
                })
                .collect();
            CompiledGroove { name: g.name.clone(), lanes }
        })
        .collect();

    // Apply first groove block to all drum patterns (simple model: one active groove)
    if let Some(groove) = grooves.first() {
        for pat in &mut patterns {
            for lane in &mut pat.lanes {
                for gl in &groove.lanes {
                    if gl.midi_note == lane.midi_note {
                        lane.swing_override = gl.swing_override;
                        lane.nudge = gl.nudge;
                    }
                }
            }
        }
    }

    Ok(CompiledSong {
        globals: song.globals.clone(),
        instruments,
        instrument_names,
        patterns,
        tracks,
        buses,
        master,
        scenes,
        plays,
        variants,
        arrangement,
        grooves,
        reverb_return,
        delay_return,
        automations: song.automations.iter().map(|a| compile_automation(song, a, a.over)).collect(),
        slowest_tempo: self::slowest_tempo(song),
    })
}

/// A lane as the engine plays it: its keyframes in the terms of what it
/// moves. `validate_automations` has already refused what does not fit, so
/// a keyframe that still does not is left as written.
pub(super) fn compile_automation(song: &Song, a: &AutomationDef, over: Option<u32>) -> CompiledAutomation {
    let unit = |i: usize| a.units.get(i).and_then(|u| u.as_deref());
    let (keyframes, reach) = match reach::reach(song, &a.target, false) {
        Ok(Some(r)) => {
            let keys = a.keyframes.iter().enumerate();
            (keys.map(|(i, &v)| reach::value_of(&r.kind, r.arg, v, unit(i)).unwrap_or(v)).collect(), Some(r.reach))
        }
        _ => {
            let spec = validate::lane_module_param(song, &a.target);
            let keys = a.keyframes.iter().enumerate();
            let value = |(i, &v): (usize, &f32)| match (unit(i), spec) {
                (Some(u), Some(spec)) => spec.value_from_quantity(v, u).unwrap_or(v),
                _ => v,
            };
            (keys.map(value).collect(), None)
        }
    };
    CompiledAutomation { target: a.target.clone(), keyframes, reach, over }
}

/// The slowest tempo a song can be played at: its own, its scenes', and the
/// bottom of any knob on `tempo` (60 BPM for a knob with no range). Never
/// under 20 BPM, the slowest the engine plays.
pub fn slowest_tempo(song: &Song) -> f32 {
    let written = song.scenes.iter().filter_map(|s| s.tempo).fold(song.globals.tempo, f32::min);
    song.midi
        .iter()
        .filter(|m| m.target.trim() == "tempo")
        .map(|m| match &m.range {
            Some(ends) => ends.iter().map(|e| e.value).fold(f32::MAX, f32::min),
            None => 60.0,
        })
        .fold(written, f32::min)
        .max(20.0)
}
