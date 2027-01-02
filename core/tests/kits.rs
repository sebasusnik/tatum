//! `use techno`: the kit is a `.synth` that comes with the engine.

use tatum_core::dsl::{self, lint};
use tatum_core::kits::{named, KITS};
use tatum_core::song_engine::SongEngine;

const SONG: &str = "use techno
scale D minor
chords 1'9 1'9 6'9/2 4'9/2
kick four
hat offbeat
openhat offbeat
clap backbeat
perc tumble
bass rolling
stab chase
lead riff every 4 rev
pad hold
";

fn render(src: &str, bars: u32) -> Vec<f32> {
    let mut engine = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let (l, r) = engine.render(bars);
    [l, r].concat()
}

/// It is the text of the kit in place of the line, and only that.
#[test]
fn a_kit_is_its_text_at_the_top() {
    let long = SONG.replace("use techno", named("techno").unwrap());
    let (a, b) = (render(SONG, 4), render(&long, 4));
    assert!(a.iter().any(|s| s.abs() > 0.1));
    assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    // Wherever the line is, the song has the last word.
    let tempo = |s: &str| dsl::parse(s).unwrap().globals.tempo;
    assert_eq!(tempo("tempo 140\nuse techno\nkick four"), 140.0);
    assert_eq!(tempo("use techno\nkick four"), 128.0);
}

/// Every sound plays every figure made for it, on its own.
#[test]
fn everything_in_it_sounds() {
    for (name, text) in KITS {
        let kit = dsl::parse(text).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(kit.tracks.iter().all(|t| t.play == "rest"), "{name} is silent until it is asked");
        let figures = kit.patterns.iter().map(|p| p.name.as_str()).filter(|p| *p != "rest");
        for figure in figures {
            let track = match figure {
                "four" => "kick",
                "offbeat" => "openhat",
                "ghost" | "shuffle" | "sixteen" => "hat",
                "backbeat" | "late" => "clap",
                "tumble" | "climb" | "scatter" | "clave" => "perc",
                "rolling" | "root" | "pulse" | "run" | "hop" | "gallop" | "lean" => "bass",
                "chase" | "push" | "early" | "bounce" | "skip" | "flick" => "stab",
                "hold" => "pad",
                "riff" | "answer" | "talk" | "jump" | "sing" => "lead",
                other => panic!("say here who plays {other}"),
            };
            let out = render(&format!("use {name}\n{track} {figure}"), 1);
            assert!(out.iter().all(|s| s.is_finite()));
            assert!(out.iter().any(|s| s.abs() > 0.02), "{track} {figure} is silent");
        }
    }
}

/// The sounds are called the same in all of them, so a song changes kit by its
/// `use`, and keeps the lines whose figures the other has too.
#[test]
fn every_kit_has_the_same_sounds() {
    for (name, text) in KITS {
        let tracks: Vec<_> = dsl::parse(text).unwrap().tracks.iter().map(|t| t.name.clone()).collect();
        assert_eq!(tracks, ["kick", "hat", "openhat", "clap", "perc", "bass", "stab", "lead", "pad"], "{name}");
    }
}

/// The loudest pitch of a track's first bar.
fn pitch(src: &str) -> f32 {
    let mut engine = SongEngine::from_source(src).unwrap();
    let (l, _) = engine.render(1);
    let power = |hz: f32| {
        let w = core::f32::consts::TAU * hz / 44100.0;
        let (s, c) = l.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, x)| {
            let a = w * i as f32;
            (s + x * a.sin(), c + x * a.cos())
        });
        s * s + c * c
    };
    (36..1000).map(|hz| hz as f32).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap()
}

/// A psytrance bass lives in octave 1, its squelch over the robot.
#[test]
fn psytrance_plays_in_its_octaves() {
    let near = |line: &str, want: f32| {
        let hz = pitch(&format!("use psytrance\n{line}"));
        assert!((12.0 * (hz / want).log2()).abs() < 3.0, "{line}: {hz} Hz, not near {want}");
    };
    near("bass { _-12 ..*15 }", 43.65);
    near("bass rolling", 43.65);
    near("pad hold", 349.2);
}

/// What a song does not take from a kit is not a loose end of the song.
#[test]
fn a_kit_leaves_no_warnings_behind() {
    let codes = |s: &str| lint::lint_song(&dsl::parse(s).unwrap()).iter().map(|l| l.code).collect::<Vec<_>>();
    assert_eq!(codes(SONG), Vec::<&str>::new());
    assert_eq!(codes("use techno\nkick four"), Vec::<&str>::new());
    assert!(codes(&format!("{SONG}pattern mine {{ 1 - }}")).contains(&"unused_pattern"));
}

#[test]
fn a_mistake_is_told_where_the_song_makes_it() {
    let error = |s: &str| dsl::parse(s).unwrap_err().iter().map(|e| (e.line, e.message.clone())).collect::<Vec<_>>();
    let e = error("tempo 120\nuse tecno\n");
    assert_eq!((e.len(), e[0].0), (1, 2));
    assert!(
        e[0].1.contains("no kit called 'tecno' (there is: techno, psytrance)")
            && e[0].1.contains("`use \"tecno.synth\"`"),
        "{e:?}"
    );
    let e = error("use techno\nkick four\nbas rolling\n");
    assert_eq!((e.len(), e[0].0), (1, 3));
    assert!(e[0].1.contains("Did you mean 'bass'?"), "{e:?}");
}
