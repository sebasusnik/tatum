// What the page relies on, against dist/ (run build.sh first): node test.mjs
import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import vm from "node:vm";

const read = (name) => fs.readFileSync(new URL("dist/" + name, import.meta.url));
const scope = vm.createContext({ console, WebAssembly, Uint8Array, Float32Array, JSON, Math });
const { Engine, compose, rigText, RIGS, moves, writing, readText, lit } = vm.runInContext(
  read("engine.js") + "\n" + read("rigs.js") + "\n" + read("code.js") + "\n" + read("moves.js") + "\n" + read("compose.js") + "\n;({ Engine, compose, rigText, RIGS, moves, writing, readText: read, lit })", scope);
const wasm = read("tatum.wasm"), encoder = new TextEncoder();
const load = (engine, song, text, rig = song.rig) => engine.load(encoder.encode(rigText(rig, song) + "\n" + text), RIGS[rig].gain);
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

test("the hands end at the text that is evaluated, and leave time to hear the one before", () => {
  for (const s of songs) {
    const all = s.steps.flatMap((x) => x.texts.map((text, i) => ({ text, bars: x.lengths[i] })));
    assert.equal(all.reduce((n, x) => n + x.bars, 0), s.bars);
    all.slice(1).forEach(({ text }, i) => {
      const { text: from, bars } = all[i], frames = moves(from, text);
      assert.notEqual(from, text, `${s.title} evaluates the same text twice`);
      assert.equal(frames.at(-1).text, text);
      assert.ok(frames.every((f) => f.caret <= f.text.length && f.ms >= 0));
      assert.equal(bars % 4, 0);
      const heard = bars - writing(from, text) / (240000 / s.bpm);
      assert.ok(heard >= 2, `${s.title}: ${heard.toFixed(1)} bars heard\n${from}\n->\n${text}`);
    });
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

test("an engine that falls starts again and plays what it was playing", () => {
  const s = perRig[0], engine = new Engine(wasm), left = new Float32Array(128), right = new Float32Array(128);
  const ask = (m) => engine.answer({ id: 1, ...m }).result, bytes = (t) => encoder.encode(rigText(s.rig, s) + "\n" + t), gain = RIGS[s.rig].gain;
  const heard = (blocks) => { let sum = 0; for (let i = 0; i < blocks; i++) { engine.fill(left, right); for (const v of left) sum += v * v; } return sum / blocks / 128; };
  assert.throws(() => engine.alloc(-1), /capacity overflow/, "a panic says what it was");
  assert.ok(ask({ load: bytes(s.full), gain }).ok);
  ask({ play: true });
  const before = heard(4000), at = engine.step();

  // While it plays: one block of silence, and on from that bar.
  engine.t.process = () => { throw new Error("fell playing"); };
  assert.equal(heard(1), 0);
  assert.match(engine.news().fell, /fell playing/);
  assert.equal(engine.news().fell, null);
  assert.equal(engine.step(), at - at % 16);
  assert.ok(heard(4000) > before / 4);

  // With a new text: it says so, and the one before goes on.
  engine.t.load_source = () => { throw new Error("fell loading"); };
  const got = ask({ load: bytes(s.steps[0].texts[0]), gain });
  assert.ok(!got.ok && /fell loading/.test(got.crash));
  assert.ok(heard(4000) > before / 4);
  assert.ok(ask({ load: bytes(s.steps[0].texts[0]), gain }).ok);

  // What falls every time is left silent.
  for (let i = 0; i < 4; i++) { engine.t.process = () => { throw new Error("again"); }; heard(1); }
  assert.equal(heard(100), 0);
  assert.ok(ask({ load: bytes(s.full), gain }).ok);
});

test("a chord written twice lights up in its turn", () => {
  const s = perRig[0], engine = new Engine(wasm), left = new Float32Array(128), right = new Float32Array(128);
  const text = "tempo 120\n\ntrack stab { play { _ -*15 } on Gm9 Gm9 Cm9 Gm9 }", map = readText(text), chords = [];
  assert.ok(load(engine, s, text).ok);
  engine.play(true);
  while (engine.step() < 5 * 16 - 1) {
    engine.fill(left, right);
    const [, root] = lit(map, engine.where().tracks.find((t) => t.name === "stab"));
    if (chords.at(-1) !== root[0]) chords.push(root[0]);
  }
  const at = [...text.slice(text.indexOf(" on ")).matchAll(/[GC]m9/g)].map((m) => text.indexOf(" on ") + m.index);
  assert.deepEqual(chords, [...at, at[0]]);
});
