//! Control sources and the ports they go into: a control that lowers what
//! it is wired to (`vel(-0.6)`, `gain(-1)` on its way to a port), the note's
//! pitch as a control (`key()`), the shapes of an `lfo`, and the ports of an
//! envelope's times, of the `svf`'s ring and of the drum nodes.
//!
//! A control signal is read here the way a patch reads it: into the `amount`
//! port of a `gain` a steady 3 kHz sine goes through, whose level over each
//! 2 ms is then 1 plus the control.

use tatum_core::dsl;
use tatum_core::graph::voice::Instrument;
use tatum_core::graph::GraphTemplate;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

fn song(body: &str) -> String {
    format!(
        "tempo 120\n\
         instrument i {{\n{body}\n}}\n\
         pattern p {{ C3 }}\n\
         track t {{ play p using i out > master }}\n"
    )
}

fn compiled(src: &str) -> Result<GraphTemplate, String> {
    let ast = dsl::parse(src).map_err(|e| format!("{e:?}"))?;
    let song = dsl::compiler::compile(&ast).map_err(|e| format!("{e:?}"))?;
    Ok(song.instruments[0].as_graph().expect("an instrument graph").clone())
}

fn graph(body: &str) -> GraphTemplate {
    compiled(&song(body)).unwrap_or_else(|e| panic!("{e}\n{body}"))
}

fn error(body: &str) -> String {
    match compiled(&song(body)) {
        Ok(_) => panic!("compiled:\n{body}"),
        Err(e) => e,
    }
}

fn run(inst: &mut Instrument, seconds: f32) -> Vec<f32> {
    let samples = (seconds * SAMPLE_RATE) as usize;
    let mut out = Vec::with_capacity(samples + BLOCK_SIZE);
    let mut block = [0.0f32; BLOCK_SIZE];
    while out.len() < samples {
        inst.process_block(&mut block);
        out.extend_from_slice(&block);
    }
    out.truncate(samples);
    out
}

fn play(body: &str, note: u8, velocity: f32, seconds: f32) -> Vec<f32> {
    let mut inst = Instrument::new(graph(body));
    inst.note_on(note, velocity);
    let out = run(&mut inst, seconds);
    assert!(out.iter().all(|x| x.is_finite()), "not a number in:\n{body}");
    out
}

const CARRIER: f32 = 3000.0;

/// Samples in a window the levels are read over: 2 ms.
fn window() -> usize {
    (SAMPLE_RATE * 0.002) as usize
}

/// The level of the carrier in each window of `buf`.
fn levels(buf: &[f32]) -> Vec<f32> {
    let w = window();
    buf.chunks_exact(w)
        .enumerate()
        .map(|(k, chunk)| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &x) in chunk.iter().enumerate() {
                let ph = std::f64::consts::TAU * CARRIER as f64 * (k * w + i) as f64 / SAMPLE_RATE as f64;
                re += x as f64 * ph.cos();
                im += x as f64 * ph.sin();
            }
            (2.0 * (re * re + im * im).sqrt() / w as f64) as f32
        })
        .collect()
}

/// The patch a control is read through.
fn reader(control: &str) -> String {
    let wire = if control.is_empty() { String::new() } else { format!("  {control} > amt.amount\n") };
    format!(
        "  fixosc sine({CARRIER}) as car\n  car > gain(1) as amt\n{wire}  amt > adsr(0.001, 0.1, 1.0, 0.05) as amp\n  amp > out"
    )
}

/// Windows skipped at the start of a reading: the 10 ms the patch's own
/// envelope takes to open.
const OPEN: usize = 5;

/// What `control` puts out, one value every 2 ms from 10 ms into the note.
fn control_of(inst: &mut Instrument, velocity: f32, seconds: f32) -> Vec<f32> {
    let got = levels(&run(inst, seconds));
    got[OPEN..].iter().map(|l| l / velocity - 1.0).collect()
}

fn control(control: &str, note: u8, velocity: f32, seconds: f32) -> Vec<f32> {
    let mut plain = Instrument::new(graph(&reader("")));
    plain.note_on(note, 1.0);
    let flat = control_of(&mut plain, 1.0, 0.1);
    assert!(flat.iter().all(|c| c.abs() < 0.02), "the reader is not flat: {flat:?}");
    let mut inst = Instrument::new(graph(&reader(control)));
    inst.note_on(note, velocity);
    control_of(&mut inst, velocity, seconds)
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len() as f32
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
}

/// Frequency from the upward zero crossings, in Hz.
fn pitch(buf: &[f32]) -> f32 {
    let ups: Vec<usize> = (1..buf.len()).filter(|&i| buf[i - 1] < 0.0 && buf[i] >= 0.0).collect();
    assert!(ups.len() >= 2, "no full cycle in the window");
    (ups.len() - 1) as f32 * SAMPLE_RATE / (ups[ups.len() - 1] - ups[0]) as f32
}

/// Energy at one frequency, over the whole buffer, with a Hann window.
fn energy_at(buf: &[f32], hz: f32) -> f32 {
    let n = buf.len() as f32;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &x) in buf.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
        let ph = std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64;
        re += (x * w) as f64 * ph.cos();
        im += (x * w) as f64 * ph.sin();
    }
    (re * re + im * im) as f32
}

fn hz(note: u8) -> f32 {
    440.0 * 2f32.powf((note as f32 - 69.0) / 12.0)
}

