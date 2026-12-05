//! The chorus node's `rate=`, `depth=`, `delay=` and `bbd=`.
//!
//! With none of them written the chorus must play exactly what it did before
//! it had them: every song written before them sounds the same, and so do the
//! `chorus_mix` of `keys` and `fm`, which run the same code. Written, they
//! must do what their units say, at whatever rate the engine was built for.

use tatum_core::effects::chorus::{self, Chorus};
use tatum_core::song_engine::SongEngine;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

/// The chorus as it was before it had arguments, line for line: the
/// reference a chorus with none written must match sample for sample.
mod before {
    use tatum_core::primitives::lfo::Lfo;
    use tatum_core::SAMPLE_RATE;

    pub struct Chorus {
        buffer: [f32; 4096],
        buffer_r: [f32; 4096],
        write_pos: usize,
        lfo: Lfo,
        base_delay: f32,
        depth: f32,
        pub mix: f32,
    }

    impl Chorus {
        pub fn new() -> Self {
            let mut lfo = Lfo::new(SAMPLE_RATE);
            lfo.set_rate(1.2);
            lfo.set_depth(1.0);
            Self {
                buffer: [0.0; 4096],
                buffer_r: [0.0; 4096],
                write_pos: 0,
                lfo,
                base_delay: if SAMPLE_RATE == 44100.0 { 1100.0 } else { 1100.0 * SAMPLE_RATE / 44100.0 },
                depth: if SAMPLE_RATE == 44100.0 { 220.0 } else { 220.0 * SAMPLE_RATE / 44100.0 },
                mix: 0.3,
            }
        }

        fn tap(buf: &[f32; 4096], write_pos: usize, offset: usize) -> f32 {
            if write_pos >= offset {
                buf[write_pos - offset]
            } else {
                buf[buf.len() - (offset - write_pos)]
            }
        }

        fn read_interp(buf: &[f32; 4096], write_pos: usize, delay: f32) -> f32 {
            let delay_int = delay as usize;
            let delay_frac = delay - delay_int as f32;
            let s0 = Self::tap(buf, write_pos, delay_int.saturating_sub(1));
            let s1 = Self::tap(buf, write_pos, delay_int);
            let s2 = Self::tap(buf, write_pos, delay_int + 1);
            let s3 = Self::tap(buf, write_pos, delay_int + 2);
            let t = delay_frac;
            let t2 = t * t;
            let t3 = t2 * t;
            s1 + 0.5 * t * (s2 - s0)
                + t2 * (s0 - 2.5 * s1 + 2.0 * s2 - 0.5 * s3)
                + t3 * (-0.5 * s0 + 1.5 * s1 - 1.5 * s2 + 0.5 * s3)
        }

        pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
            self.buffer[self.write_pos] = l;
            self.buffer_r[self.write_pos] = r;
            let lfo_val = self.lfo.next_sample();
            let dl = self.base_delay + lfo_val * self.depth;
            let dr = self.base_delay - lfo_val * self.depth;
            let wl = Self::read_interp(&self.buffer, self.write_pos, dl);
            let wr = Self::read_interp(&self.buffer_r, self.write_pos, dr);
            self.write_pos = (self.write_pos + 1) % self.buffer.len();
            let dry = 1.0 - self.mix;
            (l * dry + wl * self.mix, r * dry + wr * self.mix)
        }

        pub fn process(&mut self, input: f32) -> f32 {
            self.buffer[self.write_pos] = input;
            let lfo_val = self.lfo.next_sample();
            let delay = self.base_delay + lfo_val * self.depth;
            let delayed = Self::read_interp(&self.buffer, self.write_pos, delay);
            self.write_pos = (self.write_pos + 1) % self.buffer.len();
            input * (1.0 - self.mix) + delayed * self.mix
        }
    }
}

fn seconds(s: f32) -> usize {
    (SAMPLE_RATE * s) as usize
}

