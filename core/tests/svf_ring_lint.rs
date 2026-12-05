//! `tatum check` on `svf(..., ring=)`: a warning when the ring makes a
//! lowpass, highpass or notch peak far over its passband, and when a step
//! lock `res=` meets a ring that is used in its place. The figures hold at
//! every rate the engine is built for.

use tatum_core::dsl::{self, compiler, lint};

fn codes(src: &str, code: &str) -> Vec<String> {
    let ast = dsl::parse(src).expect("parse");
    compiler::compile(&ast).expect("compile");
    lint::lint_song(&ast).into_iter().filter(|l| l.code == code).map(|l| l.message).collect()
}

fn chain(args: &str) -> String {
    format!(
        "tempo 120\nmodule beats kit {{ hihat_level 1.0 }}\npattern b {{ hat: X - - - - - - - }}\n\
         track d {{ play b using kit out > svf({args}) > master }}\n"
    )
}

#[test]
fn a_long_ring_on_a_lowpass_is_warned_of_with_its_gain() {
    let said = codes(&chain("5khz, 0, ring=500ms"), "svf_ring_gain");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("track 'd'") && (said[0].contains("+5") || said[0].contains("+6")), "{said:?}");
    // The notch and the highpass are the same filter.
    assert_eq!(codes(&chain("5khz, 0, morph=1, ring=500ms"), "svf_ring_gain").len(), 1);
    assert_eq!(codes(&chain("1khz, 0, ring=500ms"), "svf_ring_gain").len(), 1);
}

#[test]
fn the_bandpass_a_short_ring_and_a_low_cutoff_are_not() {
    // The bandpass is at unity on its peak.
    assert!(codes(&chain("bandpass, 5khz, 0, ring=500ms"), "svf_ring_gain").is_empty());
    // 145 ms at 200 Hz is a Q of 13, +22 dB: under the line.
    assert!(codes(&chain("200hz, 0, ring=145ms"), "svf_ring_gain").is_empty());
    // No ring at all.
    assert!(codes(&chain("5khz, 1"), "svf_ring_gain").is_empty());
}

fn locks(ring: &str, lock: &str) -> String {
    format!(
        "tempo 120\ninstrument i {{\n  osc saw as src\n  src > svf(800hz, 0.3{ring}) as f\n  f > adsr(0.01, 0.1, 1, 0.1) as amp\n  amp > out\n}}\n\
         pattern p {{ C3{lock} - C3 - }}\ntrack t {{ play p using i out > master }}\n"
    )
}

#[test]
fn a_res_lock_on_a_ringing_svf_is_warned_of() {
    let said = codes(&locks(", ring=100ms", ":0.8(res=0.6)"), "svf_ring_beats_res");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("`res=`") && said[0].contains("track 't'"), "{said:?}");
    // No ring on the svf, or no res lock: nothing to say.
    assert!(codes(&locks("", ":0.8(res=0.6)"), "svf_ring_beats_res").is_empty());
    assert!(codes(&locks(", ring=100ms", ":0.8(cutoff=0.4)"), "svf_ring_beats_res").is_empty());
}