/// Seconds until the last sample that is not silence: where a voice ended.
fn length(buf: &[f32]) -> f32 {
    let last = buf.iter().rposition(|x| *x != 0.0).expect("it sounded");
    assert!(last + 1 < buf.len(), "it never ended in {} s", buf.len() as f32 / SAMPLE_RATE);
    last as f32 / SAMPLE_RATE
}

fn near(got: f32, want: f32, share: f32, what: &str) {
    assert!((got / want - 1.0).abs() < share, "{what}: {got}, expected {want} within {}%", share * 100.0);
}

// ── 1. A control that lowers what it goes into ──

#[test]
fn vel_under_zero_takes_the_port_down_as_the_note_gets_louder() {
    for (velocity, want) in [(1.0, -0.6), (0.5, -0.3), (0.25, -0.15)] {
        let c = control("vel(-0.6)", 48, velocity, 0.1);
        assert!((mean(&c) - want).abs() < 0.02, "velocity {velocity}: {} for {want}", mean(&c));
    }
    // Over zero it is what it was.
    let c = control("vel(0.6)", 48, 0.5, 0.1);
    assert!((mean(&c) - 0.3).abs() < 0.02, "{}", mean(&c));
}

/// `vel(-2) > f.cutoff`: the loud note has its filter two octaves under the
/// soft one's, so its eighth harmonic is further down against its first.
#[test]
fn a_louder_note_is_darker_with_vel_under_zero_into_the_cutoff() {
    let patch = |depth: &str, cutoff: &str| {
        format!(
            "  osc saw(55) as a\n  a > svf({cutoff}, 0.01) as f\n  vel({depth}) > f.cutoff\n  f > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out"
        )
    };
    let bright = |depth: &str, velocity: f32| {
        // Under zero the filter is at 300 and 850 Hz, over zero at 1200 and 424.
        let y = play(&patch(depth, if depth == "-2" { "1200hz" } else { "300hz" }), 45, velocity, 0.5);
        let y = &y[2000..];
        10.0 * (energy_at(y, 8.0 * hz(45)) / energy_at(y, hz(45))).log10()
    };
    let (loud, soft) = (bright("-2", 1.0), bright("-2", 0.25));
    assert!(soft - loud > 8.0, "under zero: loud {loud} dB, soft {soft} dB");
    let (loud, soft) = (bright("2", 1.0), bright("2", 0.25));
    assert!(loud - soft > 8.0, "over zero: loud {loud} dB, soft {soft} dB");
}

/// `x > gain(-1) > y.port`: an envelope held at 1 through it is an octave
/// down on a `pitch` port, where through `gain(1)` it is an octave up.
#[test]
fn a_gain_under_zero_turns_a_control_signal_upside_down() {
    let patch = |amount: &str| {
        format!(
            "  osc sine(55) as src\n  adsr(0.001, 10, 1.0, 0.1) as one\n  one > gain({amount}) > src.pitch\n  src > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out"
        )
    };
    let note = hz(60);
    near(pitch(&play(&patch("1"), 60, 1.0, 0.5)[4000..]), 2.0 * note, 0.01, "gain(1)");
    near(pitch(&play(&patch("-1"), 60, 1.0, 0.5)[4000..]), 0.5 * note, 0.01, "gain(-1)");
    near(pitch(&play(&patch("-0.5"), 60, 1.0, 0.5)[4000..]), note / 2f32.sqrt(), 0.01, "gain(-0.5)");
    // And on an lfo, sample for sample the lfo written upside down.
    let turned = control("lfo(5, 0.5) > gain(-1)", 48, 1.0, 0.4);
    let written = control("lfo(5, -0.5)", 48, 1.0, 0.4);
    assert!(turned.iter().zip(written.iter()).all(|(a, b)| (a - b).abs() < 0.01));
}

/// On sound a minus is most likely decibels: refused, with what to write.
#[test]
fn a_gain_under_zero_on_sound_is_an_error_that_offers_decibels() {
    let e = error("  osc saw(55) as a\n  a > gain(-6) as amt\n  amt > out");
    assert!(e.contains("line: 4"), "{e}");
    assert!(e.contains("this one carries sound"), "{e}");
    // What it offers compiles: a gain takes no decibels, so it gives the
    // number that is that many (`gain(-6db)` was itself an error).
    assert!(e.contains("if -6 dB was meant, that is `gain(0.50)`"), "{e}");
    graph("  osc saw(55) as a\n  a > gain(0.50) as amt\n  amt > out");
    assert!(error("  osc saw(55) as a\n  a > gain(-6db) as amt\n  amt > out").contains("takes no unit"));
    // Past the far end it says the number written, with its sign.
    let e = error("  osc saw(55) as a\n  a > svf(800hz) as f\n  lfo(2, 1) > gain(-11) > f.cutoff\n  f > out");
    assert!(e.contains("line: 5") && e.contains("amount = -11 is out of range (-10..0"), "{e}");
    // Into a port and into the sound as well: still sound.
    let e = error("  osc saw(55) as a\n  lfo(2, 1) > gain(-1) as amt\n  amt > a.pitch\n  amt > out\n  a > out");
    assert!(e.contains("carries sound") || e.contains("carries a control signal"), "{e}");
    // In a chain it is out of the range it always had.
    let src = "tempo 120\ninstrument i {\n  osc saw(55) as a\n  a > out\n}\npattern p { C3 }\ntrack t { play p using i out > gain(-1) > master }\n";
    let e = compiled(src).err().expect("a negative gain in a chain is refused");
    assert!(e.contains("out of range (0..10)"), "{e}");
}

