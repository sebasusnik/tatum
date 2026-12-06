//! Pads that change what a track plays (`hold fig play five`, `latch fig
//! slow 2`) and pads that latch a track in from silent (`latch floor`),
//! through the live planner and player: what the track reads, when the
//! change lands, what happens to the note sounding, and what a save does to
//! a variant that is on.

use tatum_core::live::{FastOp, LivePlanner, LivePlayer};
use tatum_core::song_engine::SongEngine;
use tatum_core::SAMPLE_RATE;

/// 120 BPM: a sixteenth, a bar.
const STEP: f64 = SAMPLE_RATE as f64 * 60.0 / 120.0 / 4.0;
const BAR: f64 = STEP * 16.0;
/// How finely the tests watch: the player is run this many samples at a time.
const CHUNK: usize = 16;

const SONG: &str = r#"
tempo 120
module bass voice { cutoff 0.9 sustain 1.0 attack 2ms release 20ms }
module beats kit { kick_level 1.0 }
pattern low   { C2 - C2 - C2 - C2 - C2 - C2 - C2 - C2 - }
pattern five  { E2 - E2 - - E2 - E2 - - E2 - E2 - - E2 - E2 - - }
pattern three { G2 G2 - G2 G2 - G2 G2 - G2 G2 - }
pattern beat  { kick: X - - - X - - - X - - - X - - - }
track fig   { play low using voice level 0.6 out > saturate(1.5) as warm > master }
track floor { play beat using kit level 0.8 out > master }
midi {
    pad 36 > hold fig play five q=1/16
    pad 37 > latch fig play five q=1/16
    pad 38 > latch fig play three q=1/16
    pad 39 > latch fig octave 1
    pad 40 > latch fig slow 2 q=bar
    pad 41 > latch floor q=bar
    pad 42 > hold fig octave 1
    pad 43 > latch fig play three q=bar
    pad 44 > latch fig play five q=bar
    pad 45 > mute floor q=1/16
}
"#;

struct Session {
    planner: LivePlanner,
    player: LivePlayer,
    at: usize,
    out: Vec<f32>,
    /// Samples a turn of `run`; `CHUNK` unless a test only wants the end.
    chunk: usize,
}

impl Session {
    fn new(src: &str) -> Self {
        let mut planner = LivePlanner::new();
        planner.set_output_gain(1.0);
        let mut player = LivePlayer::new();
        player.apply(planner.plan(src, player.generation()).unwrap_or_else(|e| panic!("{e:?}")));
        player.start();
        Self { planner, player, at: 0, out: Vec::new(), chunk: CHUNK }
    }

    fn engine(&self) -> &SongEngine {
        self.player.engine().unwrap()
    }

    /// Run to sample `to`, a chunk at a time, calling `watch` after each.
    fn run(&mut self, to: f64, mut watch: impl FnMut(usize, &SongEngine)) {
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        let n = self.chunk.min(256);
        while (self.at as f64) < to {
            self.player.process(&mut l[..n], &mut r[..n]);
            self.out.extend_from_slice(&l[..n]);
            self.at += n;
            watch(self.at, self.player.engine().unwrap());
            while self.player.take_retired().is_some() {}
        }
    }

    fn pad(&mut self, note: u8, velocity: u8) {
        let g = self.player.generation();
        for p in self.planner.pad(note, velocity, g).expect("mapped") {
            self.player.apply(p);
        }
    }

    /// A tap: down and up.
    fn tap(&mut self, note: u8) {
        self.pad(note, 100);
        self.pad(note, 0);
    }

    fn save(&mut self, src: &str) {
        let plan = self.planner.plan(src, self.player.generation()).unwrap_or_else(|e| panic!("{e:?}"));
        self.player.apply(plan);
    }

    /// The pattern track 0 reads, by what the pads call it: `low` as
    /// written, else the `play` and the transforms of the variant it is on.
    fn plays(&self) -> String {
        plays(self.engine())
    }

    /// The samples at which what track 0 reads changed, from now to `to`.
    fn changes(&mut self, to: f64) -> Vec<(usize, String)> {
        let mut seen = Vec::new();
        let mut last = self.plays();
        self.run(to, |at, e| {
            let now = plays(e);
            if now != last {
                last = now.clone();
                seen.push((at, now));
            }
        });
        seen
    }
}

fn plays(e: &SongEngine) -> String {
    let Some((pattern, plan)) = e.track_variant(0) else { return String::from("low") };
    assert_eq!(e.track_pattern(0), pattern, "the track reads what its variant says");
    let v = e.variants().iter().find(|v| v.pattern_idx == pattern && v.plan == plan).expect("a compiled variant");
    [v.play.clone(), v.with.clone()].into_iter().flatten().collect::<Vec<_>>().join(" + ")
}

