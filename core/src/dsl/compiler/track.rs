//! Tracks: which instrument plays which pattern, at what level, through
//! which insert chain and sends, with the arpeggiator if it has one. A scene
//! track compiles here too, filling what it leaves out from the top level.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::*;
use crate::dsl::error::CompileError;
use crate::dsl::parser::did_you_mean;
use crate::math;
use crate::graph::node::ChainStep;

use super::chains::check_unique_labels;
use super::compiled::{ArpConfig, CompiledBus, CompiledPattern, CompiledTrack, CompiledVariant, PlayPlan};
use super::transform;
use super::graph::node_def_to_spec;
use super::params::named_param;

// ── Track compilation ──

#[allow(clippy::too_many_arguments)]
pub(super) fn compile_track(
    track: &TrackDef,
    inst_names: &[String],
    patterns: &mut Vec<CompiledPattern>,
    plays: &mut Vec<PlayPlan>,
    ctx: &transform::Ctx,
    buses: &[CompiledBus],
    defaults: Option<&CompiledTrack>,
    samples_per_bar: f32,
) -> Result<CompiledTrack, CompileError> {
    // Left out here and wherever it could have come from.
    for (missing, word, like) in
        [(track.using_instrument.is_empty(), "using", "using lead"), (track.play.is_empty(), "play", "play riff")]
    {
        if missing {
            return Err(CompileError::new(format!("track '{}': has no `{}`, like `{}`", track.name, word, like)));
        }
    }
    let instrument_idx = inst_names.iter().position(|n| n == &track.using_instrument).ok_or_else(|| {
        let known: Vec<&str> = inst_names.iter().map(String::as_str).collect();
        CompileError::new(format!(
            "track '{}': unknown instrument '{}'{}",
            track.name,
            track.using_instrument,
            did_you_mean(&track.using_instrument, &known)
        ))
    })?;

    let lookup = |name: &str| {
        patterns.iter().position(|p| p.name == name).ok_or_else(|| {
            let known: Vec<&str> =
                patterns.iter().map(|p| p.name.as_str()).filter(|p| !PatternDef::is_inline(p)).collect();
            CompileError::at(
                track.play_line.0,
                format!("track '{}': unknown pattern '{}'{}", track.name, name, did_you_mean(name, &known)),
            )
        })
    };
    let base = lookup(&track.play)?;
    // A plain `play x` stays exactly what it always was: no new pattern.
    let (pattern_idx, play, play_text) = if track.play_also.is_empty() && track.transforms.is_empty() {
        (base, None, track.play_words())
    } else {
        let mut bases = alloc::vec![base];
        for name in &track.play_also {
            bases.push(lookup(name)?);
        }
        let text = transform::with_words(track.play_words(), &track.transforms);
        let (idx, plan) = transform::plan(&track.name, &bases, &track.transforms, text.clone(), patterns, ctx)?;
        let play = plan.map(|p| {
            plays.push(p);
            plays.len() - 1
        });
        (idx, play, text)
    };

    let velocity = track.velocity.unwrap_or_else(|| defaults.map(|d| d.velocity).unwrap_or(0.8));
    let level = track.level.unwrap_or_else(|| defaults.map(|d| d.level).unwrap_or(0.8));
    let pan = track.pan.unwrap_or_else(|| defaults.map(|d| d.pan).unwrap_or(0.0));
    let gate = track.gate.unwrap_or_else(|| defaults.map(|d| d.gate).unwrap_or(0.85));

    // Parse routing chain for insert FX and bus sends.
    // If scene track has no routing but a global default exists, inherit it.
    let mut insert_fx = Vec::new();
    let mut insert_fx_labels: Vec<Option<String>> = Vec::new();
    let mut bus_send = None;
    let mut to_master = true;

    if track.routing.is_empty() {
        if let Some(d) = defaults {
            insert_fx = d.insert_fx.clone();
            insert_fx_labels = d.insert_fx_labels.clone();
            bus_send = d.bus_send;
            to_master = d.to_master;
        }
    } else {
        for rnode in &track.routing {
            if let Some(bus_idx) = buses.iter().position(|b| b.name == rnode.kind) {
                bus_send = Some((bus_idx, 1.0));
                to_master = false;
            } else if rnode.kind == "master" {
                to_master = true;
            } else {
                let mut noise_seed = 100u32;
                let mut drift_seed = 9000u32;
                let node = NodeDef {
                    kind: rnode.kind.clone(),
                    alias: None,
                    params: rnode.params.clone(),
                    line: Line::default(),
                };
                let wet = named_param(&rnode.params, crate::nodes::WET).unwrap_or(1.0);
                match node_def_to_spec(&node, &mut noise_seed, &mut drift_seed, samples_per_bar) {
                    Ok(spec) => {
                        super::chains::takes_what_comes_in(&format!("track '{}'", track.name), &rnode.kind, &spec)?;
                        insert_fx.push(ChainStep { spec, wet });
                        insert_fx_labels.push(rnode.label.clone());
                    }
                    Err(e) => {
                        let bus = nearest_bus(&rnode.kind, buses);
                        return Err(CompileError::new(match bus {
                            Some(bus) => format!(
                                "track '{}': there is no effect or bus called '{}'. Did you mean '{}'?",
                                track.name, rnode.kind, bus
                            ),
                            None => format!(
                                "track '{}': {} (or declare `bus {}` if it is a bus)",
                                track.name, e.message, rnode.kind
                            ),
                        }));
                    }
                }
            }
        }
    }

    check_unique_labels(&format!("track '{}'", track.name), &insert_fx_labels)?;
    super::graph::tape_seeds(
        &format!("track '{}'", track.name),
        &mut insert_fx,
        insert_fx_labels.iter().map(|l| l.as_deref()),
    );

    let delay_send = track.delay_send.unwrap_or_else(|| defaults.map(|d| d.delay_send).unwrap_or(0.0));
    let reverb_send = track.reverb_send.unwrap_or_else(|| defaults.map(|d| d.reverb_send).unwrap_or(0.0));

    let arp = match &track.arp {
        Some(def) => compile_arp(&track.name, def)?,
        None => defaults.and_then(|d| d.arp),
    };

    Ok(CompiledTrack {
        name: track.name.clone(),
        instrument_idx,
        pattern_idx,
        velocity,
        level,
        pan,
        gate,
        insert_fx,
        insert_fx_labels,
        bus_send,
        to_master,
        delay_send,
        reverb_send,
        sidechain: track.sidechain.or_else(|| defaults.and_then(|d| d.sidechain)),
        sidechain_source: track.sidechain_source.clone().or_else(|| defaults.and_then(|d| d.sidechain_source.clone())),
        arp,
        choke: track.choke.clone().or_else(|| defaults.and_then(|d| d.choke.clone())),
        play,
        play_text,
    })
}

