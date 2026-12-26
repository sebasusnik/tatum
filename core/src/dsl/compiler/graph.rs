//! Graph instruments: `instrument { ... }` blocks become graph templates,
//! one node spec per node, and every node in an effect chain goes through
//! the same `node_def_to_spec`.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::*;
use crate::dsl::error::CompileError;
use crate::graph::{GraphBuilder, GraphError, GraphTemplate};
use crate::effects::eq::Band;
use crate::graph::node::{port, NodeSpec};
use crate::primitives::oscillator::Waveform;
use crate::primitives::lfo::LfoWaveform;
use crate::primitives::filter::FilterType;

use super::params::{filter_env_params, filter_lfo_params, first_float_param, float_param_at, named_param};

// ── Instrument compilation ──

pub(super) fn compile_instrument(inst: &InstrumentDef, samples_per_bar: f32) -> Result<GraphTemplate, CompileError> {
    let mut builder = GraphBuilder::new();
    let mut name_to_idx: Vec<(String, u8)> = Vec::new();
    let mut noise_seed = 42u32;
    let mut osc_drift_seed = 1000u32; // unique drift seed per oscillator
                                      // The instrument's name as a number, for its random nodes: two
                                      // instruments written alike do not play the same bubbles.
    let name_seed = name_hash(&inst.name);
    // What each graph node draws its own chance from ([`node_key`]).
    let mut keys = [0u32; crate::graph::MAX_GRAPH_NODES];
    let full = |line: Line| {
        CompileError::at(line.0, format!(
        "instrument '{}': more than {} nodes (an envelope counts twice, it brings its own VCA); split it into two instruments, or share a filter through `mix`",
        inst.name, crate::graph::MAX_GRAPH_NODES
    ))
    };

    // "out" and "mix" are always available as implicit nodes
    let has_mix = has_implicit_mix(inst);

    // Create implicit "mix" node if referenced
    // Which nodes make their own signal and read nothing wired into them.
    let mut sources = 0u32;
    if has_mix {
        let idx = builder.try_add_node(NodeSpec::Mix).map_err(|_| full(inst.line))?;
        name_to_idx.push((String::from("mix"), idx));
    }

    // An envelope nothing flows into, wired towards a port, is a control
    // source, not a VCA: those connections leave from the envelope itself, so
    // `fenv > gain(2) > filt.cutoff` sweeps the filter instead of multiplying
    // silence. Its other connections still leave from the VCA, which with
    // nothing in it is silent: a stray `adsr(...) as e` then `e > mix` adds
    // nothing to the sound, as it never did, rather than its curve as DC.
    let fed = |alias: &str| inst.connections.iter().any(|c| c.to == alias && c.port.is_none());
    let to_port = connections_towards_a_port(&inst.connections);
    let mut env_sources: Vec<(String, u8)> = Vec::new();

    // Create explicit nodes
    for (at, node_def) in inst.nodes.iter().enumerate() {
        let noises = noise_seed;
        // A `gain` under zero turns a control signal upside down on its way
        // to a port. It is compiled as the gain of the same size, which is
        // what the table checks, and turned over after.
        let upside_down = upside_down_gain(inst, node_def, &to_port)?;
        let node_def = upside_down.as_ref().unwrap_or(node_def);
        let mut spec =
            node_def_to_spec(node_def, &mut noise_seed, &mut osc_drift_seed, samples_per_bar).map_err(|e| {
                if e.line == 0 {
                    CompileError::at(node_def.line.0, e.message)
                } else {
                    e
                }
            })?;
        let key = node_key(inst, at);
        if let (true, NodeSpec::Gain { amount }) = (upside_down.is_some(), &mut spec) {
            *amount = -*amount;
        }
        if let NodeSpec::Lfo { seed, .. } = &mut spec {
            *seed = crate::rng::stir(key ^ RANDOM_DRAW, name_seed);
        }
        if let NodeSpec::Tape { seed, .. } = &mut spec {
            *seed = crate::rng::stir(key ^ RANDOM_DRAW, name_seed);
        }
        if let NodeSpec::Rand { seed, .. } | NodeSpec::Wander { seed, .. } | NodeSpec::Dust { seed, .. } = &mut spec {
            // Its own name and the instrument's, not its place among the
            // nodes: another node declared before it leaves its curve alone.
            // Nor does it take a number from the count the `noise` nodes
            // share, so a noise declared after it is the noise it was.
            *seed = crate::rng::stir(key ^ RANDOM_DRAW, name_seed);
            noise_seed = noises;
        }
        // An envelope is two nodes, itself and its VCA: the key is on both.
        let first = builder.node_count();
        keys.iter_mut().skip(first).take(2).for_each(|k| *k = key);

        if matches!(spec, NodeSpec::Env { .. }) {
            // Envelope+VCA pattern: an envelope in a signal chain means
            // "multiply audio by envelope". We create two nodes:
            //   1. Env node (generates the 0-1 envelope curve)
            //   2. VCA node (multiplies: input[0] * input[1])
            // The alias (e.g., "amp") points to the VCA so that:
            //   - `filter > amp` connects filter → VCA input 1 (audio)
            //   - Env is auto-wired to VCA input 0 (envelope curve)
            //   - VCA output = envelope * audio
            let env_idx = builder.try_add_node(spec).map_err(|_| full(node_def.line))?;
            let vca_idx = builder.try_add_node(NodeSpec::Vca).map_err(|_| full(node_def.line))?;
            builder.connect(env_idx, vca_idx); // env → VCA input 0, its first
            if let Some(ref alias) = node_def.alias {
                name_to_idx.push((alias.clone(), vca_idx));
                if !fed(alias) {
                    env_sources.push((alias.clone(), env_idx));
                    // Wired towards a port, with no sound through it: the
                    // voice does not wait for this one to end.
                    if inst.connections.iter().zip(to_port.iter()).any(|(c, &t)| t && c.from == *alias) {
                        builder.mark_control(env_idx);
                    }
                }
            }
        } else {
            let source = !crate::nodes::takes_input(&node_def.kind);
            let idx = builder.try_add_node(spec).map_err(|_| full(node_def.line))?;
            sources |= (source as u32) << idx;
            if let Some(ref alias) = node_def.alias {
                name_to_idx.push((alias.clone(), idx));
            }
        }
    }

    // Create "out" as Output node
    let out_idx = builder.try_add_node(NodeSpec::Output).map_err(|_| full(inst.line))?;
    name_to_idx.push((String::from("out"), out_idx));

    control_kept_out_of_the_sound(inst, &to_port, &env_sources)?;

    // Second pass: create connections
    for (conn, &control) in inst.connections.iter().zip(to_port.iter()) {
        let as_control = if control { find_node(&env_sources, &conn.from) } else { None };
        let from_idx = as_control
            .or_else(|| find_node(&name_to_idx, &conn.from))
            .ok_or_else(|| CompileError::at(conn.line.0, unknown_node(&inst.name, &conn.from)))?;
        let to_idx = find_node(&name_to_idx, &conn.to)
            .ok_or_else(|| CompileError::at(conn.line.0, unknown_node(&inst.name, &conn.to)))?;
        let port = match conn.port {
            None => port::AUDIO,
            Some(ref p) => connection_port(inst, conn, p)?,
        };
        if conn.port.is_none() && sources & (1 << to_idx) != 0 {
            return Err(CompileError::at(conn.line.0, into_a_source(inst, conn)));
        }
        // An envelope's name is its VCA's; its time ports are on the
        // envelope itself, the node made just before.
        let on_envelope = matches!(port, port::ATTACK | port::DECAY | port::RELEASE)
            && inst
                .nodes
                .iter()
                .any(|n| n.alias.as_deref() == Some(&conn.to) && matches!(n.kind.as_str(), "adsr" | "perc"));
        let to_idx = if on_envelope { to_idx - 1 } else { to_idx };
        builder.try_connect_port(from_idx, to_idx, port).map_err(|_| {
            CompileError::at(
                conn.line.0,
                format!(
                    "instrument '{}': more than {} connections into '{}'; gather them in a `mix` first",
                    inst.name,
                    crate::graph::node::MAX_NODE_INPUTS,
                    conn.to
                ),
            )
        })?;
    }

    let mut template = builder.try_build().map_err(|e| match e {
        GraphError::Cycle { stuck } => {
            // `stuck` is the loop and everything downstream of it. Peel off
            // the nodes that feed no other stuck node until only the loop is
            // left, so the message names the nodes to rewire and not `out`.
            let edges: Vec<(u8, u8)> = inst.connections.iter()
                .filter_map(|c| Some((find_node(&name_to_idx, &c.from)?, find_node(&name_to_idx, &c.to)?)))
                .collect();
            let mut stuck = stuck;
            loop {
                let tail = (0..32u8).find(|&i| stuck & (1 << i) != 0
                    && !edges.iter().any(|&(a, b)| a == i && stuck & (1 << b) != 0));
                match tail {
                    Some(i) => stuck &= !(1 << i),
                    None => break,
                }
            }
            let names: Vec<&str> = name_to_idx.iter()
                .filter(|(n, i)| stuck & (1 << i) != 0 && !n.starts_with("_anon_"))
                .map(|(n, _)| n.as_str())
                .collect();
            // The first connection between two stuck nodes is where the loop
            // shows in the file.
            let line = inst.connections.iter()
                .find(|c| [&c.from, &c.to].iter().all(|n| find_node(&name_to_idx, n).is_some_and(|i| stuck & (1 << i) != 0)))
                .map_or(inst.line, |c| c.line);
            CompileError::at(line.0, format!(
                "instrument '{}': the connections loop back on themselves ({} feed each other); a node cannot take its own output as input",
                inst.name, names.join(", ")
            ))
        }
        _ => CompileError::at(inst.line.0, format!("instrument '{}': {:?}", inst.name, e)),
    })?;
    template.output_gain = inst.gain.unwrap_or(1.0);
    template.analog = inst.analog.unwrap_or(0.0);
    template.seed = name_seed;
    template.keys = keys;
    // `pan=` on a source puts that source somewhere; with one, a `pan` node
    // or a `spread`, the instrument is stereo.
    let mut pans = [0.0f32; crate::graph::MAX_GRAPH_NODES];
    for node in &inst.nodes {
        if let (Some(pos), Some(alias)) = (named_param(&node.params, "pan"), node.alias.as_deref()) {
            if let Some(idx) = find_node(&name_to_idx, alias) {
                pans[idx as usize] = pos;
            }
        }
    }
    template.set_stereo(inst.spread.unwrap_or(0.0), pans);
    // `glide=` on any oscillator slides the whole voice: the oscillators of
    // a note move together. The longest written is the one.
    let glide_ms = inst
        .nodes
        .iter()
        .filter(|n| n.kind == "osc")
        .filter_map(|n| named_param(&n.params, "glide"))
        .fold(0.0f32, f32::max);
    template.glide_samples = (glide_ms * 0.001 * crate::SAMPLE_RATE) as u32;
    Ok(template)
}

