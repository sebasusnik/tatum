//! `<owner> <node> <argument>`: an argument of one named node, in a track's
//! chain, a bus's, the master's or an instrument's graph, as an `auto` lane
//! or a knob names it. Found here once, against the text, so the engine is
//! handed positions and never a name.
//!
//! The targets that were there before this (`<track> <node> wet`, and on a
//! chain node the ten names of `MASTER_AUTO_PARAMS`) are not answered here:
//! they keep the path they had, and a song that uses them plays as it did.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::dsl::ast::*;
use crate::nodes::{self, Arg};

use super::compiled::{Reach, ReachPlace};
use super::graph::{instrument_node_index, node_def_to_spec};
use super::validate::{chain_node_takes, MASTER_AUTO_PARAMS};

/// A chain node's dry/wet as an argument, for the chains whose `wet` no
/// target reached before: a bus's and the master's.
static WET_ARG: Arg =
    Arg { name: nodes::WET, min: 0.0, max: 1.0, default: 1.0, doc: "share of the node heard", whole: false };

/// A target found: where it is, and the argument's own row of the node
/// table, which has its range and its unit.
pub struct Reached {
    pub reach: Reach,
    pub arg: &'static Arg,
    /// The node's kind as written: `delay`, `svf`.
    pub kind: String,
    /// What the text gives the argument: the value written, else its default.
    pub written: f32,
}

/// One node as any of the four places writes it.
struct Found<'a> {
    place: ReachPlace,
    node: usize,
    kind: &'a str,
    params: &'a [Param],
}

/// The arguments of a `kind` of node written with `params` that can be
/// moved, in the table's order: what the error lists and the TUI offers.
pub fn movable(kind: &str, params: &[Param]) -> Vec<&'static str> {
    let Some(def) = nodes::lookup(kind) else { return Vec::new() };
    let Some(spec) = spec_of(kind, params) else { return Vec::new() };
    let mut names: Vec<&'static str> = Vec::new();
    for a in def.positional.iter().chain(def.named.iter()) {
        if spec.arg(a.name).is_some() && !names.contains(&a.name) {
            names.push(a.name);
        }
    }
    names
}

/// The arguments of a `kind` of node a lane or a knob can move, for the
/// reference: of the node written with nothing but the word it cannot be
/// written without (an oscillator's waveform, a `vowel`'s vowel).
pub fn movable_args(kind: &str) -> Vec<&'static str> {
    [&[][..], &[Param::Waveform(String::from("sine"))][..], &[Param::Waveform(String::from("a"))][..]]
        .into_iter()
        .map(|params| movable(kind, params))
        .find(|names| !names.is_empty())
        .unwrap_or_default()
}

fn spec_of(kind: &str, params: &[Param]) -> Option<crate::graph::node::NodeSpec> {
    let def = NodeDef { kind: String::from(kind), alias: None, params: params.to_vec(), line: Line::default() };
    // The seeds and the bar are of no account: only where the arguments
    // are kept is asked of this spec.
    node_def_to_spec(&def, &mut 0, &mut 0, 88200.0).ok()
}

/// What the text gives `arg` of a node: written by name, or in its place
/// among the positional ones, else the table's default.
fn written(kind: &str, params: &[Param], arg: &Arg) -> f32 {
    if let Some(v) = super::params::named_param(params, arg.name) {
        return v;
    }
    let at = nodes::lookup(kind).and_then(|d| d.positional.iter().position(|a| a.name == arg.name));
    at.and_then(|i| super::params::float_param_at(params, i)).unwrap_or(arg.default)
}

