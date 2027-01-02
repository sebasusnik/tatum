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

// ---- mini.html: songs of `use techno` and the other kits, as a file has them
const mini = vm.runInContext(["code.js", "moves.js", "kit.js", "lines.js", "songs.js"].map(read).join("\n") +
  "\n;({ TRACKS, KITS, kitOf, kitIn, moved, newSeed, compose, writing, blocks, changed, halves, whole, figuresIn, parse, opened, closed, eachLine, named, itemAt, chordIn, drawn, scaleOf, chordName, noteName, chordOf, lanes })", vm.createContext({ console, JSON, Math }));
const kitSongs = Array.from({ length: 200 }, (_, i) => mini.compose(((i * 40503 + 17) % 65536).toString(16)));
const kitNames = Object.keys(mini.KITS), figsOf = Object.fromEntries(kitNames.map((k) => [k, mini.figuresIn(mini.KITS[k].text)])), figs = figsOf.techno;
const WHO = Object.keys(mini.TRACKS.techno), textsOf = (s) => s.steps.flatMap((x) => x.texts);
const open = (t) => mini.eachLine(t, mini.opened, figsOf[mini.kitIn(t)], WHO), close = (t) => mini.eachLine(t, mini.closed, figsOf[mini.kitIn(t)], WHO);
const loadKit = (engine, text) => engine.load(encoder.encode(text), mini.KITS[mini.kitIn(text)].gain), same = (a, b, why) => assert.deepEqual(JSON.parse(JSON.stringify(a)), b, why);

test("every kit comes up, each with the same sounds, and never twice in a row", () => {
  same(Object.keys(mini.TRACKS), kitNames);
  for (const k of kitNames) {
    assert.ok(kitSongs.filter((s) => s.kit === k).length > 40, k);
    same(Object.keys(mini.TRACKS[k]), WHO);
  }
  for (const s of kitSongs) for (const t of textsOf(s)) assert.equal(mini.kitIn(t), s.kit);
  let was = null;
  for (let i = 0; i < 50; i++) { const k = mini.kitOf(mini.newSeed()); assert.notEqual(k, was); was = k; }
  same([mini.kitIn("use techno\n  use psytrance # the other"), mini.kitIn("# use techno\nuse \"techno\"\nuse nope") ?? null], ["psytrance", null]);
});

test("a song goes to another kit and plays there", () => {
  const engine = new Engine(wasm);
  for (const s of kitSongs.slice(0, 60)) for (const to of kitNames) for (const t of [s.full, open(s.full)]) {
    const there = mini.moved(t, s.kit, to), got = loadKit(engine, there);
    assert.ok(got.ok && mini.kitIn(there) === to, `${s.title} to ${to}: ${JSON.stringify(got)}\n${there}`);
    if (to === s.kit) assert.equal(there, t);
  }
  const mine = mini.moved("use techno\nbass rolling, root every 4 rev level 0.5\n# stab chase\nlead mine\npattern mine { 1 - }", "techno", "psytrance", { mine: "1 -" });
  assert.equal(mine, "use psytrance\nbass rolling, rolling every 4 rev level 0.5\n# stab bounce\nlead mine\npattern mine { 1 - }");
});

test("200 songs over the kits compile as they are written, by name and by note", () => {
  const engine = new Engine(wasm);
  same(mini.compose("7A3C"), JSON.parse(JSON.stringify(mini.compose("7a3c"))));
  for (const s of kitSongs) for (const text of new Set(textsOf(s))) for (const t of [text, open(text)]) {
    const got = loadKit(engine, t);
    assert.ok(got.ok, `${s.title}: ${JSON.stringify(got)}\n${t}`);
  }
});

test("a figure goes to its notes and back without a change, and plays the same", () => {
  for (const s of kitSongs) for (const t of textsOf(s)) {
    assert.equal(close(open(t)), t);
    assert.ok(!/\b(four|offbeat|rolling|chase|bounce|talk|hold)\b/.test(open(t)), open(t));
  }
  const left = new Float32Array(128), right = new Float32Array(128);
  const render = (how) => kitNames.flatMap((k) => kitSongs.filter((s) => s.kit === k).slice(0, 2)).flatMap((s) => {
    const engine = new Engine(wasm), out = [];
    assert.ok(loadKit(engine, how(s.full)).ok);
    engine.play(true);
    for (let b = 0; b < 3000; b++) { engine.fill(left, right); out.push(left[b % 128], right[b % 128], left[127]); }
    return out;
  });
  assert.deepEqual(render(open), render((t) => t));
});

test("the kit's songs leave time to hear each change, and never evaluate the same twice", () => {
  for (const s of kitSongs) {
    const all = s.steps.flatMap((x) => x.texts.map((text, i) => ({ text, bars: x.lengths[i] })));
    all.slice(1).forEach(({ text }, i) => {
      assert.notEqual(all[i].text, text, s.title);
      const heard = all[i].bars - mini.writing(all[i].text, text) / (240000 / s.bpm);
      assert.ok(heard >= 2, `${s.title}: ${heard.toFixed(1)} bars heard`);
    });
  }
});

