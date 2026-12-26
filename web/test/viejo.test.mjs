// What a hand holds may be from before another change: it is found again in
// the text as it is, or refused, and never written over something else.
import assert from "node:assert/strict";
import { test } from "node:test";
import { aplicar, leer } from "../src/estudio/archivo.ts";
import { entender } from "../src/estudio/cancion.ts";
import * as ed from "../src/estudio/ediciones.ts";
import { fundir } from "../src/estudio/pedidos.ts";

const T = `tempo 120
module bass b { osc1_wave saw cutoff 0.8 resonance 30% decay 120ms osc2_pitch -12st sustain 0 }
instrument s {
  osc(sine) as onda
  adsr(0.01, 0.1, 1, 0.1) as forma
  onda > forma
  forma > out
}
pattern p { C2 - - - }
track t { play p using s }
scene uno {
  auto t level 0.2 > 0.5
  track t { play p using s }
}
arrange { uno x4 }
`;
test("a module on one line keeps its other parameters", () => {
  const m = leer(T).sonidos[0];
  assert.deepEqual(m.ajustes.map((o) => T.slice(o.i, o.f)), ["osc1_wave saw", "cutoff 0.8", "resonance 30%", "decay 120ms", "osc2_pitch -12st", "sustain 0"]);
  assert.equal(aplicar(T, ed.ponerOpcion(T, m, m.ajustes, "cutoff", "0.5")), T.replace("cutoff 0.8", "cutoff 0.5"));
});
test("a part and a wire held through another change are found where they are now", () => {
  const [vieja, k] = [entender(T, null).partes[0], leer(T).sonidos[1].cables[0]];
  const t = T.replace("tempo 120", "tempo 98").replace("0.8 res", "0.8123 res");
  const c = entender(t, null);
  assert.equal(aplicar(t, ed.ponerCurva(c, { destino: "t.level" }, vieja, [0.1, 0.9])), t.replace("0.2 > 0.5", "0.1 > 0.9"));
  assert.equal(aplicar(t, ed.desconectar(c, "s", k)), t.replace("  onda > forma\n", ""));
  const sin = t.replace("  onda > forma\n", "");
  assert.throws(() => ed.desconectar(entender(sin, null), "s", k), /ya no está/);
});
test("what was written by hand joins what changed meanwhile, or is refused", () => {
  const ahora = T.replace("tempo 120", "tempo 98");
  const mio = T.replace("uno x4", "uno x8");
  assert.equal(fundir(T, mio, ahora), ahora.replace("uno x4", "uno x8"));
  assert.throws(() => fundir(T, T.replace("tempo 120", "tempo 130"), ahora), /mismo lugar/);
});