/// Whether `target` names an argument of a node. `knob`: the target is a
/// knob's, which reached the ten old names on a track's node as well as on
/// the master's; a lane only reached them on the master's. `Ok(None)`: it is not of
/// that form, or it is one of the targets that were there before. `Err`:
/// it names a node of the song and something the node cannot move.
pub fn reach(song: &Song, target: &str, knob: bool) -> Result<Option<Reached>, String> {
    let words: Vec<&str> = target.split('.').collect();
    let [owner, label, arg] = words.as_slice() else { return Ok(None) };
    let (owner, label, arg) = (*owner, *label, *arg);

    let mut found: Option<Found> = None;
    let mut owners = 0;
    let in_chain = |place: ReachPlace, chain: &mut dyn Iterator<Item = (&'_ str, &'_ [Param], Option<&'_ str>)>| {
        chain.enumerate().find(|(_, (_, _, l))| *l == Some(label)).map(|(node, _)| (place, node))
    };
    if owner == "master" {
        owners += 1;
        if let Some(m) = &song.master {
            // As the engine builds it: without a `limiter`.
            let chain: Vec<&ChainNode> = m.chain.iter().filter(|n| n.kind != "limiter").collect();
            let at = in_chain(
                ReachPlace::Master,
                &mut chain.iter().map(|n| (n.kind.as_str(), &n.params[..], n.label.as_deref())),
            );
            if let Some((place, node)) = at {
                found = Some(Found { place, node, kind: &chain[node].kind, params: &chain[node].params });
            }
        }
    }
    if let (None, Some(t)) = (&found, song.tracks.iter().find(|t| t.name == owner)) {
        owners += 1;
        // The effects of the chain, as `compile_track` counts them: a bus's
        // name and `master` are where it goes, not nodes of it.
        let chain: Vec<&RoutingNode> =
            t.routing.iter().filter(|n| n.kind != "master" && !song.buses.iter().any(|b| b.name == n.kind)).collect();
        let at = in_chain(
            ReachPlace::Track,
            &mut chain.iter().map(|n| (n.kind.as_str(), &n.params[..], n.label.as_deref())),
        );
        if let Some((place, node)) = at {
            found = Some(Found { place, node, kind: &chain[node].kind, params: &chain[node].params });
        }
    }
    if let (None, Some(b)) = (&found, song.buses.iter().position(|b| b.name == owner)) {
        owners += 1;
        if let Some(bc) = song.bus_chains.iter().find(|bc| bc.bus_name == owner) {
            let at = in_chain(
                ReachPlace::Bus(b),
                &mut bc.chain.iter().map(|n| (n.kind.as_str(), &n.params[..], n.label.as_deref())),
            );
            if let Some((place, node)) = at {
                found = Some(Found { place, node, kind: &bc.chain[node].kind, params: &bc.chain[node].params });
            }
        }
    }
    if let (None, Some(inst)) = (&found, song.instruments.iter().find(|i| i.name == owner)) {
        owners += 1;
        let def = inst.nodes.iter().find(|n| n.alias.as_deref() == Some(label));
        if let (Some(def), Some(node)) = (def, instrument_node_index(inst, label)) {
            found = Some(Found { place: ReachPlace::Instrument, node, kind: &def.kind, params: &def.params });
        }
    }

    let Some(f) = found else {
        // Nothing here by that name: the older forms say what is wrong,
        // unless the owner is real and only the node is not.
        if owners == 0 || arg == nodes::WET || MASTER_AUTO_PARAMS.contains(&arg) {
            return Ok(None);
        }
        return Err(format!(
            "'{}' has no node named '{}'; name one with `> effect(...) as {}` in a chain, or `effect(...) as {}` in an instrument",
            owner, label, label, label
        ));
    };

    // The targets that were there before keep the path they had.
    let chain = !matches!(f.place, ReachPlace::Instrument);
    if arg == nodes::WET {
        return match f.place {
            ReachPlace::Track => Ok(None),
            ReachPlace::Instrument => Err(format!(
                "'{}' is a node of an instrument, which has no `wet`: that is a chain node's. It moves {}",
                label,
                movable(f.kind, f.params).join(", ")
            )),
            _ => Ok(Some(Reached {
                reach: Reach { place: f.place, owner: String::from(owner), node: f.node, arg: WET_ARG.name },
                arg: &WET_ARG,
                kind: String::from(f.kind),
                written: super::params::named_param(f.params, nodes::WET).unwrap_or(1.0),
            })),
        };
    }
    let old_chain = matches!(f.place, ReachPlace::Master) || (knob && matches!(f.place, ReachPlace::Track));
    if chain && old_chain && MASTER_AUTO_PARAMS.contains(&arg) && chain_node_takes(f.kind, f.params, arg) {
        return Ok(None);
    }

    // A `gain` under zero turns a control signal over; what moves its
    // amount runs from 0 up, and would turn it back.
    if f.kind == "gain" && super::params::first_float_param(f.params).is_some_and(|a| a < 0.0) {
        return Err(format!(
            "'{}' is a gain under zero, which turns a control signal upside down, and a lane or a knob on it runs from 0 up and would turn it back; put a second `gain` after it and move that one",
            label
        ));
    }
    let names = movable(f.kind, f.params);
    let row = nodes::lookup(f.kind)
        .and_then(|d| d.positional.iter().chain(d.named.iter()).find(|a| a.name == arg))
        .filter(|a| names.contains(&a.name));
    let Some(row) = row else {
        let wet = if chain { "wet" } else { "" };
        let all: Vec<&str> = [wet].into_iter().filter(|w| !w.is_empty()).chain(names.iter().copied()).collect();
        let near = closest(arg, &all).map(|n| format!(" Did you mean '{}'?", n)).unwrap_or_default();
        return Err(if all.is_empty() {
            format!("'{}' is a {}, which has nothing that can be moved while it plays", label, f.kind)
        } else {
            format!(
                "'{}' is a {}, which has no '{}' that can be moved while it plays; it moves {}.{}",
                label,
                f.kind,
                arg,
                all.join(", "),
                near
            )
        });
    };
    // A filter's own envelope is struck by a note, and only where the
    // filter was written with a depth for it: anywhere else `edepth` would
    // be a lane that compiles and moves nothing.
    if row.name == "edepth" {
        if chain {
            return Err(format!(
                "'{}' is in a chain, where no note strikes a filter's envelope, so `edepth` moves nothing there; it moves on a filter inside an instrument",
                label
            ));
        }
        if written(f.kind, f.params, row) <= 0.0 {
            return Err(format!(
                "'{}' is written without `edepth=`, so its envelope is never struck and a lane or a knob on `edepth` would move nothing; write the node with one for it to set out from, like `{}(..., edepth=1)`",
                label, f.kind
            ));
        }
    }
    Ok(Some(Reached {
        reach: Reach { place: f.place, owner: String::from(owner), node: f.node, arg: row.name },
        arg: row,
        kind: String::from(f.kind),
        written: written(f.kind, f.params, row),
    }))
}

