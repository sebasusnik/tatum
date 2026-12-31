# A live input, and what can be built on it

A guitar plugged into a sound card plays through tatum as one more instrument. This
is how the pieces are cut, so that a smaller machine or another front end can take some
of them and leave the rest.

## Three pieces

| piece | where | knows about |
| --- | --- | --- |
| The signal as an instrument, and its effects | `core` (`modules/input.rs`, the chains) | samples. No files, threads, devices or allocation while it plays; `no_std` |
| Getting the samples in | each front end (`cli/src/capture.rs`) | one platform's audio API, its rates and its buffers |
| Moving the parameters | the `midi` block | control changes, wherever they come from |

They meet at two calls. `LivePlayer::process_with_input(in_l, in_r, out_l, out_r)` is
the whole of the audio contract; without a live session, `SongEngine::set_input` before
`process_block_stereo` is the same thing. A control change is a number and a value.

So `module input` is an instrument kind, not a second path through the mixer. That is
what gives it chains, sends, sidechain, scenes, `auto`, knobs and hot swaps with no code
of its own for any of them.

Two things about it are its own. A signal does not end when an engine is replaced, the
way a released note does: both engines hear it, so the one that takes over fades in
under the other's fade-out, or, where the track carries over untouched, the old one is
silenced on that sample. And a scene that brings it in finds it already sounding, so it
fades in there too.

## What this leaves open

None of this exists yet. It is here so that nobody has to undo something to get to it.

- **A touch pad in the body of a guitar, as a controller.** It needs nothing from tatum:
  a board that reads the pad and sends its X and Y as two control changes over USB is
  `cc 20 > gtr filt cutoff`. `examples/live_guitar.synth` has the lines.
- **A pedalboard in the browser.** `wasm` builds the same core. It would need an export
  that takes an input block, and a page that asks for the microphone. The song is a
  track with a chain.
- **A board inside an instrument.** `core` is `no_std` with no dependencies, and
  `TATUM_SAMPLE_RATE` builds it for another rate. The front end is a codec's interrupt
  calling `process_with_input`. What has to be measured first is memory: a hall is
  megabytes (see [HARDWARE.md](../HARDWARE.md)).
- **A pedalboard as a project of its own** depends on `tatum-core` and brings a front
  end. If it ever wants the effects without the sequencer, the seam is `FxChain`.
- **Loops of the live input, in bars.** The looper there is loops the song's position,
  not its sound; recording the input into a loop is a new node or module.
