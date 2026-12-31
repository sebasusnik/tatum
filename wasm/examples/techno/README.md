# Techno in a few lines

A page that plays tatum live: each visit composes seven techno tracks, one a
style, and types them line by line in an editor while they sound. Everything
can be edited as it plays. The page is in Spanish.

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
- `page/index.html`: the screen. `code.js` finds in the text the step that
  sounds, `themes.js` has the colours.
- `page/engine.head.js`, `page/engine.tail.js`: the engine in an AudioWorklet, or
  in the page where there is no worklet. `build.sh` puts wasm-bindgen's glue
  between the two.