/// A `<owner> <node>` that names two nodes: a track called as its
/// instrument is, with a node of that name in its chain and another inside
/// the instrument. The track's is the one reached; `None` when there is
/// only one. For `tatum check` to say so.
pub fn shadowed(song: &Song, target: &str) -> Option<(String, String)> {
    let mut words = target.split('.');
    let (owner, label) = (words.next()?, words.next()?);
    let track = song.tracks.iter().find(|t| t.name == owner)?;
    let inst = song.instruments.iter().find(|i| i.name == owner)?;
    let in_chain = track.routing.iter().any(|n| n.label.as_deref() == Some(label));
    let inside = inst.nodes.iter().any(|n| n.alias.as_deref() == Some(label));
    (in_chain && inside).then(|| (String::from(owner), String::from(label)))
}

/// The name in `known` nearest `name`, if one is near: a letter or two off,
/// or the start of it.
pub(crate) fn closest<'a>(name: &str, known: &[&'a str]) -> Option<&'a str> {
    known.iter().copied().find(|k| k.starts_with(name) || name.starts_with(k)).or_else(|| {
        known
            .iter()
            .copied()
            .map(|k| (crate::params::levenshtein(name, k), k))
            .filter(|(d, k)| *d <= 2 && *d < k.len().max(name.len()))
            .min_by_key(|(d, _)| *d)
            .map(|(_, k)| k)
    })
}

/// A value written for `arg` of a `kind`, with its unit if it has one, as
/// the node reads it; or what is wrong with it. `60%` is taken by any
/// argument that runs within -1..1, as a share of 1.
pub fn value_of(kind: &str, arg: &Arg, value: f32, unit: Option<&str>) -> Result<f32, String> {
    let seconds = arg.doc.contains("seconds");
    let v = match unit {
        None => value,
        Some("%") if arg.min >= -1.0 && arg.max <= 1.0 => value / 100.0,
        Some("s" | "sec") if seconds => value,
        Some("ms") if seconds => value / 1000.0,
        // A `gain`'s amount is a linear multiplier, written in dB as a level is.
        Some("db") if arg.doc.starts_with("linear") => crate::math::pow(10.0, value / 20.0),
        Some(u) => arg.value_from_quantity(value, u).map_err(|e| format!("{}: {}", kind, e))?,
    };
    if !v.is_finite() || v < arg.min || v > arg.max {
        let shown = match unit {
            Some(u) => format!("{}{}", value, u),
            None => format!("{}", value),
        };
        return Err(format!(
            "{}: {} = {} is out of range ({}..{}{})",
            kind,
            arg.name,
            shown,
            arg.min,
            arg.max,
            unit_of(arg).map(|u| format!(" {}", u)).unwrap_or_default()
        ));
    }
    Ok(v)
}

/// The unit an argument's row says it is in, if it says.
pub fn unit_of(arg: &Arg) -> Option<&'static str> {
    ["Hz", "ms", "dB"]
        .into_iter()
        .find(|u| arg.doc.starts_with(u))
        .or_else(|| arg.doc.contains("seconds").then_some("s"))
}
