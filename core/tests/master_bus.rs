//! The master's two words: `glue`, the bus compressor that sets itself
//! against the song's own level, and `mono`, which puts the lows in the
//! middle. That each does what it says at whatever rate the engine is built
//! for, that a live edit of one does not step the level, and that a song
//! which writes neither is not touched (its renders are pinned elsewhere:
//! every tracked song's hash).

use tatum_core::dsl;
use tatum_core::effects::glue::Glue;
use tatum_core::live::{Applied, LivePlanner, LivePlayer};
use tatum_core::song_engine::SongEngine;
use tatum_core::stereo::BassMono;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

fn secs(s: f32) -> usize {
    (s * SAMPLE_RATE) as usize
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.abs().max(1.0e-12).log10()
}

/// White noise, the same every run.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE).sin()).collect()
}

/// A steady bed of tones from 220 Hz up, at `level` rms.
fn bed(n: usize, level: f32) -> Vec<f32> {
    let tones = [220.0, 311.3, 466.9, 739.1, 1244.7, 2489.3];
    let amp = level * (2.0 / tones.len() as f32).sqrt();
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE;
            tones.iter().enumerate().map(|(k, f)| amp * (std::f32::consts::TAU * f * t + k as f32).sin()).sum::<f32>()
        })
        .collect()
}

/// The bed with a burst of noise 12 dB over it, 40 ms long, twice a second.
fn hits(n: usize, level: f32) -> Vec<f32> {
    let mut x = bed(n, level);
    let mut noise = Noise(3);
    let burst: Vec<f32> = (0..secs(0.04)).map(|_| noise.next()).collect();
    let mut at = secs(0.25);
    while at + burst.len() < n {
        for (i, v) in burst.iter().enumerate() {
            x[at + i] += 4.0 * level * 3.0f32.sqrt() * v;
        }
        at += secs(0.5);
    }
    x
}

/// The gain a glue put on each sample, in dB (0 or less).
fn gains(g: &mut Glue, x: &[f32]) -> Vec<f32> {
    let top = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let mut last = 0.0;
    x.iter()
        .map(|&v| {
            let y = g.process_stereo(v, v).0;
            if v.abs() > 0.05 * top {
                last = db(y / v);
            }
            last
        })
        .collect()
}

fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}

fn least(x: &[f32]) -> f32 {
    x.iter().cloned().fold(f32::MAX, f32::min)
}

// ── glue ──

/// It has no threshold: the same mix 20 dB down or 12 dB up gets the same
/// gain on every sample. A compressor with a threshold in dB does nothing to
/// the quiet one.
#[test]
fn glue_does_the_same_to_a_mix_at_any_level() {
    let n = secs(6.0);
    let at = gains(&mut Glue::new(0.5), &hits(n, 0.1));
    assert!(least(&at[secs(2.0)..]) < -1.0, "it takes {} dB at most: nothing to compare", -least(&at[secs(2.0)..]));
    for level in [0.01, 0.4] {
        let other = gains(&mut Glue::new(0.5), &hits(n, level));
        let apart = at.iter().zip(&other).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(apart < 0.05, "at {level} against 0.1: the gain is up to {apart} dB apart");
    }
}

/// `glue(0)` passes the sound, and no amount takes more than its range.
#[test]
fn glue_takes_nothing_at_zero_and_never_more_than_its_range() {
    let x = hits(secs(4.0), 0.1);
    let mut g = Glue::new(0.0);
    assert!(x.iter().all(|&v| g.process_stereo(v, -v) == (v, -v)), "glue(0) changed a sample");
    for amount in [0.25f32, 0.5, 1.0] {
        let mut g = Glue::new(amount);
        g.set_ratio(20.0);
        g.set_attack(0.1);
        // A mix whose level jumps 30 dB.
        let mut x = hits(secs(6.0), 0.01);
        for v in x[secs(3.0)..].iter_mut() {
            *v *= 30.0;
        }
        let took = -least(&gains(&mut g, &x));
        assert!(took <= 8.0 * amount + 0.01, "glue({amount}) took {took} dB, over its range of {}", 8.0 * amount);
        assert!(took > 8.0 * amount - 0.5, "glue({amount}) took {took} dB on a 30 dB jump: the range is not reached");
    }
}

/// More amount takes more; the default takes a dB or more off a hit that
/// stands 12 dB over the bed and gives it back between hits.
#[test]
fn glue_takes_the_hits_down_and_lets_go_between_them() {
    let x = hits(secs(8.0), 0.1);
    let from = secs(4.0);
    let mut last = 0.0;
    for amount in [0.25f32, 0.5, 0.75, 1.0] {
        let g = gains(&mut Glue::new(amount), &x);
        let took = -least(&g[from..]);
        assert!(took > last + 0.2, "glue({amount}) takes {took} dB at most, glue of less took {last}");
        last = took;
    }
    let g = gains(&mut Glue::new(0.5), &x);
    let most = -least(&g[from..]);
    assert!(most > 1.0 && most < 4.0, "glue(50%) takes {most} dB off a hit 12 dB over the bed");
    // Just before each hit, 460 ms after the one before: most of it is back.
    let mut at = secs(0.25) + 8 * secs(0.5);
    while at + secs(0.5) < x.len() {
        let before = -g[at - secs(0.01)];
        assert!(before < 0.6 * most, "{before} dB still taken before the hit at {at}, of {most}");
        at += secs(0.5);
    }
}

/// The attack lets the front of a loud passage through: 5 ms in little is
/// taken, 100 ms in most of what will be.
#[test]
fn glue_lets_the_front_through() {
    let n = secs(8.0);
    let at = secs(5.0);
    let mut x = bed(n, 0.1);
    for v in x[at..at + secs(0.3)].iter_mut() {
        *v *= 3.16;
    }
    let g = gains(&mut Glue::new(0.5), &x);
    let rest = mean(&g[at - secs(0.01)..at]);
    let (early, late) = (rest - g[at + secs(0.005)], rest - g[at + secs(0.1)]);
    assert!(early < 0.5, "{early} dB taken 5 ms into the passage");
    assert!(late > 1.0, "{late} dB taken 100 ms into it");
    // With `attack=1ms` it is on it at once.
    let mut fast = Glue::new(0.5);
    fast.set_attack(1.0);
    let g = gains(&mut fast, &x);
    let rest = mean(&g[at - secs(0.01)..at]);
    assert!(rest - g[at + secs(0.005)] > 2.0 * early, "attack=1ms takes no more at 5 ms than attack=30ms");
}

/// The detector's highpass: a 50 Hz note 12 dB over the bed does not duck
/// the bed. With `hp=0` it does.
#[test]
fn a_bass_note_does_not_duck_the_mix() {
    let n = secs(8.0);
    let (a, b) = (secs(5.0), secs(5.5));
    let mut x = bed(n, 0.1);
    for (v, s) in x[a..b].iter_mut().zip(sine(50.0, 0.4 * 2.0f32.sqrt(), b - a)) {
        *v += s;
    }
    let more = |g: &mut Glue| {
        let g = gains(g, &x);
        mean(&g[a - secs(0.5)..a]) - mean(&g[a + secs(0.1)..b])
    };
    let with = more(&mut Glue::new(0.5));
    let mut open = Glue::new(0.5);
    open.set_hp(0.0);
    let without = more(&mut open);
    assert!(with < 0.5, "the note takes {with} dB more off the bed through the highpass");
    assert!(without > 2.0 * with && without > 0.7, "with hp=0 it takes {without} dB more, {with} with it");
}

/// The first sound of a song is its own reference and is held little (a dB
/// at 50%), and a break under the drop is under the threshold and is not
/// turned down.
#[test]
fn the_first_hit_and_a_break_are_left_alone() {
    let n = secs(16.0);
    let mut x = hits(n, 0.1);
    // Silence up to the second hit, at 1.25 s: the song's first sound is a hit.
    let hit = secs(0.25) + 2 * secs(0.5);
    for v in x[..hit].iter_mut() {
        *v = 0.0;
    }
    // From 6 s to 12 s the bed alone, 12 dB down.
    let quiet = bed(n, 0.025);
    let (a, b) = (secs(6.0), secs(12.0));
    x[a..b].copy_from_slice(&quiet[a..b]);
    let g = gains(&mut Glue::new(0.5), &x);
    assert!(rms(&x[hit..hit + secs(0.04)]) > 3.0 * rms(&x[hit + secs(0.1)..hit + secs(0.2)]), "no hit in the window");
    let first = -least(&g[hit..hit + secs(0.2)]);
    // 1.0 dB of the 4 it could take: the hits after it, 12 dB over a bed
    // the reference has by then taken in, lose more than twice that.
    let later = -least(&g[secs(4.0)..a]);
    assert!(
        first < 1.2 && 2.0 * first < later,
        "{first} dB taken off the song's first sound, {later} dB off a later hit"
    );
    let in_break = -mean(&g[a + secs(1.0)..b]);
    assert!(in_break < 0.2, "{in_break} dB taken in a break 12 dB under the drop");
    // And the drop coming back is treated as it was before the break.
    let (before, after) = (-least(&g[secs(4.0)..a]), -least(&g[b..b + secs(1.0)]));
    assert!((after - before).abs() < 1.0, "hits take {before} dB before the break and {after} dB after it");
}