/// A lane on a gain under zero says why not and what to do, and one on the
/// gain after it moves the depth of what was turned over.
#[test]
fn a_lane_does_not_reach_a_gain_under_zero_and_says_what_does() {
    let song = |lane: &str| {
        format!(
            "tempo 120\ninstrument lead {{\n  osc saw(55) as a\n  a > svf(600hz, 0.3) as filt\n  lfo(2, 1) > gain(-1) as inv\n  inv > gain(1) as depth\n  depth > filt.cutoff\n  filt > out\n}}\npattern p {{ C3 }}\ntrack t {{ play p using lead out > master }}\n{lane}\n"
        )
    };
    let e = compiled(&song("auto lead inv amount 0 > 1 over 2")).err().expect("refused");
    assert!(e.contains("line: 12") && e.contains("put a second `gain` after it"), "{e}");
    compiled(&song("auto lead depth amount 0 > 1 over 2")).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn an_lfo_a_wander_and_a_rand_under_zero_are_the_same_curve_upside_down() {
    for (up, down) in
        [("lfo(5, 0.5)", "lfo(5, -0.5)"), ("wander(8, 0.5)", "wander(8, -0.5)"), ("rand(0.5)", "rand(-0.5)")]
    {
        let (a, b) = (control(up, 48, 1.0, 0.5), control(down, 48, 1.0, 0.5));
        assert!(rms(&a) > 0.05, "{up} does not move: {}", rms(&a));
        assert!(a.iter().zip(b.iter()).all(|(a, b)| (a + b).abs() < 0.02), "{down} is not {up} upside down");
    }
}

/// The gain goes into a node that is heard and tapped for a port as well:
/// an envelope, or a filter. What leaves the gain gets to `out`, so it
/// carries sound, however the node after it is also used. (It compiled, and
/// played the sound with its sign turned.)
#[test]
fn a_gain_under_zero_before_a_node_heard_and_tapped_is_still_on_sound() {
    for through in ["adsr(0.001, 0.1, 1.0, 0.1) as amp", "svf(800hz) as amp"] {
        let body = |amount: &str| {
            format!(
                "  fixosc sine(100) as a\n  osc sine(55) as b\n  a > gain({amount}) > {through}\n  amp > out\n  amp > gain(0) > b.fm"
            )
        };
        graph(&body("1"));
        let e = error(&body("-1"));
        assert!(e.contains("line: 5") && e.contains("this one carries sound"), "{through}: {e}");
    }
    // Through two more nodes on the way to `out`, the same.
    let e = error("  osc saw(55) as a\n  osc sine(55) as b\n  a > gain(-1) > svf(800hz) as f\n  f > gain(1) as trim\n  trim > mix\n  mix > out\n  f > b.fm");
    assert!(e.contains("this one carries sound"), "{e}");
    // What only ever reaches ports is still taken, through a gain or two
    // and into several of them.
    graph("  osc saw(55) as a\n  osc sine(55) as b\n  a > svf(800hz) as f\n  lfo(2, 1) > gain(-1) as inv\n  inv > gain(0.5) as half\n  half > f.cutoff\n  inv > b.pitch\n  a > gain(-0.3) > b.fm\n  f > out\n  b > out");
}

// ── 2. The note's pitch ──

#[test]
fn key_reads_the_octaves_the_note_sits_over_its_reference() {
    for (note, want) in [(48, 0.0), (60, 0.25), (36, -0.25), (55, 0.25 * 7.0 / 12.0), (72, 0.5)] {
        let c = control("key(0.25, from=C3)", note, 1.0, 0.1);
        assert!((mean(&c) - want).abs() < 0.01, "note {note}: {} for {want}", mean(&c));
    }
    // Unset, it reads 0 on middle C; a frequency says the same as its note.
    for (note, want) in [(60, 0.0), (72, 0.25), (48, -0.25)] {
        let c = control("key(0.25)", note, 1.0, 0.1);
        assert!((mean(&c) - want).abs() < 0.01, "from C4, note {note}: {}", mean(&c));
        let c = control("key(0.25, from=261.6256hz)", note, 1.0, 0.1);
        assert!((mean(&c) - want).abs() < 0.01, "from 261.6 Hz, note {note}: {}", mean(&c));
    }
    // Under zero it runs the other way.
    let c = control("key(-0.25, from=C3)", 60, 1.0, 0.1);
    assert!((mean(&c) + 0.25).abs() < 0.01, "{}", mean(&c));
}

/// `key(1, from=C2) > f.cutoff`: a band written four times over C2 sits on
/// the fourth harmonic of whatever note plays. How loud the fourth harmonic
/// is against the second is then the same two octaves up; without the wire
/// the band stays where it is and the note climbs out of it.
#[test]
fn a_filter_with_key_into_its_cutoff_follows_the_note() {
    let band = 4.0 * hz(36);
    let patch = |wire: &str| {
        format!(
            "  osc saw(55) as a\n  a > svf({band}hz, 0.6, bandpass) as f\n{wire}  f > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out"
        )
    };
    let fourth_over_second = |wire: &str, note: u8| {
        let y = play(&patch(wire), note, 1.0, 0.6);
        let y = &y[4000..];
        10.0 * (energy_at(y, 4.0 * hz(note)) / energy_at(y, 2.0 * hz(note))).log10()
    };
    let wire = "  key(1, from=C2) > f.cutoff\n";
    let (low, mid, high) = (fourth_over_second(wire, 36), fourth_over_second(wire, 48), fourth_over_second(wire, 60));
    assert!((low - mid).abs() < 1.0 && (low - high).abs() < 1.0, "with key: {low} / {mid} / {high} dB");
    let (low, high) = (fourth_over_second("", 36), fourth_over_second("", 60));
    assert!(low - high > 12.0, "without: {low} dB at C2, {high} dB at C4");
    // On the reference note the wire changes nothing that can be measured.
    near(fourth_over_second(wire, 36), fourth_over_second("", 36), 0.02, "at the reference");
}

/// A `~note` slide moves the oscillators in a straight line in pitch, and a
/// `key` with them.
#[test]
fn key_follows_a_slide() {
    let body = format!(
        "  osc sine(55, glide=200ms) as slid\n  slid > gain(0) as hush\n  fixosc sine({CARRIER}) as car\n  car > gain(1) as amt\n  key(0.25, from=C3) > amt.amount\n  amt > adsr(0.001, 0.1, 1.0, 0.05) as amp\n  hush > amp\n  amp > out"
    );
    let mut inst = Instrument::new(graph(&body));
    inst.note_on(48, 1.0);
    let before = control_of(&mut inst, 1.0, 0.1);
    assert!(mean(&before).abs() < 0.01, "before the slide: {}", mean(&before));
    assert!(inst.slide_to(&[48], 60), "it slides");
    let during = levels(&run(&mut inst, 0.4));
    let at = |ms: f32| during[(ms / 2.0) as usize] - 1.0;
    assert!((at(100.0) - 0.125).abs() < 0.01, "half way: {}", at(100.0));
    assert!((at(50.0) - 0.0625).abs() < 0.01, "a quarter of the way: {}", at(50.0));
    assert!((at(300.0) - 0.25).abs() < 0.01, "arrived: {}", at(300.0));
}

// ── 3. The shapes of an lfo ──

/// With no shape, with `shape=sine` and with the word alone it is one lfo.
#[test]
fn an_lfo_with_no_shape_is_the_sine() {
    let patch = |lfo: &str| reader(lfo);
    let plain = play(&patch("lfo(5, 0.5)"), 48, 1.0, 0.5);
    for same in ["lfo(5, 0.5, shape=sine)", "lfo(5, 0.5, sine)"] {
        let y = play(&patch(same), 48, 1.0, 0.5);
        assert!(plain.iter().zip(y.iter()).all(|(a, b)| a.to_bits() == b.to_bits()), "{same}");
    }
    let c = control("lfo(5, 0.5)", 48, 1.0, 1.0);
    near(rms(&c[..c.len() - c.len() % 100]), 0.5 / 2f32.sqrt(), 0.03, "a sine's rms");
    // It rises from the middle: a twentieth of a second in it is at its top.
    assert!((c[25 - OPEN] - 0.5).abs() < 0.02, "at its top: {}", c[25 - OPEN]);
}

/// Each shape over a second at 5 Hz and depth 0.5, read every 2 ms.
#[test]
fn each_shape_of_an_lfo_is_its_own_curve() {
    let read = |shape: &str| {
        let c = control(&format!("lfo(5, 0.5, shape={shape})"), 48, 1.0, 1.01);
        // Whole cycles from 10 ms in, in units of the depth.
        c[..495].iter().map(|v| v / 0.5).collect::<Vec<f32>>()
    };
    // Steps between readings that go up, as a share of all that move.
    let rising = |c: &[f32]| {
        let steps: Vec<f32> = c.windows(2).map(|w| w[1] - w[0]).filter(|d| d.abs() > 1e-3).collect();
        steps.iter().filter(|d| **d > 0.0).count() as f32 / steps.len() as f32
    };
    // The cycle is 100 readings; reading `k` is 10 ms + 2 ms * k into it.
    let at = |c: &[f32], ms: f32| c[((ms - 10.0) / 2.0) as usize];

    let tri = read("tri");
    near(rms(&tri), 1.0 / 3f32.sqrt(), 0.03, "a triangle's rms");
    assert!((at(&tri, 25.0) - 0.5).abs() < 0.05, "half way up at an eighth of the cycle: {}", at(&tri, 25.0));
    assert!((at(&tri, 50.0) - 1.0).abs() < 0.05 && (at(&tri, 150.0) + 1.0).abs() < 0.05, "its top and bottom");
    assert!((rising(&tri) - 0.5).abs() < 0.05, "it rises half the time: {}", rising(&tri));
    assert!(read("triangle") == tri, "`triangle` is `tri`");

    let saw = read("saw");
    near(rms(&saw), 1.0 / 3f32.sqrt(), 0.03, "a saw's rms");
    assert!(rising(&saw) > 0.97, "it rises all the way: {}", rising(&saw));
    assert!((at(&saw, 50.0) + 0.5).abs() < 0.05 && (at(&saw, 150.0) - 0.5).abs() < 0.05, "from the bottom up");

    let square = read("square");
    let flat = square.iter().filter(|v| (v.abs() - 1.0).abs() < 0.05).count() as f32 / square.len() as f32;
    assert!(flat > 0.97, "at one end or the other: {flat}");
    assert!(at(&square, 50.0) > 0.9 && at(&square, 150.0) < -0.9, "high first, then low");
    assert!(mean(&square).abs() < 0.05, "as long high as low: {}", mean(&square));

    let sine = read("sine");
    near(rms(&sine), 1.0 / 2f32.sqrt(), 0.03, "a sine's rms");
}

#[test]
fn a_saw_with_a_depth_under_zero_falls() {
    let c = control("lfo(5, -0.5, shape=saw)", 48, 1.0, 1.01);
    let steps: Vec<f32> = c[..495].windows(2).map(|w| w[1] - w[0]).filter(|d| d.abs() > 1e-3).collect();
    let falling = steps.iter().filter(|d| **d < 0.0).count() as f32 / steps.len() as f32;
    assert!(falling > 0.97, "{falling}");
    assert!((c[20] - 0.25).abs() < 0.03, "from the top down: {}", c[20]);
}

/// `sh`: one value a cycle, held; other values on the next note, and the
/// same ones when the same note is played again from the start.
#[test]
fn a_sample_and_hold_holds_each_cycle_and_draws_again_for_each_note() {
    let body = reader("lfo(5, 0.5, shape=sh)");
    let mut inst = Instrument::new(graph(&body));
    let note = |inst: &mut Instrument| {
        inst.note_on(48, 1.0);
        let c = control_of(inst, 1.0, 1.0);
        inst.note_off(48);
        run(inst, 0.5);
        c
    };
    let first = note(&mut inst);
    let second = note(&mut inst);
    // Five cycles: the value changes at most five times and at least thrice.
    let jumps = |c: &[f32]| c.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.02).count();
    // A jump inside a window reads as two steps.
    assert!((3..=10).contains(&jumps(&first)), "{} jumps", jumps(&first));
    let held = first.windows(2).filter(|w| (w[1] - w[0]).abs() < 1e-3).count() as f32 / first.len() as f32;
    assert!(held > 0.95, "held {held} of the time");
    assert!(first.iter().all(|v| v.abs() <= 0.51), "inside the depth");
    assert!(rms(&first) > 0.05, "it holds something: {}", rms(&first));
    let apart = first.iter().zip(second.iter()).filter(|(a, b)| (*a - *b).abs() > 0.02).count();
    assert!(apart > first.len() / 2, "the second note drew what the first did");
    let mut again = Instrument::new(graph(&body));
    assert!(note(&mut again) == first, "the same note of the same song is not the same values");
}