/// `gain(-1)` on a control signal's way to a port: the node written with the
/// amount over zero, for the caller to compile and then turn over. `None`
/// for any other node. An error where the gain carries sound: there a minus
/// was most likely decibels (`gain(-6)` for the gain of -6 dB, which is
/// `gain(0.5)`), and what it would do instead is flip the polarity, which
/// nobody hears until it cancels against something.
///
/// It carries sound when a wire leaving it does not head for a port, and
/// also when what leaves it can get to `out` along plain wires: through an
/// envelope or a filter that is tapped for a port as well as heard.
fn upside_down_gain(inst: &InstrumentDef, node: &NodeDef, to_port: &[bool]) -> Result<Option<NodeDef>, CompileError> {
    let amount = match (node.kind.as_str(), first_float_param(&node.params)) {
        ("gain", Some(a)) if a < 0.0 => a,
        _ => return Ok(None),
    };
    let alias = node.alias.as_deref().unwrap_or("");
    if amount < -10.0 {
        return Err(CompileError::at(
            node.line.0,
            format!("gain: amount = {} is out of range (-10..0 on a control signal's way to a port)", amount),
        ));
    }
    let mut leaving = inst.connections.iter().zip(to_port.iter()).filter(|(c, _)| c.from == alias).peekable();
    // What it reaches along plain wires, one link at a time.
    let mut heard: Vec<&str> = Vec::from([alias]);
    let mut at = 0;
    while at < heard.len() {
        let from = heard[at];
        for c in inst.connections.iter().filter(|c| c.port.is_none() && c.from == from) {
            if !heard.contains(&c.to.as_str()) {
                heard.push(c.to.as_str());
            }
        }
        at += 1;
    }
    if leaving.peek().is_none() || !leaving.all(|(_, &towards)| towards) || heard.contains(&"out") {
        return Err(CompileError::at(
            node.line.0,
            format!(
                "instrument '{}': gain({}) is under zero, which turns a control signal upside down on its way to a port (`lfo(2, 1) > gain(-1) > filt.cutoff`); this one carries sound. A gain takes no decibels: if {} dB was meant, that is `gain({:.2})`",
                inst.name,
                amount,
                amount,
                crate::math::pow(10.0, amount / 20.0)
            ),
        ));
    }
    let mut turned = node.clone();
    if let Some(p) = turned.params.iter_mut().find(|p| matches!(p, Param::Float(_) | Param::Expr(_))) {
        *p = Param::Float(-amount);
    }
    Ok(Some(turned))
}

/// Whether the instrument gets a `mix` node nobody declared, which then
/// stands first among its nodes.
fn has_implicit_mix(inst: &InstrumentDef) -> bool {
    inst.nodes.iter().any(|n| n.alias.as_deref() == Some("mix") || n.kind == "mix")
        || inst.connections.iter().any(|c| c.to == "mix" || c.from == "mix")
}

/// Where the node named `alias` stands among the nodes `compile_instrument`
/// makes, counted as it counts them: an implicit `mix` first, and an
/// envelope taking two places, itself and then its VCA. For an envelope this
/// is the envelope, not the VCA its name is wired by.
pub(super) fn instrument_node_index(inst: &InstrumentDef, alias: &str) -> Option<usize> {
    let mut at = has_implicit_mix(inst) as usize;
    for node in &inst.nodes {
        if node.alias.as_deref() == Some(alias) {
            return Some(at);
        }
        at += if matches!(node.kind.as_str(), "adsr" | "perc") { 2 } else { 1 };
    }
    None
}

/// The waveform word of a source node, with its `width=` for a pulse. A width
/// on any other shape is an error rather than a knob that does nothing.
fn node_waveform(node: &NodeDef) -> Result<Waveform, CompileError> {
    let word = node
        .params
        .iter()
        .find_map(|p| if let Param::Waveform(w) = p { Some(w.as_str()) } else { None })
        .unwrap_or("sine");
    let width = named_param(&node.params, "width");
    if width.is_some() && word != "pulse" {
        return Err(CompileError::new(format!(
            "{}: `width=` sets a pulse's duty cycle, and this one is {}; write `pulse` to use it",
            node.kind, word
        )));
    }
    match word {
        "sine" => Ok(Waveform::Sine),
        "saw" => Ok(Waveform::Saw),
        "square" => Ok(Waveform::Square),
        "triangle" => Ok(Waveform::Triangle),
        "pulse" => Ok(Waveform::Pulse(width.unwrap_or(0.5))),
        other => Err(CompileError::new(format!("{}: unknown waveform '{}'", node.kind, other))),
    }
}

