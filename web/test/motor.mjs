// The voices in the loop that ships, played by the engine as the browser
// plays them. Shared by the tests, which run a file each at the same time.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { CC_CONEXION } from "../src/designer/conexiones.ts";
import { IDS, MAX, PERILLAS } from "../src/designer/perillas.ts";
import { textoVivo } from "../src/designer/texto.ts";
import { EDITABLES, VOCES, voz } from "../src/designer/voces.ts";

const { initSync, Tatum, wasm_memory } = await import("../../wasm/js/pkg/tatum_wasm.js");
initSync({ module: readFileSync(new URL("../../wasm/js/pkg/tatum_wasm_bg.wasm", import.meta.url)) });

const leer = (n) => readFileSync(new URL(`../src/designer/${n}`, import.meta.url), "utf8");
export const PARTES = {
  loop: leer("loop.synth"),
  voces: Object.fromEntries(EDITABLES.map((id) => [id, leer(`voces/${id}.synth`)])),
};
const RATE = 44100;
export const SIN = Object.fromEntries(VOCES.map((v) => [v.id, []]));
export const DE_FABRICA = Object.fromEntries(VOCES.map((v) => [v.id, v.conexiones]));

export function cargar(texto) {
  const t = new Tatum();
  const cmd = (m) => JSON.parse(t.command(JSON.stringify(m)));
  const r = cmd({ op: "text", source: texto });
  assert.equal(r.ok, true, JSON.stringify(r));
  const tocar = (segundos) => {
    const bloques = Math.ceil((segundos * RATE) / 128);
    const out = new Float32Array(bloques * 128);
    for (let i = 0; i < bloques; i++) {
      const ptr = t.process(128) >>> 0;
      const mem = new Float32Array(wasm_memory().buffer, ptr, 256);
      for (let k = 0; k < 128; k++) out[i * 128 + k] = (mem[2 * k] + mem[2 * k + 1]) / 2;
    }
    return out;
  };
  return { cmd, tocar, pad: (n) => cmd({ op: "midi", bytes: [0x99, n, 100] }) };
}

/** The page's text with the knobs where they start, but for `cambios` on one voice. */
export function vivo({ con = SIN, id = "bajo", cambios = {} } = {}) {
  const m = cargar(textoVivo(PARTES, con));
  const lecturas = {};
  for (const v of EDITABLES) {
    m.cmd({ op: "voice", to: v });
    const s = { ...voz(v).original, ...(v === id ? cambios : {}) };
    lecturas[v] = PERILLAS.flatMap((p) => {
      const { readings } = m.cmd({ op: "knob", cc: p.cc, value: s[p.id] });
      assert.ok(readings.length > 0, `${v} ${p.id} moves nothing`);
      return readings;
    });
    for (const c of con[v]) m.cmd({ op: "knob", cc: CC_CONEXION + c.id, value: c.cuanto });
  }
  return { ...m, lecturas };
}
const energia = (x) => x.reduce((e, s) => e + s * s, 0) / x.length;
export const db = (x) => 10 * Math.log10(energia(x) + 1e-12);
/** What is left of `a` once `b`, at its best level, is taken away, against `a`. */
export function distinto(a, b, nivelado = false) {
  let ab = 0;
  let bb = 0;
  for (let i = 0; i < a.length; i++) {
    ab += a[i] * b[i];
    bb += b[i] * b[i];
  }
  const g = nivelado ? ab / (bb + 1e-12) : 1;
  return db(a.map((s, i) => s - g * b[i])) - db(a);
}

export function solo(opciones) {
  const m = vivo(opciones);
  m.cmd({ op: "solo", track: opciones.id ?? "bajo" });
  m.cmd({ op: "start" });
  // Past the slowest attack, into the second note of the longest pattern.
  m.tocar(opciones.id === "aire" ? 2.4 : 0.25);
  return m.tocar(2);
}

/** Every knob of a voice, from one end to the other. */
export function cadaPerilla(id) {
  for (const p of IDS) {
    const [nada, todo] = [0, MAX].map((v) => solo({ id, cambios: { [p]: v } }));
    assert.ok(distinto(todo, nada) > -14, `${p} sounds the same at both ends`);
    for (const x of [nada, todo]) assert.ok(x.every((s) => Number.isFinite(s) && Math.abs(s) < 1), `${p} overloads`);
  }
}