/// `at` is within one chunk after `line`.
fn on(at: usize, line: f64) -> bool {
    let d = at as f64 - line;
    (0.0..=(CHUNK + 2) as f64).contains(&d)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

/// The largest step from one sample to the next.
fn jump(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Every error of `src`, each as `tatum check` prints it, with its line.
fn errors(src: &str) -> String {
    let said = |e: &dyn std::fmt::Display| format!("{e}\n");
    match tatum_core::dsl::parse(src) {
        Err(errs) => errs.iter().map(|e| format!("line {}: {}\n", e.line, e.message)).collect(),
        Ok(ast) => match tatum_core::dsl::compiler::compile(&ast) {
            Err(errs) => errs.iter().map(|e| said(e)).collect(),
            Ok(_) => String::new(),
        },
    }
}

#[test]
fn the_lines_parse_and_say_what_is_wrong() {
    let song = tatum_core::dsl::parse(SONG).unwrap();
    let targets: Vec<&str> = song.midi.iter().map(|m| m.target.as_str()).collect();
    assert_eq!(
        targets,
        [
            "hold.fig.play.five",
            "latch.fig.play.five",
            "latch.fig.play.three",
            "latch.fig.octave.1",
            "latch.fig.slow.2",
            "latch.floor",
            "hold.fig.octave.1",
            "latch.fig.play.three",
            "latch.fig.play.five",
            "mute.floor"
        ]
    );
    use tatum_core::dsl::ast::{Quantize, Transform};
    let slow = song.midi[4].variant.as_ref().expect("a variant");
    assert_eq!((slow.play.as_deref(), &slow.transforms[..]), (None, &[Transform::Slow(2)][..]));
    assert_eq!(song.midi[4].quantize, Some(Quantize::Bar));
    assert!(song.midi[5].variant.is_none(), "`latch floor` is the track in and out, not a variant");
    // Six things to play besides `low`: two patterns, two transforms... and
    // each pattern with each transform.
    let compiled = tatum_core::dsl::compiler::compile(&song).unwrap();
    assert_eq!(compiled.variants.len(), 8, "{:?}", compiled.variants);
    assert!(compiled
        .variants
        .iter()
        .any(|v| v.play.as_deref() == Some("three") && v.with.as_deref() == Some("slow 2")));

    let with = |line: &str| format!("{SONG}midi {{\n  {line}\n}}\n");
    // `midi {` is the line after SONG's last, the pad's the one after that.
    let line = SONG.lines().count() + 2;
    let at = |says: &str| format!("line {line}: {says}");
    for (line, says) in [
        (
            "pad 50 > latch fug play five",
            at("midi: pad 50 > latch fug play five: no track named 'fug'. Did you mean 'fig'?"),
        ),
        (
            "pad 50 > hold fig play fiv",
            at("midi: pad 50 > hold fig play fiv: no pattern named 'fiv'. Did you mean 'five'?"),
        ),
        ("pad 50 > latch fig play low, thre rev", String::from("no pattern named 'thre'. Did you mean 'three'?")),
        ("pad 50 > latch fug", String::from("no track named 'fug'")),
        ("pad 50 > latch fig slwo 2", at("track 'fig': unknown transform 'slwo'. Did you mean 'slow'?")),
        ("pad 50 > latch fig play five slwo 2", at("track 'fig': unknown transform 'slwo'. Did you mean 'slow'?")),
        ("pad 50 > latch fig plays five", at("midi: `latch fig plays`: unknown word 'plays'. Did you mean 'play'?")),
        ("pad 50 > latch fig five", String::from("hold|latch <track> play <pattern> [<transforms>]")),
        ("pad 50 > latch fig plya five", at("midi: `latch fig plya`: unknown word 'plya'. Did you mean 'play'?")),
        (
            "pad 50 > hold fig play\n  pad 51 > mute fig",
            at("midi: `hold fig play` needs a pattern after it, like `hold fig play cel5`"),
        ),
        ("pad 50 > hold fig play five,\n  pad 51 > mute fig", at("midi: `hold fig play` needs a pattern after it")),
        (
            "pad 50 > latch fig ply 2 q=bar\n}\npattern none { }\nmidi {\n  pad 51 > latch fig play none",
            String::from(
                "midi: pad 51 > latch fig play none: pattern 'none' has no steps; for silence write rests, like `-*16`",
            ),
        ),
        ("pad 50 > latch fig slow 9", String::from("`slow 9`: takes 2 to 4")),
        ("pad 50 > latch fig play five q=1/3", String::from("bar, beat, 1/8, 1/16 or off")),
    ] {
        let err = errors(&with(line));
        assert!(err.contains(&says), "{line}: {err}");
    }
    // Mappings that share a line stay what they were: the next one's first
    // word is not a transform of this one.
    let shared = with("pad 50 > hold floor pad 51 > mute fig  key 60 > latch floor key 61 > hold fig q=bar");
    let song = tatum_core::dsl::parse(&shared).unwrap_or_else(|e| panic!("{e:?}"));
    let last: Vec<&str> = song.midi.iter().rev().take(4).rev().map(|m| m.target.as_str()).collect();
    assert_eq!(last, ["hold.floor", "mute.fig", "latch.floor", "hold.fig"]);
    assert!(song.midi.iter().rev().take(4).all(|m| m.variant.is_none()));
    // A trigger key does what a pad does, and a line can carry a whole
    // `play`: two patterns in turn, a transform on some loops.
    let keyed = with("key 60 > latch fig play five, three every 2 rev q=bar");
    let song = tatum_core::dsl::parse(&keyed).unwrap();
    assert_eq!(song.midi.last().unwrap().target, "latch.fig.play.five,.three.every.2.rev");
    assert!(SongEngine::from_source(&keyed).is_ok(), "{}", errors(&keyed));
}

/// `hold`: the variant while the pad is down, the track's own line again
/// when it comes up; each on a sixteenth, and never the same one.
#[test]
fn a_held_variant_lasts_while_the_pad_is_down() {
    let mut s = Session::new(SONG);
    s.run(4.4 * STEP, |_, _| {});
    assert_eq!(s.plays(), "low");
    s.pad(36, 100);
    assert_eq!(s.plays(), "low", "a quantized press acted before its line");
    let c = s.changes(8.6 * STEP);
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].1 == "five" && on(c[0].0, 5.0 * STEP), "{c:?}");
    s.pad(36, 0);
    let c = s.changes(12.0 * STEP);
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].1 == "low" && on(c[0].0, 9.0 * STEP), "{c:?}");
    // A tap lasts a division: the release waits for the line after the press.
    s.run(12.4 * STEP, |_, _| {});
    s.tap(36);
    let c = s.changes(16.0 * STEP);
    assert_eq!(c.len(), 2, "{c:?}");
    assert!(on(c[0].0, 13.0 * STEP) && on(c[1].0, 14.0 * STEP), "{c:?}");
}