/// The bus that `name`, which is no node, is nearer to than to any effect.
fn nearest_bus<'a>(name: &str, buses: &'a [CompiledBus]) -> Option<&'a str> {
    if crate::nodes::lookup(name).is_some() {
        return None;
    }
    let off = |w: &str| crate::params::levenshtein(name, w);
    let effect = crate::nodes::suggest(name).map_or(3, off);
    let bus = buses.iter().map(|b| b.name.as_str()).min_by_key(|b| off(b))?;
    (off(bus) <= effect.min(2) && off(bus) < name.len()).then_some(bus)
}

/// How a variant pad's line reads, as the two things it can be: the `play`
/// it puts in, or the transforms it adds on top. One of the two is `None`.
pub fn variant_key(v: &PlayVariant) -> (Option<String>, Option<String>) {
    match &v.play {
        Some(play) => (Some(transform::describe(play, &v.play_also, &v.transforms)), None),
        None => (None, Some(String::from(transform::describe("", &[], &v.transforms).trim_start()))),
    }
}

/// The patterns the `midi` block's variant pads can switch a track to: for
/// each track, every `play` a pad can put in, every set of transforms a pad
/// can add, and every pair of the two. They are pushed onto `patterns` (and
/// `plays`, where loops differ), so a switch on the audio thread is one
/// index. A line that names no track or no pattern is an error with its
/// line number.
pub(super) fn compile_variants(
    song: &Song,
    patterns: &mut Vec<CompiledPattern>,
    plays: &mut Vec<PlayPlan>,
    ctx: &transform::Ctx,
    errors: &mut Vec<CompileError>,
) -> Vec<CompiledVariant> {
    let mut out = Vec::new();
    let lines: Vec<(&MidiMapDef, &PlayVariant, &str)> = song
        .midi
        .iter()
        .filter_map(|m| {
            let v = m.variant.as_ref()?;
            Some((m, v, m.target.split('.').nth(1)?))
        })
        .collect();
    let head = |m: &MidiMapDef| {
        let source = match m.source {
            MidiSource::Key(n) => format!("key {}", n),
            MidiSource::Pad(n) => format!("pad {}", n),
            _ => String::new(),
        };
        format!("midi: {} > {}", source, m.target.replace('.', " "))
    };
    let near = |name: &str, known: Vec<&str>| {
        super::reach::closest(name, &known).map(|n| format!(". Did you mean '{}'?", n)).unwrap_or_default()
    };
    let mut seen: Vec<&str> = Vec::new();
    for &(_, _, name) in &lines {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let own: Vec<&(&MidiMapDef, &PlayVariant, &str)> = lines.iter().filter(|l| l.2 == name).collect();
        let Some(track) = song.tracks.iter().find(|t| t.name == name) else {
            for (m, _, _) in own {
                let known = song.tracks.iter().map(|t| t.name.as_str()).collect();
                errors.push(CompileError::at(
                    m.line,
                    format!("{}: no track named '{}'{}", head(m), name, near(name, known)),
                ));
            }
            continue;
        };
        // Each thing a pad can put in once, however many pads ask for it.
        let mut puts: Vec<(&PlayVariant, String)> = Vec::new();
        let mut adds: Vec<(&PlayVariant, String)> = Vec::new();
        for (m, v, _) in own {
            let missing = v.play.iter().chain(v.play_also.iter()).find(|p| !patterns.iter().any(|c| &c.name == *p));
            if let Some(p) = missing {
                let known = song.patterns.iter().map(|p| p.name.as_str()).collect();
                errors
                    .push(CompileError::at(m.line, format!("{}: no pattern named '{}'{}", head(m), p, near(p, known))));
                continue;
            }
            // A pattern with no steps has nothing to count the track's place
            // by: the track would stand still while it is on.
            let empty = v
                .play
                .iter()
                .chain(v.play_also.iter())
                .find(|p| patterns.iter().any(|c| &c.name == *p && c.is_empty()));
            if let Some(p) = empty {
                errors.push(CompileError::at(
                    m.line,
                    format!("{}: pattern '{}' has no steps; for silence write rests, like `-*16`", head(m), p),
                ));
                continue;
            }
            match variant_key(v) {
                (Some(key), _) if !puts.iter().any(|p| p.1 == key) => puts.push((v, key)),
                (None, Some(key)) if !adds.iter().any(|a| a.1 == key) => adds.push((v, key)),
                _ => {}
            }
        }
        if (puts.len() + 1) * (adds.len() + 1) > transform::MAX_VARIANTS {
            errors.push(CompileError::new(format!(
                "midi: the pads give track '{}' {} patterns and {} transforms, {} versions in all; the most is {}",
                name,
                puts.len(),
                adds.len(),
                (puts.len() + 1) * (adds.len() + 1),
                transform::MAX_VARIANTS
            )));
            continue;
        }
        for put in core::iter::once(None).chain(puts.iter().enumerate().map(Some)) {
            for add in core::iter::once(None).chain(adds.iter().enumerate().map(Some)) {
                let (put_id, add_id) = (put.map(|p| p.0 as u16), add.map(|a| a.0 as u16));
                let (put, add) = (put.map(|p| p.1), add.map(|a| a.1));
                if put.is_none() && add.is_none() {
                    continue;
                }
                let (play, also, mut transforms) = match put {
                    Some((v, _)) => (v.play.as_deref().unwrap_or_default(), &v.play_also, v.transforms.clone()),
                    None => (track.play.as_str(), &track.play_also, track.transforms.clone()),
                };
                if let Some((v, _)) = add {
                    transforms.extend(v.transforms.iter().cloned());
                }
                let bases: Option<Vec<usize>> = core::iter::once(play)
                    .chain(also.iter().map(String::as_str))
                    .map(|n| patterns.iter().position(|p| p.name == n))
                    .collect();
                // A track whose own pattern is missing is already an error.
                let Some(bases) = bases else { continue };
                let text = match put {
                    Some(_) => transform::describe(play, also, &transforms),
                    None => transform::with_words(track.play_words(), &transforms),
                };
                let (pattern_idx, plan) = if bases.len() == 1 && transforms.is_empty() {
                    (bases[0], None)
                } else {
                    match transform::plan(name, &bases, &transforms, text, patterns, ctx) {
                        Ok(made) => made,
                        Err(e) => {
                            errors.push(e);
                            continue;
                        }
                    }
                };
                let plan = plan.map(|p| {
                    plays.push(p);
                    plays.len() - 1
                });
                out.push(CompiledVariant {
                    track: String::from(name),
                    play: put.map(|p| p.1.clone()),
                    with: add.map(|a| a.1.clone()),
                    put: put_id,
                    add: add_id,
                    pattern_idx,
                    plan,
                });
            }
        }
    }
    out
}

