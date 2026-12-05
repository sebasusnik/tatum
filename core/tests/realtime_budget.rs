//! Does it survive a live callback? Rendering faster than real time on
//! average says nothing: the audio device asks for one small block at a time,
//! and a single late block is an audible click.
//!
//! So the honest thing to measure is the worst block — and on a shared CI
//! runner you cannot. The worst block there is the hypervisor taking the CPU
//! away, not the engine. `live_set` failed this at 94% of the budget on one
//! block out of 5170, while its mean was 4% and its 99th percentile 6%: the
//! engine was nowhere near late, the machine went to sleep for 2.7 ms.
//!
//! The 99th percentile is not safe either: on a laptop with a build running,
//! liquid_dnb's p99 went from 268 us to 1443 us — half the budget — while its
//! median barely moved. Fifty blocks out of 5170 is not many blocks.
//!
//! So this asserts the **median**, which is the one statistic a busy machine
//! cannot ruin, against half the budget. That is not the claim about clicks;
//! it is the claim that the engine has a large margin, and it is the one that
//! catches what this test is actually for — an engine that got several times
//! slower. Everything else is printed, because on a shared runner those
//! numbers describe the runner.

use std::time::Instant;
use tatum_core::song_engine::SongEngine;
use tatum_core::BLOCK_SIZE;

fn report(name: &str, path: &str) -> f64 {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    report_source(name, path, &src)
}

fn report_source(name: &str, path: &str, src: &str) -> f64 {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|err| panic!("{path}: {err}"));
    e.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    let budget_us = BLOCK_SIZE as f64 / tatum_core::SAMPLE_RATE as f64 * 1e6;
    let blocks = (tatum_core::SAMPLE_RATE as f64 * 60.0 / BLOCK_SIZE as f64) as usize;

    let mut times = Vec::with_capacity(blocks);
    for _ in 0..blocks {
        let t = Instant::now();
        e.process_block_stereo(&mut l, &mut r);
        times.push(t.elapsed().as_secs_f64() * 1e6);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pick = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    let worst = *times.last().unwrap();
    let median = pick(0.5);
    println!(
        "{name:<18} budget {budget_us:.0} us | median {median:6.1} = {:4.1}% | p99 {:6.1} | worst {worst:7.1} us  (p99 and worst are the machine)",
        median / budget_us * 100.0,
        pick(0.99),
    );
    median / budget_us
}

/// Release only. A debug build is about five times slower than the one you
/// would actually play with (`cargo run --release -- play`), so under
/// `cargo test` this measures a machine nobody uses. Ignoring it in debug is
/// not weakening the check, it is pointing it at the build the claim is
/// about. CI runs it in the `ci` profile: release without fat LTO, which
/// renders just as fast.
#[test]
#[cfg_attr(debug_assertions, ignore = "release only: debug is ~5x slower than the build you would play with")]
fn the_engine_fits_in_a_callback_with_room_to_spare() {
    println!();
    for (n, p) in [
        ("liquid_dnb", "../examples/liquid_dnb.synth"),
        ("psytech_goa", "../examples/psytech_goa.synth"),
        ("primus_mud", "../examples/primus_mud.synth"),
        ("live_rig (apagado)", "../examples/rigs/live_rig.synth"),
        ("live_set", "../examples/live_set.synth"),
    ] {
        let used = report(n, p);
        // Half the budget at the median. The corpus sits between 2% and 8%,
        // so this is a six-fold margin: it is here to catch an engine that
        // got several times slower, not to police a runner's scheduler.
        assert!(used < 0.5, "{n}: the median block took {:.0}% of the callback budget", used * 100.0);
    }
}

/// `src` with `<setting>` written into every instrument graph and every
/// `keys`, `bass` and `fm` module of it.
fn with_setting(src: &str, setting: &str) -> String {
    let mut out = String::new();
    for line in src.lines() {
        out.push_str(line);
        out.push('\n');
        let t = line.trim_start();
        let module = ["module keys ", "module bass ", "module fm "].iter().any(|m| t.starts_with(m));
        if (t.starts_with("instrument ") || module) && t.trim_end().ends_with('{') {
            out.push_str(&format!("  {setting}\n"));
        }
    }
    out
}