/// A connection names a node that is not there. `kick` without its
/// parentheses is a name, so say how to make it the node; the same for the
/// rest of the kit.
fn unknown_node(instrument: &str, name: &str) -> String {
    match name {
        "kick" => format!("instrument '{instrument}': unknown node 'kick'; the kick node is written with its parentheses, `kick()` or `kick(A1)`"),
        "tom" => format!("instrument '{instrument}': unknown node 'tom'; the tom node is written with its parentheses, `tom()` or `tom(A2)`"),
        "hat" | "snare" | "clap" => format!("instrument '{instrument}': unknown node '{name}'; the {name} node is written with its parentheses, `{name}()`"),
        _ => format!("instrument '{instrument}': unknown node '{name}'"),
    }
}

/// `tom(note, ...)`: a kick's machinery with one fall instead of three -- a
/// sine that drops from `start` onto its note in `drop` ms, held and released.
/// It is the kick node's state with the snap and the chirp left out (the knee
/// and the chirp sit on the start), so the two share every line of DSP.
pub fn tom_spec(params: &[Param]) -> Result<NodeSpec, CompileError> {
    let opt = |name: &str, default: f32| named_param(params, name).unwrap_or(default);
    let note = float_param_at(params, 0).unwrap_or(110.0);
    // Unset (or 0), the hit starts 1.6 times over the note, a minor sixth:
    // the drop of a tom struck hard, heard as one drum and not as a sweep.
    let start = match opt("start", 0.0) {
        s if s > 0.0 => s,
        _ => 1.6 * note,
    };
    if start <= 1.1 * note {
        return Err(CompileError::new(format!(
            "tom: start={} is within 10% of the note {} or under it; a tom drops from its start onto its note, so the start sits over {:.0} Hz (or leave start= out)",
            start,
            note,
            1.1 * note
        )));
    }
    let click_db = opt("click", -80.0);
    Ok(NodeSpec::Kick {
        note,
        start,
        knee: start,
        snap_ms: 1.0,
        chirp: start,
        chirp_ms: 1.0,
        body_ms: opt("drop", 40.0),
        attack_ms: 0.0,
        hold_ms: opt("hold", 20.0),
        sag_db: 0.0,
        release_ms: opt("release", 250.0),
        phase: 0.0,
        click: if click_db <= -80.0 { 0.0 } else { crate::math::pow(10.0, click_db / 20.0) },
        tone: opt("tone", 2500.0),
        drive: opt("drive", 0.0),
        vary: opt("vary", 0.0),
        vary_pitch: 0.0,
    })
}

/// `kick(note, ...)`: the times come in ms and the levels in dB, as written;
/// the spec takes cycles for the phase and a linear level for the click.
/// Public so that `tatum kick fit` builds every kick it tries by these rules.
///
/// With `heard=1` the note written is the note the kick is heard as
/// ([`crate::graph::node::kick_heard_hz`]), and the note it settles on is
/// found under it: a few steps of the settling note times written over
/// heard, each a rendering of the shape, not of the sound. A kick that is
/// still heard over the note written when it settles on 20 Hz is an error.
pub fn kick_spec(params: &[Param]) -> Result<NodeSpec, CompileError> {
    let written = float_param_at(params, 0).unwrap_or(50.0);
    if named_param(params, "heard").unwrap_or(0.0) < 0.5 {
        return kick_spec_on(params, written);
    }
    let mut note = written;
    for _ in 0..16 {
        let heard = crate::graph::node::kick_heard_hz(&kick_spec_on(params, note)?);
        let next = (note * written / heard).clamp(20.0, 200.0);
        let done = crate::math::abs(crate::math::ln(next / note)) < 1.0e-4;
        note = next;
        if done {
            break;
        }
    }
    // The steps only stop short of the note written at the floor of the
    // range: a sweep that lifts the note heard by more than there is room
    // under it. That kick is not the one asked for, so it is not built.
    let spec = kick_spec_on(params, note)?;
    let heard = crate::graph::node::kick_heard_hz(&spec);
    let over = 12.0 * crate::math::ln(heard / written) / core::f32::consts::LN_2;
    if crate::math::abs(over) > HEARD_WITHIN_ST {
        return Err(CompileError::new(format!(
            "kick: heard=1 cannot bring this kick to be heard on {} Hz: settling on {:.0} Hz, the lowest a kick goes, it is still heard {:.1} semitones over, on {:.1} Hz, because its sweep stays loud for too long; shorten body={} or lower knee= until it fits, or leave heard=1 out and write the note it settles on",
            written,
            note,
            over,
            heard,
            named_param(params, "body").unwrap_or(60.0),
        )));
    }
    Ok(spec)
}

/// How near the note written a `heard=1` kick has to be heard, in semitones:
/// a tenth of what an ear tells apart down there, and far over where the
/// steps stop when there is room under the note.
const HEARD_WITHIN_ST: f32 = 0.05;

/// The kick settling on `note`.
fn kick_spec_on(params: &[Param], note: f32) -> Result<NodeSpec, CompileError> {
    let opt = |name: &str, default: f32| named_param(params, name).unwrap_or(default);
    let start = opt("start", 800.0);
    if start <= 1.1 * note {
        return Err(CompileError::new(format!(
            "kick: start={} is within 10% of the note {} or under it; a kick falls from its start onto its note, so the start sits over {:.0} Hz",
            start,
            note,
            1.1 * note
        )));
    }
    // Unset (or 0), the knee is three times the note: an octave and a fifth
    // over it, where a body starts to read as a pitch falling rather than a
    // click. Held under the start, so a low start is one stage.
    let knee = match opt("knee", 0.0) {
        k if k > 0.0 => k,
        _ => (3.0 * note).min(start),
    };
    if knee <= 1.1 * note {
        return Err(CompileError::new(format!(
            "kick: knee={} is within 10% of the note {}; the body falls from the knee onto the note, so it sits over {:.0} Hz (or leave knee= out)",
            knee,
            note,
            1.1 * note
        )));
    }
    if knee > start {
        return Err(CompileError::new(format!(
            "kick: knee={} is over start={}; the snap falls from the start to the knee, so the knee sits at or under the start (equal to it, there is no snap)",
            knee, start
        )));
    }
    // Unset (or 0), no chirp: it starts where the snap does.
    let chirp = match opt("chirp", 0.0) {
        c if c > 0.0 => c,
        _ => start,
    };
    if chirp < start {
        return Err(CompileError::new(format!(
            "kick: chirp={} is under start={}; the chirp falls from its own top onto the start, so it sits over it (or leave chirp= out)",
            chirp, start
        )));
    }
    let click_db = opt("click", -80.0);
    Ok(NodeSpec::Kick {
        note,
        start,
        knee,
        snap_ms: opt("snap", 6.0),
        chirp,
        chirp_ms: opt("chirp_time", 1.0),
        body_ms: opt("body", 60.0),
        attack_ms: opt("attack", 0.0),
        hold_ms: opt("hold", 60.0),
        sag_db: opt("sag", 0.0),
        release_ms: opt("release", 180.0),
        phase: opt("phase", 0.0) / 360.0,
        click: if click_db <= -80.0 { 0.0 } else { crate::math::pow(10.0, click_db / 20.0) },
        tone: opt("tone", 3000.0),
        drive: opt("drive", 0.0),
        vary: opt("vary", 0.0),
        vary_pitch: opt("vary_pitch", 0.0),
    })
}