/// `latch`: on with one hit, off with the next; another pad's variant of
/// the same kind takes its place; a transform goes on top of either.
#[test]
fn a_latched_variant_stays_and_another_replaces_it() {
    let mut s = Session::new(SONG);
    s.run(2.4 * STEP, |_, _| {});
    s.tap(37);
    s.run(8.0 * STEP, |_, _| {});
    assert_eq!(s.plays(), "five", "the pad came up and the variant went with it");
    assert_eq!(s.planner.varied(), [(String::from("fig"), String::from("five"))]);
    // Another pattern: it replaces the first, it does not join it.
    s.tap(38);
    s.run(10.0 * STEP, |_, _| {});
    assert_eq!(s.plays(), "three");
    // A transform is another kind: it goes on top.
    s.tap(39);
    assert_eq!(s.plays(), "three + octave 1", "the unquantized pad waited");
    assert_eq!(s.planner.varied(), [(String::from("fig"), String::from("three octave 1"))]);
    // The pattern's pad again: the track's own pattern, the transform still on.
    s.tap(38);
    s.run(12.0 * STEP, |_, _| {});
    assert_eq!(s.plays(), "octave 1");
    s.tap(39);
    assert_eq!(s.plays(), "low");
    assert!(s.planner.varied().is_empty());
    // A held pad over a latched one: the held one while it is down, the
    // latched one again after.
    s.tap(38);
    s.run(14.0 * STEP, |_, _| {});
    s.pad(36, 100);
    s.run(16.0 * STEP, |_, _| {});
    assert_eq!(s.plays(), "five");
    s.pad(42, 100);
    assert_eq!(s.plays(), "five + octave 1");
    s.pad(36, 0);
    s.run(18.0 * STEP, |_, _| {});
    assert_eq!(s.plays(), "three + octave 1");
    s.pad(42, 0);
    assert_eq!(s.plays(), "three");
}

/// What the variant sounds like: the track's instrument and chain, the
/// other pattern's notes. An octave up is the same figure twice as high.
#[test]
fn the_variant_is_heard() {
    // The note the engine holds, a step after each of a bar's lines.
    let notes = |s: &mut Session, from: f64| -> Vec<Option<u8>> {
        let mut seen = Vec::new();
        for k in 0..16 {
            s.run(from + (k as f64 + 0.3) * STEP, |_, _| {});
            seen.push(s.engine().track_note(0));
        }
        seen
    };
    let mut s = Session::new(SONG);
    let low = notes(&mut s, 0.0);
    assert_eq!(&low[..4], [Some(36), None, Some(36), None]);
    s.tap(39);
    let up = notes(&mut s, BAR);
    assert_eq!(&up[..4], [Some(48), None, Some(48), None], "an octave up");
    s.tap(39);
    s.tap(38);
    s.run(2.0 * BAR, |_, _| {});
    // `three` is twelve steps long: the track keeps its place in time, so
    // bar 2 starts on step 32 of it, which is step 8 of the pattern.
    let three = notes(&mut s, 2.0 * BAR);
    assert_eq!(&three[..5], [None, Some(43), Some(43), None, Some(43)], "{three:?}");
    assert!(rms(&s.out[(2.0 * BAR) as usize..]) > 0.01, "the variant is silent");
}

/// When it lands: at once without `q=`, on the line of its grid with it.
/// The track is never restarted: it reads the new pattern at the step it
/// would be on had it played it from the start.
#[test]
fn a_switch_lands_on_its_line_and_keeps_the_tracks_place() {
    let mut s = Session::new(SONG);
    s.run(1.5 * BAR, |_, _| {});
    s.tap(40);
    let c = s.changes(3.0 * BAR);
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(
        c[0].1 == "slow 2" && on(c[0].0, 2.0 * BAR),
        "a bar-quantized switch landed at {c:?}, bar 2 is {}",
        2.0 * BAR
    );
    // Bar 3, a step and a half in: step 49 of the song is sounding, which
    // is step 17 of a pattern twice as long.
    s.run(3.0 * BAR + 1.5 * STEP, |_, _| {});
    assert_eq!(s.engine().track_step(0), 17, "the track was restarted, or lost its place");
    s.tap(40);
    s.run(4.0 * BAR + 0.5 * STEP, |_, _| {});
    assert_eq!((s.plays().as_str(), s.engine().track_step(0)), ("low", 0));

    // Two pads of the same kind hit before one line: the second, whatever
    // order the player finds them in.
    for (first, second, lands) in [(43, 44, "five"), (44, 43, "three")] {
        let mut s = Session::new(SONG);
        s.run(0.4 * BAR, |_, _| {});
        // Something else waiting for an earlier line, so the queue has a gap.
        s.run(0.53 * BAR, |_, _| {});
        s.tap(45);
        s.tap(first);
        assert_eq!(s.player.waiting_pads(), 3);
        s.run(0.7 * BAR, |_, _| {});
        s.tap(second);
        assert_eq!(s.player.waiting_pads(), 1, "the second word on the line took the first one's place");
        let c = s.changes(1.5 * BAR);
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(c[0].1 == lands && on(c[0].0, BAR), "{c:?}");
    }
}

const HELD: &str = r#"
tempo 120
module bass voice { cutoff 0.5 sustain 1.0 attack 2ms release 30ms }
pattern long { C2 ..*15 }
pattern tied { D2 ..*15 }
pattern rest { -*16 }
pattern busy { - - - - - - - - E2 - E2 - E2 - E2 - }
track fig { play long using voice level 0.6 out > master }
midi {
    pad 36 > latch fig play tied q=1/16
    pad 37 > latch fig play rest q=1/16
    pad 38 > latch fig play busy q=1/16
    pad 39 > latch fig play rest
}
"#;

