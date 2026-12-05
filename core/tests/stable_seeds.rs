//! What a random node of an instrument draws does not depend on where the
//! node stands among the others.
//!
//! `rand`, `wander` and `dust` are seeded from their own name and the
//! instrument's; `noise` from which of the instrument's noises it is; what
//! `analog` gives an oscillator, an envelope or a filter from that node's
//! name. So adding, removing or moving a node that has nothing to do with
//! them leaves every one of them the samples it was.

use tatum_core::dsl;
use tatum_core::graph::node::NodeSpec;
use tatum_core::graph::GraphTemplate;
use tatum_core::song_engine::SongEngine;

fn song(body: &str) -> String {
    format!(
        "tempo 120\n\
         instrument i {{\n{body}\n}}\n\
         pattern p {{ C3 - E3 - G3 - C4 - C3 - E3 - G3 - C4 - }}\n\
         track t {{ play p using i out > master }}\n"
    )
}

fn graph(body: &str) -> GraphTemplate {
    let ast = dsl::parse(&song(body)).unwrap_or_else(|e| panic!("{e:?}"));
    let song = dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{e:?}"));
    song.instruments[0].as_graph().expect("an instrument graph").clone()
}

/// Four bars of the instrument, as the song plays it.
fn render(body: &str) -> Vec<f32> {
    let out = SongEngine::from_source(&song(body)).unwrap_or_else(|e| panic!("{e}\n{body}")).render(4).0;
    assert!(out.iter().any(|v| v.abs() > 0.01), "silent:\n{body}");
    out
}

/// The seeds of the random nodes of a graph, in the order they stand.
fn seeds(t: &GraphTemplate) -> Vec<u32> {
    t.specs[..t.node_count as usize]
        .iter()
        .filter_map(|s| match s {
            NodeSpec::Rand { seed, .. } | NodeSpec::Wander { seed, .. } | NodeSpec::Dust { seed, .. } => Some(*seed),
            _ => None,
        })
        .collect()
}

/// Nodes that have nothing to do with the sound, to declare before the rest:
/// one of each kind that draws from a seed, and some that only take a place
/// in the graph (the envelope takes two). Not an oscillator: the slow drift
/// of an oscillator's pitch is still told apart by which oscillator of the
/// instrument it is, so one more before it gives it another drift.
const STRANGERS: [&str; 7] = [
    "  noise as stranger",
    "  wander(2hz, 1) as stranger",
    "  rand(1) as stranger",
    "  dust(9hz) as stranger",
    "  lfo(3, 1) as stranger",
    "  svf(500, 0.2) as stranger",
    "  adsr(0.005, 0.1, 1.0, 0.05) as stranger",
];

/// `body` is the same samples with any of the strangers declared before it.
fn unmoved_by_a_stranger(body: &str) {
    let alone = render(body);
    assert_eq!(alone, render(body), "two renders differ:\n{body}");
    for stranger in STRANGERS {
        let with = render(&format!("{stranger}\n{body}"));
        assert!(alone == with, "`{}` declared first changed what this plays:\n{body}", stranger.trim());
    }
}

const WANDER: &str = "  osc saw(110) as src\n  wander(3hz, 1.5) as w\n  svf(700, 0.5) as filt\n  src > filt\n  \
                      w > filt.cutoff\n  filt > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  amp > out";

const RAND: &str = "  osc saw(110) as src\n  rand(1.5) as r\n  svf(700, 0.5) as filt\n  src > filt\n  \
                    r > filt.cutoff\n  filt > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  amp > out";

const DUST: &str = "  dust(40hz, spread=12db, level=20db) as d\n  svf(900, 0.9, bandpass) as ping\n  d > ping\n  \
                    ping > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  amp > out";

const NOISE: &str =
    "  noise as n\n  svf(2000, 0.3) as filt\n  n > filt\n  filt > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  \
                     amp > out";

/// Everything `analog` gives a node of its own: two oscillators, a filter
/// with its envelope, the envelope the sound goes through.
const ANALOG: &str =
    "  analog 100%\n  osc saw(110) as a\n  osc pulse(110) as b\n  ladder(900, 0.6, edepth=2, ed=0.2) as filt\n  \
                      a > filt\n  b > filt\n  filt > adsr(0.01, 0.2, 0.6, 0.1) as amp\n  amp > out";

#[test]
fn a_node_declared_before_a_wander_leaves_its_curve() {
    unmoved_by_a_stranger(WANDER);
}

#[test]
fn a_node_declared_before_a_rand_leaves_its_values() {
    unmoved_by_a_stranger(RAND);
}

#[test]
fn a_node_declared_before_a_dust_leaves_its_impulses() {
    unmoved_by_a_stranger(DUST);
}