/// A named option of `kind` as written, or the default its table gives: the
/// drum nodes keep their defaults in one place, the table the docs are made
/// from.
fn named_or_default(kind: &str, params: &[Param], name: &str) -> f32 {
    named_param(params, name).unwrap_or_else(|| crate::nodes::arg_at(kind, Some(name), 0).map_or(0.0, |a| a.default))
}

/// Which of all the streams the random sources could draw is the one they
/// do. Any number gives streams of the same kind; this one was picked among
/// them for what the sounds of `sounds/liquid` were made to, with the seeds
/// they had before (which came from each node's place in the graph). With
/// it the bubbles still measure as the record they were made after, at
/// every rate (`core/tests/liquid_sounds.rs`: 36 of the first 1650 numbers
/// do; the count of pings alone goes from 4.3 to 6.3 a second with the
/// stream), and of those 36 it is the one that leaves
/// `sounds/liquid_kit.synth` nearest what it was: no band of the whole
/// song moves by over 0.35 dB, nor its `sheen` alone by over 0.4 dB of
/// loudness, where the others take that part up to 7 dB down.
const RANDOM_DRAW: u32 = 624;

/// A name as a number (FNV-1a).
fn name_hash(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// What node `at` of an instrument draws its own chance from: its name
/// (`as name`), or without one its kind and which of the unnamed nodes of
/// that kind it is. Not its place among all the nodes, so adding, removing
/// or moving another node leaves it what it was. What still moves it: a new
/// name, and for unnamed nodes of one kind, their order among themselves.
fn node_key(inst: &InstrumentDef, at: usize) -> u32 {
    let unnamed = |n: &NodeDef| n.alias.as_deref().is_none_or(|a| a.starts_with("_anon_"));
    let node = &inst.nodes[at];
    match node.alias.as_deref() {
        Some(alias) if !unnamed(node) => name_hash(alias),
        _ => {
            let nth = inst.nodes[..at].iter().filter(|n| n.kind == node.kind && unnamed(n)).count();
            crate::rng::stir(name_hash(&node.kind) ^ 0x6b69_6e64, nth as u32)
        }
    }
}

/// What the hiss of each `tape` of a chain is drawn from: the name of what
/// the chain belongs to (`owner`: a track, a bus, the master) and the node's
/// own label, or without one which of the chain's unlabelled tapes it is.
/// Not its place among the other nodes, so one written in front of it leaves
/// its hiss what it was, and two tracks' tapes do not hiss as one.
pub(super) fn tape_seeds<'a>(
    owner: &str,
    steps: &mut [crate::graph::node::ChainStep],
    labels: impl Iterator<Item = Option<&'a str>>,
) {
    let mut unlabelled = 0;
    for (step, label) in steps.iter_mut().zip(labels) {
        if let NodeSpec::Tape { seed, .. } = &mut step.spec {
            let key = match label {
                Some(l) => name_hash(l),
                None => {
                    unlabelled += 1;
                    crate::rng::stir(name_hash("tape") ^ 0x6b69_6e64, unlabelled - 1)
                }
            };
            *seed = crate::rng::stir(key ^ RANDOM_DRAW, name_hash(owner));
        }
    }
}