/// A note sounding when the switch lands ends as a note ends: released, on
/// its envelope. It is not cut, it does not ring on, and a tie in the new
/// pattern does not keep it: that tie holds a note that never started.
#[test]
fn a_note_held_across_the_switch_ends_cleanly() {
    // The steady note, for what its wave does from one sample to the next.
    let mut plain = Session::new(HELD);
    plain.run(BAR, |_, _| {});
    let steady = jump(&plain.out[(0.25 * BAR) as usize..]);
    assert!(steady > 0.0);

    for (pad, what) in
        [(36, "a pattern of ties"), (37, "a pattern of rests"), (38, "rests, then notes"), (39, "at once")]
    {
        let mut s = Session::new(HELD);
        s.run(4.4 * STEP, |_, _| {});
        assert_eq!(s.engine().track_note(0), Some(36));
        s.tap(pad);
        // Unquantized, mid-step: the note goes on to the next step, where
        // the new pattern has a rest for it.
        s.run(5.0 * STEP + 64.0, |_, _| {});
        assert_eq!(s.engine().track_note(0), None, "{what}: the old note is still held after the line");
        s.run(BAR, |_, _| {});
        let after = &s.out[(4.4 * STEP) as usize..(7.9 * STEP) as usize];
        // No click: the release is no rougher than the note was.
        assert!(jump(after) <= steady * 1.5, "{what}: a step of {} against {steady} in the steady note", jump(after));
        // No stuck note: silent well before the bar ends (or, with `busy`,
        // before its first note at step 8).
        let quiet = &s.out[(6.5 * STEP) as usize..(7.9 * STEP) as usize];
        assert!(rms(quiet) < 1e-4, "{what}: still sounding a step and a half after the line: {}", rms(quiet));
        if pad == 38 {
            assert!(rms(&s.out[(8.2 * STEP) as usize..(9.0 * STEP) as usize]) > 0.01, "the new pattern's notes");
        }
        // The next bar is the new pattern's own: `tied` holds its D2 from
        // the one, the others hold nothing at the end of it.
        s.run(2.0 * BAR - 0.05 * STEP, |_, _| {});
        assert_eq!(s.engine().track_note(0), (pad == 36).then_some(38), "{what}");
    }
}

/// A save while a variant is latched. The variant's pattern edited: it
/// plays the edit. An edit elsewhere: it stays on. Its line and pattern
/// removed: the track plays what is written, and the latch is forgotten.
/// A text that still asks for a pattern that is gone does not compile, and
/// what plays goes on.
#[test]
fn a_save_under_a_latched_variant() {
    let mut s = Session::new(SONG);
    s.run(0.4 * BAR, |_, _| {});
    s.tap(37);
    s.run(0.9 * BAR, |_, _| {});
    assert_eq!(s.plays(), "five");

    // A value edit, on the fast path.
    s.save(&SONG.replace("level 0.6", "level 0.5"));
    assert_eq!(s.player.swaps(), 0);
    s.run(1.1 * BAR, |_, _| {});
    assert_eq!(s.plays(), "five");

    // An edit to the variant's pattern: a new engine on the bar line, the
    // variant still on, with the new notes.
    let edited = SONG.replace("pattern five  { E2", "pattern five  { A2");
    s.save(&edited);
    s.run(2.0 * BAR + 0.3 * STEP, |_, _| {});
    assert_eq!((s.player.swaps(), s.plays().as_str()), (1, "five"));
    assert_eq!(s.engine().track_note(0), Some(45), "step 32 of the edited `five` is its A2");

    // The pattern renamed under a pad that still names it: refused.
    let renamed = edited.replace("pattern five ", "pattern cinco ");
    let err = s.planner.plan(&renamed, s.player.generation()).err().expect("a pad names a pattern that is gone");
    assert!(format!("{err:?}").contains("no pattern named 'five'"), "{err:?}");
    s.run(2.5 * BAR, |_, _| {});
    assert_eq!(s.plays(), "five");

    // The pattern and its pads removed: back to what is written, on the line.
    let gone: String = edited.lines().filter(|l| !l.contains("five")).map(|l| format!("{l}\n")).collect();
    s.save(&gone);
    let c = s.changes(3.5 * BAR);
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].1 == "low" && on(c[0].0, 3.0 * BAR), "{c:?}");
    assert!(s.planner.varied().is_empty());
    assert!(rms(&s.out[(3.0 * BAR) as usize..]) > 0.01, "the track went silent");
    // Put back, it is not on again by itself.
    s.save(&edited);
    s.run(4.5 * BAR, |_, _| {});
    assert_eq!(s.plays(), "low");

    // The track itself removed, with a variant on it and a pad of it held.
    s.tap(38);
    s.pad(36, 100);
    s.run(5.0 * BAR, |_, _| {});
    assert_eq!(s.plays(), "five");
    let trackless: String = edited.lines().filter(|l| !l.contains("fig")).map(|l| format!("{l}\n")).collect();
    s.save(&trackless);
    s.run(6.5 * BAR, |_, _| {});
    assert_eq!(s.engine().track_count(), 1);
    assert_eq!(s.engine().track_variant(0), None, "the floor took the figure's variant");
    assert!(s.planner.pad(36, 0, s.player.generation()).is_none(), "the pad's line is gone");
}

/// An index the engine does not have is refused, wherever it comes from: a
/// plan made against another engine, a front end that is not the planner.
#[test]
fn an_index_that_is_not_there_is_refused() {
    let mut e = SongEngine::from_source(SONG).unwrap();
    e.start();
    let written = e.track_pattern(0);
    for id in [u16::MAX, 9999, 2] {
        for put in [true, false] {
            e.hold(FastOp::TrackLatch { track: 0, put, id: Some(id) });
            assert_eq!((e.track_pattern(0), e.track_variant(0)), (written, None), "{put} {id}");
            e.hold(FastOp::TrackHeld { track: 0, pad: 200, put, id, seq: 7, on: true });
            assert_eq!((e.track_pattern(0), e.track_variant(0)), (written, None), "{put} {id}");
        }
    }
    // More pads down than the track keeps count of, and tracks that are not there.
    for pad in 0..40u8 {
        e.hold(FastOp::TrackHeld {
            track: 0,
            pad,
            put: pad % 2 == 0,
            id: 9000 + pad as u16,
            seq: pad as u32,
            on: true,
        });
    }
    assert_eq!((e.track_pattern(0), e.track_variant(0)), (written, None));
    e.hold(FastOp::TrackLatch { track: 99, put: true, id: Some(0) });
    e.hold(FastOp::TrackLatch { track: usize::MAX, put: false, id: None });
    e.hold(FastOp::TrackHeld { track: usize::MAX, pad: 0, put: true, id: 0, seq: 0, on: false });
    let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
    for _ in 0..200 {
        e.process_block_stereo(&mut l, &mut r);
    }
    assert_eq!(e.track_pattern(0), written);
}