/// With `bars=` the shapes are read off the song's position: at 120 a bar
/// is two seconds.
#[test]
fn the_shapes_keep_the_songs_bars_too() {
    let read = |lfo: &str, seconds: f32| {
        let mut inst = Instrument::new(graph(&reader(lfo)));
        inst.set_bpm(120.0);
        inst.note_on(48, 1.0);
        control_of(&mut inst, 1.0, seconds)
    };
    let at = |c: &[f32], ms: f32| c[((ms - 10.0) / 2.0) as usize] / 0.5;
    let saw = read("lfo(1, 0.5, bars=1, shape=saw)", 2.5);
    for (ms, want) in [(500.0, -0.5), (1000.0, 0.0), (1500.0, 0.5), (2250.0, -0.75)] {
        assert!((at(&saw, ms) - want).abs() < 0.03, "saw at {ms} ms: {} for {want}", at(&saw, ms));
    }
    let tri = read("lfo(1, 0.5, bars=1, shape=tri)", 2.0);
    for (ms, want) in [(250.0, 0.5), (500.0, 1.0), (1000.0, 0.0), (1500.0, -1.0)] {
        assert!((at(&tri, ms) - want).abs() < 0.03, "tri at {ms} ms: {} for {want}", at(&tri, ms));
    }
    let square = read("lfo(1, 0.5, bars=1, shape=square, phase=25%)", 2.0);
    assert!(at(&square, 250.0) > 0.95 && at(&square, 750.0) < -0.95 && at(&square, 1750.0) > 0.95, "a quarter on");
    // One value a cycle of half a second, the same for a note struck later.
    let sh = read("lfo(1, 0.5, bars=0.25, shape=sh)", 2.0);
    let cycles: Vec<f32> = [100.0, 600.0, 1100.0, 1600.0].iter().map(|ms| at(&sh, *ms)).collect();
    for (k, v) in cycles.iter().enumerate() {
        let end = at(&sh, 100.0 + 500.0 * k as f32 + 350.0);
        assert!((v - end).abs() < 0.01, "cycle {k} moved: {v} to {end}");
    }
    assert!(cycles.windows(2).any(|w| (w[0] - w[1]).abs() > 0.05), "every cycle the same value: {cycles:?}");
    let mut late = Instrument::new(graph(&reader("lfo(1, 0.5, bars=0.25, shape=sh)")));
    late.set_bpm(120.0);
    run(&mut late, 1.0);
    late.note_on(60, 1.0);
    let c = control_of(&mut late, 1.0, 0.4);
    assert!((at(&c, 100.0) - cycles[2]).abs() < 0.01, "a later note reads another value in the same cycle");
}