pub(super) fn node_def_to_spec(
    node: &NodeDef,
    noise_seed: &mut u32,
    osc_drift_seed: &mut u32,
    samples_per_bar: f32,
) -> Result<NodeSpec, CompileError> {
    let problems = crate::nodes::validate(&node.kind, &node.params);
    if !problems.is_empty() {
        return Err(CompileError::new(problems.join("; ")));
    }
    match node.kind.as_str() {
        "osc" => {
            let wf = node_waveform(node)?;
            let freq = first_float_param(&node.params).unwrap_or(440.0);
            let seed = *osc_drift_seed;
            *osc_drift_seed += 1;
            let pitch_semitones = named_param(&node.params, "pitch").unwrap_or(0.0);
            let pitch_env = named_param(&node.params, "pitch_env").unwrap_or(0.0);
            let pitch_decay = named_param(&node.params, "pitch_decay").unwrap_or(5.0) / 1000.0;
            Ok(NodeSpec::Osc {
                waveform: wf,
                freq,
                drift_seed: seed,
                fixed: false,
                pitch_semitones,
                pitch_env,
                pitch_decay,
            })
        }
        "fixosc" => {
            let wf = node_waveform(node)?;
            let freq = first_float_param(&node.params).unwrap_or(440.0);
            let seed = *osc_drift_seed;
            *osc_drift_seed += 1;
            Ok(NodeSpec::Osc {
                waveform: wf,
                freq,
                drift_seed: seed,
                fixed: true,
                pitch_semitones: 0.0,
                pitch_env: 0.0,
                pitch_decay: 0.005,
            })
        }
        "pitch_osc" => {
            let wf = node_waveform(node)?;
            let start_freq = float_param_at(&node.params, 0).unwrap_or(300.0);
            let end_freq = float_param_at(&node.params, 1).unwrap_or(55.0);
            let decay = named_param(&node.params, "decay").or_else(|| float_param_at(&node.params, 2)).unwrap_or(0.995);
            let fast = named_param(&node.params, "fast").unwrap_or(0.99);
            // Unset, mid is the start: one stage, the sweep as it always was,
            // rising or falling. Written, it has to sit between the two ends,
            // or one of the stages would run the wrong way.
            let mid_freq = match named_param(&node.params, "mid") {
                None => start_freq,
                Some(m) => {
                    let (low, high) = (start_freq.min(end_freq), start_freq.max(end_freq));
                    if m < low || m > high {
                        let (side, at) = if m > high { ("over", high) } else { ("under", low) };
                        let which = if at == start_freq { "start" } else { "end" };
                        return Err(CompileError::new(format!(
                            "pitch_osc: mid={} is {} the {} frequency {}; the fast stage goes from the start to mid, then the slow one from mid to the end, so mid sits between {} and {}",
                            m, side, which, at, start_freq, end_freq
                        )));
                    }
                    m
                }
            };
            Ok(NodeSpec::PitchOsc { waveform: wf, start_freq, end_freq, decay, mid_freq, fast })
        }
        "kick" => kick_spec(&node.params),
        "tom" => tom_spec(&node.params),
        "hat" => {
            let opt = |name: &str| named_or_default("hat", &node.params, name);
            let (decay_ms, band, floor, noise, pitch, vary) =
                (opt("decay"), opt("band"), opt("floor"), opt("noise"), opt("pitch"), opt("vary"));
            // Found here, once, so a hit costs nothing more for it.
            let gain = crate::graph::drums::hat_gain(decay_ms, band, floor, noise, pitch, vary);
            Ok(NodeSpec::Hat { decay_ms, band, floor, noise, pitch, gain, vary })
        }
        "snare" => {
            let opt = |name: &str| named_or_default("snare", &node.params, name);
            Ok(NodeSpec::Snare {
                note: float_param_at(&node.params, 0).unwrap_or(185.0),
                snap_ms: opt("snap"),
                body_ms: opt("body"),
                wires_ms: opt("wires"),
                band: opt("band"),
                balance: opt("balance"),
                drive: opt("drive"),
                vary: opt("vary"),
            })
        }
        "clap" => {
            let opt = |name: &str| named_or_default("clap", &node.params, name);
            Ok(NodeSpec::Clap {
                // A whole number: the table says so, and a fraction was
                // refused with the rest of the arguments above.
                bursts: opt("bursts"),
                spacing_ms: opt("spacing"),
                tail_ms: opt("tail"),
                band: opt("band"),
                vary: opt("vary"),
            })
        }
        "noise" => {
            *noise_seed += 1;
            Ok(NodeSpec::Noise { seed: *noise_seed })
        }
        "lfo" => {
            let rate = float_param_at(&node.params, 0).unwrap_or(1.0);
            let depth = float_param_at(&node.params, 1).unwrap_or(0.5);
            let bars = named_param(&node.params, "bars").unwrap_or(0.0);
            let phase = named_param(&node.params, "phase");
            let mut shape = LfoWaveform::Sine;
            for p in node.params.iter() {
                if let Param::Waveform(w) = p {
                    shape = LfoWaveform::from_word(w).ok_or_else(|| {
                        CompileError::new(format!(
                            "lfo: '{}' is not a shape; `shape=` takes {}",
                            w,
                            crate::primitives::lfo::LFO_SHAPES.join(", ")
                        ))
                    })?;
                }
            }
            if bars <= 0.0 && phase.is_some() {
                return Err(CompileError::new(String::from(
                    "lfo: `phase=` is where a bar line falls in the cycle of an lfo with `bars=`; this one starts again with each note, so write `bars=` too or leave it out",
                )));
            }
            // The seed is given by where the node stands: `compile_instrument`.
            Ok(NodeSpec::Lfo { rate, depth, bars, phase: phase.unwrap_or(0.0), shape, seed: 1 })
        }
        "vel" => Ok(NodeSpec::Vel { depth: float_param_at(&node.params, 0).unwrap_or(1.0) }),
        "key" => Ok(NodeSpec::Key {
            depth: float_param_at(&node.params, 0).unwrap_or(1.0),
            from: named_or_default("key", &node.params, "from"),
        }),
        // The random sources take their seeds from the same count as the
        // noise, so two in one instrument differ; `compile_instrument` then
        // stirs the instrument's name in, so two instruments do as well.
        "rand" => {
            *noise_seed += 1;
            Ok(NodeSpec::Rand {
                spread: float_param_at(&node.params, 0).unwrap_or(1.0),
                bias: named_param(&node.params, "bias").unwrap_or(0.0),
                glide_ms: named_param(&node.params, "glide").unwrap_or(0.0),
                seed: *noise_seed,
            })
        }
        "wander" => {
            *noise_seed += 1;
            Ok(NodeSpec::Wander {
                rate: float_param_at(&node.params, 0).unwrap_or(1.0),
                depth: float_param_at(&node.params, 1).unwrap_or(0.5),
                jitter: named_param(&node.params, "jitter").unwrap_or(0.5),
                seed: *noise_seed,
            })
        }
        "dust" => {
            *noise_seed += 1;
            Ok(NodeSpec::Dust {
                density: float_param_at(&node.params, 0).unwrap_or(5.0),
                jitter: named_param(&node.params, "jitter").unwrap_or(1.0),
                spread_db: named_param(&node.params, "spread").unwrap_or(0.0),
                level_db: named_param(&node.params, "level").unwrap_or(0.0),
                seed: *noise_seed,
            })
        }
        "adsr" => {
            let a = float_param_at(&node.params, 0).unwrap_or(0.01);
            let d = float_param_at(&node.params, 1).unwrap_or(0.1);
            let s = float_param_at(&node.params, 2).unwrap_or(0.7);
            let r = float_param_at(&node.params, 3).unwrap_or(0.3);
            Ok(NodeSpec::Env { a, d, s, r })
        }
        "perc" => {
            let a = float_param_at(&node.params, 0).unwrap_or(0.001);
            let d = float_param_at(&node.params, 1).unwrap_or(0.3);
            Ok(NodeSpec::Env { a, d, s: 0.0, r: 0.01 })
        }
        "lowpass" => {
            let cutoff = float_param_at(&node.params, 0).unwrap_or(1000.0);
            let res = float_param_at(&node.params, 1).unwrap_or(0.01);
            let (ea, ed, es, er, edepth) = filter_env_params(&node.params);
            Ok(NodeSpec::Biquad {
                filter_type: FilterType::LowPass,
                cutoff,
                resonance: res,
                env_attack: ea,
                env_decay: ed,
                env_sustain: es,
                env_release: er,
                env_depth: edepth,
                lfo: filter_lfo_params(&node.params),
            })
        }
        "highpass" => {
            let cutoff = float_param_at(&node.params, 0).unwrap_or(1000.0);
            let res = float_param_at(&node.params, 1).unwrap_or(0.01);
            let (ea, ed, es, er, edepth) = filter_env_params(&node.params);
            Ok(NodeSpec::Biquad {
                filter_type: FilterType::HighPass,
                cutoff,
                resonance: res,
                env_attack: ea,
                env_decay: ed,
                env_sustain: es,
                env_release: er,
                env_depth: edepth,
                lfo: filter_lfo_params(&node.params),
            })
        }
        "bandpass" => {
            let cutoff = float_param_at(&node.params, 0).unwrap_or(1000.0);
            let res = float_param_at(&node.params, 1).unwrap_or(0.5);
            let (ea, ed, es, er, edepth) = filter_env_params(&node.params);
            Ok(NodeSpec::Biquad {
                filter_type: FilterType::BandPass,
                cutoff,
                resonance: res,
                env_attack: ea,
                env_decay: ed,
                env_sustain: es,
                env_release: er,
                env_depth: edepth,
                lfo: filter_lfo_params(&node.params),
            })
        }
        "ladder" => {
            let cutoff = float_param_at(&node.params, 0).unwrap_or(1000.0);
            let res = float_param_at(&node.params, 1).unwrap_or(0.5);
            let (ea, ed, es, er, edepth) = filter_env_params(&node.params);
            Ok(NodeSpec::Ladder {
                cutoff,
                resonance: res,
                env_attack: ea,
                env_decay: ed,
                env_sustain: es,
                env_release: er,
                env_depth: edepth,
                lfo: filter_lfo_params(&node.params),
            })
        }
        "svf" => {
            let cutoff = float_param_at(&node.params, 0).unwrap_or(1000.0);
            let res = float_param_at(&node.params, 1).unwrap_or(0.01);
            let (ea, ed, es, er, edepth) = filter_env_params(&node.params);
            let mut bandpass = false;
            for p in node.params.iter() {
                if let Param::Waveform(w) = p {
                    match w.as_str() {
                        w if crate::nodes::SVF_BANDPASS.contains(&w) => bandpass = true,
                        other => {
                            return Err(CompileError::new(format!(
                                "svf: '{}' is not a mode; `morph=` turns it from lowpass to highpass, and the word is `bandpass`",
                                other
                            )))
                        }
                    }
                }
            }
            let morph = named_param(&node.params, "morph");
            if bandpass && morph.is_some() {
                return Err(CompileError::new(String::from(
                    "svf: `morph=` turns the lowpass into the highpass, and this one is the bandpass; write one or the other",
                )));
            }
            Ok(NodeSpec::Svf {
                cutoff,
                resonance: res,
                morph: morph.unwrap_or(0.0),
                bandpass,
                ring: named_param(&node.params, "ring").unwrap_or(0.0),
                env_attack: ea,
                env_decay: ed,
                env_sustain: es,
                env_release: er,
                env_depth: edepth,
                lfo: filter_lfo_params(&node.params),
            })
        }
        "mix" => Ok(NodeSpec::Mix),
        "pan" => Ok(NodeSpec::Pan { pos: float_param_at(&node.params, 0).unwrap_or(0.0) }),
        "gain" => {
            let amount = float_param_at(&node.params, 0).unwrap_or(1.0);
            Ok(NodeSpec::Gain { amount })
        }
        "saturate" | "drive" => {
            let drive = float_param_at(&node.params, 0).unwrap_or(1.0);
            Ok(NodeSpec::Saturator { drive })
        }
        "tape" => {
            use crate::effects::tape::{Settings, ARGS};
            let amount = float_param_at(&node.params, 0).unwrap_or(0.5);
            // The seed is given by what the node stands in: `tape_seed`.
            Ok(NodeSpec::Tape { set: Settings::new(amount, ARGS.map(|a| named_param(&node.params, a))), seed: 1 })
        }
        "chorus" => {
            let mix = float_param_at(&node.params, 0).unwrap_or(0.3);
            use crate::effects::chorus::{DELAY_MS, DEPTH_MS, LFO_HZ};
            Ok(NodeSpec::Chorus {
                mix,
                rate: named_param(&node.params, "rate").unwrap_or(LFO_HZ),
                depth: named_param(&node.params, "depth").unwrap_or(DEPTH_MS),
                delay: named_param(&node.params, "delay").unwrap_or(DELAY_MS),
                bbd: named_param(&node.params, "bbd").unwrap_or(0.0),
            })
        }
        "bitcrush" => {
            let bits = float_param_at(&node.params, 0).unwrap_or(8.0);
            let rate = float_param_at(&node.params, 1).unwrap_or(0.0);
            Ok(NodeSpec::Bitcrusher { bits, rate })
        }
        "compressor" => {
            let threshold = float_param_at(&node.params, 0).unwrap_or(-3.0);
            let ratio = named_param(&node.params, "ratio").unwrap_or(3.0);
            let attack_ms = named_param(&node.params, "attack").unwrap_or(20.0);
            let release_ms = named_param(&node.params, "release").unwrap_or(100.0);
            let makeup = named_param(&node.params, "makeup").unwrap_or(1.0);
            Ok(NodeSpec::Compressor { threshold_db: threshold, ratio, attack_ms, release_ms, makeup })
        }
        "limiter" => {
            let threshold = float_param_at(&node.params, 0).unwrap_or(0.95);
            Ok(NodeSpec::Limiter { threshold })
        }
        "tilt" => {
            let amount = float_param_at(&node.params, 0).unwrap_or(0.0);
            Ok(NodeSpec::TiltEq { amount })
        }
        "eq" => {
            let low = named_param(&node.params, "low").unwrap_or(0.0);
            let mid = named_param(&node.params, "mid").unwrap_or(0.0);
            let high = named_param(&node.params, "high").unwrap_or(0.0);
            Ok(NodeSpec::ThreeBandEq { low, mid, high })
        }
        "bell" | "lowshelf" | "highshelf" => {
            let band = match node.kind.as_str() {
                "bell" => Band::Bell,
                "lowshelf" => Band::LowShelf,
                _ => Band::HighShelf,
            };
            let freq = float_param_at(&node.params, 0).unwrap_or(1000.0);
            let gain_db = float_param_at(&node.params, 1).unwrap_or(0.0);
            let q = float_param_at(&node.params, 2).or_else(|| named_param(&node.params, "q")).unwrap_or(1.0);
            Ok(NodeSpec::ParamEq { band, freq, gain_db, q })
        }
        "clip" => {
            let drive = float_param_at(&node.params, 0).unwrap_or(1.0);
            let ceiling_db = named_param(&node.params, "ceiling").unwrap_or(0.0);
            let exact = named_param(&node.params, "exact").unwrap_or(0.0) >= 0.5;
            Ok(NodeSpec::Clip { drive, ceiling: crate::math::db_to_linear(ceiling_db), exact })
        }
        "transient" => {
            let attack_db = float_param_at(&node.params, 0).unwrap_or(0.0);
            let sustain_db = float_param_at(&node.params, 1).unwrap_or(0.0);
            Ok(NodeSpec::Transient { attack_db, sustain_db })
        }
        "glue" => Ok(NodeSpec::Glue {
            amount: float_param_at(&node.params, 0).unwrap_or(crate::effects::glue::DEFAULT_AMOUNT),
            ratio: named_param(&node.params, "ratio").unwrap_or(crate::effects::glue::DEFAULT_RATIO),
            attack_ms: named_param(&node.params, "attack").unwrap_or(crate::effects::glue::DEFAULT_ATTACK_MS),
            release_ms: named_param(&node.params, "release").unwrap_or(0.0),
            hp: named_param(&node.params, "hp").unwrap_or(crate::effects::glue::DEFAULT_HP),
        }),
        "mono" => {
            Ok(NodeSpec::BassMono { freq: float_param_at(&node.params, 0).unwrap_or(crate::stereo::SIDE_FLOOR_HZ) })
        }
        "delay" => {
            // The division is its own kind of argument and takes no place
            // among the positional ones: the feedback is the first number,
            // with the division written before it or not. (Counted as the
            // first positional, `delay(1/8, 0.4)` lost its 0.4.)
            let sync_div = match node.params.iter().find_map(|p| match p {
                Param::RhythmDiv(num, den) => Some((*num, *den)),
                _ => None,
            }) {
                Some((num, den)) if num == 0 || den == 0 => {
                    return Err(CompileError::new(format!(
                        "delay: {}/{} is not a note division; write one like 1/8, 3/16 (a dotted eighth) or 1/12 (an eighth triplet)",
                        num, den
                    )));
                }
                Some((num, den)) => num as f32 / den as f32,
                None => 0.25,
            };
            let feedback = first_float_param(&node.params).unwrap_or(0.3);
            let named = |name: &str| named_param(&node.params, name).unwrap_or(0.0);
            Ok(NodeSpec::Delay {
                sync_div,
                feedback,
                wow: named("wow"),
                flutter: named("flutter"),
                damp: named("damp"),
                low: named("low"),
                drive: named("drive"),
                offset: named("offset"),
            })
        }
        "reverb" => {
            let room_size = float_param_at(&node.params, 0).unwrap_or(0.5);
            Ok(NodeSpec::Reverb { room_size })
        }
        "hall" => Ok(NodeSpec::Hall {
            size: float_param_at(&node.params, 0).unwrap_or(0.5),
            damp: named_param(&node.params, "damp").unwrap_or(0.6),
            low: named_param(&node.params, "low").unwrap_or(crate::effects::hall::DEFAULT_LOW),
            depth: named_param(&node.params, "mod").unwrap_or(crate::effects::hall::DEFAULT_MOD),
            predelay: named_param(&node.params, "predelay").unwrap_or(0.0),
            attack: named_param(&node.params, "attack").unwrap_or(0.0),
            air: named_param(&node.params, "air").unwrap_or(0.0),
            grain: named_param(&node.params, "grain").unwrap_or(0.0),
        }),
        "phaser" => {
            let mix = float_param_at(&node.params, 0).unwrap_or(0.5);
            let bars = named_param(&node.params, "bars").unwrap_or(0.0);
            let hz = named_param(&node.params, "hz").unwrap_or(if bars > 0.0 { 0.0 } else { 0.3 });
            let stages = named_param(&node.params, "stages").unwrap_or(6.0) as u8;
            let feedback = named_param(&node.params, "feedback").unwrap_or(0.4);
            let depth = named_param(&node.params, "depth").unwrap_or(1.0);
            Ok(NodeSpec::Phaser { mix, hz, bars, stages, feedback, depth })
        }
        "vowel" => {
            let words: Vec<&str> = node
                .params
                .iter()
                .filter_map(|p| if let Param::Waveform(w) = p { Some(w.as_str()) } else { None })
                .collect();
            let mut idx = Vec::new();
            for w in &words {
                match crate::effects::formant::vowel_index(w) {
                    Some(i) => idx.push(i),
                    None => return Err(CompileError::new(format!("vowel: '{}' is not a vowel (a, e, i, o, u)", w))),
                }
            }
            if idx.is_empty() {
                return Err(CompileError::new(String::from(
                    "vowel: needs one or two vowels, e.g. vowel(a, o, bars=2)",
                )));
            }
            let from = idx[0];
            let to = *idx.get(1).unwrap_or(&from);
            let bars = named_param(&node.params, "bars").unwrap_or(0.0);
            let hz = named_param(&node.params, "hz").unwrap_or(if bars > 0.0 { 0.0 } else { 0.25 });
            let mix = named_param(&node.params, "mix").unwrap_or(1.0);
            Ok(NodeSpec::Vowel { from, to, hz, bars, mix })
        }
        "capture" => {
            let bars = float_param_at(&node.params, 0).or_else(|| named_param(&node.params, "bars")).unwrap_or(2.0);
            let start = named_param(&node.params, "start").unwrap_or(0.0);
            let speed = named_param(&node.params, "speed").unwrap_or(1.0);
            let reverse = named_param(&node.params, "reverse").unwrap_or(0.0) >= 0.5;
            let mix = named_param(&node.params, "mix").unwrap_or(1.0);
            Ok(NodeSpec::Capture {
                samples: (bars * samples_per_bar) as u32,
                start_samples: (start * samples_per_bar) as u32,
                speed,
                reverse,
                mix,
            })
        }
        "autowah" | "envfilter" => {
            let sens = float_param_at(&node.params, 0).unwrap_or(0.7);
            let base = named_param(&node.params, "base").unwrap_or(300.0);
            let range = named_param(&node.params, "range").unwrap_or(2200.0);
            let q = named_param(&node.params, "peak").unwrap_or(0.75);
            let attack_ms = named_param(&node.params, "attack").unwrap_or(8.0);
            let release_ms = named_param(&node.params, "release").unwrap_or(200.0);
            let down = named_param(&node.params, "down").unwrap_or(0.0) > 0.5;
            let wobble = named_param(&node.params, "wobble").unwrap_or(0.0);
            let wobble_hz = named_param(&node.params, "wobble_hz").unwrap_or(5.0);
            let mut mode = 0u8;
            for p in node.params.iter() {
                if let Param::Waveform(w) = p {
                    mode = match w.as_str() {
                        "lowpass" | "lp" => 0,
                        "bandpass" | "bp" => 1,
                        "highpass" | "hp" => 2,
                        other => {
                            return Err(CompileError::new(format!(
                                "autowah: '{}' is not a mode (lowpass, bandpass, highpass)",
                                other
                            )))
                        }
                    };
                }
            }
            Ok(NodeSpec::AutoWah { sens, base, range, q, attack_ms, release_ms, mode, down, wobble, wobble_hz })
        }
        "panenv" => {
            let depth = float_param_at(&node.params, 0).unwrap_or(0.6);
            let attack_ms = named_param(&node.params, "attack").unwrap_or(5.0);
            let release_ms = named_param(&node.params, "release").unwrap_or(300.0);
            Ok(NodeSpec::PanEnv { depth, attack_ms, release_ms })
        }
        "autopan" => {
            let depth = float_param_at(&node.params, 0).unwrap_or(0.5);
            let bars = named_param(&node.params, "bars").unwrap_or(0.0);
            let hz = named_param(&node.params, "hz").unwrap_or(if bars > 0.0 { 0.0 } else { 0.25 });
            Ok(NodeSpec::AutoPan { hz, bars, depth })
        }
        other => Err(CompileError { line: 0, message: format!("unknown node type '{}'", other) }),
    }
}

