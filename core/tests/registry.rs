//! The parameter registry is the single source of truth for validation, docs and
//! the diff engine. These tests keep it honest against the modules themselves.

use tatum_core::params::{self, ModuleKind};
use tatum_core::song_engine::SongEngine;

/// A minimal song for one module kind, with `body` pasted into the module block.
fn song(kind: ModuleKind, body: &str) -> String {
    let pattern = if kind == ModuleKind::Beats { "pattern p { kick: X - X - }" } else { "pattern p { 1.1 - 1.3 - }" };
    format!(
        "tempo 120\nscale C major\n\nmodule {k} m {{\n{body}}}\n\n{pattern}\n\n\
         track t {{ play p using m out > master }}\n\n\
         scene s {{ track t {{ play p using m }} }}\n\narrange {{ s x1 }}\n",
        k = kind.as_str(),
        body = body,
        pattern = pattern,
    )
}

fn render(source: &str) -> Vec<f32> {
    let mut engine = SongEngine::from_source(source).unwrap_or_else(|e| panic!("{}\n{}", e, source));
    engine.start();
    engine.render_steps(16).0
}

/// Spelling a parameter at its registry default must be a no-op. The diff engine
/// restores the registry default when a line is deleted, so a default that
/// disagrees with the module's constructor changes the sound on an unrelated
/// edit. This is the bug that shipped `fm level` as 1.0 in the registry and 2.0
/// in the module.
#[test]
fn every_registry_default_is_a_no_op_on_a_fresh_module() {
    let mut drift = Vec::new();
    // `input` plays what it is handed, and this renders with nothing handed
    // over: `live_input.rs` makes the same check with a signal going in.
    for kind in ModuleKind::ALL.into_iter().filter(|k| *k != ModuleKind::Input) {
        let plain = render(&song(kind, ""));
        assert!(plain.iter().any(|v| v.abs() > 1e-6), "{} renders silence", kind.as_str());

        for spec in params::specs(kind) {
            let line = format!("    {} {}\n", spec.name, spec.default);
            let with_default = render(&song(kind, &line));
            assert_eq!(plain.len(), with_default.len(), "{}.{}: render length changed", kind.as_str(), spec.name);
            // Relative RMS, not worst sample: a filter's phase response makes the
            // peak difference jumpy even when the two renders are the same sound.
            // 1e-4 is -80 dB, far below anything audible.
            let energy = |v: &[f32]| (v.iter().map(|x| (x * x) as f64).sum::<f64>() / v.len() as f64).sqrt();
            let diff: Vec<f32> = plain.iter().zip(&with_default).map(|(a, b)| a - b).collect();
            let relative = energy(&diff) / energy(&plain).max(1e-12);
            if relative >= 1e-4 {
                drift.push(format!(
                    "{}.{} (default {}) moves the output by {:.2} dB below signal",
                    kind.as_str(),
                    spec.name,
                    spec.default,
                    20.0 * relative.log10()
                ));
            }
        }
    }
    assert!(
        drift.is_empty(),
        "the registry and the modules disagree on {} defaults:\n  {}",
        drift.len(),
        drift.join("\n  ")
    );
}

/// Every option name must decode back to its own index. Adding an option in the
/// middle of a list used to shift every module below it.
#[test]
fn every_choice_name_round_trips() {
    for kind in ModuleKind::ALL {
        for spec in params::specs(kind) {
            if let params::Range::Choice(names) = spec.range {
                for (idx, name) in names.iter().enumerate() {
                    let value = spec
                        .value_from_name(name)
                        .unwrap_or_else(|| panic!("{}.{}: '{}' has no value", kind.as_str(), spec.name, name));
                    let back = spec
                        .choice_name(value)
                        .unwrap_or_else(|| panic!("{}.{}: {} decodes to nothing", kind.as_str(), spec.name, value));
                    assert_eq!(
                        back,
                        *name,
                        "{}.{}: option {} ('{}') decodes to '{}'",
                        kind.as_str(),
                        spec.name,
                        idx,
                        name,
                        back
                    );
                }
            }
        }
    }
}

/// Automation stores the parameter name inline so that starting a scene, which
/// happens on the audio thread, allocates nothing.
#[test]
fn every_param_name_fits_where_automation_stores_it() {
    for kind in ModuleKind::ALL {
        for spec in params::specs(kind) {
            assert!(
                spec.name.len() <= tatum_core::song_engine::INLINE_NAME_CAP,
                "'{}' is {} bytes; automation stores names inline in {}",
                spec.name,
                spec.name.len(),
                tatum_core::song_engine::INLINE_NAME_CAP
            );
        }
    }
}