/// `latch <track>`: the track is out until the pad is hit, in until it is
/// hit again, each on the pad's line.
#[test]
fn a_latch_brings_a_track_in_from_silent() {
    let song = tatum_core::dsl::parse(SONG).unwrap();
    assert_eq!(tatum_core::midi::held_out(&song), ["floor"], "what a session measures its level without");
    let mut s = Session::new(SONG);
    let muted = |s: &Session| s.engine().track_muted(1);
    assert!(muted(&s), "the floor is in before its pad");
    assert_eq!(s.planner.waiting_for_pads(), ["floor"]);
    s.run(0.5 * BAR, |_, _| {});
    s.tap(41);
    assert!(muted(&s), "a bar-quantized latch acted before the line");
    let mut flips = Vec::new();
    let mut last = true;
    let mut watch = |at: usize, e: &SongEngine| {
        if e.track_muted(1) != last {
            last = !last;
            flips.push(at);
        }
    };
    s.run(2.5 * BAR, &mut watch);
    assert!(s.planner.waiting_for_pads().is_empty());
    s.tap(41);
    s.run(4.0 * BAR, &mut watch);
    assert_eq!(flips.len(), 2, "{flips:?}");
    assert!(on(flips[0], BAR) && on(flips[1], 3.0 * BAR), "{flips:?}");
    // Heard: nothing of the kick in bar 0, the kick in bar 2, nothing in bar 3.
    let solo = SONG.replace("level 0.6", "level 0");
    let mut s = Session::new(&solo);
    s.run(0.5 * BAR, |_, _| {});
    s.tap(41);
    s.run(2.5 * BAR, |_, _| {});
    s.tap(41);
    s.run(4.0 * BAR, |_, _| {});
    let bar = |b: usize| rms(&s.out[b * BAR as usize..(b + 1) * BAR as usize]);
    // (Bar 3 has the first milliseconds of its kick in it: a mute is a
    // fader that takes 3 ms, as it always has.)
    assert!(bar(0) < 1e-5 && bar(2) > 0.02 && bar(3) < bar(2) * 0.25, "{} {} {}", bar(0), bar(2), bar(3));
    // A save that rebuilds the engine keeps the track in.
    let mut s = Session::new(SONG);
    s.tap(41);
    s.run(1.5 * BAR, |_, _| {});
    assert!(!muted(&s));
    s.save(&format!("{SONG}pattern unused {{ C3 - - - }}\n"));
    s.run(2.5 * BAR, |_, _| {});
    assert_eq!((s.player.swaps(), muted(&s)), (1, false));
}

const SCENES: &str = r#"
tempo 120
module bass voice { cutoff 0.9 sustain 1.0 }
pattern low  { C2 - C2 - C2 - C2 - C2 - C2 - C2 - C2 - }
pattern high { C3 - C3 - C3 - C3 - C3 - C3 - C3 - C3 - }
pattern five { E2 - E2 - - E2 - E2 - - E2 - E2 - - E2 - E2 - - }
track fig { play low every 2 rev using voice level 0.6 out > master }
scene a { track fig { play low using voice } }
scene b { track fig { play high using voice } }
arrange { a x2  b x2  a x2 }
midi {
    pad 36 > latch fig play five
    pad 37 > latch fig play five, low sometimes 50% rev
}
"#;

/// A scene that starts does not take the variant off, and letting go of it
/// gives the track what the scene playing writes.
#[test]
fn a_variant_stays_on_across_a_scene_line() {
    let mut e = SongEngine::from_source(SCENES).unwrap();
    e.start();
    let (five, id) = e
        .variants()
        .iter()
        .find(|v| v.play.as_deref() == Some("five"))
        .map(|v| (Some((v.pattern_idx, v.plan)), v.put))
        .expect("compiled");
    let (mut l, mut r) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
    let mut run = |e: &mut SongEngine, bars: f64| {
        for _ in 0..(bars * BAR / CHUNK as f64) as usize {
            e.process_block_stereo(&mut l, &mut r);
        }
    };
    run(&mut e, 0.5);
    let scene_a = e.track_pattern(0);
    e.hold(FastOp::TrackLatch { track: 0, put: true, id });
    run(&mut e, 2.0);
    assert_eq!(Some(e.track_pattern(0)), five.map(|f| f.0), "scene b took the variant off");
    e.hold(FastOp::TrackLatch { track: 0, put: true, id: None });
    let scene_b = e.track_pattern(0);
    assert_ne!(scene_b, scene_a, "let go in scene b, the track plays scene a's pattern");
    run(&mut e, 2.0);
    assert_eq!(e.track_pattern(0), scene_a);

    // A variant whose loops differ plays one of its own patterns, and lets
    // go to the written one.
    let mut s = Session::new(SCENES);
    s.run(0.5 * BAR, |_, _| {});
    s.tap(37);
    let (pattern, plan) = s.engine().track_variant(0).expect("on");
    assert!(plan.is_some(), "`sometimes` needs a plan");
    let mut seen = vec![pattern];
    s.run(8.0 * BAR, |_, e| {
        if e.running() && !seen.contains(&e.track_pattern(0)) {
            seen.push(e.track_pattern(0));
        }
    });
    assert!(seen.len() >= 2 && !seen.contains(&scene_a), "{seen:?}");
}