/// A kick: a sine falling from 200 to 50 Hz, 120 ms of decay, with a click.
fn kick(level: f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    let mut noise = Noise(5);
    (0..secs(0.4))
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE;
            phase += std::f32::consts::TAU * (50.0 + 150.0 * (-t / 0.03).exp()) / SAMPLE_RATE;
            level * (phase.sin() * (-t / 0.12).exp() + 0.5 * noise.next() * (-t / 0.004).exp())
        })
        .collect()
}

/// A song that starts on a hit: the same bar of kicks over the bed from the
/// first sample on. The reference is where it settles within two bars, so
/// bar 3 is taken as the same bar a minute in is. (It used to hold the
/// loudest the first milliseconds of the first kick had averaged, 8 dB over
/// that, and bar 3 had a fifth of the glue.)
#[test]
fn a_song_that_starts_on_a_hit_has_its_glue_from_the_third_bar() {
    let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
    let bar = 4 * beat;
    let bars = 34;
    for (amount, hp) in [(0.5, 120.0), (1.0, 120.0), (0.5, 0.0)] {
        let mut x = bed(bars * bar, 0.05);
        let k = kick(0.5);
        for b in 0..bars * 4 {
            for (i, v) in k.iter().enumerate() {
                x[b * beat + i] += v;
            }
        }
        let mut glue = Glue::new(amount);
        glue.set_hp(hp);
        let g = gains(&mut glue, &x);
        let taken = |b: usize| (-least(&g[b * bar..(b + 1) * bar]), -mean(&g[b * bar..(b + 1) * bar]));
        // Bar 3 is the third bar; the bar that starts at 60 s is the 32nd.
        let ((most3, mean3), (most, mean_)) = (taken(2), taken(32));
        eprintln!("glue({amount}, hp={hp}): bar 1 {:?}, bar 2 {:?}, bar 3 {most3:.2}/{mean3:.2}, at 60 s {most:.2}/{mean_:.2}", taken(0), taken(1));
        assert!(most > 1.0, "glue({amount}): {most} dB at the most a minute in, nothing to compare");
        assert!(
            (most3 - most).abs() < 0.5,
            "glue({amount}, hp={hp}): {most3} dB at the most in bar 3, {most} dB at 60 s"
        );
        assert!(
            (mean3 - mean_).abs() < 0.5,
            "glue({amount}, hp={hp}): {mean3} dB on average in bar 3, {mean_} dB at 60 s"
        );
        // And the first hit itself is not crushed for being first.
        let first = -least(&g[..beat]);
        assert!(
            first < most + 0.5,
            "glue({amount}, hp={hp}): {first} dB off the first hit, {most} dB off one a minute in"
        );
    }
}

/// A sound that rises from nothing is taken as the same sound steady is: a
/// fade-in, straight or in dB (30 dB a second, and 7.5), of the bed. Against
/// the mean of the fifth of a second behind it a rising level stands 4 to 5
/// dB over all the way up, and the fade was held at 3.4 to 3.7 dB of the 4
/// at `50%` for as long as it rose (and for seconds after: the slow stage
/// had followed), where the bed takes 1.6 once it is there. Now 1.4 to 1.7.
/// The first 0.6 s are left out: a rise is told from a hit by lasting, 150
/// ms of sound at the least, and until then it is read as it was (3.6 dB)
/// and let go over the release.
#[test]
fn a_rise_from_silence_is_taken_as_the_same_sound_steady() {
    let n = secs(14.0);
    let x = bed(n, 0.1);
    for amount in [0.5f32, 1.0] {
        let steady = gains(&mut Glue::new(amount), &x);
        let steady = -least(&steady[secs(2.0)..]);
        assert!(steady > 1.0, "glue({amount}) takes {steady} dB off the steady bed, nothing to compare");
        for fade in [2.0f32, 8.0] {
            let over = secs(fade) as f32;
            let straight: Vec<f32> = x.iter().enumerate().map(|(i, v)| v * (i as f32 / over).min(1.0)).collect();
            // From 60 dB down, as many dB each second.
            let by_db: Vec<f32> =
                x.iter().enumerate().map(|(i, v)| v * 10f32.powf(-3.0 * (1.0 - (i as f32 / over).min(1.0)))).collect();
            for (what, y) in [("straight", straight), ("in dB", by_db)] {
                // `gains` reads the gain off the samples that are not near
                // nothing: the same ones in the fade as in the bed.
                let g = gains(&mut Glue::new(amount), &y);
                let rising = -least(&g[secs(0.6)..secs(fade)]);
                let after = -least(&g[secs(fade)..secs(fade + 2.0)]);
                let there = -least(&g[secs(fade + 4.0)..]);
                eprintln!("glue({amount}), {fade} s {what}: {rising:.2} dB rising, {after:.2} after, {there:.2} there, {steady:.2} steady");
                assert!(
                    rising < steady + 0.15 && after < steady + 0.15,
                    "glue({amount}), a {fade} s fade, {what}: {rising} dB taken while it rises and {after} dB in the two seconds after, {steady} dB off the same sound steady"
                );
                // It is still at work on the way up, and once there it is the glue it always was.
                assert!(
                    rising > 0.5 * steady,
                    "glue({amount}), a {fade} s fade, {what}: only {rising} dB while it rises"
                );
                assert!(
                    (there - steady).abs() < 0.05,
                    "glue({amount}), a {fade} s fade, {what}: {there} dB once there, {steady} steady"
                );
            }
        }
    }
}

/// A hit is not a rise: a song that opens on a kick, or on the bed with a
/// burst a quarter of a second in, is read against the mean of what there
/// was, as before the rise had a rule of its own. (The figures are the ones
/// the cold start had: 0.63 dB off the first kick at `50%`, 2.66 off the
/// second; the first burst over the bed 3.0.)
#[test]
fn a_hit_at_the_start_is_not_taken_for_a_rise() {
    let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
    let mut x = bed(8 * beat, 0.05);
    let k = kick(0.5);
    for b in 0..8 {
        for (i, v) in k.iter().enumerate() {
            x[b * beat + i] += v;
        }
    }
    let g = gains(&mut Glue::new(0.5), &x);
    let (first, second) = (-least(&g[..beat]), -least(&g[beat..2 * beat]));
    eprintln!("kicks from the first sample: {first:.2} dB off the first, {second:.2} off the second");
    assert!(first > 0.4 && first < 0.9, "{first} dB off a kick that opens the song");
    assert!(second > 2.3 && second < 3.0, "{second} dB off the second kick");
    let g = gains(&mut Glue::new(0.5), &hits(secs(2.0), 0.1));
    let burst = -least(&g[secs(0.25)..secs(0.45)]);
    eprintln!("a burst a quarter of a second into the bed: {burst:.2} dB");
    assert!(burst > 2.5, "{burst} dB off the first burst over the bed: it was let through as a rise");
}

/// White noise at `level` rms, the same every run for a seed.
fn hiss(n: usize, level: f32, seed: u32) -> Vec<f32> {
    let mut noise = Noise(seed);
    (0..n).map(|_| level * 3.0f32.sqrt() * noise.next()).collect()
}

/// `x` coming up to its level at its end, `db_s` dB every second.
fn riser(x: &[f32], db_s: f32) -> Vec<f32> {
    let n = x.len();
    x.iter().enumerate().map(|(i, v)| v * 10f32.powf(-db_s * (n - i) as f32 / SAMPLE_RATE / 20.0)).collect()
}