/// A bright, uneven test sound: a naive saw chord, bass under it, and noise.
fn sound(i: usize) -> (f32, f32) {
    let t = i as f64 / SAMPLE_RATE as f64;
    let saw = |hz: f64| ((t * hz).fract() * 2.0 - 1.0) as f32;
    let mut seed = (i as u32).wrapping_mul(2654435761).wrapping_add(12345);
    seed ^= seed >> 15;
    seed = seed.wrapping_mul(2246822519);
    seed ^= seed >> 13;
    let noise = seed as f32 / u32::MAX as f32 - 0.5;
    let l = 0.3 * saw(220.0) + 0.2 * saw(277.2) + 0.3 * saw(55.0) + 0.1 * noise;
    let r = 0.3 * saw(329.6) + 0.2 * saw(220.7) + 0.3 * saw(55.0) - 0.1 * noise;
    (l, r)
}

#[test]
fn with_nothing_written_the_chorus_plays_exactly_as_before() {
    for mix in [0.3, 0.5, 1.0] {
        // As `keys` and `fm` make it, and as the node makes it with every
        // argument at its default.
        for as_the_node in [false, true] {
            let mut old = before::Chorus::new();
            let mut new = Chorus::new();
            old.mix = mix;
            new.set_mix(mix);
            if as_the_node {
                new.set_rate(chorus::LFO_HZ);
                new.set_delay_ms(chorus::DELAY_MS);
                new.set_depth_ms(chorus::DEPTH_MS);
                new.set_bbd(0.0);
            }
            let (mut old_m, mut new_m) = (before::Chorus::new(), Chorus::new());
            old_m.mix = mix;
            new_m.set_mix(mix);
            if as_the_node {
                new_m.set_rate(chorus::LFO_HZ);
                new_m.set_delay_ms(chorus::DELAY_MS);
                new_m.set_depth_ms(chorus::DEPTH_MS);
                new_m.set_bbd(0.0);
            }
            for i in 0..seconds(3.0) {
                let (l, r) = sound(i);
                let (a, b) = (old.process_stereo(l, r), new.process_stereo(l, r));
                assert_eq!((a.0.to_bits(), a.1.to_bits()), (b.0.to_bits(), b.1.to_bits()), "stereo, sample {i}");
                assert_eq!(old_m.process(l).to_bits(), new_m.process(l).to_bits(), "mono, sample {i}");
            }
        }
    }
}

fn song(chain: &str) -> String {
    format!(
        "tempo 120\n\
         instrument pad {{\n  osc saw(220) as a\n  a > lowpass(4000hz, 0.1) as f\n  f > adsr(0.01, 0.2, 0.8, 0.3) as amp\n  amp > {} out\n}}\n\
         pattern p {{ [A2 C4 E4] ... .... [F2 A3 C4] ... .... }}\n\
         track t {{ play p using pad level 0.5 out > {} master }}\n",
        if chain.starts_with("in:") { format!("{} >", &chain[3..]) } else { String::new() },
        if chain.starts_with("in:") || chain.is_empty() { String::new() } else { format!("{chain} >") },
    )
}

fn render(src: &str, secs: f32) -> (Vec<f32>, Vec<f32>) {
    let mut engine = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    engine.start();
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    while l.len() < seconds(secs) {
        engine.process_block_stereo(&mut bl, &mut br);
        l.extend_from_slice(&bl);
        r.extend_from_slice(&br);
    }
    (l, r)
}

/// In a song: the defaults written out are the node with nothing written, in
/// a chain and inside an instrument, and each argument on its own is heard.
#[test]
fn the_defaults_written_out_are_the_node_as_it_was() {
    for place in ["", "in:"] {
        let bare = render(&song(&format!("{place}chorus(0.5)")), 2.0);
        let full = render(&song(&format!("{place}chorus(0.5, rate=1.2hz, depth=5ms, delay=25ms, bbd=0%)")), 2.0);
        assert!(bare.0.iter().any(|v| *v != 0.0), "it plays");
        assert!(bare == full, "{place}: the defaults written out changed the sound");
        for arg in ["rate=0.5hz", "depth=2ms", "delay=6ms", "bbd=50%"] {
            let turned = render(&song(&format!("{place}chorus(0.5, {arg})")), 2.0);
            assert!(turned != bare, "{place}: {arg} changes nothing");
            let again = render(&song(&format!("{place}chorus(0.5, {arg})")), 2.0);
            assert!(turned == again, "{place}: {arg} renders differently the second time");
        }
    }
    // In a chain it is stereo; the two sides differ.
    let (l, r) = render(&song("chorus(0.5, rate=0.5hz, depth=2ms, delay=4ms, bbd=60%)"), 2.0);
    assert!(l != r, "left and right are the same");
}