/// `analog` on every instrument of a song: each voice steps three walks
/// every 0.7 ms and retunes its filters. What that costs is printed next to
/// the song without it, and the song still has the same room to spare.
#[test]
#[cfg_attr(debug_assertions, ignore = "release only: debug is ~5x slower than the build you would play with")]
fn analog_on_every_instrument_still_fits() {
    println!();
    for (n, p) in [("dub_techno", "../examples/dub_techno.synth"), ("oberheim_dark", "../examples/oberheim_dark.synth")]
    {
        let src = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}"));
        let loose = with_setting(&src, "analog 60%");
        assert!(loose.contains("analog 60%"), "{n}: nothing to write analog into");
        let plain = report_source(n, p, &src);
        let used = report_source(&format!("{n} analog 60%"), p, &loose);
        println!("{n}: analog on everything takes {:+.1}% of the budget more", (used - plain) * 100.0);
        assert!(used < 0.5, "{n} with analog: the median block took {:.0}% of the callback budget", used * 100.0);
    }
}

/// `src` with `node` written at the end of its master chain.
fn on_the_master(src: &str, node: &str) -> String {
    match src.find("\nmaster {").and_then(|at| src[at..].find("> out").map(|out| at + out)) {
        Some(out) => format!("{}> {node} {}", &src[..out], &src[out..]),
        None => format!("{src}\nmaster {{ in > {node} > out }}\n"),
    }
}

/// A `tape` at the end of the master chain: four times the rate for its
/// ceiling, a moving read, two filters and the hiss, on every sample of the
/// song. What it costs is printed next to the song without it and next to a
/// `saturate` in the same place, and the song still has its room to spare.
#[test]
#[cfg_attr(debug_assertions, ignore = "release only: debug is ~5x slower than the build you would play with")]
fn a_tape_on_the_master_still_fits() {
    println!();
    for (n, p) in [("dub_techno", "../examples/dub_techno.synth"), ("liquid_dnb", "../examples/liquid_dnb.synth")] {
        let src = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}"));
        let plain = report_source(n, p, &src);
        let sat = report_source(&format!("{n} saturate"), p, &on_the_master(&src, "saturate(0.3)"));
        let used = report_source(&format!("{n} tape"), p, &on_the_master(&src, "tape(60%)"));
        println!(
            "{n}: a tape on the master takes {:+.2}% of the budget more, a saturate {:+.2}%",
            (used - plain) * 100.0,
            (sat - plain) * 100.0
        );
        assert!(used < 0.5, "{n} with a tape: the median block took {:.0}% of the callback budget", used * 100.0);
    }
}

/// Nanoseconds a sample of a hall takes with noise going through it: the
/// best of five runs of two seconds.
fn hall_ns(set: impl Fn(&mut tatum_core::effects::hall::Hall)) -> f64 {
    let n = (2.0 * tatum_core::SAMPLE_RATE) as usize;
    (0..5)
        .map(|_| {
            let mut h = tatum_core::effects::hall::Hall::new();
            h.set_room_size(0.8);
            set(&mut h);
            let (mut seed, mut sum) = (7u32, 0.0f32);
            let t = Instant::now();
            for _ in 0..n {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let x = (seed >> 8) as f32 / 8_388_608.0 - 1.0;
                let (l, r) = h.process(x, -x);
                sum += l + r;
            }
            std::hint::black_box(sum);
            t.elapsed().as_secs_f64() * 1e9 / n as f64
        })
        .fold(f64::MAX, f64::min)
}

/// The hall with `attack`, `air` and `grain` all on, as the reverb of a song
/// that sends a lot to it: the song still has the same room to spare. What a
/// sample of one hall costs, plain and with everything on, is printed.
#[test]
#[cfg_attr(debug_assertions, ignore = "release only: debug is ~5x slower than the build you would play with")]
fn the_hall_with_every_shape_on_still_fits() {
    println!();
    let (plain, shaped) = (
        hall_ns(|_| {}),
        hall_ns(|h| {
            h.set_attack(300.0);
            h.set_air(1.0);
            h.set_grain(1.0);
        }),
    );
    let budget = 1e9 / tatum_core::SAMPLE_RATE as f64;
    println!(
        "one hall: {plain:.0} ns a sample plain ({:.2}% of a sample's time), {shaped:.0} ns with attack, air and grain ({:.2}%)",
        plain / budget * 100.0,
        shaped / budget * 100.0
    );
    let p = "../examples/dub_techno.synth";
    let src = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}"));
    // Its own `reverb` line comes later and writes neither of the three.
    let before = report_source("dub_techno", p, &src);
    let used = report_source("  its reverb, all on", p, &format!("reverb attack=300 air=100% grain=100%\n{src}"));
    println!("attack, air and grain on the send's reverb take {:+.2}% of the budget more", (used - before) * 100.0);
    assert!(used < 0.5, "with every shape on: the median block took {:.0}% of the callback budget", used * 100.0);
}