/// A file whose pads are never hit plays what the file without them plays,
/// to the sample, and a song with no such line compiles to nothing new.
#[test]
fn a_song_that_does_not_use_them_is_untouched() {
    let render = |src: &str| {
        let mut s = Session::new(src);
        s.run(4.0 * BAR, |_, _| {});
        s.out
    };
    let bare: String =
        SONG.lines().filter(|l| !(l.contains(" fig ") && l.contains("pad"))).map(|l| format!("{l}\n")).collect();
    assert!(bare.contains("latch floor") && !bare.contains("latch fig"));
    assert!(render(SONG) == render(&bare), "the lines alone changed the sound");
    let compiled = tatum_core::dsl::compiler::compile(&tatum_core::dsl::parse(&bare).unwrap()).unwrap();
    assert!(compiled.variants.is_empty());
    assert_eq!(compiled.patterns.len(), 4);
    // And on again, off again, is where it never left.
    let mut s = Session::new(SONG);
    s.run(0.4 * BAR, |_, _| {});
    s.tap(38);
    s.run(1.4 * BAR, |_, _| {});
    s.tap(38);
    s.run(4.0 * BAR, |_, _| {});
    let plain = render(SONG);
    let from = (2.0 * BAR) as usize;
    assert!(s.out[from..] == plain[from..], "back from the variant, the figure is not where it would have been");
}

/// `pad 47 > perform raga`: a pad names a performance scene, for whoever
/// runs the session to call as the scene's own key would.
#[test]
fn a_pad_names_a_performance_scene() {
    let rig = format!(
        "{SONG}perform drop {{\n  set fig level 0.2\n}}\nperform raga {{\n  set fig level 0.4\n}}\n\
         midi {{\n  zone triggers 36..47\n  pad 47 > perform raga\n  key 40 > perform drop\n}}\n"
    );
    let mut s = Session::new(&rig);
    assert_eq!(s.planner.pad_scene(47, false).as_deref(), Some("raga"));
    assert_eq!(s.planner.pad_scene(40, true).as_deref(), Some("drop"));
    assert_eq!((s.planner.pad_scene(47, true), s.planner.pad_scene(36, false)), (None, None));
    // The planner plans nothing for it: the scene is the caller's to call.
    assert!(s.planner.pad(47, 100, s.player.generation()).is_some_and(|p| p.is_empty()));
    let line = rig.lines().count() + 2;
    for (pad, says) in [
        (
            "pad 46 > perform rega",
            format!("line {line}: midi: pad 46 > perform rega: no `perform` scene named 'rega'. Did you mean 'raga'?"),
        ),
        ("pad 46 > perform raga q=bar", String::from("`perform` keeps its own time")),
    ] {
        let err = errors(&format!("{rig}midi {{\n  {pad}\n}}\n"));
        assert!(err.contains(&says), "{pad}: {err}");
    }
}

/// A pattern only a pad plays is not an unused one.
#[test]
fn a_pattern_a_pad_plays_is_not_unused() {
    let warned = |src: &str| -> Vec<String> {
        let song = tatum_core::dsl::parse(src).unwrap();
        tatum_core::dsl::lint::lint_song(&song)
            .into_iter()
            .filter(|w| w.code == "unused_pattern")
            .map(|w| w.message)
            .collect()
    };
    assert!(warned(SONG).is_empty(), "{:?}", warned(SONG));
    let bare: String = SONG.lines().filter(|l| !l.contains("five")).map(|l| format!("{l}\n")).collect();
    let bare = format!("{bare}pattern five {{ E2 - - - }}\n");
    assert!(warned(&bare).iter().any(|m| m.contains("five")), "{:?}", warned(&bare));
}

/// A loop of bars goes back in time, not back to what the track played when
/// the loop began: a variant put in, or taken off, while it loops stays so.
#[test]
fn a_loop_of_bars_keeps_what_the_pad_chose() {
    let mut s = Session::new(SONG);
    s.run(1.2 * BAR, |_, _| {});
    let g = s.player.generation();
    s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopIn });
    s.run(1.6 * BAR, |_, _| {});
    s.tap(39);
    assert_eq!(s.plays(), "octave 1");
    s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopOut { bars: 1 } });
    // Through three passes of the loop: still the variant, on the loop's steps.
    let mut seen = Vec::new();
    s.run(4.5 * BAR, |_, e| {
        if !seen.contains(&plays(e)) {
            seen.push(plays(e));
        }
    });
    assert_eq!(seen, ["octave 1"]);
    assert_eq!(s.engine().track_note(0), Some(48));
    s.tap(39);
    s.run(6.5 * BAR, |_, _| {});
    assert_eq!((s.plays().as_str(), s.engine().track_note(0)), ("low", Some(36)));
}

/// The planner's and the engine's word on what `fig` plays, in one form.
fn agree(s: &Session) -> (String, String) {
    let (play, with) = s.planner.track_plays("fig");
    let said: Vec<String> = [play, with].into_iter().flatten().collect();
    (if said.is_empty() { String::from("low") } else { said.join(" + ") }, s.plays())
}

const GRIDS: &str = r#"
tempo 120
module bass voice { cutoff 0.9 sustain 1.0 attack 2ms release 20ms }
pattern low   { C2 - C2 - C2 - C2 - C2 - C2 - C2 - C2 - }
pattern five  { E2 - E2 - - E2 - E2 - - E2 - E2 - - E2 - E2 - - }
pattern three { G2 G2 - G2 G2 - G2 G2 - G2 G2 - }
track fig   { play low using voice level 0.6 out > master }
midi {
    pad 36 > hold fig play five q=1/16
    pad 37 > latch fig play five q=1/16
    pad 38 > latch fig play three q=1/16
    pad 39 > latch fig octave 1
    pad 40 > latch fig slow 2 q=beat
    pad 43 > latch fig play three q=bar
    pad 46 > hold fig play five q=bar
    pad 47 > latch fig octave 1 q=1/16
    pad 48 > hold fig slow 2
    pad 49 > hold fig play three q=beat
}
"#;