#[test]
fn arguments_out_of_range_are_errors() {
    for bad in ["rate=0hz", "rate=30hz", "depth=25ms", "delay=0.5ms", "delay=60ms", "bbd=120%", "depth=3hz", "speed=2"]
    {
        assert!(SongEngine::from_source(&song(&format!("chorus(0.5, {bad})"))).is_err(), "chorus(0.5, {bad}) compiled");
    }
}

/// The wet copy of a steady sine, cycle by cycle: (seconds, Hz).
fn pitch_track(x: &[f32], skip: usize) -> Vec<(f64, f64)> {
    let mut crossings = Vec::new();
    for i in skip.max(1)..x.len() {
        let (a, b) = (x[i - 1] as f64, x[i] as f64);
        if a < 0.0 && b >= 0.0 {
            crossings.push((i - 1) as f64 + a / (a - b));
        }
    }
    let sr = SAMPLE_RATE as f64;
    crossings.windows(2).map(|w| (w[1] / sr, sr / (w[1] - w[0]))).collect()
}

/// How far the wet copy of a 1 kHz sine is bent at the most, in cents, and
/// how many times a second the bend comes round.
fn bend(rate: f32, depth_ms: f32, delay_ms: f32, bbd: f32) -> (f64, f64) {
    let mut c = Chorus::new();
    c.set_mix(1.0);
    c.set_rate(rate);
    c.set_delay_ms(delay_ms);
    c.set_depth_ms(depth_ms);
    c.set_bbd(bbd);
    let secs = 12.0;
    let wet: Vec<f32> = (0..seconds(secs))
        .map(|i| c.process(0.3 * (i as f64 / SAMPLE_RATE as f64 * 1000.0 * core::f64::consts::TAU).sin() as f32))
        .collect();
    let track = pitch_track(&wet, seconds(0.2));
    let cents = track.iter().map(|p| (1200.0 * (p.1 / 1000.0).log2()).abs()).fold(0.0, f64::max);
    // Each time the pitch rises through 1 kHz is one turn of the sweep.
    let ups: Vec<f64> = track.windows(2).filter(|w| w[0].1 < 1000.0 && w[1].1 >= 1000.0).map(|w| w[1].0).collect();
    let turns = if ups.len() > 1 { (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) } else { 0.0 };
    (cents, turns)
}

/// What a sweep of `depth_ms` at `rate` should bend a copy by: the delay
/// moves at up to `2 pi rate depth` seconds a second, which is the detune.
fn cents_of(rate: f32, depth_ms: f32) -> f64 {
    1200.0 * (1.0 + core::f64::consts::TAU * rate as f64 * depth_ms as f64 / 1000.0).log2()
}

#[test]
fn rate_and_depth_move_the_sweep_by_what_they_say() {
    // As it comes: 1.2 Hz and 5 ms, the 64 cents it has always been.
    let (cents, turns) = bend(1.2, 5.0, 25.0, 0.0);
    assert!((cents - 64.0).abs() < 3.0, "the default bends {cents:.1} cents");
    assert!((turns - 1.2).abs() < 0.05, "the default turns {turns:.2} times a second");
    // Slow and deep, fast and shallow, a Juno's first button, and a shimmer.
    for (rate, depth, delay) in [(0.4, 8.0, 25.0), (3.0, 1.0, 25.0), (0.5, 1.85, 3.5), (8.0, 0.2, 3.5)] {
        let (cents, turns) = bend(rate, depth, delay, 0.0);
        let want = cents_of(rate, depth);
        assert!(
            (cents / want - 1.0).abs() < 0.08,
            "rate={rate} depth={depth}: bends {cents:.2} cents, {want:.2} by its numbers"
        );
        assert!((turns / rate as f64 - 1.0).abs() < 0.05, "rate={rate}: turns {turns:.3} times a second");
    }
    // Twice the rate is twice the bend at twice the speed; no depth, no bend.
    let (slow, _) = bend(0.6, 5.0, 25.0, 0.0);
    let (fast, _) = bend(1.2, 5.0, 25.0, 0.0);
    assert!((fast / slow - 2.0).abs() < 0.1, "{slow:.1} cents at 0.6 Hz, {fast:.1} at 1.2");
    let (still, _) = bend(1.2, 0.0, 25.0, 0.0);
    assert!(still < 0.5, "depth=0 bends {still:.2} cents");
    // The character does not move the sweep.
    let (dark, turns) = bend(0.5, 1.85, 3.5, 1.0);
    assert!((dark / cents_of(0.5, 1.85) - 1.0).abs() < 0.08 && (turns / 0.5 - 1.0).abs() < 0.05, "{dark} {turns}");
}

