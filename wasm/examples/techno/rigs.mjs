// Writes dist/rigs.js: the sounds the page offers, one rig a style, out of
// rigs/, each with the gain that levels it. The engine would find the gain by
// itself by rendering the first text it gets, which on a phone is seconds of
// silence at every song. And dist/kit.js: the kit of `use techno`, for mini.html
// to show, with its gain.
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

const kit = { text: read("../../../core/src/kits/techno.synth").trim() }, song = vm.createContext({ Math });
const { compose: written } = vm.runInContext(read("page/moves.js") + "\n" + read("page/code.js") + "\n" + read("page/lines.js") + "\n" + read("page/songs.js") + "\n;({ compose })", song);
const gains = ["0001", "7A3C", "C0DE"].map((n) => {
  engine.boot();
  const got = engine.load(new TextEncoder().encode(written(n).full));
  if (!got.ok) throw new Error(`techno: ${JSON.stringify(got)}`);
  return engine.t.output_gain();
});
kit.gain = +Math.cbrt(gains.reduce((a, b) => a * b)).toFixed(4);
fs.writeFileSync(new URL("dist/kit.js", import.meta.url), "// Made by rigs.mjs out of core/src/kits/techno.synth: edit that.\nconst KIT = " + JSON.stringify(kit, null, 1) + ";\n");