/// A drop at the end of a rise: the bed, or a noise riser, comes up and the
/// kick loop lands on top of it. The kick is a hit on the rise, not more
/// rise: the rise ends there with what it had reached as the reference, and
/// the first kick is read as the first kick after a steady bed is, the
/// second as any kick. At `50%` 3.24 to 3.27 dB off the first against 3.27
/// after the steady bed and 2.78 settled, 2.80 off the second; at `100%`
/// 6.72 to 6.77 against 6.75 and 5.58, 5.72 off the second. (The first kick
/// after any opening that has no kick in it is held 0.5 dB more than a
/// settled one at `50%` and 1.2 at `100%`: its reference is the bed's.)
///
/// Taken for more rise, the kick's own level became the reference: the
/// first kick lost 1.26 dB and the second 2.10 at `50%`, 4.24 and 4.30 at
/// `100%`, where the third lost 2.76 and 5.55.
#[test]
fn a_hit_at_the_end_of_a_rise_is_a_first_hit() {
    let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
    let mut drop = bed(40 * beat, 0.05);
    let k = kick(0.5);
    for b in 0..40 {
        for (i, v) in k.iter().enumerate() {
            drop[b * beat + i] += v;
        }
    }
    for (amount, first_most, second_most) in [(0.5f32, 0.6, 0.15), (1.0, 1.3, 0.25)] {
        let kicks = |intro: &[f32]| {
            let mut y = intro.to_vec();
            y.extend_from_slice(&drop);
            let t = taken(&mut Glue::new(amount), &y, |v| v);
            let at = intro.len();
            let per = |b: usize| most(&t[at + b * beat..at + (b + 1) * beat]);
            (per(0), per(1), per(32))
        };
        let (steady, _, settled) = kicks(&bed(8 * beat, 0.05));
        assert!(settled > 1.0, "glue({amount}): {settled} dB off a settled kick, nothing to compare");
        for (what, intro) in [
            ("the bed up 60 dB over two bars", riser(&bed(8 * beat, 0.05), 60.0 * SAMPLE_RATE / (8 * beat) as f32)),
            ("the bed up 12 dB a second for 4 s", riser(&bed(secs(4.0), 0.05), 12.0)),
            ("a noise riser, 5 dB a second for 8 s", riser(&hiss(secs(8.0), 0.05, 1), 5.0)),
            ("a noise riser, 5 dB a second for 8 s, another", riser(&hiss(secs(8.0), 0.05, 2), 5.0)),
        ] {
            let (first, second, _) = kicks(&intro);
            eprintln!("glue({amount}), {what}: {first:.2} dB off the first kick, {second:.2} off the second; {steady:.2} after a steady bed, {settled:.2} settled");
            assert!(
                first > settled - 0.1 && first < settled + first_most,
                "glue({amount}), {what}: {first} dB off the first kick of the drop, {settled} off a settled one"
            );
            assert!(
                (first - steady).abs() < 0.1,
                "glue({amount}), {what}: {first} dB off the first kick of the drop, {steady} after a steady bed"
            );
            assert!(
                (second - settled).abs() < second_most,
                "glue({amount}), {what}: {second} dB off the second kick of the drop, {settled} off a settled one"
            );
        }
    }
}

/// What the cap on how fast a rise may go (60 dB a second) does not catch by
/// itself: a sound that lands on the rise and stays. The bed steps up 8 dB
/// at the end of its rise and holds there. A level 6 dB over what the rise
/// had reached ends the rise, with what it had reached as the reference, so
/// the step is read as the same step after the bed steady: half a second in,
/// 1.89 to 1.92 dB at `50%` against 1.88, and 4.89 to 4.92 at `100%` against
/// 4.88. (Without that rule the step is followed up at 60 dB a second as
/// more rise, 8 dB in 130 ms, and let go: 1.49 to 1.55 and 4.39 to 4.55.
/// With kicks the cap alone does it: see the test above.)
#[test]
fn a_sound_that_lands_on_a_rise_and_stays_ends_it() {
    let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
    let step = bed(16 * beat, 0.125);
    for amount in [0.5f32, 1.0] {
        let after = |intro: &[f32]| {
            let mut y = intro.to_vec();
            y.extend_from_slice(&step);
            let t = taken(&mut Glue::new(amount), &y, |v| v);
            let at = intro.len();
            (most(&t[at..at + beat]), t[at + secs(0.5)])
        };
        let steady = after(&bed(secs(2.0), 0.05));
        assert!(steady.1 > 1.0, "glue({amount}): {} dB half a second into the step, nothing to compare", steady.1);
        for (rise, intro) in [
            ("30 dB a second for 2 s", riser(&bed(secs(2.0), 0.05), 30.0)),
            ("12 dB a second for 4 s", riser(&bed(secs(4.0), 0.05), 12.0)),
            ("noise, 5 dB a second for 8 s", riser(&hiss(secs(8.0), 0.05, 1), 5.0)),
        ] {
            let risen = after(&intro);
            eprintln!(
                "glue({amount}), the bed 8 dB up after {rise}: {:.2} dB at the most, {:.2} half a second in; after the bed steady {:.2}, {:.2}",
                risen.0, risen.1, steady.0, steady.1
            );
            assert!(
                (risen.1 - steady.1).abs() < 0.1,
                "glue({amount}), the bed 8 dB up after {rise}: {} dB half a second in, {} after the bed steady",
                risen.1,
                steady.1
            );
            assert!(
                (risen.0 - steady.0).abs() < 0.25 + 0.25 * amount,
                "glue({amount}), the bed 8 dB up after {rise}: {} dB at the most, {} after the bed steady",
                risen.0,
                steady.0
            );
        }
    }
}

/// What counts as a rise does not turn on the rate the engine runs at, nor
/// on the noise in the sound: a riser of 3.5 dB a second or more is one,
/// of tones or of white noise from any of twelve seeds, and one of 2 dB a
/// second is not. On average over seconds 2 to 6 of eight a rise loses
/// 1.2 to 1.5 dB at `50%`, and what is not one 1.7 to 1.9 (the same sounds
/// steady: 1.6). The line is between 2.6 and 3 dB a second: a rise is known
/// by the mean of a fifth of a second going up 3% every 50 ms for 100 ms.
///
/// (It was decided once, 200 ms into the sound, where that mean goes up at
/// half the rate, and for noise by the luck of the samples: of twelve noise
/// risers at 5 dB a second, eight were a rise at 44.1 kHz and five at 32.)
#[test]
fn a_rise_is_told_the_same_at_any_rate_and_in_any_noise() {
    let n = secs(8.0);
    let over = |x: &[f32]| {
        let t = taken(&mut Glue::new(0.5), x, |v| v);
        mean(&t[secs(2.0)..secs(6.0)])
    };
    for (db_s, rises) in [(2.0f32, false), (3.5, true), (5.0, true), (7.5, true), (10.0, true)] {
        let tones = over(&riser(&bed(n, 0.1), db_s));
        let noise: Vec<f32> = (1..=12).map(|seed| over(&riser(&hiss(n, 0.1, seed), db_s))).collect();
        let (low, high) = (least(&noise), most(&noise));
        eprintln!("{db_s} dB a second: tones {tones:.2} dB, noise {low:.2} to {high:.2}");
        if rises {
            assert!(
                tones < 1.6 && high < 1.6,
                "{db_s} dB a second: {tones} dB off the tones, up to {high} off the noise: not taken for a rise"
            );
            assert!(
                tones > 0.8 && low > 0.8,
                "{db_s} dB a second: {tones} dB off the tones, {low} off the noise: let go"
            );
        } else {
            assert!(
                tones > 1.65 && low > 1.65,
                "{db_s} dB a second: {tones} dB off the tones, {low} off the noise: taken for a rise"
            );
        }
    }
}

/// The detector's highpass edited live, `hp=0` to `hp=120`, on the kick
/// loop: the new glue keeps what the old one was taking, but not its
/// reference, which was read with the kick's body in it and would leave the
/// glue weak for most of a minute (bar 1 after the edit took 2.13 dB at the
/// most against 2.78 settled, and was still 0.1 short twenty bars on). It
/// measures the song again from the edit, and the first bar after it is
/// within half a dB of a glue that always had `hp=120`.
#[test]
fn a_glue_whose_detector_is_edited_measures_the_song_again() {
    let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
    let bar = 4 * beat;
    let (bars, at) = (24, 12);
    let mut x = bed(bars * bar, 0.05);
    let k = kick(0.5);
    for b in 0..bars * 4 {
        for (i, v) in k.iter().enumerate() {
            x[b * beat + i] += v;
        }
    }
    let mut old = Glue::new(0.5);
    old.set_hp(0.0);
    let mut before = gains(&mut old, &x[..at * bar]);
    let mut edited = Glue::new(0.5);
    edited.set_hp(120.0);
    edited.keep(&old, true);
    before.extend(gains(&mut edited, &x[at * bar..]));
    let mut always = Glue::new(0.5);
    always.set_hp(120.0);
    let settled = gains(&mut always, &x);
    let taken = |g: &[f32], b: usize| (-least(&g[b * bar..(b + 1) * bar]), -mean(&g[b * bar..(b + 1) * bar]));
    let ((most, mean_), (most_s, mean_s)) = (taken(&before, at), taken(&settled, at));
    eprintln!(
        "bar 1 after the edit {most:.2}/{mean_:.2}, settled {most_s:.2}/{mean_s:.2}, bar 2 {:?}",
        taken(&before, at + 1)
    );
    assert!(most_s > 1.0, "{most_s} dB at the most settled, nothing to compare");
    assert!((most - most_s).abs() < 0.5, "bar 1 after the edit: {most} dB at the most, {most_s} settled");
    assert!((mean_ - mean_s).abs() < 0.5, "bar 1 after the edit: {mean_} dB on average, {mean_s} settled");
    // And nothing steps at the edit: the first 5 ms take what the old one did.
    let edge = (-before[at * bar - 1], -before[at * bar + secs(0.005)]);
    assert!((edge.0 - edge.1).abs() < 0.5, "{:?} dB taken either side of the edit", edge);
}