/// Where a click comes out of the wet path, in ms.
fn click_at(delay_ms: f32, depth_ms: f32) -> f32 {
    let mut c = Chorus::new();
    c.set_mix(1.0);
    c.set_delay_ms(delay_ms);
    c.set_depth_ms(depth_ms);
    let out: Vec<f32> = (0..seconds(0.09)).map(|i| c.process(if i == 0 { 1.0 } else { 0.0 })).collect();
    let peak = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
    peak as f32 * 1000.0 / SAMPLE_RATE
}

#[test]
fn delay_is_where_the_copy_rests_and_the_sweep_stays_inside_it() {
    for ms in [1.0, 3.5, 12.0, 25.0, 40.0] {
        let at = click_at(ms, 0.0);
        assert!((at - ms).abs() < ms * 0.01 + 1000.0 / SAMPLE_RATE, "delay={ms}ms: the click comes out at {at} ms");
    }
    // A sweep written longer than the delay is held short of the write head:
    // the copy never comes out before it went in, and never from further
    // back than twice the delay.
    let mut c = Chorus::new();
    c.set_mix(1.0);
    c.set_rate(5.0);
    c.set_delay_ms(3.0);
    c.set_depth_ms(20.0);
    let period = seconds(0.2);
    let mut last_in = 0usize;
    for i in 0..seconds(2.0) {
        let x = if i % period == 0 {
            last_in = i;
            1.0
        } else {
            0.0
        };
        let y = c.process(x);
        assert!(y.is_finite());
        if y.abs() > 0.5 {
            let late = (i - last_in) as f32 * 1000.0 / SAMPLE_RATE;
            assert!(late > 0.0 && late < 6.2, "a click came out {late} ms after it went in");
        }
    }
    // The longest of both fits the line at this rate.
    let at = click_at(40.0, 0.0);
    assert!(at > 39.0, "{at}");
    // ... and so does the deepest tap: a fast sweep reaches both ends of it,
    // on the left and on the right.
    let mut c = Chorus::new();
    c.set_mix(1.0);
    c.set_delay_ms(40.0);
    c.set_depth_ms(20.0);
    c.set_rate(20.0);
    let mut s = Chorus::new();
    s.set_mix(1.0);
    s.set_delay_ms(40.0);
    s.set_depth_ms(20.0);
    s.set_rate(20.0);
    for i in 0..seconds(1.0) {
        let (l, r) = sound(i);
        assert!(c.process(l).is_finite());
        let (a, b) = s.process_stereo(l, r);
        assert!(a.is_finite() && b.is_finite());
    }
}

/// The wet path's gain for a steady sine of `amp` at `hz`, in dB, the sweep
/// stopped so that nothing but the character is measured.
fn wet_gain_db(bbd: f32, hz: f32, amp: f32) -> f32 {
    let mut c = Chorus::new();
    c.set_mix(1.0);
    c.set_depth_ms(0.0);
    c.set_bbd(bbd);
    let n = seconds(1.5);
    let w = core::f64::consts::TAU * hz as f64 / SAMPLE_RATE as f64;
    // The part of the output at `hz` itself, from the last second.
    let (mut re, mut im, mut count) = (0.0f64, 0.0f64, 0usize);
    for i in 0..n {
        let y = c.process(amp * (w * i as f64).sin() as f32) as f64;
        if i >= n - seconds(1.0) {
            re += y * (w * i as f64).sin();
            im += y * (w * i as f64).cos();
            count += 1;
        }
    }
    let got = 2.0 * (re * re + im * im).sqrt() / count as f64;
    20.0 * (got / amp as f64).log10() as f32
}

