// The designer without a page: its knobs as numbers and words, and its voice
// in the loop that ships, played by the engine as the browser plays it.
// `npm test`, after `npm run build` in wasm/js.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  IDS,
  MAX,
  ORIGINAL,
  PERILLAS,
  enEscala,
  enPalabras,
  iguales,
  seguir,
  variantes,
} from "../src/designer/perillas.ts";

const { initSync, Tatum, wasm_memory } = await import("../../wasm/js/pkg/tatum_wasm.js");
initSync({ module: readFileSync(new URL("../../wasm/js/pkg/tatum_wasm_bg.wasm", import.meta.url)) });

const leer = (n) => readFileSync(new URL(`../src/designer/${n}`, import.meta.url), "utf8");
const TEXTO = `${leer("loop.synth")}\n${leer("bajo.synth")}`;
const RATE = 44100;

function motor(sonido = ORIGINAL) {
  const t = new Tatum();
  const cmd = (m) => JSON.parse(t.command(JSON.stringify(m)));
  const r = cmd({ op: "text", source: TEXTO });
  assert.equal(r.ok, true, JSON.stringify(r));
  for (const p of PERILLAS) {
    const { readings } = cmd({ op: "knob", cc: p.cc, value: sonido[p.id] });
    assert.ok(readings.length > 0, `${p.id} moves nothing`);
  }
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
  return { cmd, tocar, pausa: () => cmd({ op: "midi", bytes: [0x99, 127, 100] }) };
}
const db = (x) => 10 * Math.log10(x.reduce((e, s) => e + s * s, 0) / x.length + 1e-12);
/** What is left of `a` once `b` is taken away, against `a`. */
const distinto = (a, b) => db(a.map((s, i) => s - b[i])) - db(a);

function solo(sonido) {
  const m = motor(sonido);
  m.cmd({ op: "solo", track: "bajo" });
  m.cmd({ op: "start" });
  m.tocar(0.5);
  return m.tocar(2);
}

test("every knob is heard from end to end, and none overloads", () => {
  for (const id of IDS) {
    const [nada, todo] = [0, MAX].map((v) => solo({ ...ORIGINAL, [id]: v }));
    assert.ok(distinto(todo, nada) > -12, `${id} sounds the same at both ends`);
    for (const x of [nada, todo]) assert.ok(x.every((s) => Number.isFinite(s) && Math.abs(s) < 1), `${id} overloads`);
  }
});

test("paused, the line rests and the keys play; playing, the line is there", () => {
  const m = motor();
  m.pausa();
  for (const t of ["pum", "fig"]) m.cmd({ op: "mute", track: t });
  m.cmd({ op: "start" });
  assert.ok(db(m.tocar(1)) < -100, "something sounds while paused");
  m.cmd({ op: "midi", bytes: [0x90, 42, 100] });
  assert.ok(db(m.tocar(0.2)) > -40, "a key is mute while paused");
  m.cmd({ op: "midi", bytes: [0x80, 42, 0] });
  m.tocar(1.5);
  m.pausa();
  assert.ok(db(m.tocar(1)) > -45, "the line did not come back");
});

test("a knob of the keyboard never jumps the screen, nor goes dead", () => {
  assert.equal(seguir(42, undefined, 100), 42, "the first message only says where it is");
  assert.ok(seguir(42, 100, 101) > 42 && seguir(42, 100, 101) < 46);
  assert.ok(seguir(42, 100, 99) < 42);
  for (const [pantalla, metal, hasta] of [[42, 100, 127], [90, 3, 0], [0, 60, 127], [127, 60, 0]]) {
    let v = pantalla;
    const d = Math.sign(hasta - metal);
    for (let m = metal; m !== hasta; m += d) {
      const n = seguir(v, m, m + d);
      assert.ok(d > 0 ? n >= v : n <= v, "it went the other way");
      v = n;
    }
    assert.equal(v, hasta, "both ends are reached together");
  }
});

test("the variants differ from the sound they start at", () => {
  const extremos = [ORIGINAL, Object.fromEntries(IDS.map((i) => [i, 0])), Object.fromEntries(IDS.map((i) => [i, MAX]))];
  for (const base of extremos) {
    for (const vuelta of [0, 1, 2]) {
      const vs = variantes(base, vuelta);
      assert.ok(vs.length >= 2);
      assert.equal(new Set(vs.map((v) => v.nombre)).size, vs.length);
      for (const v of vs) assert.ok(!iguales(v.sonido, base), v.nombre);
    }
  }
});

test("a position reads as words", () => {
  assert.equal(enPalabras("rareza", 0), "normal del todo");
  assert.equal(enPalabras("brillo", 64), "entre oscuro y brillante");
  assert.equal(enPalabras("brillo", 110), "bastante brillante");
});

test("a key off the scale lights the note it sounds", () => {
  const frigia = [0, 1, 3, 5, 7, 8, 10];
  assert.equal(enEscala(42, 6, frigia), 42);
  assert.equal(enEscala(44, 6, frigia), 43);
});
