//! A track the next scene drops fades out over 10 ms instead of stopping dead,
//! and one it keeps glides to its new level rather than jumping.
//!
//! Stopping dead cut the wave to zero wherever it was in its cycle, and that
//! step is a click: `tatum debug` found one on nearly every section change of
//! `hitech_psy`, on every pad, drone and lead that did not carry over. A
//! level, pan or send that jumped was the same step, smaller, and it was
//! the only click left in `detroit`.

use tatum_core::song_engine::SongEngine;

const SONG: &str = r#"
tempo 120
scale C major

module keys pad { cutoff 0.8 sustain 1.0 attack 1ms release 0.8 }
module beats kit { kick_level 1.0 }

pattern hold { 1.3 .. .. ..  .. .. .. ..  .. .. .. ..  .. .. .. .. }
pattern beat { kick: - - - -  - - - -  - - - -  - - - - }

track pad   { play hold using pad out > master }
track drums { play beat using kit out > master }

scene a {
    track pad   { play hold using pad }
}
scene b {
    track drums { play beat using kit }
}
arrange { a x1 b x1 }
"#;

#[test]
fn a_dropped_track_fades_instead_of_stopping_dead() {
    let mut e = SongEngine::from_source(SONG).unwrap();
    let (l, _) = e.render(2);
    let playing = l[..l.len() / 2].iter().fold(0.0f32, |a, v| a.max(v.abs()));
    assert!(playing > 0.05, "the pad should be playing, peak {playing}");
    // Scene b has nothing to play, so the last sound is where the pad ended.
    let end = l.iter().rposition(|v| v.abs() > 1e-6).expect("some sound");
    // Stopping dead leaves the wave at full height on its last sample.
    assert!(l[end].abs() < playing * 0.02, "the pad was cut at {:.3} of its level", l[end].abs() / playing);
    // Over about ten milliseconds, starting on the bar line.
    let bar = l.len() / 2;
    // (300 to 600 samples at 44.1 kHz, said as time so it holds at any rate.)
    let samples = |at_44k: f32| (at_44k * tatum_core::SAMPLE_RATE / 44100.0) as usize;
    assert!(end > bar + samples(300.0) && end < bar + samples(600.0), "faded from {bar} to {end}");
}

const REBALANCED: &str = r#"
tempo 120
scale C major

module keys pad { cutoff 0.8 sustain 1.0 attack 1ms release 0.8 }

pattern hold { 1.3 .. .. ..  .. .. .. ..  .. .. .. ..  .. .. .. .. }

track pad { play hold using pad out > master }

scene loud  { track pad { play hold using pad level 1.0 } }
scene quiet { track pad { play hold using pad level 0.2 } }
arrange { loud x1 quiet x1 }
"#;

/// How loud `l` is against `reference` over `from..to`.
fn against(l: &[f32], reference: &[f32], from: usize, to: usize) -> f32 {
    let sum = |x: &[f32]| x[from..to].iter().map(|v| v.abs()).sum::<f32>();
    sum(l) / sum(reference)
}

#[test]
fn a_kept_track_glides_to_its_new_level() {
    let (l, _) = SongEngine::from_source(REBALANCED).unwrap().render(2);
    // The same song with the level left where it was.
    let steady = REBALANCED.replace("level 0.2", "level 1.0");
    let (reference, _) = SongEngine::from_source(&steady).unwrap().render(2);
    let bar = l.len() / 2;
    let start = against(&l, &reference, bar, bar + 16);
    assert!(start > 0.8, "the level fell to {start:.2} on the first samples of the new scene");
    let later = against(&l, &reference, bar + 2000, bar + 4000);
    assert!((later - 0.2).abs() < 0.01, "the level arrived at {later:.3}, not 0.2");
}

/// A scene's mix starts on its bar line, whichever sample of a block that is.
///
/// The level a scene gives a track was worked out for a whole block, so the
/// glide to it began at the top of the block the bar line fell in: 7 samples
/// before the bar at 120 BPM and 44.1 kHz, 127 at 32 kHz, where the test
/// above then found the level a third of the way down already. Now the block
/// is rendered in two parts, up to the bar line and from it.
#[test]
fn a_scene_changes_the_mix_on_its_bar_line_at_any_tempo() {
    use tatum_core::output::OUTPUT_DELAY;
    use tatum_core::SAMPLE_RATE;
    for tempo in [120, 97, 133, 150] {
        let song = REBALANCED.replace("tempo 120", &format!("tempo {tempo}"));
        let (l, _) = SongEngine::from_source(&song).unwrap().render(2);
        let (reference, _) = SongEngine::from_source(&song.replace("level 0.2", "level 1.0")).unwrap().render(2);
        // The first step of the second bar: sixteen steps of a quarter of a
        // beat, the first of them on sample 0 and the clock one sample ahead.
        let bar = (16.0 * SAMPLE_RATE as f64 * 60.0 / tempo as f64 / 4.0).ceil() as usize - 1;
        let first = l.iter().zip(&reference).position(|(a, b)| a != b).expect("the level changes");
        let want = bar + OUTPUT_DELAY;
        assert!(
            first >= want && first <= want + 2,
            "tempo {tempo}: the level starts to move on sample {first}, the bar line comes out on {want}"
        );
    }
}
