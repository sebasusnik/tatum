//! The last pass of the parser, over the whole song: what a line may leave
//! out is filled in here, from wherever in the file it is said. Everything
//! that reads a `Song` -- the compiler, the lints, the live diff, the tools --
//! then reads it as if it had been written in full.

use crate::dsl::ast::*;

/// A scene's track plays what its top-level track does, on the same
/// instrument, where it says nothing about it. Its level, pan, gate, sends and
/// arp come the same way, in the compiler.
pub(super) fn inherit_in_scenes(song: &mut Song) {
    for track in song.scenes.iter_mut().flat_map(|s| s.tracks.iter_mut()) {
        // A track the top level does not have is the compiler's error.
        let Some(top) = song.tracks.iter().find(|t| t.name == track.name) else { continue };
        track.inherit_play(top);
        if track.using_instrument.is_empty() {
            track.using_instrument = top.using_instrument.clone();
        }
    }
}