/// What the character takes from a quiet sine at `hz`, in dB: the wet copy
/// with it against the wet copy without. (The clean copy is not flat by
/// itself at every rate: where 25 ms is not a whole number of samples the
/// interpolation takes a few tenths of a dB off the top, as it always has.)
fn darkening_db(bbd: f32, hz: f32) -> f32 {
    wet_gain_db(bbd, hz, 0.02) - wet_gain_db(0.0, hz, 0.02)
}

#[test]
fn bbd_darkens_the_wet_copy_and_cuts_a_little_low_end() {
    // Clean, the copy is the sound.
    for hz in [50.0, 1000.0] {
        let g = wet_gain_db(0.0, hz, 0.1);
        assert!(g.abs() < 0.1, "clean, {hz} Hz comes out {g:.2} dB");
    }
    // All the way: a 12 dB lowpass at 6 kHz (3 dB down there, and steeper
    // above) and a 6 dB low cut at 100 Hz, at any rate.
    assert!((chorus::bbd_lowpass_hz(1.0) - 6000.0).abs() < 1.0);
    let mid = darkening_db(1.0, 1000.0);
    assert!(mid.abs() < 0.3, "bbd=1 takes {mid:.2} dB at 1 kHz");
    let corner = darkening_db(1.0, 6000.0);
    assert!((corner + 3.0).abs() < 0.4, "bbd=1 takes {corner:.2} dB at 6 kHz");
    let top = darkening_db(1.0, 9000.0);
    assert!(top < -7.5, "bbd=1 takes {top:.2} dB at 9 kHz");
    let low = darkening_db(1.0, 100.0);
    assert!((low + 3.0).abs() < 0.4, "bbd=1 takes {low:.2} dB at 100 Hz");
    let sub = darkening_db(1.0, 50.0);
    assert!((sub + 7.0).abs() < 0.5, "bbd=1 takes {sub:.2} dB at 50 Hz");
    // Any amount is 3 dB down at its own corner: 10.4 kHz half way (a
    // Juno's), or 0.45 of the engine's rate where that is lower.
    for bbd in [0.3, 0.5, 0.8] {
        let hz = chorus::bbd_lowpass_hz(bbd);
        assert!(hz <= 0.45 * SAMPLE_RATE + 1.0 && hz <= 18000.0);
        let g = darkening_db(bbd, hz);
        assert!((g + 3.0).abs() < 0.4, "bbd={bbd} takes {g:.2} dB at its corner, {hz:.0} Hz");
    }
    if SAMPLE_RATE >= 44100.0 {
        assert!((chorus::bbd_lowpass_hz(0.5) - 10392.0).abs() < 2.0);
    }
    // More of it is darker, all the way up.
    let mut last = 0.0;
    for bbd in [0.1, 0.3, 0.5, 0.7, 1.0] {
        let g = darkening_db(bbd, 8000.0);
        assert!(g < last, "bbd={bbd} takes {g:.2} dB at 8 kHz, {last:.2} with less");
        last = g;
    }
}

#[test]
fn bbd_rounds_loud_sound_and_never_gives_more_than_went_in() {
    // Quiet sound passes at its level; a full-scale sine comes out rounded.
    let quiet = wet_gain_db(1.0, 1000.0, 0.02);
    let loud = wet_gain_db(1.0, 1000.0, 1.0);
    assert!((1.0..3.5).contains(&(quiet - loud)), "full scale is held {:.2} dB", quiet - loud);
    let half = wet_gain_db(0.5, 1000.0, 1.0);
    assert!(half > loud && half < quiet, "bbd=0.5 holds full scale {:.2} dB", quiet - half);

    // Far too loud a square, the worst there is for a filter's overshoot: the
    // wet copy stays under the soft ceiling's `1 / bbd` and what the two
    // filters can add to a step.
    for bbd in [0.25, 0.5, 1.0] {
        let mut c = Chorus::new();
        c.set_mix(1.0);
        c.set_rate(6.0);
        c.set_delay_ms(4.0);
        c.set_depth_ms(3.0);
        c.set_bbd(bbd);
        let mut peak = 0.0f32;
        for i in 0..seconds(2.0) {
            let x = if (i / seconds(0.004)) % 2 == 0 { 8.0 } else { -8.0 };
            let (l, r) = c.process_stereo(x, -x);
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak < 2.4 / bbd, "bbd={bbd}: a square of 8 came out at {peak}");
        assert!(peak < 8.0, "bbd={bbd}: more came out than went in ({peak})");
    }
}

