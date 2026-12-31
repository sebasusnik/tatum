// What the page relies on, against dist/ (run build.sh first): node test.mjs
import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import vm from "node:vm";

const read = (name) => fs.readFileSync(new URL("dist/" + name, import.meta.url));
const scope = vm.createContext({ console, WebAssembly, Uint8Array, Float32Array, JSON, Math });
const { Engine, compose, rigText, RIGS } = vm.runInContext(
  read("engine.js") + "\n" + read("rigs.js") + "\n" + read("compose.js") + "\n;({ Engine, compose, rigText, RIGS })", scope);
const wasm = read("tatum.wasm"), encoder = new TextEncoder();
const load = (engine, song, text, rig = song.rig) => engine.load(encoder.encode(rigText(rig, song) + "\n" + text));
const songs = Array.from({ length: 200 }, (_, i) => compose(((i * 40503 + 17) % 65536).toString(16)));
const perRig = Object.keys(RIGS).map((rig) => songs.find((s) => s.rig === rig));

test("a number is always the same song", () => {
  for (const s of songs.slice(0, 20)) assert.deepEqual(compose(s.seed), s);
});

test("every style comes up", () => assert.ok(perRig.every(Boolean)));

test("every text of 200 songs compiles", () => {
  const engine = new Engine(wasm);
  for (const s of songs) for (const text of new Set(s.steps.flatMap((x) => x.texts))) {
    const got = load(engine, s, text);
    assert.ok(got.ok, `${s.title}: ${JSON.stringify(got)}\n${text}`);
  }
});

test("every song plays with every rig", () => {
  const engine = new Engine(wasm);
  for (const s of perRig) for (const rig of Object.keys(RIGS)) for (const x of s.steps) {
    const got = load(engine, s, x.texts.at(-1), rig);
    assert.ok(got.ok, `${s.title} with ${rig}: ${JSON.stringify(got)}`);
  }
});

for (const s of perRig) test(`${s.rig} sounds, does not clip, and says where it is`, () => {
  const engine = new Engine(wasm), left = new Float32Array(128), right = new Float32Array(128);
  assert.ok(load(engine, s, s.full).ok);
  engine.play(true);
  let sum = 0, peak = 0;
  const blocks = Math.round((4 * 240 / s.bpm) * 44100 / 128);
  for (let i = 0; i < blocks; i++) {
    engine.fill(left, right);
    for (const v of [...left, ...right]) {
      assert.ok(Number.isFinite(v));
      sum += v * v;
      peak = Math.max(peak, Math.abs(v));
    }
  }
  const rms = 10 * Math.log10(sum / (blocks * 256));
  assert.ok(rms > -26 && rms < -14, `${rms.toFixed(1)} dB rms`);
  assert.ok(peak < 1, `peak ${peak}`);
  const { tracks } = engine.where();
  assert.deepEqual(tracks.map((t) => t.name).sort(), ["air", "bass", "clap", "hats", "kick", "lead", "open", "perc", "stab"]);
  assert.ok(tracks.find((t) => t.name === "kick").rms > 0);
});