/// Two pads of one track on different grids. Each lands on its own line with
/// what that pad asks for, and what the track plays is put together there:
/// a pad hit earlier for a later line does not undo one hit after it, and
/// the screen and the engine say the same thing. (Each press used to carry
/// the track's whole state as it was when hit, and the last to land won.)
#[test]
fn pads_on_different_grids_land_as_the_hand_left_them() {
    let at = |s: &mut Session, bars: f64| s.run(bars * BAR, |_, _| {});
    // `three` for the bar line, then `five` for the next sixteenth: `five`,
    // and the bar line does not bring `three` back.
    let mut s = Session::new(GRIDS);
    at(&mut s, 1.3);
    s.tap(43);
    at(&mut s, 1.52);
    s.tap(37);
    let c = s.changes(4.0 * BAR);
    assert_eq!(c.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["five"], "{c:?}");
    assert!(on(c[0].0, 1.5 * BAR + STEP), "{c:?}");
    assert_eq!(agree(&s), (String::from("five"), String::from("five")));

    // `three` for the bar line, an octave for the next sixteenth: the octave
    // on what plays then, `three` under it from its own line, both to stay.
    let mut s = Session::new(GRIDS);
    at(&mut s, 1.3);
    s.tap(43);
    at(&mut s, 1.52);
    s.tap(47);
    let c = s.changes(4.0 * BAR);
    assert_eq!(c.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["octave 1", "three + octave 1"], "{c:?}");
    assert!(on(c[0].0, 1.5 * BAR + STEP) && on(c[1].0, 2.0 * BAR), "{c:?}");
    assert_eq!(agree(&s).0, "three + octave 1");

    // A `hold` tapped, then a `latch` hit in the same sixteenth: the tap's
    // release, a division later, lets go of the tap and of nothing else.
    let mut s = Session::new(GRIDS);
    at(&mut s, 1.52);
    s.pad(36, 100);
    at(&mut s, 1.53);
    s.pad(36, 0);
    at(&mut s, 1.54);
    s.tap(38);
    at(&mut s, 4.0);
    assert_eq!(agree(&s), (String::from("three"), String::from("three")));

    // A `hold` for the bar line let go before it (so on for bar 2), and an
    // unquantized octave latched in bar 2: `five` until bar 3, the octave
    // through it and after.
    let mut s = Session::new(GRIDS);
    at(&mut s, 1.4);
    s.pad(46, 100);
    at(&mut s, 1.5);
    s.pad(46, 0);
    at(&mut s, 2.5);
    s.tap(39);
    assert_eq!(s.plays(), "five + octave 1", "the octave took the held `five` off");
    let c = s.changes(5.0 * BAR);
    assert_eq!(c.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["octave 1"], "{c:?}");
    assert!(on(c[0].0, 3.0 * BAR), "`five` was let go at {c:?}, its line is bar 3");

    // The same `hold` still down, the octave hit before its line: the octave
    // at once on what plays, `five` from bar 2, the octave still there.
    let mut s = Session::new(GRIDS);
    at(&mut s, 1.3);
    s.pad(46, 100);
    at(&mut s, 1.5);
    s.tap(39);
    assert_eq!(s.plays(), "octave 1", "`five` came in before its bar line");
    let c = s.changes(3.5 * BAR);
    assert_eq!(c.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["five + octave 1"], "{c:?}");
    assert!(on(c[0].0, 2.0 * BAR), "{c:?}");
    assert_eq!(agree(&s).0, "five + octave 1");
    s.pad(46, 0);
    at(&mut s, 5.0);
    assert_eq!(agree(&s), (String::from("octave 1"), String::from("octave 1")));

    // Two `hold` pads of one kind on different grids: the one pressed last,
    // whichever line comes first, and the other again when it is let go.
    let mut s = Session::new(GRIDS);
    at(&mut s, 1.3);
    s.pad(46, 100);
    at(&mut s, 1.6);
    s.pad(49, 100);
    at(&mut s, 2.5);
    assert_eq!(agree(&s), (String::from("three"), String::from("three")));
    s.pad(49, 0);
    at(&mut s, 3.5);
    assert_eq!(agree(&s), (String::from("five"), String::from("five")));
}

/// Random sessions on pads of every grid: presses, releases, taps, saves
/// that rebuild the engine, loops of bars. After three quiet bars the
/// engine plays what the planner (and so the screen) says, every time.
#[test]
fn the_planner_and_the_engine_agree_after_any_session() {
    const PADS: [u8; 10] = [36, 37, 38, 39, 40, 43, 46, 47, 48, 49];
    let mut disagreed = Vec::new();
    for round in 0..60u32 {
        let mut seed = 0x9e37_79b9u32.wrapping_mul(round + 1) | 1;
        let mut rand = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % n
        };
        let mut s = Session::new(GRIDS);
        s.chunk = 256;
        let mut down: Vec<u8> = Vec::new();
        let mut text = String::from(GRIDS);
        let mut now = 0.0;
        for _ in 0..(12 + rand(30)) {
            // Close together as often as not: within a sixteenth, a beat, a bar.
            now += [0.004, 0.02, 0.06, 0.25, 0.7, 1.3][rand(6) as usize] * (0.3 + rand(100) as f64 / 100.0);
            s.run(now * BAR, |_, _| {});
            let g = s.player.generation();
            match rand(20) {
                0 => {
                    // A save that rebuilds the engine, on the next bar line.
                    text = if text.contains("unused") {
                        String::from(GRIDS)
                    } else {
                        format!("{GRIDS}pattern unused {{ C3 - - - }}\n")
                    };
                    s.save(&text);
                }
                1 => s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopIn }).pipe(),
                2 => {
                    s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopOut { bars: 1 } }).pipe()
                }
                3 => s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopExit }).pipe(),
                k => {
                    let pad = PADS[rand(PADS.len() as u32) as usize];
                    match (k % 3, down.iter().position(|d| *d == pad)) {
                        (_, Some(i)) => {
                            down.remove(i);
                            s.pad(pad, 0);
                        }
                        (0, None) => s.tap(pad),
                        (_, None) => {
                            down.push(pad);
                            s.pad(pad, 100);
                        }
                    }
                }
            }
        }
        // Half the rounds end with whatever is held still held.
        if round % 2 == 0 {
            for pad in down.drain(..) {
                s.pad(pad, 0);
            }
        }
        let g = s.player.generation();
        s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopExit });
        s.run((now + 3.2) * BAR, |_, _| {});
        let (planner, engine) = agree(&s);
        if planner != engine {
            disagreed.push(format!("round {round}: the planner says {planner}, the engine plays {engine}"));
        }
        assert_eq!(s.player.waiting_pads(), 0, "round {round}: something still waits for a line");
    }
    assert!(disagreed.is_empty(), "{} of 60 sessions:\n{}", disagreed.len(), disagreed.join("\n"));
}