test("every figure of a kit is on the page, and any of a track's plays on it", () => {
  const engine = new Engine(wasm);
  for (const kit of kitNames) {
    const figs = figsOf[kit], listed = Object.values(mini.TRACKS[kit]).flat();
    same(Object.keys(figs).filter((n) => n !== "rest" && !listed.includes(n)), []);
    for (const [who, set] of Object.entries(mini.TRACKS[kit])) for (const f of set) {
      assert.ok(loadKit(engine, `use ${kit}\n${who} ${f}`).ok, `${kit}: ${who} ${f}`);
      assert.ok(mini.drawn(figs[f]).length % 16 === 0 && mini.drawn(figs[f]).some((x) => x.v > 0), f);
    }
  }
});

test("what is changed in a kit goes in the song, and the song still has the last word", () => {
  const engine = new Engine(wasm);
  for (const name of kitNames) {
    const kit = mini.KITS[name].text, { figs: patterns, sound } = mini.halves(kit), song = kitSongs.find((s) => s.kit === name).full;
    same([patterns, sound].flatMap((t) => mini.changed(t, kit)), []);
    const count = [patterns, sound].flatMap(mini.blocks).length;
    assert.equal(count, mini.blocks(kit).filter((b) => !/^(tempo|scale|chords)$/.test(b.key)).length);
    // Every block of it, one at a time, said again.
    for (const b of [patterns, sound].flatMap(mini.blocks)) {
      const { text } = mini.whole(song, [{ ...b, doc: "sound" }]), got = loadKit(engine, text);
      assert.ok(got.ok, `${b.text}: ${JSON.stringify(got)}`);
    }
    const quiet = patterns.replace(/^pattern four .*/m, "pattern four { kick: X -*15 }"), extra = mini.changed(quiet, kit).map((b) => ({ ...b, doc: "figs" }));
    assert.equal(extra.length, 1);
    const { text, whose } = mini.whole(`use ${name}\nkick four\nhat nope(`, extra), got = loadKit(engine, text);
    same(whose[text.split("\n").indexOf("kick four")], { doc: "song", line: 2 });
    same(whose[got.errors[0].line - 1], { doc: "song", line: 3 }, JSON.stringify(got));
    assert.equal(quiet.split("\n")[whose.find((w) => w.doc === "figs").line - 1], "pattern four { kick: X -*15 }");
  }
});

test("what sounds is found in the line that says it", () => {
  const engine = new Engine(wasm), left = new Float32Array(128), right = new Float32Array(128);
  const all = ["bass { - _ - _*2 }, rolling, { _ -*15 } every 4 rev", "stab chase, push level 0.4 out > lowpass(2khz, 0.05), rest", "lead { 8 - 10 - }"];
  assert.equal(mini.parse(all[1], figs, WHO).items.length, 3);
  assert.ok(loadKit(engine, "use techno\nscale D minor\nchords 1'9 6'9/2\n" + all[0] + "\nstab chase, push\n" + all[2]).ok);
  const lines = Object.fromEntries([all[0], "stab chase, push", all[2]].map((l) => [l.split(" ")[0], mini.parse(l, figs, WHO)])), seen = { bass: new Set(), stab: new Set(), lead: new Set() };
  engine.play(true);
  while (engine.step() < 16 * 8) {
    engine.fill(left, right);
    for (const t of engine.where().tracks) if (lines[t.name]) {
      const item = mini.itemAt(lines[t.name], t.pattern);
      assert.ok(item, `${t.name}: ${t.pattern}`);
      seen[t.name].add(lines[t.name].items.indexOf(item));
      if (t.name === "stab") assert.ok(["1'9", "6'9/2"].includes(mini.chordIn(t.pattern)), t.pattern);
    }
  }
  assert.deepEqual([seen.bass.size, seen.stab.size, seen.lead.size], [3, 2, 1]);
});

test("a line that is not a track's is left alone", () => {
  for (const l of ["use techno", "tempo 130", "auto stab lp cutoff 300hz > 5khz over 8", "kit { in > master }", "# kick four", "track kick { play four }", "bas rolling"]) assert.equal(mini.parse(l, figs, WHO), null, l);
  assert.equal(mini.parse("bass level 0.4", figs, WHO).items.length, 0);
  assert.equal(mini.parse("bass nope", figs, WHO).items[0].body, undefined);
  assert.equal(mini.opened("# bass rolling, nope up 2", figs, WHO), `# bass { ${figs.rolling} }, nope up 2`);
});

test("a chord by degree is called by its name", () => {
  const say = (scale, line) => line.split(" ").map((c) => mini.chordName(mini.scaleOf("scale " + scale), c)).join(" ");
  assert.equal(say("F# minor", "1'9 6'7/2 b2'7 5'7sus4/2 5'dom7 2'5"), "F#m9 Dmaj7 Gmaj7 C#7sus4 C#7 G#dim");
  assert.equal(say("D minor", "1'9 6'9 4'9 7'6 5'm9 5'9 2'7 3'add9 5'1"), "Dm9 Bbmaj9 Gm9 C6 Am9 Am7b9 Em7b5 Fadd9 A");
  assert.equal(say("E phrygian", "1'7 2'7 7'7 1'9"), "Em7 Fmaj7 Dm7 Em7b9");
  assert.equal(say("A major", "1'7 5'9 b7'7"), "Amaj7 E9 Gmaj7");
  assert.equal(mini.noteName(mini.scaleOf("scale D minor"), 10), "F");
});