/// The port a connection lands on, once it is checked against the node it
/// goes into: an oscillator's `width` only on a pulse, the `svf`'s `morph`
/// only when it is not the bandpass.
fn connection_port(inst: &InstrumentDef, conn: &ConnectionDef, name: &str) -> Result<u8, CompileError> {
    let err = |message: String| CompileError::at(conn.line.0, format!("instrument '{}': {}", inst.name, message));
    let Some(node) = inst.nodes.iter().find(|n| n.alias.as_deref() == Some(conn.to.as_str())) else {
        return Err(err(format!(
            "'{}' has no ports, so there is no `{}.{}`; a port is on an oscillator or a filter: `osc1.fm`, `filt.cutoff`",
            conn.to, conn.to, name
        )));
    };
    let ports = crate::nodes::ports(&node.kind);
    let kind = crate::nodes::lookup(&node.kind).map_or(node.kind.as_str(), |d| d.name);
    if name == "cutoff" && matches!(kind, "lowpass" | "highpass" | "bandpass") {
        return Err(err(format!(
            "'{}' is a {}, a biquad, which goes unstable when its cutoff is moved every sample; make it an `svf` or a `ladder`, whose `cutoff` port stays bounded under anything",
            conn.to, node.kind
        )));
    }
    if !ports.iter().any(|p| p.name == name) {
        let known: Vec<&str> = ports.iter().map(|p| p.name).collect();
        return Err(err(if known.is_empty() {
            format!("'{}' is a {}, which has no ports to modulate", conn.to, node.kind)
        } else {
            let base =
                format!("'{}' is a {}, which has no `{}` port (it has {})", conn.to, node.kind, name, known.join(", "));
            match closest_port(name, &known) {
                Some(near) => format!("{}. Did you mean `{}.{}`?", base, conn.to, near),
                None => base,
            }
        }));
    }
    let word = |w: &str| node.params.iter().any(|p| matches!(p, Param::Waveform(x) if x == w));
    if name == "width" && !crate::nodes::port_fits(name, word) {
        return Err(err(format!(
            "`{}.width` moves a pulse's duty cycle, and '{}' is not a pulse; write `{} pulse(...)`",
            conn.to, conn.to, node.kind
        )));
    }
    if name == "rate" && node.kind == "lfo" && named_param(&node.params, "bars").is_some_and(|b| b > 0.0) {
        return Err(err(format!(
            "`{}.rate` speeds an lfo up and slows it down, and '{}' keeps the song's time with `bars=`: nothing can move its rate",
            conn.to, conn.to
        )));
    }
    if name == "ring" && named_param(&node.params, "ring").is_none_or(|r| r <= 0.0) {
        return Err(err(format!(
            "`{}.ring` makes the ring written with `ring=` longer and shorter, and '{}' has none: write one for it to set out from, like `svf(..., ring=80ms)`",
            conn.to, conn.to
        )));
    }
    if name == "morph" && !crate::nodes::port_fits(name, word) {
        return Err(err(format!(
            "`{}.morph` turns the lowpass into the highpass, and '{}' is the bandpass, which has no mode to turn",
            conn.to, conn.to
        )));
    }
    Ok(port::from_name(name).expect("every documented port has a number"))
}