/// The part of the wet copy at `at` Hz for a sine of `amp` at `hz`, in dB
/// against the sine.
fn wet_part_db(bbd: f32, hz: f64, amp: f32, at: f64) -> f64 {
    let mut c = Chorus::new();
    c.set_mix(1.0);
    c.set_depth_ms(0.0);
    c.set_bbd(bbd);
    let n = seconds(1.5);
    let sr = SAMPLE_RATE as f64;
    let (mut re, mut im, mut count) = (0.0f64, 0.0f64, 0usize);
    for i in 0..n {
        let y = c.process(amp * (core::f64::consts::TAU * hz / sr * i as f64).sin() as f32) as f64;
        if i >= n - seconds(1.0) {
            let w = core::f64::consts::TAU * at / sr * i as f64;
            // A Hann window, so that a part between two bins is still read.
            let win = 0.5 - 0.5 * (core::f64::consts::TAU * count as f64 / seconds(1.0) as f64).cos();
            re += win * y * w.sin();
            im += win * y * w.cos();
            count += 1;
        }
    }
    20.0 * (4.0 * (re * re + im * im).sqrt() / count as f64 / amp as f64).log10()
}

/// The soft ceiling runs at the engine's own rate, so what it makes past the
/// top of the band folds back. It is a gentle curve behind a lowpass: for a
/// 5 kHz partial at the level a loud pad has (-12 dBFS) the strongest thing
/// it adds is 70 dB under it at 44.1 kHz (the third harmonic, in the band)
/// and 52 dB under at 22.05 kHz (the same one, folded to 7 kHz); a full-scale
/// sine up there, which no pad has, reaches -49 and -32 dB.
#[test]
fn what_the_soft_ceiling_folds_back_is_far_under_the_sound() {
    let sr = SAMPLE_RATE as f64;
    let fold = |hz: f64| {
        let f = hz % sr;
        if f > sr / 2.0 {
            sr - f
        } else {
            f
        }
    };
    for (amp, floor) in [(0.25f32, -48.0), (1.0, -24.0)] {
        let mut worst = (f64::MIN, 0.0);
        for k in [3.0, 5.0, 7.0, 9.0] {
            let at = fold(5000.0 * k);
            let db = wet_part_db(1.0, 5000.0, amp, at);
            println!("5 kHz at {amp}: harmonic {k} lands at {at:.0} Hz, {db:.1} dB against the sine");
            if db > worst.0 {
                worst = (db, at);
            }
        }
        assert!(worst.0 < floor, "at {amp} of full scale: {:.1} dB at {:.0} Hz", worst.0, worst.1);
    }
}

/// No hiss: with nothing going in, what comes out is nothing at all, soon.
#[test]
fn silence_in_is_silence_out() {
    for bbd in [0.0, 0.1, 0.5, 1.0] {
        let mut c = Chorus::new();
        c.set_mix(0.5);
        c.set_bbd(bbd);
        for i in 0..seconds(1.0) {
            let (l, r) = sound(i);
            c.process_stereo(l * 2.0, r * 2.0);
        }
        // A second for the line to empty and the filters to settle.
        let mut tail = 0.0f32;
        for i in 0..seconds(3.0) {
            let (l, r) = c.process_stereo(0.0, 0.0);
            if i == seconds(0.5) {
                assert!(l.abs() < 1e-4 && r.abs() < 1e-4, "bbd={bbd}: {l} {r} half a second into silence");
            }
            if i >= seconds(2.0) {
                tail = tail.max(l.abs()).max(r.abs());
            }
        }
        assert_eq!(tail, 0.0, "bbd={bbd}: it does not go quiet");
        // And a chorus that never heard anything says nothing.
        let mut c = Chorus::new();
        c.set_bbd(bbd);
        assert!((0..seconds(0.5)).all(|_| c.process_stereo(0.0, 0.0) == (0.0, 0.0)));
    }
}

