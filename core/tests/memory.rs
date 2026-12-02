//! How much memory a song holds once its engine is built. A microcontroller
//! has a few hundred kilobytes of fast RAM; a simple song should fit in 512 KB
//! of it, and it did not while every delay line held two seconds whatever the
//! echo asked for.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use tatum_core::song_engine::SongEngine;

struct Counting;

// Both a thread's own: the tests of this file run side by side in one
// process under `cargo test`, and each counts what its own thread took.
thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static HELD: Cell<isize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ARMED.with(Cell::get) {
            HELD.with(|h| h.set(h.get() + layout.size() as isize));
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if ARMED.with(Cell::get) {
            HELD.with(|h| h.set(h.get() - layout.size() as isize));
        }
        System.dealloc(p, layout)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Bytes still held by what `build` returns, counted on this thread alone.
/// It is dropped while the count still runs, so nothing is left in it.
fn held_while<T>(build: impl FnOnce() -> T) -> usize {
    HELD.with(|h| h.set(0));
    ARMED.with(|a| a.set(true));
    let built = build();
    let held = HELD.with(Cell::get);
    drop(built);
    ARMED.with(|a| a.set(false));
    held as usize
}

fn held_by(path: &str) -> usize {
    let src = std::fs::read_to_string(path).unwrap();
    held_while(|| SongEngine::from_source(&src).unwrap())
}

/// The send's reverb is 210 KB of every song (a hall: 733 ms of tank, a
/// diffuser, 100 ms of pre-delay a side), 111 KB more than the comb reverb
/// before it. With it only the lightest song is under 512 KB; `live_set`
/// (551 KB) and `acid_arp` (591 KB) were, and are held to 600.
#[test]
fn a_simple_song_fits_in_512_kb() {
    for (song, most) in [("arp_keys", 512), ("live_set", 600), ("acid_arp", 600)] {
        let path = format!("{}/../examples/{song}.synth", env!("CARGO_MANIFEST_DIR"));
        let kb = held_by(&path) / 1024;
        assert!(kb <= most, "{song} holds {kb} KB once built, and {most} is its budget");
    }
}

/// The reverb itself: what it holds is its lines, and nothing grew beside
/// them. 210 KB at 44.1 kHz; the lines are lengths of time, so less at the
/// lower rates the engine also builds at.
#[test]
fn the_send_reverb_holds_210_kb() {
    let kb = held_while(|| Box::new(tatum_core::effects::hall::Hall::new())) as f32 / 1024.0;
    let at_44100 = kb * 44100.0 / tatum_core::SAMPLE_RATE;
    assert!((200.0..=216.0).contains(&at_44100), "a hall holds {kb:.0} KB, which is {at_44100:.0} KB at 44.1 kHz");
}

#[test]
fn the_slowest_tempo_counts_the_tempo_knob() {
    let song = |midi: &str| {
        let src = format!(
            "tempo 130\nmodule beats kit {{ kick_level 1.0 }}\npattern b {{ kick: X - - - }}\ntrack d {{ play b using kit }}\n{midi}\n"
        );
        let parsed = tatum_core::dsl::parse(&src).unwrap();
        tatum_core::dsl::compiler::compile(&parsed).unwrap().slowest_tempo
    };
    assert_eq!(song(""), 130.0);
    assert_eq!(song("midi { cc 27 > tempo 118..132 }"), 118.0);
    // A knob with no range spans 60 to 180 BPM.
    assert_eq!(song("midi { cc 27 > tempo }"), 60.0);
}
