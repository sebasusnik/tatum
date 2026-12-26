//! `use "rig.synth"` on a disk: the core resolves includes over a
//! [`Files`] (`tatum_core::include`), and this is that over `std::fs`, with
//! the paths back as `PathBuf`s for the watcher and the editors.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tatum_core::include::Files;
use tatum_core::song_engine::DslError;

/// The disk, as the core reads files.
pub struct Disk;

impl Files for Disk {
    fn read(&self, path: &str) -> Option<String> {
        fs::read_to_string(path).ok()
    }
}

pub struct Source {
    /// The combined text the core parses.
    pub text: String,
    /// Files in the order they were first opened; index 0 is the root.
    pub files: Vec<PathBuf>,
    inner: tatum_core::include::Source,
}

impl Source {
    pub fn load(path: &Path) -> Result<Source, String> {
        let inner = tatum_core::include::Source::load(&path.to_string_lossy(), &Disk)?;
        Ok(Source { text: inner.text.clone(), files: inner.files.iter().map(PathBuf::from).collect(), inner })
    }

    /// Where a 1-based line of the combined text came from.
    pub fn locate(&self, combined_line: usize) -> (&Path, usize) {
        let (file, line) = self.inner.locate(combined_line);
        let i = self.inner.files.iter().position(|f| f == file).unwrap_or(0);
        (&self.files[i], line)
    }

    /// Newest modification time across every file involved.
    pub fn newest_mtime(&self) -> Option<SystemTime> {
        self.files.iter().filter_map(|f| fs::metadata(f).ok()?.modified().ok()).max()
    }

    pub fn print_errors(&self, err: &DslError) {
        for line in self.error_lines(err) {
            eprintln!("{}", line);
        }
    }