/// What the mono sum of a chain's chorus keeps of white noise, against the
/// mean of the two sides: (dB over the whole band, dB in the deepest third
/// of an octave between 100 Hz and 5 kHz, where that is).
fn mono_sum(mix: f32, rate: f32, depth: f32, delay: f32, bbd: f32) -> (f64, f64, f64) {
    let mut c = Chorus::new();
    c.set_mix(mix);
    c.set_rate(rate);
    c.set_delay_ms(delay);
    c.set_depth_ms(depth);
    c.set_bbd(bbd);
    let n = seconds(20.0);
    let mut seed = 0x9E3779B9u32;
    let (mut mono, mut left, mut right) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    for _ in 0..n {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let x = (seed as f32 / u32::MAX as f32 - 0.5) * 0.5;
        let (l, r) = c.process_stereo(x, x);
        mono.push(0.5 * (l + r));
        left.push(l);
        right.push(r);
    }
    let power = |x: &[f32]| x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64;
    let whole = 10.0 * (power(&mono) / (0.5 * (power(&left) + power(&right)))).log10();
    // Third-octave bands with a two-pole bandpass each.
    let band = |x: &[f32], hz: f64| {
        let w = core::f64::consts::TAU * hz / SAMPLE_RATE as f64;
        let alpha = w.sin() / (2.0 * 4.3);
        let (b0, a0, a1, a2) = (alpha, 1.0 + alpha, -2.0 * w.cos(), 1.0 - alpha);
        let (mut x1, mut x2, mut y1, mut y2, mut sum) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for v in x {
            let v = *v as f64;
            let y = (b0 * v - b0 * x2 - a1 * y1 - a2 * y2) / a0;
            x2 = x1;
            x1 = v;
            y2 = y1;
            y1 = y;
            sum += y * y;
        }
        sum
    };
    let mut worst = (0.0f64, 0.0f64);
    let mut hz = 100.0f64;
    while hz < 5000.0 {
        let db = 10.0 * (band(&mono, hz) / (0.5 * (band(&left, hz) + band(&right, hz)))).log10();
        if db < worst.0 {
            worst = (db, hz);
        }
        hz *= 2f64.powf(1.0 / 3.0);
    }
    (whole, worst.0, worst.1)
}

/// The chorus is safe to sum to mono: the two sides sweep opposite ways, so
/// where one combs a band out the other one has it, and over a sweep the sum
/// keeps within a few dB of what each side has. The numbers this prints (with
/// `--nocapture`) are the ones in the documentation.
#[test]
fn the_mono_sum_keeps_the_sound() {
    for (name, mix, rate, depth, delay, bbd) in [
        ("chorus(0.5)", 0.5, 1.2, 5.0, 25.0, 0.0),
        ("chorus(0.3)", 0.3, 1.2, 5.0, 25.0, 0.0),
        ("chorus(0.5, bbd=50%)", 0.5, 1.2, 5.0, 25.0, 0.5),
        ("chorus(0.5, bbd=100%)", 0.5, 1.2, 5.0, 25.0, 1.0),
        ("chorus(0.5, rate=0.5hz, depth=1.85ms, delay=3.5ms)", 0.5, 0.5, 1.85, 3.5, 0.0),
        ("chorus(0.5, rate=0.5hz, depth=1.85ms, delay=3.5ms, bbd=50%)", 0.5, 0.5, 1.85, 3.5, 0.5),
    ] {
        let (whole, worst, at) = mono_sum(mix, rate, depth, delay, bbd);
        println!("{name}: mono sum {whole:+.2} dB over the band, {worst:+.2} dB at the worst third of an octave ({at:.0} Hz)");
        assert!(whole > -1.5 && whole < 0.1, "{name}: the mono sum is {whole:.2} dB against the sides");
        assert!(worst > -3.0, "{name}: the mono sum loses {worst:.2} dB around {at:.0} Hz");
    }
}