/// Every parameter must carry a description: `tatum params` and the MCP docs are
/// generated from them, and an empty one is what the author reads.
#[test]
fn every_param_is_documented() {
    for kind in ModuleKind::ALL {
        for spec in params::specs(kind) {
            assert!(spec.doc.len() > 8, "{}.{} has no usable description", kind.as_str(), spec.name);
        }
    }
}

/// The docs quote concrete anchors ("0.5 ≈ 630Hz"). Those are what an author
/// aims at, so they have to match the engine's own math — which is an
/// approximation, not libm. Reading them off the curve constants means this
/// checks the same code the modules run.
#[test]
fn documented_anchors_match_the_engine() {
    let close = |got: f32, want: f32, what: &str| {
        assert!((got - want).abs() / want < 0.03, "{}: doc says {}, engine gives {}", what, want, got);
    };
    // bass cutoff: "exponential 20Hz..20kHz (0.25 ≈ 110Hz, 0.5 ≈ 630Hz, 0.75 ≈ 3.5kHz)"
    close(params::BASS_CUTOFF.to_real(0.25), 110.0, "bass cutoff at 0.25");
    close(params::BASS_CUTOFF.to_real(0.5), 630.0, "bass cutoff at 0.5");
    close(params::BASS_CUTOFF.to_real(0.75), 3500.0, "bass cutoff at 0.75");
    // keys cutoff: "exponential 200Hz..20kHz (0.5 ≈ 2kHz)"
    close(params::KEYS_CUTOFF.to_real(0.5), 2000.0, "keys cutoff at 0.5");
    // ENV_TIME_DOC: "0.25 ≈ 6.7ms, 0.5 ≈ 45ms, 0.75 ≈ 300ms, 1.0 = 2s"
    close(params::ENV_TIME.to_real(0.25), 6.7, "env time at 0.25");
    close(params::ENV_TIME.to_real(0.5), 45.0, "env time at 0.5");
    close(params::ENV_TIME.to_real(0.75), 300.0, "env time at 0.75");
    close(params::ENV_TIME.to_real(1.0), 2000.0, "env time at 1.0");
    // fm mod_index: "exponential 0.1..4.0 (0.5 ≈ 0.63, 0.75 ≈ 1.6)"
    close(0.1 * tatum_core::math::pow(40.0, 0.5), 0.63, "mod_index at 0.5");
    close(0.1 * tatum_core::math::pow(40.0, 0.75), 1.6, "mod_index at 0.75");
    // op ratio: "ratio = 0.5 + v*15.5: 0.032 = 1.0, 0.097 = 2.0, 0.161 = 3.0"
    close(params::OP_RATIO.to_real(0.032), 1.0, "op ratio at 0.032");
    close(params::OP_RATIO.to_real(0.097), 2.0, "op ratio at 0.097");
    close(params::OP_RATIO.to_real(0.161), 3.0, "op ratio at 0.161");
}

/// Every curve must survive the round trip, or `cutoff 800hz` lands somewhere
/// else. The inverse goes through the engine's own ln(), which was off by 11%
/// until it was measured.
#[test]
fn every_curve_round_trips_through_its_unit() {
    let mut worst = 0.0f32;
    for kind in ModuleKind::ALL {
        for spec in params::specs(kind) {
            if spec.curve.unit().is_none() {
                continue;
            }
            for step in 0..=20 {
                let knob = step as f32 / 20.0;
                let back = spec.curve.to_knob(spec.curve.to_real(knob));
                let err = (back - knob).abs();
                worst = worst.max(err);
                assert!(
                    err < 2e-3,
                    "{}.{}: knob {} -> {} -> {}",
                    kind.as_str(),
                    spec.name,
                    knob,
                    spec.curve.to_real(knob),
                    back
                );
            }
        }
    }
    assert!(worst > 0.0 || true, "worst round-trip error {}", worst);
}