#[test]
fn a_shape_that_is_not_one_is_an_error_that_lists_them() {
    for wrong in ["shape=wobble", "shape=pulse", "pulse"] {
        let e =
            error(&format!("  osc saw(55) as a\n  a > svf(800) as f\n  lfo(2, 0.5, {wrong}) > f.cutoff\n  f > out"));
        assert!(e.contains("line: 5"), "{wrong}: {e}");
        assert!(e.contains("is not a shape; `shape=` takes sine, tri, saw, square, sh"), "{wrong}: {e}");
    }
}

// ── 4. The ports of an envelope's times ──

/// Seconds from the start of `buf` until the carrier is under `share` of
/// the loudest it gets, from where it is loudest on.
fn falls_to(buf: &[f32], share: f32) -> f32 {
    let l = levels(buf);
    let top = l.iter().cloned().fold(0.0f32, f32::max);
    let peak = l.iter().position(|v| *v == top).unwrap();
    let at = l[peak..].iter().position(|v| *v < share * top).expect("it falls that far") + peak;
    at as f32 * 0.002
}

fn decaying(wire: &str) -> String {
    format!("  fixosc sine({CARRIER}) as car\n  car > perc(0.001, 1.2) as amp\n{wire}  amp > out")
}

/// `vel(1) > amp.decay`: an octave of time at full velocity, so the loudest
/// note takes twice as long to fall and one at half velocity 1.41 times.
#[test]
fn a_decay_port_makes_a_louder_note_longer_by_octaves_of_time() {
    let fall = |wire: &str, velocity: f32| falls_to(&play(&decaying(wire), 48, velocity, 4.0), 0.1);
    let written = fall("", 1.0);
    near(fall("", 0.5), written, 0.02, "the velocity alone changes no time");
    let wire = "  vel(1) > amp.decay\n";
    near(fall(wire, 1.0), 2.0 * written, 0.05, "full velocity");
    near(fall(wire, 0.5), 2f32.sqrt() * written, 0.05, "half velocity");
    near(fall("  vel(-1) > amp.decay\n", 1.0), 0.5 * written, 0.05, "under zero, shorter");
    near(fall("  vel(1) > gain(-1) > amp.decay\n", 1.0), 0.5 * written, 0.05, "through a gain under zero");
}