/// A plain connection into a node that makes its own signal: an oscillator,
/// the noise, an LFO, a whole drum. The node reads nothing that comes in, so
/// the connection compiled and what it carried was never heard. What was
/// meant is the two together, which is `mix`, or to move the node, which is
/// one of its ports.
fn into_a_source(inst: &InstrumentDef, conn: &ConnectionDef) -> String {
    let node = inst.nodes.iter().find(|n| n.alias.as_deref() == Some(conn.to.as_str()));
    let kind = node.map_or("", |n| crate::nodes::lookup(&n.kind).map_or(n.kind.as_str(), |d| d.name));
    let named = |alias: &str| if alias.starts_with("_anon_") { String::from(kind) } else { format!("'{}'", alias) };
    let from = match inst.nodes.iter().find(|n| n.alias.as_deref() == Some(conn.from.as_str())) {
        Some(n) if conn.from.starts_with("_anon_") => format!("the {}", n.kind),
        _ => format!("'{}'", conn.from),
    };
    let to = named(&conn.to);
    let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) || kind == "lfo" { "an" } else { "a" };
    let ports: Vec<&str> = node.map_or(Vec::new(), |n| crate::nodes::ports(&n.kind).iter().map(|p| p.name).collect());
    let or_port = if ports.is_empty() || conn.to.starts_with("_anon_") {
        String::new()
    } else {
        format!(", or into one of its ports to move it (`{}.{}`)", conn.to, ports[0])
    };
    format!(
        "instrument '{}': {} goes into {}, and {} {} makes its own signal and takes nothing in: {} would not be heard. To hear both, wire each into `mix`{}",
        inst.name, from, to, article, kind, from, or_port
    )
}

