// Writes dist/rigs.js: the sounds the page offers, one rig a style, out of
// rigs/, each with the gain that levels it. The engine would find the gain by
// itself by rendering the first text it gets, which on a phone is seconds of
// silence at every song. And dist/kit.js: the kits of `use techno` and `use
// psytrance`, for mini.html to show, each with its gain.
import fs from "node:fs";
import vm from "node:vm";
const LABELS = { niebla: "Niebla", hipnosis: "Hipnosis", metal: "Metal", subsuelo: "Subsuelo", detroit: "Detroit", maquina: "Máquina", robo: "Robo" };
const read = (f) => fs.readFileSync(new URL(f, import.meta.url), "utf8");
const rigs = Object.fromEntries(Object.entries(LABELS).map(([name, label]) => [name, { label, text: read(`rigs/${name}.synth`).trim() }]));

const scope = vm.createContext({ console, WebAssembly, Uint8Array, Float32Array, JSON, Math });
const { Engine, compose } = vm.runInContext(
  read("dist/engine.js") + "\nconst RIGS = " + JSON.stringify(rigs) + ";\n" + read("page/moves.js") + "\n" + read("page/compose.js") + "\n;({ Engine, compose })", scope);
const engine = new Engine(fs.readFileSync(new URL("dist/tatum.wasm", import.meta.url)));
const songs = Array.from({ length: 200 }, (_, i) => compose(((i * 40503 + 17) % 65536).toString(16)));
for (const [name, rig] of Object.entries(rigs)) {
  const text = vm.runInContext("rigText", scope);
  const gains = songs.filter((s) => s.rig === name).slice(0, 2).map((s) => {
    engine.boot();
    const got = engine.load(new TextEncoder().encode(text(name, s) + "\n" + s.full));
    if (!got.ok) throw new Error(`${name}: ${JSON.stringify(got)}`);
    return engine.t.output_gain();
  });
  rig.gain = +Math.sqrt(gains[0] * gains[1]).toFixed(4);
}
fs.writeFileSync(new URL("dist/rigs.js", import.meta.url), "// Made by rigs.mjs out of rigs/*.synth: edit those.\nconst RIGS = " + JSON.stringify(rigs, null, 1) + ";\n");

const KITS = Object.fromEntries(["techno", "psytrance"].map((name) => [name, { text: read(`../../../core/src/kits/${name}.synth`).trim() }]));
const song = vm.createContext({ Math, KITS });
const { compose: written, kitOf } = vm.runInContext(read("page/moves.js") + "\n" + read("page/code.js") + "\n" + read("page/lines.js") + "\n" + read("page/songs.js") + "\n;({ compose, kitOf })", song);
for (const name in KITS) {
  const gains = songs.map((s) => s.seed).filter((n) => kitOf(n) === name).slice(0, 3).map((n) => {
    engine.boot();
    const got = engine.load(new TextEncoder().encode(written(n).full));
    if (!got.ok) throw new Error(`${name}: ${JSON.stringify(got)}`);
    return engine.t.output_gain();
  });
  KITS[name].gain = +Math.cbrt(gains.reduce((a, b) => a * b)).toFixed(4);
}
fs.writeFileSync(new URL("dist/kit.js", import.meta.url), "// Made by rigs.mjs out of core/src/kits/*.synth: edit those.\nconst KITS = " + JSON.stringify(KITS, null, 1) + ";\n");