#[test]
fn the_attack_and_the_release_have_ports_as_well() {
    let patch = |wire: &str| {
        format!("  fixosc sine({CARRIER}) as car\n  car > adsr(0.2, 0.1, 1.0, 0.3) as amp\n{wire}  amp > out")
    };
    // The attack: seconds until the carrier is over half of where it ends up.
    let rise = |wire: &str| {
        let l = levels(&play(&patch(wire), 48, 1.0, 2.0));
        let top = l[l.len() - 1];
        l.iter().position(|v| *v > 0.5 * top).unwrap() as f32 * 0.002
    };
    let written = rise("");
    near(rise("  vel(1) > amp.attack\n"), 2.0 * written, 0.06, "attack, an octave longer");
    near(rise("  vel(-1) > amp.attack\n"), 0.5 * written, 0.06, "attack, an octave shorter");
    near(rise("  vel(1) > amp.release\n"), written, 0.02, "the release port leaves the attack alone");
    // The release: seconds from the note's end to a tenth of the level held.
    let release = |wire: &str| {
        let mut inst = Instrument::new(graph(&patch(wire)));
        inst.note_on(48, 1.0);
        run(&mut inst, 1.5);
        inst.note_off(48);
        falls_to(&run(&mut inst, 3.0), 0.1)
    };
    let written = release("");
    near(release("  vel(1) > amp.release\n"), 2.0 * written, 0.05, "release, an octave longer");
    near(release("  vel(-1) > amp.release\n"), 0.5 * written, 0.05, "release, an octave shorter");
    near(release("  vel(1) > amp.decay\n"), written, 0.02, "the decay port leaves the release alone");
}

/// An attack of any length ends, and the note goes on to its decay. Near the
/// top a float moves in steps too large for a slow attack to take, and one
/// over some 5.2 s at 44.1 kHz stood still just under where the stage ends:
/// the note held full level until it was let go, with a sustain of nothing.
/// Written that long, or taken there by the port.
#[test]
fn an_attack_of_any_length_ends_and_the_note_decays() {
    let patch = |attack: &str, wire: &str| {
        format!("  fixosc sine({CARRIER}) as car\n  car > adsr({attack}, 0.2, 0.0, 0.1) as amp\n{wire}  amp > out")
    };
    for (attack, wire, seconds) in [
        ("0.5", "  vel(3.5) > amp.attack\n", 5.7),
        ("0.5", "  vel(4) > amp.attack\n", 8.0),
        ("8", "", 8.0),
        ("10", "", 10.0),
        ("10", "  vel(4) > amp.attack\n", 160.0),
    ] {
        // Long enough for the attack as written, the decay and then some.
        let l = levels(&play(&patch(attack, wire), 48, 1.0, 1.6 * seconds + 4.0));
        let top = l.iter().cloned().fold(0.0f32, f32::max);
        assert!(top > 0.995, "attack {attack}{wire}: it got to {top}");
        let end = l[l.len() - 1];
        assert!(end < 0.001 * top, "attack {attack}{wire}: still at {end} of {top} after {} s", 1.6 * seconds + 4.0);
        // And where the stage ends there is no step to hear: from one 2 ms
        // window to the next the level never rises by over 1% of the top.
        let step = l.windows(2).map(|w| w[1] - w[0]).fold(0.0f32, f32::max);
        assert!(step < 0.01 * top, "attack {attack}{wire}: a step of {step} against {top}");
    }
    // A short one, which never stood still, decays as it did.
    let l = levels(&play(&patch("0.5", ""), 48, 1.0, 3.0));
    assert!(l[l.len() - 1] < 0.001, "a short attack decays as it did");
}

