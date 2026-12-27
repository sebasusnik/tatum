import assert from "node:assert/strict";
import { test } from "node:test";
import { contexto, diferencia, meter, revisar } from "../src/estudio/pedidos.ts";
import { leer } from "../src/estudio/archivo.ts";

const T = `tempo 120
module bass b { cutoff 0.5 }
pattern p { C2 - - - }
track a { play p using b }
scene uno {
  auto b cutoff 0.2 > 0.5
  track a { play p using b }
}
arrange { uno x4 }
`;
const o = (bloques, partes = []) => ({ nombre: "x", que: "", bloques, partes });

test("a block takes the place of the one of its name", () => {
  const t = meter(T, o(["pattern p { C2 - C2 - }"]));
  assert.equal(t, T.replace("C2 - - -", "C2 - C2 -"));
});
test("a new voice comes in with its sound, its pattern and its part", () => {
  const t = meter(T, o(["instrument s { osc(saw) as o\n o > out }", "pattern q { x - }", "track n { play q using s }"], [{ escena: "uno", linea: "track n { play q using s }" }]));
  const a = leer(t);
  assert.deepEqual(a.sonidos.map((s) => s.nombre), ["b", "s"]);
  assert.deepEqual(a.pistas.map((s) => s.nombre), ["a", "n"]);
  assert.deepEqual(a.escenas[0].pistas.map((s) => s.nombre), ["a", "n"]);
  assert.equal(a.arreglo.entradas.length, 1);
});
test("a curve replaces the one on the same thing", () => {
  const t = meter(T, o([], [{ escena: "uno", linea: "auto b cutoff 0.9 > 0.1" }]));
  assert.equal(leer(t).escenas[0].curvas.length, 1);
  assert.match(t, /0\.9 > 0\.1/);
});
test("what does not fit is refused with its reason", () => {
  assert.throws(() => meter(T, o(["hola"])), /bloque/);
  assert.throws(() => meter(T, o([], [{ escena: "dos", linea: "track a { play p }" }])), /dos/);
  assert.throws(() => revisar({}), /opciones/);
});
test("the difference is what goes and what comes; the context has the voice whole", () => {
  assert.deepEqual(diferencia("a\nb\nc", "a\nd\nc"), { sale: ["b"], entra: ["d"] });
  const c = contexto(leer(T), { voz: "a", escena: "uno", sonido: "b" });
  for (const x of ["pattern p { C2", "cutoff 0.5", "scene uno", "VOZ ELEGIDA: a"]) assert.ok(c.includes(x), x);
});
