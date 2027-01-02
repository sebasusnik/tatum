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
- `page/mini.html`: the same idea with little more than the text, and the text is
  a tatum file as it stands: `use techno`, `chords 1'9 6'9/2`, `bass rolling`. It
  goes over the kits of tatum, techno and psytrance, and changes the other two
  tabs when the `use` line changes.
  Nothing is translated on the way to the engine, so what is on the screen can be
  pasted in a `.synth`. Each line draws its rhythm, hollow until it sounds, and
  each degree has its note written small under it. A switch puts the notes of
  every figure in place of its name, which is tatum too and plays the same samples
  (`test.mjs` checks it); a tab each has the kit's patterns and sounds, and what is
  changed there goes in the song under its `use`, as "Copiar" gives it.
  `page/songs.js` writes a song out of a number over one of the kits, and `page/lines.js`
  reads a line enough to draw it. It is an experiment beside `index.html`, which
  does not use it.
- `rigs.mjs` writes `dist/rigs.js`, and `dist/kit.js` out of the kits in `core/`, and
  measures the gain that levels each, so the page does not have to: finding it
  means rendering a song.
- `page/engine.head.js`, `page/engine.tail.js`: the engine in an AudioWorklet, or
  in the page where there is no worklet. `build.sh` puts wasm-bindgen's glue
  between the two. If the engine panics, `engine.tail.js` starts another
  instance, plays on from that bar and tells the page what the panic said.
