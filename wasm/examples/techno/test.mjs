// What the page relies on, against dist/ (run build.sh first): node test.mjs
import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import vm from "node:vm";

const read = (name) => fs.readFileSync(new URL("dist/" + name, import.meta.url));
const scope = vm.createContext({ console, WebAssembly, Uint8Array, Float32Array, JSON, Math });
const { keyOf, chordAt, headsOf, playable, library, figures, readFigures, chordsOf, toOrders, toNotes, toSynth, drawn, Engine, compose, rigText, RIGS, moves, writing, readText, lit } = vm.runInContext(
  read("engine.js") + "\n" + read("rigs.js") + "\n" + read("code.js") + "\n" + read("moves.js") + "\n" + read("compose.js") + "\n" + read("orders.js") + "\n;({ keyOf, chordAt, headsOf, playable, library, figures, readFigures, chordsOf, toOrders, toNotes, toSynth, drawn, Engine, compose, rigText, RIGS, moves, writing, readText: read, lit })", scope);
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

const inOrders = (s, text, figs) => { const got = toSynth(toOrders(text, s, figs), figs); assert.ok(!got.error, `${s.title}: ${got.error}`); return playable(library(figs), figs, keyOf(figs.scale)) + "\n" + got.text; };

test("every text of 200 songs can be said in orders, and compiles", () => {
  const engine = new Engine(wasm);
  for (const s of songs) {
    const figs = figures(s), all = s.steps.flatMap((x) => x.texts), said = toOrders(all.join("\n"), s, figs);
    assert.ok(!/undefined|\{|\bauto\b|\btrack\b/.test(said), said);
    for (const text of new Set(all)) {
      const got = load(engine, s, inOrders(s, text, figs));
      assert.ok(got.ok, `${s.title}: ${JSON.stringify(got)}\n${toOrders(text, s, figs)}`);
    }
  }
});

for (const s of perRig) test(`${s.rig} in orders plays the same samples`, () => {
  const figs = figures(s), left = new Float32Array(128), right = new Float32Array(128);
  const render = (say) => {
    const engine = new Engine(wasm), out = [];
    s.steps.flatMap((x) => x.texts).filter((_, i, all) => i % 3 === 0 || i === all.length - 1).forEach((t, i) => {
      assert.ok(load(engine, s, say(t)).ok);
      if (!i) engine.play(true);
      for (let b = 0; b < 800; b++) { engine.fill(left, right); out.push(left[b % 128], right[b % 128], left[127]); }
    });
    return out;
  };
  assert.deepEqual(render((t) => inOrders(s, t, figs)), render((t) => t));
});

test("an order that cannot be is said with its line, and what is drawn has as many steps as what plays", () => {
  const s = perRig[0], figs = figures(s);
  assert.match(toSynth("tempo 120\nhats nope", figs).error, /no tiene la figura nope/);
  assert.equal(toSynth("tempo 120\nhats nope", figs).line, 2);
  assert.match(toSynth("tempo 120\nbass " + Object.keys(figs.all.bass)[0], figs).error, /qué notas/);
  assert.equal(drawn("kick: X(4,16)").map((x) => (x.v ? "X" : "-")).join(""), "X---X---X---X---");
  assert.equal(drawn("snare: x(2,16,4)").map((x) => (x.v ? "x" : "-")).join(""), "----x-------x---");
  for (const x of songs) for (const [who, set] of Object.entries(figures(x).all)) for (const [name, body] of Object.entries(set))
    assert.ok(drawn(body).length % (who === "lead" ? 1 : 16) === 0 && drawn(body).some((y) => y.v > 0), `${x.title} ${who} ${name}: ${body}`);
});

test("a song goes to orders and back to its notes, and to and fro, without a change", () => {
  for (const s of songs) {
    const figs = figures(s), again = readFigures("# mine\n" + library(figs), figs);
    assert.deepEqual(JSON.parse(JSON.stringify(again.all)), JSON.parse(JSON.stringify(figs.all)), s.title);
    for (const text of new Set(s.steps.flatMap((x) => x.texts))) {
      assert.equal(toNotes(toOrders(text, s, figs), figs), text.replace("\n", `\nscale ${figs.scale}\n`), s.title);
      assert.ok([null, s.chords].includes(chordsOf(text)), s.title);
    }
  }
});

test("what is changed by hand survives the way there and back", () => {
  const s = perRig[0], figs = figures(s), name = Object.keys(figs.all.bass)[0], added = [];
  const orders = `tempo 120\nkey A minor\nchords'7 1 F6/3\nbass ${name} every 4 rev level 0.5\nhats offbeat + sixteen\n# lead melody up 2\nfilter all 9khz > 300hz over 4\nstab _:0.5 -*15 on 4'7\n# a note of mine\nair 1 - 8 [3 5]:0.4 every 4 rev`;
  const notes = toNotes(orders, figs);
  assert.match(notes, /^scale A minor$/m);
  assert.match(notes, /track bass .* on A1 F1 every 4 rev level 0.5/);
  assert.match(notes, /track stab .* on Dm7 /);
  assert.match(notes, /track air \{ play \{ A3 - A4 \[C4 E4\]:0.4 \} every 4 rev \}/);
  assert.match(notes, /^# track lead .* up 2 \}$/m);
  assert.equal(toNotes(toOrders(notes, { chords: "'7 1 F6/3" }, figs, (who, body) => { added.push(who, body); figs.all[who].mine = body; return "mine"; }), figs), notes);
  assert.deepEqual(added, ["stab", "_:0.5 -*15", "air", "1 - 8 [3 5]:0.4"]);
  assert.equal(readFigures("pattern a_b { - \npattern hats_x { x }", figs).broken, 1);
  const engine = new Engine(wasm), got = load(engine, s, playable(library(figs), figs, keyOf("A minor")) + "\n" + toSynth(orders, figs).text);
  assert.ok(got.ok, JSON.stringify(got));
  assert.ok(load(engine, s, playable(library(figs), figs, keyOf("A minor")) + "\n" + toSynth(orders, figs, true).text).ok);
});

test("the songs are in one key, and a key moves all of a song", () => {
  let all = 0, chords = 0;
  for (const s of songs) {
    const figs = figures(s), text = toOrders(s.full, s, figs);
    for (const who of ["lead", "perc"]) for (const b of Object.values(figs.all[who])) assert.ok(!/[A-G][#b]?\d/.test(b), `${s.title}: ${b}`);
    for (const c of figs.chords.replace(/^'\w+ /, "").split(" ")) { all++; if (!/^[A-G]/.test(c)) chords++; }
    const moved = toNotes(text.replace(/^key .*/m, "key D dorian"), figs), names = moved.split("\n").filter((l) => !l.startsWith("#") && l.startsWith("track")).join("\n").match(/(?<![\w])[A-G][#b]?(?=\d|m|maj)/g).filter((n) => n !== "Eb" || !/ b2/.test(text));
    for (const n of names) assert.ok(["D", "E", "F", "G", "A", "B", "C"].includes(n), `${s.title}: ${n} in ${moved}`);
  }
  assert.equal(chords, all);
});

test("a chord on a degree is the one the scale gives", () => {
  const say = (key, line) => line.split(" ").map((c) => chordAt(keyOf(key), 57, c)).join(" ");
  assert.equal(say("C# minor", "1'9 4'9 6'7 7'6 3 5'7 2"), "C#m9 F#m9 A" + "maj7/2 B6/2 Emaj G#m7 D#dim");
  assert.equal(say("G phrygian", "1'7 2'7 1'9 1'm9"), "Gm7 Abmaj7 Gm7 Gm9");
  assert.equal(say("A major", "1'7 5'7 6 1'1 8'1 Bb7/2"), "Amaj7/2 E7/3 F#m A3 A4 Bb7/2");
  assert.equal(say("D minor", "b2'7 5'7 5'dom7 i9 bII7"), "Ebmaj7 Am7/2 A7/2 Dm9 Ebmaj7");
  assert.equal(say("D phrygian", "b2'7 2'7 b7'7"), "Ebmaj7 Ebmaj7 Cm7");
  const s = perRig[0], figs = figures(s), said = (l) => toSynth("key C minor\n" + l + "\nstab _ -*15", figs);
  assert.match(said("chords'9 1 4'7 b2 Fm7").text, / on Cm9 Fm7 Dbmaj9 Fm7 /);
  assert.deepEqual([said("chords 1'foo").line, said("chords 8'9").line, said("chords'x 1").line, said("chords 1 nope").line], [2, 2, 2, 2]);
});