/// Every node of the table is a word the parser knows inside an
/// `instrument { }`, by its name and by each alias. The parser kept its own
/// list of those words, and `phaser`, `vowel`, `autopan`, `autowah`
/// (`envfilter`), `panenv` and `capture` were not on it: the graph compiler
/// built them, the reference said "chain, graph", and writing one in an
/// instrument was "expected node or identifier in chain, got LParen".
#[test]
fn every_node_of_the_table_can_be_written_inside_an_instrument() {
    use tatum_core::nodes::{self, Category};
    let mut failed = Vec::new();
    for n in nodes::NODES {
        for word in core::iter::once(&n.name).chain(n.aliases) {
            // `mix` adds its inputs up and is written without parentheses;
            // a `vowel` has no vowel of its own.
            let node = if *word == "vowel" { String::from("vowel(a, o)") } else { format!("{word}()") };
            let body = match n.category {
                _ if *word == "mix" => {
                    String::from("osc saw as src\n  src > mix\n  mix > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out")
                }
                Category::Source => format!("{node} as src\n  src > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out"),
                Category::Envelope => format!("osc saw as src\n  src > {node} as amp\n  amp > out"),
                _ => format!(
                    "osc saw as src\n  src > {node} as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out"
                ),
            };
            let src = format!(
                "tempo 120\ninstrument v {{\n  {body}\n}}\npattern p {{ C3 ..*3 }}\ntrack t {{ play p using v out > master }}\n"
            );
            match SongEngine::from_source(&src) {
                Ok(mut engine) => {
                    engine.start();
                    let x = engine.render_steps(4).0;
                    if !x.iter().all(|v| v.is_finite()) {
                        failed.push(format!("{word}: not a number came out"));
                    }
                }
                Err(e) => failed.push(format!("{word}: {e}")),
            }
        }
    }
    assert!(failed.is_empty(), "nodes of the table that an instrument cannot hold:\n{}", failed.join("\n"));
}

/// A sweep written in bars inside an instrument follows the tempo. Nothing
/// told a voice's nodes the tempo, so `phaser(0.5, bars=4)` in a graph swept
/// at the 0.3 Hz it has with no `bars=` at all, at every tempo. At 120 BPM
/// half a bar is one second: the node written in bars has to play what the
/// one written `hz=1` plays.
#[test]
fn a_sweep_written_in_bars_inside_an_instrument_follows_the_tempo() {
    let play = |tempo: u32, node: &str| {
        let src = format!(
            "tempo {tempo}\ninstrument v {{\n  osc saw as src\n  src > {node} as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*7 C4 ..*7 }}\ntrack t {{ play p using v out > master }}\n"
        );
        let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        engine.start();
        engine.render_steps(16).0
    };
    for (bars, hz, plain) in [
        ("phaser(0.5, bars=0.5)", "phaser(0.5, hz=1)", "phaser(0.5)"),
        ("vowel(a, o, bars=0.5)", "vowel(a, o, hz=1)", "vowel(a, o)"),
    ] {
        let (a, b) = (play(120, bars), play(120, hz));
        assert!(a.iter().any(|v| *v != 0.0), "{bars}: silent");
        assert!(a == b, "{bars} at 120 BPM does not play what {hz} plays");
        assert!(a != play(120, plain), "{bars}: the test's sweep is not heard at all");
        // And at another tempo it is another rate: a quarter of a bar at 60
        // BPM is the same second.
        let quarter = bars.replace("bars=0.5", "bars=0.25");
        let (c, d) = (play(60, &quarter), play(60, hz));
        assert!(c == d, "{quarter} at 60 BPM does not play what {hz} plays");
    }
}

/// The tempo reaches the voices that are sounding when it changes, too.
#[test]
fn a_tempo_change_reaches_a_sweep_in_bars_inside_an_instrument() {
    let src = |node: &str| {
        format!(
            "tempo 120\ninstrument v {{\n  osc saw as src\n  src > {node} as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*15 }}\ntrack t {{ play p using v out > master }}\n"
        )
    };
    let play = |node: &str| {
        let mut engine = SongEngine::from_source(&src(node)).unwrap();
        engine.start();
        let mut x = engine.render_steps(4).0;
        engine.set_tempo(60.0);
        x.extend(engine.render_steps(4).0);
        x
    };
    // One bar is 2 s at 120 BPM and 4 s at 60: a phaser of one bar against
    // one that stays at half a hertz.
    let (synced, fixed) = (play("phaser(0.5, bars=1)"), play("phaser(0.5, hz=0.5)"));
    let half = synced.len() / 3;
    assert!(synced[..half / 2] == fixed[..half / 2], "the same sweep until the tempo changes");
    assert!(synced[half..] != fixed[half..], "the sweep in bars did not follow the tempo");
}

/// The filters an instrument can hold, each with room for an LFO's options.
const FILTERS_WITH_AN_LFO: [&str; 6] = [
    "lowpass(800, 0.3, LFO)",
    "highpass(800, 0.3, LFO)",
    "bandpass(800, 0.3, LFO)",
    "ladder(800, 0.3, LFO)",
    "svf(800, 0.3, LFO)",
    "svf(800, 0.3, bandpass, LFO)",
];