/// The port is read once, as the note starts: a square lfo that starts high
/// and goes low a tenth of a second in leaves the note the times it began with.
#[test]
fn a_time_port_is_read_as_the_note_starts_and_not_after() {
    let fall = |wire: &str| falls_to(&play(&decaying(wire), 48, 1.0, 4.0), 0.1);
    near(fall("  lfo(5, 1, shape=square) > amp.decay\n"), 2.0 * fall(""), 0.05, "the square's first half");
    // A sine lfo starts in the middle: nothing.
    near(fall("  lfo(5, 1) > amp.decay\n"), fall(""), 0.01, "a sine starts on zero");
}

/// A port that reads zero changes no sample, on an envelope or on a drum.
#[test]
fn a_port_that_reads_zero_leaves_the_node_as_written() {
    let same = |plain: &str, wired: &str| {
        let (a, b) = (play(plain, 48, 0.8, 0.6), play(wired, 48, 0.8, 0.6));
        assert!(a.iter().any(|x| *x != 0.0));
        assert!(a.iter().zip(b.iter()).all(|(a, b)| a.to_bits() == b.to_bits()), "{wired}");
    };
    same(&decaying(""), &decaying("  vel(0) > amp.decay\n  vel(0) > amp.attack\n"));
    for drum in ["kick(F#1)", "tom(A2)", "hat()", "snare(F#3)", "clap()"] {
        let pitch = if drum == "clap()" { "" } else { "  vel(0) > drum.pitch\n" };
        same(
            &format!("  {drum} as drum\n  drum > out"),
            &format!("  {drum} as drum\n  vel(0) > drum.decay\n{pitch}  drum > out"),
        );
    }
    let ring = |wire: &str| {
        format!("  noise > svf(1000hz, bandpass, ring=40ms) as f\n{wire}  f > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out")
    };
    same(&ring(""), &ring("  vel(0) > f.ring\n"));
}

/// The ends of every new port, at once: nothing that is not a number, and
/// something heard.
#[test]
fn the_ports_stay_finite_at_their_ends() {
    for depth in ["8", "-8"] {
        for note in [0u8, 127] {
            let body = format!(
                "  osc saw(55) as a\n  a > svf(2000hz, bandpass, ring=100ms) as f\n  a > ladder(2000hz, 0.9) as l\n  vel({depth}) as v\n  key({depth}, from=C4) as k\n  k > f.cutoff\n  k > l.cutoff\n  v > f.ring\n  f > mix\n  l > mix\n  mix > adsr(0.01, 0.1, 0.5, 0.1) as amp\n  v > amp.attack\n  v > amp.decay\n  k > amp.release\n  amp > out"
            );
            let mut inst = Instrument::new(graph(&body));
            inst.note_on(note, 1.0);
            let mut y = run(&mut inst, 0.3);
            inst.note_off(note);
            y.extend(run(&mut inst, 0.3));
            assert!(y.iter().all(|x| x.is_finite() && x.abs() < 100.0), "depth {depth}, note {note}");
        }
        for drum in ["kick(F#1)", "tom(A2)", "hat()", "snare(F#3)", "clap()"] {
            let pitch = if drum == "clap()" { "" } else { "  v > drum.pitch\n" };
            let y = play(
                &format!("  {drum} as drum\n  vel({depth}) as v\n  v > drum.decay\n{pitch}  drum > out"),
                60,
                1.0,
                0.2,
            );
            assert!(y.iter().any(|x| *x != 0.0) && y.iter().all(|x| x.abs() <= 1.5), "{drum} at {depth}");
        }
    }
}

#[test]
fn the_envelope_ports_are_checked_against_the_node() {
    let adsr = |port: &str| {
        error(&format!(
            "  osc saw(55) as a\n  a > adsr(0.01, 0.1, 0.5, 0.1) as amp\n  vel(1) > amp.{port}\n  amp > out"
        ))
    };
    let e = adsr("sustain");
    assert!(e.contains("line: 5") && e.contains("no `sustain` port (it has attack, decay, release)"), "{e}");
    let e = adsr("relase");
    assert!(e.contains("Did you mean `amp.release`?"), "{e}");
    let e = error("  osc saw(55) as a\n  a > perc(0.001, 0.2) as amp\n  vel(1) > amp.release\n  amp > out");
    assert!(e.contains("no `release` port (it has attack, decay)"), "{e}");
    // An envelope that moves a port has them too.
    graph("  osc saw(55) as a\n  a > svf(400hz) as f\n  adsr(0.001, 0.2, 0, 0.1) as fenv\n  fenv > gain(2) > f.cutoff\n  vel(1) > fenv.decay\n  f > adsr(0.01, 0.1, 0.5, 0.1) as amp\n  amp > out");
}

// ── 5. The svf's ring and the drums ──

/// Seconds the ringing in `y` takes to fall 60 dB, from the slope between
/// two windows a tenth and six tenths of the way into `about`.
fn ring_seconds(y: &[f32], about: f32) -> f32 {
    let w = (SAMPLE_RATE * about * 0.1) as usize;
    let energy = |from: f32| {
        let a = (SAMPLE_RATE * about * from) as usize;
        y[a..a + w].iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>()
    };
    let db = 10.0 * (energy(0.1) / energy(0.6)).log10();
    (60.0 / (db / (about as f64 * 0.5))) as f32
}