/// Validate and compile an `arp` clause. `arp off` yields `None`.
fn compile_arp(track_name: &str, def: &ArpDef) -> Result<Option<ArpConfig>, CompileError> {
    let pattern = match def.mode.as_str() {
        "off" => return Ok(None),
        "up" => 0.0,
        "down" => 0.5,
        "updown" => 1.0,
        other => {
            return Err(CompileError::new(format!(
                "track '{}': arp mode '{}' — expected up, down, updown or off",
                track_name, other
            )))
        }
    };
    let rate = def.rate.unwrap_or(16.0);
    if ![4.0, 8.0, 16.0, 32.0].contains(&rate) {
        return Err(CompileError::new(format!(
            "track '{}': arp rate {} — expected 4, 8, 16 or 32 (notes per bar)",
            track_name, rate
        )));
    }
    let gate = def.gate.unwrap_or(0.6);
    if !(0.1..=1.0).contains(&gate) {
        return Err(CompileError::new(format!("track '{}': arp gate {} — expected 0.1..1.0", track_name, gate)));
    }
    let octaves = def.octaves.unwrap_or(1.0);
    if !(1.0..=4.0).contains(&octaves) || octaves != math::floor(octaves) {
        return Err(CompileError::new(format!(
            "track '{}': arp octaves {} — expected 1, 2, 3 or 4",
            track_name, octaves
        )));
    }
    Ok(Some(ArpConfig { pattern, rate_mult: rate / 16.0, gate, octaves: octaves as u8 }))
}