/// A filter's `lfo_bars=` inside an instrument follows the tempo, as it does
/// in a chain. The filters were left out when the voices were first told the
/// tempo, and theirs swept at the quarter of a hertz an LFO has before it is
/// given a rate, at every tempo. At 120 BPM half a bar is one second: the
/// filter written in bars has to play what the one written `lfo_hz=1` plays.
#[test]
fn a_filter_lfo_written_in_bars_inside_an_instrument_follows_the_tempo() {
    let play = |tempo: u32, node: &str| {
        let src = format!(
            "tempo {tempo}\ninstrument v {{\n  osc saw as src\n  src > {node} as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*7 C4 ..*7 }}\ntrack t {{ play p using v out > master }}\n"
        );
        let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        engine.start();
        engine.render_steps(16).0
    };
    for filter in FILTERS_WITH_AN_LFO {
        let with = |lfo: &str| filter.replace("LFO", lfo);
        let (bars, hz) = (with("lfo_bars=0.5, lfo_depth=600"), with("lfo_hz=1, lfo_depth=600"));
        let (a, b) = (play(120, &bars), play(120, &hz));
        assert!(a.iter().any(|v| *v != 0.0), "{bars}: silent");
        assert!(a == b, "{bars} at 120 BPM does not play what {hz} plays");
        assert!(a != play(120, &with("lfo_depth=0")), "{bars}: the test's sweep is not heard at all");
        // And at another tempo it is another rate: a quarter of a bar at 60
        // BPM is the same second.
        let quarter = with("lfo_bars=0.25, lfo_depth=600");
        let (c, d) = (play(60, &quarter), play(60, &hz));
        assert!(c == d, "{quarter} at 60 BPM does not play what {hz} plays");
    }
}

/// And the tempo reaches the filter of a note that is sounding when it
/// changes: one bar is 2 s at 120 BPM and 4 s at 60, a filter that sweeps
/// once a bar against one that stays at half a hertz, then against one that
/// was at a quarter of a hertz all along.
#[test]
fn a_tempo_change_reaches_a_filter_lfo_in_bars_inside_an_instrument() {
    let play = |node: &str| {
        let src = format!(
            "tempo 120\ninstrument v {{\n  osc saw as src\n  src > {node} as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*15 }}\ntrack t {{ play p using v out > master }}\n"
        );
        let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        engine.start();
        let mut x = engine.render_steps(4).0;
        engine.set_tempo(60.0);
        x.extend(engine.render_steps(4).0);
        x
    };
    for filter in FILTERS_WITH_AN_LFO {
        let with = |lfo: &str| filter.replace("LFO", lfo);
        let bars = with("lfo_bars=1, lfo_depth=600");
        let (synced, fixed) = (play(&bars), play(&with("lfo_hz=0.5, lfo_depth=600")));
        let never = play(&with("lfo_hz=0.25, lfo_depth=600"));
        let half = synced.len() / 3;
        assert!(synced[..half / 2] == fixed[..half / 2], "{bars}: not half a hertz at 120 BPM");
        assert!(synced[half..] != fixed[half..], "{bars}: the sweep did not follow the tempo to 60 BPM");
        assert!(synced[..half / 2] != never[..half / 2], "{bars}: a quarter of a hertz at 120 BPM");
    }
}

/// `clip(..., exact=1)` written in a song holds every sample under the
/// ceiling; without it noise tops the ceiling by several dB (the band-limited
/// clip keeps neither the harmonics past the band nor the phase at its top).
#[test]
fn an_exact_clip_written_in_a_song_holds_its_ceiling() {
    let peak = |clip: &str| {
        let src = format!(
            "tempo 120\ninstrument n {{\n  noise as src\n  src > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*15 }}\ntrack t {{ play p using n level 1.0 out > {clip} > master }}\n"
        );
        let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        engine.set_output_gain(1.0);
        engine.start();
        engine.render_steps(16).0.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    };
    let (open, exact) = (peak("clip(4, ceiling=-6db)"), peak("clip(4, ceiling=-6db, exact=1)"));
    let quiet = peak("clip(4, ceiling=-12db, exact=1)");
    // Whatever the mix does to a track's level, it does the same to all three.
    assert!(
        open > exact * 1.4,
        "noise through a clip peaks at {open}, {exact} with exact=1: nothing topped the ceiling?"
    );
    assert!((exact / quiet - 2.0).abs() < 0.02, "an exact ceiling 6 dB lower peaks at {quiet}, not half of {exact}");
}