    /// The errors as `print_errors` writes them, one line each.
    pub fn error_lines(&self, err: &DslError) -> Vec<String> {
        self.inner.error_lines(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_on_disk_is_read_through_its_uses() {
        let dir = std::env::temp_dir().join(format!("tatum-use-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("rig.synth"), "module beats kit { kick_level 1.0 }\n").unwrap();
        let perf = dir.join("perf.synth");
        fs::write(&perf, "tempo 120\nuse \"rig.synth\"\n").unwrap();
        let src = Source::load(&perf).unwrap();
        assert_eq!(src.text, "tempo 120\nmodule beats kit { kick_level 1.0 }\n");
        assert_eq!(src.files.len(), 2);
        assert!(src.locate(2).0.ends_with("rig.synth"));
        assert!(src.newest_mtime().is_some());
        let err = Source::load(&dir.join("nope.synth")).err().expect("must fail");
        assert!(err.starts_with("cannot read"), "{}", err);
    }
}

#[cfg(test)]
mod sounds_tests {
    use super::Source;
    use std::path::Path;

    /// `sounds/vintage_kit.synth` plays the sounds in the spirit of classic
    /// machines together, through `use`: every one of them is read from its
    /// own file, plays on its own track at a level of its own, and the five
    /// together stay under full scale on their way into the master.
    #[test]
    fn the_vintage_kit_plays_its_sounds_together() {
        let src = Source::load(Path::new("../sounds/vintage_kit.synth")).expect("every use resolves");
        let mut e = tatum_core::song_engine::SongEngine::from_source(&src.text).expect("compiles");
        let (l, r) = e.render(2);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        // Each track's meter is that sound alone, after its level and before
        // the master. The floors are a third of what each measures at
        // 44.1 kHz (kick 0.141, hat 0.0150, open 0.0094, bass 0.076, pad
        // 0.065) and a tenth for the hats, which a build at 22.05 kHz plays
        // 9.5 dB down: a sound gone silent fails here whatever the other
        // four do.
        let sounds = [
            ("kick", "boom", "kicks/boom.synth", 0.045),
            ("hat", "metal_closed", "hats/metal_closed.synth", 0.0015),
            ("open", "metal_open", "hats/metal_open.synth", 0.001),
            ("bass", "rubber", "bass/rubber.synth", 0.025),
            ("pad", "chorus_pad", "keys/chorus_pad.synth", 0.02),
        ];
        assert_eq!(e.track_count(), sounds.len());
        for (track, sound, file, floor) in sounds {
            assert!(src.files.iter().any(|f| f.ends_with(file)), "{file} is read");
            let t = (0..e.track_count()).find(|&t| e.track_name(t) == track).expect(track);
            let inst = e.track_instrument(t).map(|i| e.instrument_name(i));
            assert_eq!(inst, Some(sound), "track {track} plays {sound}");
            let (peak, rms) = (e.track_peak(t), e.track_rms(t));
            assert!(rms > floor, "{sound} plays: rms {rms}, floor {floor}");
            assert!(peak < 1.0, "{sound} alone stays under full scale: peak {peak}");
        }
        let (peak, _) = e.master_input_peak_rms();
        assert!(peak < 1.0, "the five together do not clip the mix: peak {peak} into the master");
    }

    /// `sounds/liquid_kit.synth` plays the liquid sounds together: each is
    /// read from its own file and sounds on its own track somewhere in the
    /// 24 bars (the pad's on a second one too, two octaves up: the sheen),
    /// nothing leaves full scale, and the piece is the same samples
    /// on every render, random sources and all.
    #[test]
    fn the_liquid_kit_plays_its_sounds_together() {
        let src = Source::load(Path::new("../sounds/liquid_kit.synth")).expect("every use resolves");
        let sounds = [
            ("bubbles", "bubbles", "liquid/bubbles.synth"),
            ("pad", "shoal", "liquid/shoal.synth"),
            ("sheen", "shoal", "liquid/shoal.synth"),
            ("bass", "tide", "liquid/tide.synth"),
            ("drop", "drop", "liquid/drop.synth"),
            ("bell", "glass", "liquid/glass.synth"),
        ];
        let play = |bars: u32| {
            let mut e = tatum_core::song_engine::SongEngine::from_source(&src.text).expect("compiles");
            let out = e.render(bars);
            (e, out)
        };
        // The last scene has all six tracks; the meters read the end of it.
        let (e, (l, r)) = play(24);
        assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() <= 1.0));
        assert_eq!(e.track_count(), sounds.len());
        for (track, sound, file) in sounds {
            assert!(src.files.iter().any(|f| f.ends_with(file)), "{file} is read");
            let t = (0..e.track_count()).find(|&t| e.track_name(t) == track).expect(track);
            let inst = e.track_instrument(t).map(|i| e.instrument_name(i));
            assert_eq!(inst, Some(sound), "track {track} plays {sound}");
            let (peak, rms) = (e.track_peak(t), e.track_rms(t));
            assert!(rms > 0.001, "{sound} plays: rms {rms}");
            assert!(peak < 1.0, "{sound} alone stays under full scale: peak {peak}");
        }
        let (again, _) = play(24).1;
        assert!(l == again, "two renders of the liquid kit differ");
    }

    /// `sounds/node_kit.synth` plays the kit made of one node a piece: the
    /// kick, the hat, the snare, the clap and the tom are each read from
    /// their own file and each is heard on its own track. The floors are a
    /// third of what each measures at 44.1 kHz over four bars (kick 0.139,
    /// hat 0.0052, snare 0.0173, clap 0.0088, tom 0.0317), the hat's too now
    /// that a build at 22.05 kHz plays it as loud: a piece gone silent fails
    /// here whatever the other four do.
    #[test]
    fn the_node_kit_plays_every_piece() {
        let src = Source::load(Path::new("../sounds/node_kit.synth")).expect("every use resolves");
        let mut e = tatum_core::song_engine::SongEngine::from_source(&src.text).expect("compiles");
        let (l, r) = e.render(4);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        let sounds = [
            ("kick", "deep_kick", "kicks/deep.synth", 0.045),
            ("hat", "tick", "hats/tick.synth", 0.0017),
            ("snare", "crack", "snares/crack.synth", 0.0055),
            ("clap", "room", "claps/room.synth", 0.0029),
            ("tom", "low_tom", "toms/low.synth", 0.0105),
        ];
        assert_eq!(e.track_count(), sounds.len());
        for (track, sound, file, floor) in sounds {
            assert!(src.files.iter().any(|f| f.ends_with(file)), "{file} is read");
            let t = (0..e.track_count()).find(|&t| e.track_name(t) == track).expect(track);
            let inst = e.track_instrument(t).map(|i| e.instrument_name(i));
            assert_eq!(inst, Some(sound), "track {track} plays {sound}");
            let (peak, rms) = (e.track_peak(t), e.track_rms(t));
            assert!(rms > floor, "{sound} plays: rms {rms}, floor {floor}");
            assert!(peak < 1.0, "{sound} alone stays under full scale: peak {peak}");
            // Each file is one node and nothing else.
            let text = std::fs::read_to_string(Path::new("../sounds").join(file)).expect("reads");
            let nodes = text.lines().filter(|l| !l.starts_with('#') && l.contains(" as ")).count();
            assert_eq!(nodes, 1, "{file} is one node");
        }
        let (peak, _) = e.master_input_peak_rms();
        assert!(peak < 1.0, "the five together do not clip the mix: peak {peak} into the master");
    }

    /// The open hat rings its 320 ms whatever the length of the note: on a
    /// one-step note (123 ms at 122 BPM) it is still there 200 ms in, and
    /// gone by 400.
    #[test]
    fn the_open_hat_rings_past_a_short_note() {
        let sound = std::fs::read_to_string("../sounds/hats/metal_open.synth").expect("reads");
        let song = format!(
            "tempo 122\n{sound}pattern p {{ C3 - - -  - - - -  - - - -  - - - - }}\ntrack t {{ play p using metal_open }}\n"
        );
        let mut e = tatum_core::song_engine::SongEngine::from_source(&song).expect("compiles");
        let (l, _) = e.render(1);
        let peak_in = |from_ms: f32, to_ms: f32| {
            let at = |ms: f32| (ms * 0.001 * tatum_core::SAMPLE_RATE) as usize;
            l[at(from_ms)..at(to_ms)].iter().fold(0.0f32, |m, v| m.max(v.abs()))
        };
        let peak = peak_in(0.0, 100.0);
        assert!(peak > 0.05, "it plays: peak {peak}");
        // 38 dB down at 200 ms; a note-off that cut it would leave nothing.
        let ringing = peak_in(200.0, 250.0);
        assert!(ringing > peak * 0.003, "still ringing after the note: {ringing} of {peak}");
        let after = peak_in(400.0, 1000.0);
        assert!(after < peak * 0.001, "and over by 400 ms: {after} of {peak}");
    }
}