#[test]
fn a_random_source_declared_before_a_noise_leaves_the_noise() {
    let alone = render(NOISE);
    // Every stranger but the noise: a noise is told apart by which noise it is.
    for stranger in &STRANGERS[1..] {
        assert!(alone == render(&format!("{stranger}\n{NOISE}")), "`{}` changed the noise", stranger.trim());
    }
}

#[test]
fn a_node_declared_before_an_analog_voice_leaves_its_differences() {
    unmoved_by_a_stranger(ANALOG);
}

/// The drums' `vary` is drawn from the hit and the kind alone.
#[test]
fn a_node_declared_before_a_drum_leaves_its_vary() {
    for drum in ["hat(vary=0.3)", "snare(vary=0.3)", "clap(vary=0.3)", "kick(vary=0.2)"] {
        unmoved_by_a_stranger(&format!("  {drum} as d\n  d > out"));
    }
}

/// Moving a named node among the others changes nothing either.
#[test]
fn the_order_named_nodes_are_declared_in_does_not_matter() {
    let nodes = [
        "  osc saw(110) as src",
        "  wander(3hz, 1.5) as slow",
        "  wander(11hz, 0.5) as fast",
        "  rand(0.8) as r",
        "  dust(30hz, level=10db) as d",
        "  svf(700, 0.5) as filt",
    ];
    let wires = "  src > filt\n  d > filt\n  slow > filt.cutoff\n  fast > filt.cutoff\n  r > filt.cutoff\n  \
                 filt > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  amp > out";
    let body = |order: [usize; 6]| format!("{}\n{wires}", order.map(|i| nodes[i]).join("\n"));
    let written = render(&body([0, 1, 2, 3, 4, 5]));
    for order in [[5, 4, 3, 2, 1, 0], [2, 1, 0, 4, 3, 5], [0, 2, 1, 3, 4, 5]] {
        assert!(written == render(&body(order)), "declared in the order {order:?}, it plays something else");
    }
}

/// A node with no name is told from the others of its kind by which of them
/// it is, so a node of another kind before it still leaves it alone.
#[test]
fn an_unnamed_wander_is_not_moved_by_another_kind_of_node() {
    let body = "  osc saw(110) as src\n  svf(700, 0.5) as filt\n  src > filt\n  wander(3hz, 1.5) > filt.cutoff\n  \
                filt > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  amp > out";
    unmoved_by_a_stranger(body);
    let alone = seeds(&graph(body));
    assert_eq!(alone.len(), 1);
    // An unnamed noise, an unnamed rand: neither is a wander.
    let with = seeds(&graph(&format!("{body}\n  noise > filt\n  rand(0.1) > filt.cutoff")));
    assert_eq!(alone[0], with[0]);
}

/// Stability is not sameness: every random node of an instrument still has
/// a seed of its own, named or not, and two instruments still differ.
#[test]
fn every_random_node_still_has_its_own_seed() {
    let named = seeds(&graph(
        "  osc saw(110) as src\n  wander(1hz, 1) as a\n  wander(1hz, 1) as b\n  rand(1) as c\n  rand(1) as d\n  \
         dust(5hz) as e\n  dust(5hz) as f\n  a > src.pitch\n  b > src.pitch\n  c > src.pitch\n  d > src.pitch\n  \
         src > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  e > amp\n  f > amp\n  amp > out",
    ));
    let unnamed = seeds(&graph(
        "  osc saw(110) as src\n  wander(1hz, 1) > src.pitch\n  wander(1hz, 1) > src.pitch\n  rand(1) > src.pitch\n  \
         rand(1) > src.pitch\n  src > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  amp > out",
    ));
    for found in [&named, &unnamed] {
        let mut once = found.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), found.len(), "two random nodes share a seed: {found:x?}");
    }
    assert_eq!((named.len(), unnamed.len()), (6, 4));
}

/// Two noises of one instrument are still two noises.
#[test]
fn two_noises_of_an_instrument_still_differ() {
    let t = graph(
        "  rand(1) as r\n  noise as a\n  wander(1hz, 1) as w\n  noise as b\n  svf(900, 0.3) as filt\n  a > filt\n  \
         b > filt\n  r > filt.cutoff\n  w > filt.cutoff\n  filt > adsr(0.005, 0.1, 1.0, 0.05) as amp\n  amp > out",
    );
    let noises: Vec<u32> =
        t.specs.iter().filter_map(|s| if let NodeSpec::Noise { seed } = s { Some(*seed) } else { None }).collect();
    assert_eq!(noises.len(), 2);
    assert_ne!(noises[0], noises[1]);
}