/// So a match arm can be a statement.
trait Pipe {
    fn pipe(self);
}
impl<T> Pipe for T {
    fn pipe(self) {}
}

const UNEQUAL: &str = r#"
tempo 120
module bass voice { cutoff 0.9 sustain 1.0 attack 2ms release 20ms }
pattern a    { C2 - C2 - C2 - C2 - C2 - C2 - C2 - C2 - }
pattern b    { E2 E2 - - G2 G2 - - }
pattern five { A2 - A2 - - A2 - A2 - - }
track fig { play a, b using voice level 0.6 out > master }
midi {
    pad 36 > hold fig play five
    pad 37 > latch fig octave 1
}
"#;

/// A track whose `play` takes patterns of different lengths in turn goes on
/// counting its loops while a pad has it play something else, and comes back
/// where it would be: the same samples as the session nobody touched. (It
/// used to come back with its loops counted as if all were as long as the
/// first, 8 steps out for good.) A loop of bars keeps that count too.
#[test]
fn a_line_of_unequal_patterns_comes_back_where_it_would_be() {
    let mut plain = Session::new(UNEQUAL);
    plain.run(8.0 * BAR, |_, _| {});
    let mut s = Session::new(UNEQUAL);
    s.run(2.4 * BAR, |_, _| {});
    s.pad(36, 100);
    s.run(2.6 * BAR, |_, _| {});
    assert_eq!(s.plays(), "five");
    s.pad(36, 0);
    s.run(8.0 * BAR, |_, _| {});
    let from = (4.0 * BAR) as usize;
    assert!(s.out[from..] == plain.out[from..], "the track came back out of step with itself");
    // The same through a transform latched over two loops and taken off.
    let mut s = Session::new(UNEQUAL);
    s.run(1.1 * BAR, |_, _| {});
    s.tap(37);
    s.run(3.9 * BAR, |_, _| {});
    s.tap(37);
    s.run(8.0 * BAR, |_, _| {});
    let from = (5.5 * BAR) as usize;
    assert!(s.out[from..] == plain.out[from..], "after a transform, out of step");

    // A loop of bars, a pad pressed and let go inside it: every pass of the
    // loop after that is the pass of the loop nobody touched.
    let looped = |pad: bool| {
        let mut s = Session::new(UNEQUAL);
        // From bar 2, where the line is half way through an `a` it began
        // on step 24: nothing a division by one length would find.
        s.run(2.2 * BAR, |_, _| {});
        let g = s.player.generation();
        s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopIn });
        s.run(3.2 * BAR, |_, _| {});
        s.player.apply(tatum_core::live::Plan::Control { base: g, op: FastOp::LoopOut { bars: 2 } });
        s.run(4.3 * BAR, |_, _| {});
        if pad {
            s.pad(36, 100);
            s.run(4.6 * BAR, |_, _| {});
            s.pad(36, 0);
        }
        s.run(12.0 * BAR, |_, _| {});
        s.out
    };
    let (touched, untouched) = (looped(true), looped(false));
    let from = (8.0 * BAR) as usize;
    assert!(touched[from..] == untouched[from..], "the loop's passes differ after a pad inside it");
}

/// `hold <track>` and `latch <track>` on one track: either lets it in.
#[test]
fn a_hold_lets_a_track_in_past_its_latch() {
    let rig = SONG.replace("pad 45 > mute floor q=1/16", "pad 45 > hold floor");
    let mut s = Session::new(&rig);
    let muted = |s: &Session| s.engine().track_muted(1);
    assert!(muted(&s));
    s.pad(45, 100);
    assert!(!muted(&s), "the `hold` pad is down and the track is still out");
    s.pad(45, 0);
    assert!(muted(&s));
    // Latched in, the `hold` pad coming up does not take it out.
    s.tap(41);
    s.run(1.1 * BAR, |_, _| {});
    s.pad(45, 100);
    s.pad(45, 0);
    assert!(!muted(&s));
}

/// A save while a variant is on: the count of the written line's loops goes
/// over to the new engine with the rest, so the track still comes back where
/// it would be. (The new engine used to start that count from nothing, and
/// a `play a, b` of 16 and 8 steps came back 8 steps behind for good.)
#[test]
fn a_save_under_a_variant_keeps_the_written_lines_count() {
    let saved = format!("{UNEQUAL}pattern unused {{ C3 - - - }}\n");
    let session = |pad: bool| {
        let mut s = Session::new(UNEQUAL);
        s.run(2.4 * BAR, |_, _| {});
        if pad {
            s.pad(36, 100);
        }
        s.run(2.5 * BAR, |_, _| {});
        s.save(&saved);
        s.run(4.6 * BAR, |_, _| {});
        assert_eq!((s.player.swaps(), s.plays().as_str()), (1, if pad { "five" } else { "low" }));
        if pad {
            s.pad(36, 0);
        }
        s.run(10.0 * BAR, |_, _| {});
        s.out
    };
    let (touched, untouched) = (session(true), session(false));
    let from = (6.0 * BAR) as usize;
    assert!(touched[from..] == untouched[from..], "after a save under the pad, the track came back out of step");
}