/// dB a glue is taking after each sample of `x`, with `front` standing for
/// the nodes in front of it in its chain: the chain tells the glue what
/// enters it (`hear`) and hands it what comes out of them.
fn taken(g: &mut Glue, x: &[f32], mut front: impl FnMut(f32) -> f32) -> Vec<f32> {
    x.iter()
        .map(|&v| {
            g.hear(v, v);
            let y = front(v);
            g.process_stereo(y, y);
            g.reduction_db()
        })
        .collect()
}

fn most(x: &[f32]) -> f32 {
    x.iter().cloned().fold(0.0, f32::max)
}

fn apart(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

/// A highpass of one pole at `hz`, for a filter in front of a glue.
fn one_pole(hz: f32) -> impl FnMut(f32) -> f32 {
    let k = (-std::f32::consts::TAU * hz / SAMPLE_RATE).exp();
    let (mut x1, mut y1) = (0.0f32, 0.0f32);
    move |x| {
        y1 = k * (y1 + x - x1);
        x1 = x;
        y1
    }
}

/// The kick loop over its bed for `bars`, then a break of four bars (the bed
/// alone, 12 dB down), then the loop again.
fn loop_break_drop(bars: usize) -> (Vec<f32>, usize) {
    let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
    let lp = |n: usize| {
        let mut x = bed(n * beat, 0.05);
        let k = kick(0.5);
        for b in 0..n {
            for (i, v) in k.iter().enumerate() {
                x[b * beat + i] += v;
            }
        }
        x
    };
    let mut x = lp(4 * bars);
    x.extend(bed(16 * beat, 0.0125));
    x.extend(lp(4 * bars));
    (x, beat)
}

/// A live edit of what stands in front of a glue (`keep` with `same_input`
/// false) does not move what the glue does. It knows what the nodes in front
/// of it did to the level, and learns what the new ones do, so it goes on
/// reading the song on the scale its reference is on.
///
/// Against the glue carried whole with nothing in front moved, which is what
/// an edit behind it gets: with the same sound in front after the edit (a
/// node written in that leaves the level alone) it is the same gain to the
/// thousandth of a dB, and so it is with the sound 6 or 12 dB down or 6 dB
/// up, wherever the edit lands: on a kick, 100 ms after one, between two, 50
/// ms before one, or in a break. So a break stays under the drop's reference
/// and the drop is taken as it would have been.
///
/// (Carried without a word, the reference stood 6 dB over the sound and the
/// kick loop had half its glue for twenty bars: 1.33 dB at the most in the
/// bar after, 2.78 settled. Measured again from a cold start, the bar after
/// was right when the edit fell on a kick, but a break became its own
/// reference in a fifth of a second and was turned down by what a steady
/// sound takes, 1.6 dB at `50%` and 4.6 at `100%`, and the first kick of the
/// drop after it was held 0.6 and 1.3 dB more than it should.)
#[test]
fn a_glue_behind_an_edit_goes_on_as_if_nothing_in_front_had_moved() {
    let (x, beat) = loop_break_drop(12);
    let bar = 4 * beat;
    let (in_break, drop) = (14 * bar, 16 * bar);
    for amount in [0.5f32, 1.0] {
        for (place, at) in [
            ("on a kick", 8 * bar),
            ("100 ms after a kick", 8 * bar + secs(0.1)),
            ("between two kicks", 8 * bar + beat / 2),
            ("50 ms before a kick", 8 * bar + beat - secs(0.05)),
            ("on a bar line of the break", in_break),
            ("in the middle of a beat of the break", in_break + beat / 2),
        ] {
            let mut old = Glue::new(amount);
            taken(&mut old, &x[..at], |v| v);
            let mut whole = Glue::new(amount);
            whole.keep(&old, true);
            let whole = taken(&mut whole, &x[at..], |v| v);
            for scale in [1.0f32, 0.5, 0.25, 2.0] {
                let mut edited = Glue::new(amount);
                edited.keep(&old, false);
                let t = taken(&mut edited, &x[at..], |v| v * scale);
                let far = apart(&t, &whole);
                assert!(
                    far < 0.02,
                    "glue({amount}), x{scale} in front {place}: {far} dB from the glue nothing moved in front of"
                );
                // Said again in the terms of the song: the break is not
                // turned down and the drop is not held more.
                let quiet = mean(&t[in_break + bar - at..drop - at]);
                let (k1, k1_whole) = (most(&t[drop - at..][..beat]), most(&whole[drop - at..][..beat]));
                assert!(quiet < 0.2, "glue({amount}), x{scale} in front {place}: {quiet} dB taken in the break");
                assert!(
                    (k1 - k1_whole).abs() < 0.02,
                    "glue({amount}), x{scale} in front {place}: {k1} dB off the first kick of the drop, {k1_whole} with no edit"
                );
            }
        }
    }
}

/// The same with filters in front, where what they do to the level depends
/// on the sound, and with a second edit before the first has settled.
///
/// A subsonic highpass turned from 25 to 30 Hz in front of the glue leaves
/// the level where it was: the glue is within 0.05 dB of the one carried
/// whole from the first sample, in the groove and in the break (0.1 is the
/// bound). A highpass at 300 Hz written in takes a part of the bed away and
/// less of the kick's click: in the groove the glue finds the scale of that
/// within the second it listens for, and in the second bar after the edit
/// takes what a glue that always had the filter in front takes, within 0.3
/// dB (2.41 against 2.52 at the most at `50%`, 5.40 against 5.59 at `100%`;
/// with the reference carried as it was, 1.29 and 3.41). Written in during
/// the break it is read on the break's sound, which is not the drop's: the
/// break is left alone, and the drop is 0.7 dB short at `50%` and 1.4 at
/// `100%` (1.2 and 2.1 with the reference carried as it was), 0.2 and 0.4
/// six bars on.
#[test]
fn a_glue_behind_an_edited_filter_keeps_its_place() {
    let (x, beat) = loop_break_drop(12);
    let bar = 4 * beat;
    let (in_break, drop) = (14 * bar, 16 * bar);
    for amount in [0.5f32, 1.0] {
        for (place, at) in [("between two kicks", 8 * bar + beat / 2), ("in the break", in_break + beat / 2)] {
            // 25 Hz to 30 Hz.
            let mut front = one_pole(25.0);
            let mut old = Glue::new(amount);
            taken(&mut old, &x[..at], &mut front);
            let mut whole = Glue::new(amount);
            whole.keep(&old, true);
            let whole = taken(&mut whole, &x[at..], &mut front);
            let mut edited = Glue::new(amount);
            edited.keep(&old, false);
            let t = taken(&mut edited, &x[at..], one_pole(30.0));
            let far = apart(&t, &whole);
            eprintln!("glue({amount}), highpass 25 to 30 Hz {place}: {far:.3} dB from the glue carried whole");
            assert!(far < 0.1, "glue({amount}), highpass 25 to 30 Hz {place}: {far} dB from the glue carried whole");

            // A highpass at 300 Hz written in.
            let always = taken(&mut Glue::new(amount), &x, one_pole(300.0));
            let mut old = Glue::new(amount);
            taken(&mut old, &x[..at], |v| v);
            let mut edited = Glue::new(amount);
            edited.keep(&old, false);
            let t = taken(&mut edited, &x[at..], one_pole(300.0));
            let per = |g: &[f32], from: usize| (most(&g[from..from + bar]), mean(&g[from..from + bar]));
            // The second bar after the edit in the groove; after the edit in
            // the break, the first bar of the drop and the break itself.
            let from = if at < in_break { 10 * bar } else { drop };
            let ((most_t, mean_t), (most_a, mean_a)) = (per(&t, from - at), per(&always, from));
            let quiet = (mean(&t[in_break + bar - at..drop - at]), mean(&always[in_break + bar..drop]));
            eprintln!(
                "glue({amount}), highpass 300 Hz written in {place}: {most_t:.2}/{mean_t:.2} against {most_a:.2}/{mean_a:.2} always; the break {:.2} against {:.2}",
                quiet.0, quiet.1
            );
            // What main did: the reference carried as it was.
            let mut carried = Glue::new(amount);
            carried.keep(&old, true);
            let c = taken(&mut carried, &x[at..], one_pole(300.0));
            let (most_c, mean_c) = per(&c, from - at);
            let later = per(&t, from + 6 * bar - at).0 - per(&always, from + 6 * bar).0;
            eprintln!("  carried as it was: {most_c:.2}/{mean_c:.2}; six bars later {later:.2} dB from always");
            if at < in_break {
                assert!(
                    (most_t - most_a).abs() < 0.3 && (mean_t - mean_a).abs() < 0.3,
                    "glue({amount}), highpass 300 Hz written in {place}: {most_t}/{mean_t} dB, {most_a}/{mean_a} with it always there"
                );
            } else {
                // Read on the break's sound, the filter's scale is not the
                // drop's: what is left is less than with nothing done.
                assert!(
                    (most_t - most_a).abs() < (most_c - most_a).abs() && (most_t - most_a).abs() < 1.6 * amount,
                    "glue({amount}), highpass 300 Hz written in {place}: {most_t} dB, {most_a} with it always there, {most_c} with the reference carried as it was"
                );
            }
            assert!(
                (quiet.0 - quiet.1).abs() < 0.2,
                "glue({amount}), highpass 300 Hz written in {place}: the break loses {} dB, {} with it always there",
                quiet.0,
                quiet.1
            );
        }
        // Two edits 300 ms apart, 6 dB down and 6 more: the second glue
        // takes over from one that has not settled yet.
        let at = 8 * bar + beat / 2;
        let next = at + secs(0.3);
        let mut old = Glue::new(amount);
        taken(&mut old, &x[..at], |v| v);
        let mut whole = Glue::new(amount);
        whole.keep(&old, true);
        let whole = taken(&mut whole, &x[at..], |v| v);
        let mut first = Glue::new(amount);
        first.keep(&old, false);
        let mut t = taken(&mut first, &x[at..next], |v| v * 0.5);
        let mut second = Glue::new(amount);
        second.keep(&first, false);
        t.extend(taken(&mut second, &x[next..], |v| v * 0.25));
        // (A kept glue takes the old one's reduction into its quick stage,
        // on main as here: the glue carried whole twice is the fair one.)
        let mut twice = Glue::new(amount);
        twice.keep(&old, true);
        let mut w = taken(&mut twice, &x[at..next], |v| v);
        let mut again = Glue::new(amount);
        again.keep(&twice, true);
        w.extend(taken(&mut again, &x[next..], |v| v));
        let far = apart(&t, &w);
        let _ = whole;
        assert!(
            far < 0.02,
            "glue({amount}), two edits in front 300 ms apart: {far} dB from the glue nothing moved in front of"
        );
    }
}

/// A `gain` in front of the glue, written in, taken out or turned, is known
/// by what is written: the chain hands the glue the ratio (`keep_scaled`)
/// and nothing is measured. Against the glue carried whole with nothing in
/// front moved the reduction is the same at every sample, wherever the edit
/// lands (0.002 dB apart at the most; 0.01 is the bound), and so it is for a
/// glue that is itself still settling behind an edited filter.
#[test]
fn a_glue_behind_an_edited_gain_takes_the_ratio_as_written() {
    let (x, beat) = loop_break_drop(12);
    let bar = 4 * beat;
    let in_break = 14 * bar;
    for amount in [0.5f32, 1.0] {
        for (place, at) in [
            ("on a kick", 8 * bar),
            ("100 ms after a kick", 8 * bar + secs(0.1)),
            ("50 ms before a kick", 8 * bar + beat - secs(0.05)),
            ("in the middle of a beat of the break", in_break + beat / 2),
        ] {
            let mut old = Glue::new(amount);
            taken(&mut old, &x[..at], |v| v);
            let mut whole = Glue::new(amount);
            whole.keep(&old, true);
            let whole = taken(&mut whole, &x[at..], |v| v);
            assert!(most(&whole) > 1.0, "glue({amount}): nothing taken, nothing to compare");
            for scale in [0.5f32, 0.25, 2.0, 0.8, -0.3, 3.3] {
                let mut edited = Glue::new(amount);
                edited.keep_scaled(&old, scale);
                let t = taken(&mut edited, &x[at..], |v| v * scale);
                let far = apart(&t, &whole);
                assert!(
                    far < 0.01,
                    "glue({amount}), gain({scale}) written in front {place}: {far} dB from the glue nothing moved in front of"
                );
            }
        }
        // Turned 300 ms after a filter in front was: the glue it takes over
        // from is still settling, and goes on settling.
        let at = 8 * bar + beat / 2;
        let next = at + secs(0.3);
        let mut old = Glue::new(amount);
        taken(&mut old, &x[..at], one_pole(25.0));
        let run = |by: f32| {
            let mut front = one_pole(30.0);
            let mut first = Glue::new(amount);
            first.keep(&old, false);
            let mut t = taken(&mut first, &x[at..next], &mut front);
            let mut second = Glue::new(amount);
            if by == 1.0 {
                second.keep(&first, true);
            } else {
                second.keep_scaled(&first, by);
            }
            t.extend(taken(&mut second, &x[next..], |v| by * front(v)));
            t
        };
        let far = apart(&run(0.4), &run(1.0));
        eprintln!("glue({amount}), a gain turned behind a filter that had just been: {far:.4} dB");
        assert!(
            far < 0.01,
            "glue({amount}), a gain turned while the glue settles: {far} dB from the same with no gain"
        );
    }
}

/// A feedback echo of `seconds` in front of a glue.
fn echo(seconds: f32, feedback: f32) -> impl FnMut(f32) -> f32 {
    let mut line = vec![0.0f32; secs(seconds)];
    let mut at = 0;
    move |x| {
        let y = x + feedback * line[at];
        line[at] = y;
        at = (at + 1) % line.len();
        y
    }
}

/// Behind an edit the second the glue listens for is a second of sound that
/// reaches it, not of sound that enters the chain. A kick every two beats
/// with silence between, through a feedback echo (94 ms, 0.8): for most of
/// the time nothing enters the chain and the echo's tail reaches the glue.
/// Counted only while a hit was sounding, the second took three bars, and
/// the tails in it were read as they came against a reference still on the
/// old scale: eight bars after the edit the hits were still 0.2 dB short.
///
/// With the same echo in front before and after (the chain does not send
/// such an edit here any more, it carries the glue whole: this is the path
/// of an edit that did change something, given nothing to find), against
/// the glue carried whole: eight bars on it is the same to 0.01 dB. In
/// between it is not: what an echo does to the level is not one number (a
/// hit's front passes as it is, its end is mostly echo), the reading of a
/// second depends on where in the hits that second fell, and the
/// second hit after the edit is 0.2 to 0.55 dB short at `50%` (2.24 to 2.57
/// against 2.78) and 0.3 to 0.7 at `100%` (4.81 to 5.21 against 5.50), which
/// goes over the next ten seconds.
#[test]
fn a_glue_behind_an_edit_settles_in_a_second_of_sound_through_an_echo() {
    let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
    let cell = 2 * beat;
    let cells = 40;
    let mut x = vec![0.0f32; cells * cell];
    let k = kick(0.5);
    for c in 0..cells {
        x[c * cell..c * cell + k.len()].copy_from_slice(&k);
    }
    for amount in [0.5f32, 1.0] {
        for (place, at) in [
            ("on a hit", 12 * cell),
            ("100 ms into a hit", 12 * cell + secs(0.1)),
            ("in a tail", 12 * cell + secs(0.6)),
        ] {
            let mut front = echo(0.094, 0.8);
            let mut old = Glue::new(amount);
            taken(&mut old, &x[..at], &mut front);
            let mut same = echo(0.094, 0.8);
            x[..at].iter().for_each(|v| {
                same(*v);
            });
            let mut whole = Glue::new(amount);
            whole.keep(&old, true);
            let whole = taken(&mut whole, &x[at..], &mut front);
            let mut edited = Glue::new(amount);
            edited.keep(&old, false);
            let t = taken(&mut edited, &x[at..], &mut same);
            let per = |g: &[f32], c: usize| most(&g[c * cell - at..(c + 1) * cell - at]);
            eprintln!(
                "glue({amount}), the same echo, edit {place}: hits 2, 3, 5 and 17 after it {:.2} {:.2} {:.2} {:.2} against {:.2} {:.2} {:.2} {:.2} carried whole",
                per(&t, 14), per(&t, 15), per(&t, 17), per(&t, 29),
                per(&whole, 14), per(&whole, 15), per(&whole, 17), per(&whole, 29),
            );
            assert!(per(&whole, 29) > 1.0, "glue({amount}): nothing taken, nothing to compare");
            for (hit, bound) in [(14, 1.2 * amount), (17, 1.2 * amount), (29, 0.05)] {
                let (now, was) = (per(&t, hit), per(&whole, hit));
                assert!(
                    (now - was).abs() < bound,
                    "glue({amount}), the same echo, edit {place}: {now} dB off hit {} after it, {was} carried whole",
                    hit - 12
                );
            }
        }
    }
}

/// A glue that has heard nothing of what enters its chain has no scale to
/// go by, and behind an edit it starts as at the start of a song: a glue in
/// a voice, or one kept before the first sound.
#[test]
fn a_glue_that_never_heard_its_chain_measures_again_behind_an_edit() {
    let (x, beat) = loop_break_drop(12);
    let at = 32 * beat;
    let mut old = Glue::new(0.5);
    gains(&mut old, &x[..at]);
    let mut edited = Glue::new(0.5);
    edited.keep(&old, false);
    let half: Vec<f32> = x[at..].iter().map(|v| v * 0.5).collect();
    let g = gains(&mut edited, &half);
    let settled = gains(&mut Glue::new(0.5), &x);
    let (bar1, was) = (-least(&g[..4 * beat]), -least(&settled[at..at + 4 * beat]));
    assert!((bar1 - was).abs() < 0.5, "{bar1} dB at the most in the bar after the edit, {was} settled");
}

/// A written release holds as long as it says; none follows the programme.
#[test]
fn a_written_release_is_the_time_it_takes() {
    let n = secs(8.0);
    let at = secs(5.0);
    let mut x = bed(n, 0.1);
    let mut noise = Noise(8);
    for v in x[at..at + secs(0.04)].iter_mut() {
        *v += 0.7 * noise.next();
    }
    let end = at + secs(0.04);
    let half_back = |ms: f32| {
        let mut g = Glue::new(0.5);
        g.set_release(ms);
        let g = gains(&mut g, &x);
        let rest = mean(&g[n - secs(0.2)..]);
        let half = 0.5 * (rest + g[end]);
        g[end..].iter().position(|&v| v > half).unwrap() as f32 / SAMPLE_RATE * 1000.0
    };
    let (short, long) = (half_back(50.0), half_back(800.0));
    assert!(long > 4.0 * short, "release=50 gives half back in {short} ms, release=800 in {long} ms");
}

/// What it adds to a low tone while it works: the detector reads the level,
/// not the wave, so the gain does not ride each cycle.
#[test]
fn glue_does_not_bend_a_bass_note() {
    let mut g = Glue::new(1.0);
    g.set_hp(0.0);
    let n = secs(3.0);
    let x = sine(60.0, 0.5, n);
    let y: Vec<f32> = x.iter().map(|&v| g.process_stereo(v, v).0).collect();
    // The tone is turned down ...
    let took = db(rms(&y[n / 2..]) / rms(&x[n / 2..]));
    assert!(took < -2.0, "a steady tone at glue(100%) is turned by {took} dB: it is not working");
    // ... and the gain it rides on moves less than 0.1 dB over a cycle.
    let gain: Vec<f32> =
        x[n / 2..].iter().zip(&y[n / 2..]).filter(|(a, _)| a.abs() > 0.1).map(|(a, b)| db(b / a)).collect();
    let (lo, hi) = (least(&gain), gain.iter().cloned().fold(f32::MIN, f32::max));
    assert!(hi - lo < 0.1, "the gain swings {} dB within the tone's cycles", hi - lo);
}

/// Made twice it plays the same; `reset` makes it new; one channel alone is
/// the stereo one fed the same on both sides.
#[test]
fn glue_is_the_same_every_time() {
    let x = hits(secs(2.0), 0.1);
    let (mut a, mut b, mut m) = (Glue::new(0.7), Glue::new(0.7), Glue::new(0.7));
    let first: Vec<(f32, f32)> = x.iter().map(|&v| a.process_stereo(v, v)).collect();
    assert!(x.iter().zip(&first).all(|(&v, &y)| b.process_stereo(v, v) == y));
    assert!(x.iter().zip(&first).all(|(&v, &y)| m.process(v) == y.0), "mono is not the stereo one's left");
    a.reset();
    assert!(x.iter().zip(&first).all(|(&v, &y)| a.process_stereo(v, v) == y), "after reset it is not as new");
}

// ── mono ──

/// The mono sum is not touched; under the corner the two sides come out
/// alike, over it they stay as they were.
#[test]
fn mono_puts_the_lows_in_the_middle_and_leaves_the_sum() {
    let n = secs(2.0);
    let (mut a, mut b) = (Noise(1), Noise(2));
    let (l, r): (Vec<f32>, Vec<f32>) = (0..n).map(|_| (a.next(), b.next())).unzip();
    let mut m = BassMono::new(120.0);
    let out: Vec<(f32, f32)> = l.iter().zip(&r).map(|(&x, &y)| m.process_stereo(x, y)).collect();
    let moved: Vec<f32> = out.iter().zip(l.iter().zip(&r)).map(|((ol, or), (x, y))| (ol + or) - (x + y)).collect();
    let sum: Vec<f32> = l.iter().zip(&r).map(|(x, y)| x + y).collect();
    assert!(db(rms(&moved) / rms(&sum)) < -100.0, "the mono sum moved by {} dB", db(rms(&moved) / rms(&sum)));

    // A tone on the left only is half side: what is left of that side.
    let side_left = |hz: f32, corner: f32| {
        let mut m = BassMono::new(corner);
        let x = sine(hz, 0.5, n);
        let side: Vec<f32> = x
            .iter()
            .map(|&v| {
                let (a, b) = m.process_stereo(v, 0.0);
                a - b
            })
            .collect();
        db(rms(&side[n / 2..]) / rms(&x[n / 2..]))
    };
    assert!(side_left(30.0, 120.0) < -20.0, "30 Hz: side {} dB", side_left(30.0, 120.0));
    assert!(side_left(60.0, 120.0) < -10.0, "60 Hz: side {} dB", side_left(60.0, 120.0));
    assert!((side_left(120.0, 120.0) + 3.0).abs() < 0.3, "120 Hz: side {} dB, not -3", side_left(120.0, 120.0));
    assert!(side_left(1000.0, 120.0) > -0.05, "1 kHz: side {} dB", side_left(1000.0, 120.0));
    // The corner is the one written.
    assert!((side_left(200.0, 200.0) + 3.0).abs() < 0.3, "mono(200hz) at 200 Hz: side {} dB", side_left(200.0, 200.0));
    // And it never lifts a side: a sub on the left comes out of both.
    let mut m = BassMono::new(120.0);
    let x = sine(40.0, 0.5, n);
    let (ol, or): (Vec<f32>, Vec<f32>) = x.iter().map(|&v| m.process_stereo(v, 0.0)).unzip();
    let lean = db(rms(&ol[n / 2..]) / rms(&or[n / 2..]));
    assert!(lean.abs() < 3.0, "a 40 Hz tone on the left leans {lean} dB after it");
    assert!(rms(&ol[n / 2..]) < 0.7 * rms(&x[n / 2..]), "the left kept its level");
}

// ── In a song ──

const SONG: &str = r#"
tempo 126
scale A minor
reverb size=0.7 damp=0.4
module beats kit { kick_level 1.0 hihat_level 0.5 }
module keys pad { voice_mode poly attack 20ms release 300ms cutoff 2500hz chorus_mix 60% }
module bass low { cutoff 400hz }
pattern beat {
  kick: X - - - X - - - X - - - X - - -
  hat:  - - X - - - X - - - X - - - X -
}
pattern hold { [1.3 3.3 5.3]:0.8 ..*15 }
pattern line { 1.1 - - 1.1 - - 1.1 - 1.1 - - 1.1 - - 5.1 - }
track drums { play beat using kit level 0.9 out > master }
track pad   { play hold using pad level 0.5 reverb_send 0.5 out > master }
track bass  { play line using low level 0.6 pan -0.5 out > master }
"#;

fn song(master: &str) -> String {
    format!("{SONG}{master}\n")
}

fn render(src: &str, bars: u32) -> (Vec<f32>, Vec<f32>) {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    e.render(bars)
}

/// The language takes them, with their units, and refuses what is out of
/// range.
#[test]
fn the_words_parse_with_their_units_and_their_ranges() {
    let ok = [
        "master { in > glue() > out }",
        "master { in > glue(40%) > out }",
        "master { in > glue(0.4, ratio=4, attack=10ms, release=200ms, hp=80hz) > out }",
        "master { in > glue(60%, hp=0, wet=0.5) > out }",
        "master { in > mono() > out }",
        "master { in > highpass(25hz, 0.011) > mono(120hz) > glue(50%) > highshelf(10khz, 1.5db) > out }",
    ];
    for m in ok {
        let ast = dsl::parse(&song(m)).unwrap_or_else(|e| panic!("{m}: {e:?}"));
        dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{m}: {e:?}"));
    }
    let bad = [
        "master { in > glue(1.5) > out }",
        "master { in > glue(50%, ratio=0.5) > out }",
        "master { in > glue(50%, attack=2s) > out }",
        "master { in > glue(50%, threshold=-10) > out }",
        "master { in > mono(5hz) > out }",
        "master { in > mono(120db) > out }",
    ];
    for m in bad {
        let failed = match dsl::parse(&song(m)) {
            Err(_) => true,
            Ok(ast) => dsl::compiler::compile(&ast).is_err(),
        };
        assert!(failed, "{m} was taken");
    }
}

/// In a song: `mono` takes the side out of the lows and leaves the mono sum,
/// `glue` turns the song down by what it takes, and the same file renders the
/// same samples whatever the size of the blocks it is asked for in.
#[test]
fn a_song_with_both_renders_the_same_however_it_is_asked() {
    let plain = render(&song(""), 4);
    let mono = render(&song("master { in > mono(150hz) > out }"), 4);
    let glued = render(&song("master { in > mono(150hz) > glue(70%) > out }"), 4);
    // The panned bass is in the side of the plain render and not of the other.
    let low_side = |x: &(Vec<f32>, Vec<f32>)| {
        // Two one-pole lowpasses at 80 Hz over the side.
        let k = 1.0 - (-std::f32::consts::TAU * 80.0 / SAMPLE_RATE).exp();
        let (mut a, mut b) = (0.0f32, 0.0f32);
        let low: Vec<f32> =
            x.0.iter()
                .zip(&x.1)
                .map(|(l, r)| {
                    a += k * (0.5 * (l - r) - a);
                    b += k * (a - b);
                    b
                })
                .collect();
        rms(&low)
    };
    assert!(low_side(&plain) > 0.002, "the plain song has no low side to take out: {}", low_side(&plain));
    assert!(
        db(low_side(&mono) / low_side(&plain)) < -6.0,
        "mono(150hz) left the side under 80 Hz at {} dB of what it was",
        db(low_side(&mono) / low_side(&plain))
    );
    let sum = |x: &(Vec<f32>, Vec<f32>)| x.0.iter().zip(&x.1).map(|(l, r)| l + r).collect::<Vec<f32>>();
    let moved: Vec<f32> = sum(&plain).iter().zip(sum(&mono)).map(|(a, b)| a - b).collect();
    assert!(db(rms(&moved) / rms(&sum(&plain))) < -80.0, "mono moved the mono sum");
    assert!(rms(&glued.0) < 0.98 * rms(&mono.0), "glue(70%) took nothing off the song");

    // Twice, and in blocks of odd sizes.
    let src = song("master { in > mono(150hz) > glue(70%) > out }");
    assert!(render(&src, 4) == glued, "two renders differ");
    let mut e = SongEngine::from_source(&src).unwrap();
    e.start();
    let (mut l, mut r) = (vec![0.0f32; glued.0.len()], vec![0.0f32; glued.0.len()]);
    let mut pos = 0;
    let mut size = 1;
    while pos < l.len() {
        let n = size.min(BLOCK_SIZE).min(l.len() - pos);
        e.process_block_stereo(&mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
        size = size % 97 + 13;
    }
    let apart = l.iter().zip(&glued.0).position(|(a, b)| a != b);
    assert!(apart.is_none(), "in odd blocks it differs from sample {apart:?}");
}

/// Inside an instrument a voice is one channel: `glue` works on it, `mono`
/// has no side to cut and passes it.
#[test]
fn in_a_voice_mono_passes_and_glue_works() {
    let voice = |chain: &str| {
        let src = format!(
            "tempo 120\ninstrument i {{\n  osc saw(110) as a\n  a > adsr(0.001, 0.05, 0.2, 0.1) as amp\n  amp > {chain}out\n}}\npattern p {{ C3 - - - C3 - - - C3 - - - C3 - - - }}\ntrack t {{ play p using i out > master }}\n"
        );
        let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{chain}: {e}"));
        e.set_output_gain(1.0);
        e.render(2).0
    };
    let (plain, mono, glued) = (voice(""), voice("mono(120hz) > "), voice("glue(100%, attack=1ms) > "));
    assert!(plain == mono, "mono changed a voice");
    assert!(rms(&glued) < 0.95 * rms(&plain), "glue took nothing off a voice");
}

// ── Live ──

const STEP: f32 = SAMPLE_RATE * 60.0 / 126.0 / 4.0;
const BAR: usize = (STEP * 16.0) as usize;

/// Render through the player, loading `edit` as the render passes `at`.
fn render_live(first: &str, edit: &str, at: usize, bars: usize) -> (Vec<f32>, Vec<usize>) {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(first, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    assert_eq!(player.apply(plan), Applied::Loaded);
    player.start();
    let total = bars * BAR;
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    let mut swaps = Vec::new();
    let mut loaded = false;
    let mut pos = 0;
    while pos < total {
        if !loaded && pos >= at {
            let plan = planner.plan(edit, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
            assert_ne!(player.apply(plan), Applied::Stale);
            loaded = true;
        }
        let chunk = BLOCK_SIZE.min(total - pos);
        if player.process(&mut l[pos..pos + chunk], &mut r[pos..pos + chunk]).is_some() {
            swaps.push(pos);
        }
        while player.take_retired().is_some() {}
        pos += chunk;
    }
    (l, swaps)
}

/// A held note through a glue that is taking 4 dB of it (a steady sound at
/// 100% sits 9 dB over the threshold), and the glue's amount edited while it
/// plays. The new chain's glue goes on from the old one's
/// reference and reduction: against the same session without the edit, the
/// first 5 ms after the swap are within a dB (the two amounts are 0.6 dB
/// apart). Started from nothing, the new glue gives the whole reduction back
/// in one sample and the chord jumps by it.
#[test]
fn a_live_edit_of_the_glue_does_not_step_the_level() {
    let base = "tempo 126\ninstrument pad {\n  osc saw(110) as a\n  a > lowpass(1500) as f\n  f > adsr(0.005, 0.01, 1.0, 0.005) as amp\n  amp > out\n}\npattern hold { C3 ..*15 }\ntrack pad { play hold using pad level 0.3 out > master }\n";
    let first = format!("{base}master {{ in > glue(100%) > out }}\n");
    let edit = format!("{base}master {{ in > glue(90%) > out }}\n");
    let at = 3 * BAR + BAR / 2;
    let (still, none) = render_live(&first, &first, at, 6);
    let (edited, swaps) = render_live(&first, &edit, at, 6);
    assert!(none.is_empty() && swaps.len() == 1, "swaps: {none:?} without the edit, {swaps:?} with it");
    let w = secs(0.005);
    // The swap falls inside the block that reported it.
    let from = swaps[0] + BLOCK_SIZE;
    let jump = db(rms(&edited[from..from + w]) / rms(&still[from..from + w]));
    assert!(jump.abs() < 1.0, "the chord is {jump} dB from where it was, 5 ms after the edit landed");
    // And the edit is heard: half a second on, the lighter glue takes less.
    let later = from + secs(0.5);
    let settled = db(rms(&edited[later..later + w]) / rms(&still[later..later + w]));
    assert!(settled > 0.2 && settled < 1.2, "glue(90%) against glue(100%), settled: {settled} dB");
}

/// A node written in front of the glue that moves the level, while the song
/// plays: `gain(0.5)`, 6 dB down, before a glue that is taking 4.6 dB of a
/// held chord. The glue's reading of the song is of the sound 6 dB up; kept,
/// the chord stood 6 dB under a reference that takes a minute to come down,
/// and the glue let go of 3 dB of what it was taking over the second after
/// the edit and stayed there. A `gain` is taken by the ratio it is written
/// with: from the crossfade on, the chord is where a session that
/// always had the `gain` has it, within 0.1 dB at every 20 ms of the next
/// two seconds (0.01 measured). Neither a step nor a swell.
///
/// And an edit behind the glue leaves its reading alone: a chord 15 dB under
/// the note in the middle of each bar is under the threshold, and a
/// `highpass` written after the glue while the chord sounds alone does not
/// make the glue take the chord for the song (measured again there, it
/// would take 4.6 dB of it).
#[test]
fn a_live_edit_in_front_of_the_glue_does_not_leave_it_slack() {
    let pad = "tempo 126\ninstrument pad {\n  osc saw(110) as a\n  a > lowpass(1500) as f\n  f > adsr(0.005, 0.01, 1.0, 0.005) as amp\n  amp > out\n}\npattern hold { C3 ..*15 }\ntrack pad { play hold using pad level 0.3 out > master }\n";
    let first = format!("{pad}master {{ in > glue(100%) > out }}\n");
    let edit = format!("{pad}master {{ in > gain(0.5) > glue(100%) > out }}\n");
    let at = 3 * BAR + BAR / 2;
    let (always, none) = render_live(&edit, &edit, at, 6);
    let (edited, swaps) = render_live(&first, &edit, at, 6);
    assert!(none.is_empty() && swaps.len() == 1, "swaps: {none:?} without the edit, {swaps:?} with it");
    let w = secs(0.02);
    let from = swaps[0] + BLOCK_SIZE;
    // The output stage keeps the gain it found for the song as it was first
    // loaded (an edit does not level the song again), so the edited session
    // plays the `gain`'s 6 dB under one loaded with it: that much is the
    // edit itself, and what is left is the glue's.
    let apart: Vec<f32> =
        (0..100).map(|k| from + k * w).map(|i| db(2.0 * rms(&edited[i..i + w]) / rms(&always[i..i + w]))).collect();
    let worst = apart.iter().cloned().fold(0.0f32, |m, v| if v.abs() > m.abs() { v } else { m });
    eprintln!(
        "gain(0.5) written before the glue: {:.2} dB at 20 ms, {:.2} at 1 s, {worst:.2} at the most",
        apart[0], apart[50]
    );
    assert!(
        worst.abs() < 0.1,
        "after a gain written before the glue the chord is {worst} dB from where the glue settles ({:.2} dB a second on)",
        apart[50]
    );

    let two = format!(
        "{}{}pattern once {{ - - - - - - - - C3 .. .. .. - - - - }}\ntrack loud {{ play once using stab level 0.3 out > master }}\n",
        pad.replace("level 0.3", "level 0.06"),
        &pad[pad.find("instrument").unwrap()..pad.find("pattern").unwrap()].replace("instrument pad", "instrument stab")
    );
    let first = format!("{two}master {{ in > glue(100%) > out }}\n");
    let edit = format!("{two}master {{ in > glue(100%) > highpass(25hz) > out }}\n");
    let (still, _) = render_live(&first, &first, at, 6);
    let (edited, swaps) = render_live(&first, &edit, at, 6);
    assert_eq!(swaps.len(), 1, "{swaps:?}");
    let (plain, _) = render_live(&two, &two, at, 6);
    // The edit lands on the bar line, in the chord alone.
    let from = swaps[0] + BLOCK_SIZE + secs(0.1);
    let quiet = from..from + secs(0.3);
    let under = db(rms(&plain[quiet.clone()]) / rms(&plain[3 * BAR + BAR / 2..3 * BAR + BAR / 2 + BAR / 8]));
    assert!(under < -10.0, "the chord alone is {under} dB from the loud note: not under the threshold");
    let more = db(rms(&still[quiet.clone()]) / rms(&edited[quiet.clone()]));
    eprintln!("a highpass written after the glue, in a quiet note: {more:.2} dB more taken than without the edit");
    assert!(more < 0.3, "after an edit behind the glue a quiet note is {more} dB under where it was");

    // And neither does an edit in front of it: the quiet chord is not taken
    // for the song, whether the edit leaves the level where it was (a
    // subsonic highpass turned) or moves it (a `gain` written in, 6 dB
    // down: the chord and the loud note after it are the edit's 6 dB under
    // where they were and no more). Measured again from a cold start, as
    // this was for a while, the chord lost 4.6 dB from the save on.
    for (what, was, now, by) in [
        ("a highpass turned", "in > highpass(25hz) > glue(100%) > out", "in > highpass(30hz) > glue(100%) > out", 1.0),
        ("a gain written", "in > glue(100%) > out", "in > gain(0.5) > glue(100%) > out", 2.0),
    ] {
        let first = format!("{two}master {{ {was} }}\n");
        let edit = format!("{two}master {{ {now} }}\n");
        let (still, _) = render_live(&first, &first, at, 6);
        let (edited, swaps) = render_live(&first, &edit, at, 6);
        assert_eq!(swaps.len(), 1, "{what}: {swaps:?}");
        let from = swaps[0] + BLOCK_SIZE;
        let quiet = from + secs(0.1)..from + secs(0.4);
        let loud = from + BAR / 2..from + BAR / 2 + BAR / 8;
        let more = db(rms(&still[quiet.clone()]) / (by * rms(&edited[quiet])));
        let note = db(rms(&still[loud.clone()]) / (by * rms(&edited[loud])));
        eprintln!(
            "{what} before the glue, in a quiet note: {more:.2} dB more taken, {note:.2} off the loud note after it"
        );
        assert!(more.abs() < 0.3, "{what} before the glue: a quiet note is {more} dB under where it was");
        assert!(note.abs() < 0.3, "{what} before the glue: the loud note after it is {note} dB under where it was");
    }
}

/// The glue is found again wherever the edit left it: a node written in
/// front of it on the master, and a glue on a bus whose amount is turned,
/// go on from what the old one was taking (and, where nothing in front of
/// it was edited, from its reading of the song). (A track's own chain does
/// not: an edited track is a new track.) Started again it
/// would give back the 4 dB it was taking in one sample.
///
/// A `mono` is the other way round: it starts from nothing. The old engine
/// plays on for the crossfade through its own chain, its `mono` ringing out
/// what it holds there, so the new one only has to take what comes after
/// the edit; a copy of the old one's memory in it is heard twice, a step
/// the size of the low side it was holding (a wide sound, `mono` and `glue`
/// changing places: 4.6 dB under the sound sample by sample with the copy,
/// 25 dB under without).
#[test]
fn a_live_edit_keeps_the_glue_wherever_it_stands() {
    let pad = "tempo 126\ninstrument pad {\n  osc saw(110) as a\n  a > lowpass(1500) as f\n  f > adsr(0.005, 0.01, 1.0, 0.005) as amp\n  amp > out\n}\npattern hold { C3 ..*15 }\n";
    let on_master = |chain: &str| {
        format!("{pad}track pad {{ play hold using pad level 0.3 out > master }}\nmaster {{ {chain} }}\n")
    };
    // Two saws apart left and right, for a `mono` to have a side to work on:
    // on the pad above it is the identity, and whatever it starts from is
    // never heard.
    let wide = pad.replace(
        "  osc saw(110) as a\n  a > lowpass(1500) as f\n",
        "  osc saw(110, pan=-0.8) as a\n  osc saw(110, pitch=0.09, pan=0.8) as b\n  a > mix\n  b > mix\n  mix > lowpass(1500) as f\n",
    );
    assert_ne!(wide, pad);
    let wide_on_master = |chain: &str| {
        format!("{wide}track pad {{ play hold using pad level 0.3 out > master }}\nmaster {{ {chain} }}\n")
    };
    let on_bus = |chain: &str| {
        format!("{pad}bus group\ngroup {{ {chain} }}\ntrack pad {{ play hold using pad level 0.3 out > group }}\n")
    };
    // What each may move: the level 5 ms after the edit, in dB, and where a
    // case says so, the largest sample-by-sample difference from the session
    // without the edit, in dB against the sound. (A highpass written in has
    // nothing in the old chain to ring out for it and starts from nothing.)
    for (what, first, edit, most, apart_most) in [
        (
            "a highpass written before the master's glue",
            on_master("in > glue(100%) > out"),
            on_master("in > highpass(25hz) > glue(100%) > out"),
            1.0,
            None,
        ),
        (
            "a mono and a glue that change places, on a wide sound",
            wide_on_master("in > mono(400hz) > glue(100%) > out"),
            wide_on_master("in > glue(100%) > mono(400hz) > out"),
            0.3,
            Some(-15.0),
        ),
        ("a bus's glue turned", on_bus("in > glue(100%) > out"), on_bus("in > glue(90%) > out"), 1.0, Some(-15.0)),
    ] {
        let at = 3 * BAR + BAR / 2;
        let (still, _) = render_live(&first, &first, at, 6);
        let (edited, swaps) = render_live(&first, &edit, at, 6);
        assert_eq!(swaps.len(), 1, "{what}: {swaps:?}");
        let w = secs(0.005);
        let from = swaps[0] + BLOCK_SIZE;
        let jump = db(rms(&edited[from..from + w]) / rms(&still[from..from + w]));
        let apart = (from - BLOCK_SIZE..from + w).map(|i| (edited[i] - still[i]).abs()).fold(0.0f32, f32::max);
        let apart = db(apart / rms(&still[from..from + w]));
        eprintln!("{what}: {jump} dB, {apart} dB apart at the most");
        assert!(jump.abs() < most, "{what}: the chord is {jump} dB from where it was, 5 ms after the edit landed");
        if let Some(bound) = apart_most {
            assert!(apart < bound, "{what}: {apart} dB from the session without the edit, sample by sample");
        }
    }
}

/// After a sound, in silence, what it holds reaches zero and stays there:
/// it is not left falling through the subnormals, which cost a processor
/// many times a normal number on every sample. The slow stage takes longest
/// (1.5 s a step of 8.7 dB): a minute and a half covers it.
#[test]
fn glue_is_not_left_on_denormals_in_silence() {
    let mut g = Glue::new(0.5);
    for v in hits(secs(1.0), 0.1) {
        g.process_stereo(v, v);
    }
    for _ in 0..secs(1.0) {
        g.process_stereo(0.0, 0.0);
    }
    assert!(g.level_is_at_rest(), "a second into silence the level reading has not reached zero");
    for _ in 0..secs(90.0) {
        g.process_stereo(0.0, 0.0);
    }
    assert_eq!(g.reduction_db(), 0.0, "still taking {} dB after a minute and a half of silence", g.reduction_db());
}
