# Techno in a few lines

A page that plays tatum live: each visit composes seven techno tracks, one a
style, and plays them as a live coder would: a change is written in silence,
evaluated, and heard from the next bar line. Everything can be edited as it
plays. The page is in Spanish.

| Key | |
|---|---|
| `Ctrl+Enter` | evaluate: what is written sounds from the next bar |
| `Ctrl+/` | mute the line, or bring it back (`#` in front) |
| `Ctrl+.` | pause and go on |

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.128   # the one in Cargo.lock
./build.sh
node test.mjs
python3 -m http.server -d dist                     # http://localhost:8000
```

- `rigs/*.synth`: the sounds, one file a style. A rig declares the nine tracks
  with their whole mix and `play nada` (silence); a song then says only
  `track kick { play { ... } }`, and keeps the rest. `KICK`, `LOW2`, `LOW3` and
  `VOCALES` are filled in for each song (`rigText` in `compose.js`), so these
  files do not compile as they are.
- `page/compose.js`: a track out of a four-digit number, always the same one for
  the same number. The figures are written by hand, a bank a style; chance picks
  among them and writes the melodies by rule.
- `page/moves.js`: how the demo's hands go from one text to the next: a line is
  written, a figure is picked and written over, and what goes quiet gets a `#`.
  `compose.js` gives each change the bars it needs to be written after the one
  before has been heard.
- `page/index.html`: the screen. `code.js` finds in the text the step that
  sounds, `themes.js` has the colours.
- `page/mini.html`: the same songs on a screen with little more than the text. A
  song is said in orders, `bass rolling` in place of
  `track bass { play { ... } on C#2 }`, and each line draws its rhythm, hollow
  until it sounds. The key is said once, `key C# minor`, and the rest counts in it:
  `chords'9 1 1 4 1`, `4'7`, `b2'7`, `lead 1 - - 3:0.5`, with the chord or the note each one
  is written small under it. A switch shows the same song with its notes in place, each
  step lit as it sounds; the patterns and the sounds have a tab each, and
  everything can be edited. `page/orders.js` turns the songs into orders and
  back. The engine gets the same text either way, so the switch is not heard, and
  `test.mjs` checks that no song changes on the way there and back. It is an
  experiment beside `index.html`, which does not use it.
- `rigs.mjs` writes `dist/rigs.js` and measures the gain that levels each rig, so
  the page does not have to: finding it means rendering a song.
- `page/engine.head.js`, `page/engine.tail.js`: the engine in an AudioWorklet, or
  in the page where there is no worklet. `build.sh` puts wasm-bindgen's glue
  between the two. If the engine panics, `engine.tail.js` starts another
  instance, plays on from that bar and tells the page what the panic said.