/// `vel(1) > f.ring`: at full velocity a ring written 40 ms takes 80.
#[test]
fn the_ring_port_makes_the_ring_longer_by_octaves_of_time() {
    let patch = |wire: &str| {
        format!(
            "  noise > perc(0.0005, 0.002) as click\n  click > svf(1000hz, bandpass, ring=40ms) as f\n{wire}  f > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out"
        )
    };
    let ring = |wire: &str, velocity: f32, about: f32| {
        let y = play(&patch(wire), 48, velocity, 0.4);
        ring_seconds(&y[(0.02 * SAMPLE_RATE) as usize..], about)
    };
    near(ring("", 1.0, 0.04), 0.040, 0.06, "as written");
    let wire = "  vel(1) > f.ring\n";
    near(ring(wire, 1.0, 0.08), 0.080, 0.06, "full velocity");
    near(ring(wire, 0.5, 0.0566), 0.0566, 0.06, "half velocity");
    near(ring("  vel(-1) > f.ring\n", 1.0, 0.02), 0.020, 0.06, "under zero");
    let e = error("  noise > svf(1000hz, bandpass) as f\n  vel(1) > f.ring\n  f > out");
    assert!(e.contains("line: 4") && e.contains("write one for it to set out from"), "{e}");
}

/// A drum's `decay` port: the hit as long again at full velocity, 1.41 times
/// at half. Each drum ends its own voice 60 dB down, so the length of what
/// it played is the measure.
#[test]
fn a_drums_decay_port_makes_the_hit_longer_per_hit() {
    for drum in [
        "kick(F#1, attack=0, hold=40ms, release=150ms)",
        "tom(A2, hold=20ms, release=200ms)",
        "hat(decay=120ms)",
        "snare(F#3, body=150ms, wires=120ms)",
        "clap(bursts=1, tail=150ms)",
    ] {
        let hit = |wire: &str, velocity: f32| {
            length(&play(&format!("  {drum} as drum\n{wire}  drum > out"), 60, velocity, 1.5))
        };
        let written = hit("", 1.0);
        near(hit("", 0.5), written, 0.01, drum);
        let wire = "  vel(1) > drum.decay\n";
        near(hit(wire, 1.0), 2.0 * written, 0.03, drum);
        near(hit(wire, 0.5), 2f32.sqrt() * written, 0.03, drum);
        near(hit("  vel(-1) > drum.decay\n", 1.0), 0.5 * written, 0.03, drum);
    }
}

/// A drum's `pitch` port, in octaves: the note a kick, a tom and a snare
/// settle on, read off the tail once the sweep is over.
#[test]
fn a_drums_pitch_port_tunes_the_hit() {
    for (drum, from) in [
        ("kick(150hz, start=600, body=30ms, hold=300ms, release=100ms)", 0.15),
        ("tom(150hz, drop=20ms, hold=300ms, release=100ms)", 0.15),
        ("snare(150hz, balance=0, snap=4ms, body=900ms)", 0.05),
    ] {
        let tail = |wire: &str, velocity: f32| {
            let y = play(&format!("  {drum} as drum\n{wire}  drum > out"), 60, velocity, 0.3);
            pitch(&y[(from * SAMPLE_RATE) as usize..])
        };
        let written = tail("", 1.0);
        near(written, 150.0, 0.03, drum);
        near(tail("  vel(1) > drum.pitch\n", 1.0), 2.0 * written, 0.02, drum);
        near(tail("  vel(1) > drum.pitch\n", 0.5), 2f32.sqrt() * written, 0.02, drum);
        near(tail("  vel(-1) > drum.pitch\n", 1.0), 0.5 * written, 0.02, drum);
        near(tail("  key(1, from=C4) > drum.pitch\n", 1.0), written, 0.02, drum);
    }
    // Down, a drum stops at 20 Hz: under it there is no pitch, only an
    // offset under the hit (a kick on F#1 four octaves down sat at 0.43 of
    // full scale for its first eighth of a second).
    for drum in [
        "kick(F#1, hold=600ms, release=100ms)",
        "tom(A2, hold=600ms, release=100ms)",
        "snare(F#3, balance=0, body=2000ms)",
    ] {
        let y = play(&format!("  {drum} as drum\n  vel(-4) > drum.pitch\n  drum > out"), 60, 1.0, 0.6);
        let first = &y[..(0.125 * SAMPLE_RATE) as usize];
        assert!(mean(first).abs() < 0.2, "{drum}: an offset of {}", mean(first));
        let settled = pitch(&y[(0.2 * SAMPLE_RATE) as usize..]);
        assert!((19.0..23.0).contains(&settled), "{drum}: settles on {settled} Hz");
    }
    // One a little down is not held: the floor is only for what is under it.
    let y = play(
        "  kick(100hz, start=600, body=30ms, hold=300ms, release=100ms) as drum\n  vel(-1) > drum.pitch\n  drum > out",
        60,
        1.0,
        0.3,
    );
    near(pitch(&y[(0.15 * SAMPLE_RATE) as usize..]), 50.0, 0.03, "an octave down from 100 Hz");

    // A hat an octave up through its port is the hat written an octave up,
    // but for the level each was compiled with.
    let hat = |args: &str, wire: &str| {
        let y = play(&format!("  hat({args}) as drum\n{wire}  drum > out"), 60, 1.0, 0.1);
        let top = y.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        y.iter().map(|x| x / top).collect::<Vec<f32>>()
    };
    let (ported, written, plain) =
        (hat("pitch=205", "  vel(1) > drum.pitch\n"), hat("pitch=410", ""), hat("pitch=205", ""));
    let apart = |a: &[f32], b: &[f32]| a.iter().zip(b.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(apart(&ported, &written) < 0.02, "{}", apart(&ported, &written));
    assert!(apart(&ported, &plain) > 0.2, "{}", apart(&ported, &plain));
}
