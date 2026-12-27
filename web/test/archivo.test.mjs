// The song reader against the engine: on every example, both see the same
// tracks, patterns and steps, and an edit moves nothing but its own characters.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { aplicar, leer } from "../src/estudio/archivo.ts";

const { initSync, Tatum } = await import("../../wasm/js/pkg/tatum_wasm.js");
initSync({ module: readFileSync(new URL("../../wasm/js/pkg/tatum_wasm_bg.wasm", import.meta.url)) });

const DIR = new URL("../../examples/", import.meta.url);
const canciones = readdirSync(DIR)
  .filter((f) => f.endsWith(".synth"))
  .map((f) => ({ f, texto: readFileSync(new URL(f, DIR), "utf8") }));

function cargar(texto) {
  const t = new Tatum();
  const cmd = (m) => JSON.parse(t.command(JSON.stringify(m)));
  cmd({ op: "output_gain", gain: 1 });
  const r = cmd({ op: "text", source: texto });
  assert.equal(r.ok, true, JSON.stringify(r).slice(0, 300));
  return cmd;
}
const juntos = (x) => [...new Set(x)].sort();

test("every example reads as the engine reads it", () => {
  assert.ok(canciones.length > 20);
  for (const { f, texto } of canciones) {
    const cmd = cargar(texto);
    const a = leer(texto);
    const s = cmd({ op: "song" });
    assert.deepEqual(juntos(a.pistas.map((p) => p.nombre)), juntos(s.tracks.map((t) => t.name)), f);
    assert.deepEqual(juntos(a.patrones.map((p) => p.nombre)), juntos(s.patterns), f);
    for (const { name } of s.tracks) {
      const { pattern } = cmd({ op: "pattern_get", track: name });
      const mio = a.patrones.filter((p) => p.nombre === pattern.name).pop();
      assert.equal(Math.max(...mio.carriles.map((c) => c.pasos.length)), pattern.length, `${f} ${pattern.name}`);
      pattern.lanes.forEach((lane, i) =>
        lane.steps.forEach((paso, j) =>
          assert.equal(mio.carriles[i].pasos[j]?.t === "-", paso.kind === "rest", `${f} ${pattern.name} ${j}`),
        ),
      );
    }
    const autos = texto.split("\n").filter((l) => /^\s*auto\s/.test(l)).length;
    const curvas = [...a.curvas, ...a.escenas.flatMap((e) => e.curvas)];
    assert.equal(curvas.length, autos, f);
    assert.ok(curvas.every((c) => c.puntos.length >= 2 && c.destino), f);
  }
});

test("a value put back in its own place leaves the text as it was", () => {
  for (const { f, texto } of canciones) {
    const a = leer(texto);
    const lugares = [
      ...a.escenas.flatMap((e) => e.curvas.flatMap((c) => c.puntos)),
      ...a.sonidos.flatMap((s) => (s.clase === "grafo" ? s.nodos.flatMap((n) => n.args.map((x) => x.v)) : [])),
      ...a.pistas.flatMap((p) => p.cadena.flatMap((n) => n.args.map((x) => x.v))),
    ];
    assert.equal(aplicar(texto, lugares.map((l) => ({ i: l.i, f: l.f, por: texto.slice(l.i, l.f) }))), texto, f);
    for (const n of a.escenas.flatMap((e) => e.curvas.flatMap((c) => c.puntos)))
      assert.equal(parseFloat(texto.slice(n.i, n.f).replace(/\s/g, "")), n.n, f);
  }
});

test("an operator's envelope is read whole, and what follows it too", () => {
  const [m] = leer("module fm x {\n  op0_envelope 0.2 0.4 0.6 0.8 level 2.0\n  attack 5 ms\n}\n").sonidos;
  assert.deepEqual(m.ajustes.map((o) => [o.clave, ...o.valores.map((v) => v.t)]), [["op0_envelope", "0.2", "0.4", "0.6", "0.8"], ["level", "2.0"], ["attack", "5", "ms"]]);
});