/// The port of a node that a misspelt one was most likely meant to be, if
/// any is near enough: `cutof` is `cutoff`, `res` is nothing an `svf` has.
fn closest_port<'a>(name: &str, known: &[&'a str]) -> Option<&'a str> {
    let limit = (name.len() / 2).clamp(1, 2);
    known.iter().map(|k| (crate::params::levenshtein(name, k), *k)).filter(|(d, _)| *d <= limit).min().map(|(_, k)| k)
}

/// For each connection, whether what it carries ends up on a port: it lands
/// on one, or the node it goes into is wired on towards one (`e > gain(2) >
/// f.cutoff` is two connections, and both are). Worked back from the ports,
/// one pass per link of the longest chain.
fn connections_towards_a_port(connections: &[ConnectionDef]) -> Vec<bool> {
    let mut towards: Vec<bool> = connections.iter().map(|c| c.port.is_some()).collect();
    loop {
        let mut grew = false;
        for i in 0..connections.len() {
            if !towards[i] && connections.iter().zip(towards.iter()).any(|(c, &t)| t && c.from == connections[i].to) {
                towards[i] = true;
                grew = true;
            }
        }
        if !grew {
            return towards;
        }
    }
}

/// What moves a port is a control signal, not sound: an LFO, an envelope
/// nothing flows into, or a `gain` fed only by those. One of them wired into
/// a port and into the sound as well (`e > gain(2) as g`, `g > f.cutoff`,
/// `g > mix`) would put its curve in the output as DC, a full-scale offset on
/// every note for an envelope, so that second connection is refused. (An
/// envelope's own connections towards `out` leave from its VCA, which with
/// nothing in it is silent, and are left alone.) Only a graph with a port in
/// it can get here.
fn control_kept_out_of_the_sound(
    inst: &InstrumentDef,
    to_port: &[bool],
    env_sources: &[(String, u8)],
) -> Result<(), CompileError> {
    if !to_port.iter().any(|&t| t) {
        return Ok(());
    }
    let kind = |alias: &str| {
        inst.nodes
            .iter()
            .find(|n| n.alias.as_deref() == Some(alias))
            .map_or("", |n| crate::nodes::lookup(&n.kind).map_or(n.kind.as_str(), |d| d.name))
    };
    let envelope = |alias: &str| find_node(env_sources, alias).is_some();
    // The gains that carry nothing but control, found one link at a time.
    let mut control: Vec<&str> = Vec::new();
    loop {
        let before = control.len();
        for node in inst.nodes.iter() {
            let Some(alias) = node.alias.as_deref() else { continue };
            if control.contains(&alias) || kind(alias) != "gain" {
                continue;
            }
            let mut inputs =
                inst.connections.iter().zip(to_port.iter()).filter(|(c, _)| c.to == alias && c.port.is_none());
            let mut any = false;
            let all = inputs.all(|(c, &t)| {
                any = true;
                crate::nodes::is_control(kind(&c.from))
                    || (t && envelope(&c.from))
                    || control.contains(&c.from.as_str())
            });
            if any && all {
                control.push(alias);
            }
        }
        if control.len() == before {
            break;
        }
    }
    for (conn, &t) in inst.connections.iter().zip(to_port.iter()) {
        if t || conn.port.is_some()
            || !(crate::nodes::is_control(kind(&conn.from)) || control.contains(&conn.from.as_str()))
        {
            continue;
        }
        let Some(port) = inst.connections.iter().zip(to_port.iter()).find(|(c, &t)| t && c.from == conn.from) else {
            continue;
        };
        let from = if conn.from.starts_with("_anon_") { kind(&conn.from) } else { conn.from.as_str() };
        let lands = match port.0.port {
            Some(ref p) => format!("`{}.{}`", port.0.to, p),
            None => format!("'{}', on its way to a port", port.0.to),
        };
        return Err(CompileError::at(
            conn.line.0,
            format!(
                "instrument '{}': '{}' carries a control signal, not sound: it goes into {}. Wired into '{}' as well it would sit in the output as DC; take this connection out, or feed '{}' from something that sounds",
                inst.name, from, lands, conn.to, conn.to
            ),
        ));
    }
    Ok(())
}

fn find_node(names: &[(String, u8)], name: &str) -> Option<u8> {
    names.iter().find(|(n, _)| n == name).map(|(_, idx)| *idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pitch_osc(params: Vec<Param>) -> Result<NodeSpec, CompileError> {
        let node = NodeDef { kind: String::from("pitch_osc"), alias: None, params, line: Line(1) };
        node_def_to_spec(&node, &mut 0, &mut 0, 88200.0)
    }

    fn sweep(start: f32, end: f32) -> Vec<Param> {
        Vec::from([Param::Waveform(String::from("sine")), Param::Float(start), Param::Float(end), Param::Float(0.999)])
    }

    #[test]
    fn a_rising_sweep_with_no_mid_is_one_stage() {
        let spec = pitch_osc(sweep(50.0, 300.0)).expect("a rising sweep compiles");
        let one_stage = NodeSpec::PitchOsc {
            waveform: Waveform::Sine,
            start_freq: 50.0,
            end_freq: 300.0,
            decay: 0.999,
            mid_freq: 50.0,
            fast: 0.99,
        };
        assert_eq!(format!("{spec:?}"), format!("{one_stage:?}"));
    }

    #[test]
    fn a_mid_over_the_start_is_an_error() {
        let mut params = sweep(300.0, 50.0);
        params.push(Param::Named(String::from("mid"), 400.0));
        let e = pitch_osc(params).expect_err("mid over the start");
        assert!(format!("{e}").contains("mid=400 is over the start frequency 300"), "{e}");
    }

    #[test]
    fn a_mid_under_the_end_is_an_error() {
        let mut params = sweep(300.0, 50.0);
        params.push(Param::Named(String::from("mid"), 40.0));
        let e = pitch_osc(params).expect_err("mid under the end");
        assert!(format!("{e}").contains("mid=40 is under the end frequency 50"), "{e}");
    }

    /// A rising sweep takes a mid too, between its ends, and one outside
    /// them is named on the side it falls.
    #[test]
    fn a_rising_sweep_keeps_its_mid_between_the_ends() {
        let mut inside = sweep(50.0, 300.0);
        inside.push(Param::Named(String::from("mid"), 200.0));
        assert!(pitch_osc(inside).is_ok());
        let mut over = sweep(50.0, 300.0);
        over.push(Param::Named(String::from("mid"), 400.0));
        let e = pitch_osc(over).expect_err("mid over the end");
        assert!(format!("{e}").contains("mid=400 is over the end frequency 300"), "{e}");
        let mut under = sweep(50.0, 300.0);
        under.push(Param::Named(String::from("mid"), 40.0));
        let e = pitch_osc(under).expect_err("mid under the start");
        assert!(format!("{e}").contains("mid=40 is under the start frequency 50"), "{e}");
    }
}
