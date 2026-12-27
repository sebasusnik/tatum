// What changed is listed place by place, and each put back alone: the rest
// stays, and with all of them back the song is the one there was.
import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync, readdirSync } from "node:fs";
import { aplicar } from "../src/estudio/archivo.ts";
import { entender } from "../src/estudio/cancion.ts";
import { comparar, juntar, volverTodo } from "../src/estudio/comparar.ts";
import * as ed from "../src/estudio/ediciones.ts";

const { initSync, Tatum } = await import("../../wasm/js/pkg/tatum_wasm.js");
initSync({ module: readFileSync(new URL("../../wasm/js/pkg/tatum_wasm_bg.wasm", import.meta.url)) });
const t = new Tatum();
const cmd = (m) => JSON.parse(t.command(JSON.stringify(m)));
const cat = cmd({ op: "catalog" });
const lee = (x) => entender(x, cat);

const BASE = `tempo 120
module bass grave { osc1_wave saw cutoff 0.8 resonance 30% decay 120ms }
instrument tapa {
  osc(sine) as onda
  adsr(0.01, 0.1, 1, 0.1) as forma
  onda > forma
  forma > out
}
pattern p { C2 - - - }
pattern q { C3 - E3 - }
track bajo { play p using grave level 0.5 }
track techo { play q using tapa level 0.4
              out > saturate(2) > master }
scene uno {
  auto grave cutoff 0.4 > 0.6
  track bajo { play p using grave }
  track techo { play q using tapa }
}
scene dos {
  track bajo { play p using grave }
}
arrange { uno x4 dos x4 }
`;
/** One hand's change, as text put for text. */
const cambia = (x, ...pares) => pares.reduce((s, [a, b]) => (assert.ok(s.includes(a), a), s.replace(a, b)), x);

test("the same song said another way has no changes", () => {
  assert.deepEqual(comparar(lee(BASE), lee(cambia(BASE, ["level 0.5", "level 0.50"], ["resonance 30%", "resonance 0.3"], ["saturate(2)", "saturate(2.0)"])), cat), []);
});

test("each change says whose it is and where, and goes back alone", () => {
  const ahora = cambia(BASE, ["level 0.5", "level 0.9"], ["0.4 > 0.6", "0.7 > 0.9"], ["saturate(2)", "saturate(5)"], ["C3 - E3 -", "C3 - G3 -"], ["scene dos {", "scene dos {\n  auto grave cutoff 0.2 > 0.2"], ["adsr(0.01", "adsr(0.5"]);
  const base = lee(BASE);
  const ds = comparar(base, lee(ahora), cat);
  const donde = (d) => [d.voz, d.parte];
  assert.deepEqual(Object.fromEntries(ds.map((d) => [d.id, donde(d)])), {
    "sonido/tapa/1": ["techo", null], "voz/bajo/level": ["bajo", null], "efectos/techo/0": ["techo", null],
    "notas/q": ["techo", null], "parte/uno/~grave.cutoff": ["bajo", "uno"], "parte/dos/~grave.cutoff": ["bajo", "dos"],
  });
  for (const d of ds) {
    const vuelto = aplicar(ahora, d.volver);
    assert.deepEqual(comparar(base, lee(vuelto), cat).map((x) => x.id), ds.filter((x) => x !== d).map((x) => x.id), d.id);
    assert.ok(cmd({ op: "text", source: vuelto }).ok, d.id);
  }
  assert.equal(volverTodo(base, ahora, cat, () => true), BASE);
  const solo = volverTodo(base, ahora, cat, (d) => d.parte === "uno");
  assert.ok(solo.includes("0.4 > 0.6") && solo.includes("0.2 > 0.2"));
});

test("what came goes, and what went comes back", () => {
  const ahora = cambia(BASE, ["  track techo { play q using tapa }\n", ""], ["scene dos {", "scene dos {\n  track techo { play q using tapa }"], ["out > saturate(2) > master", "out > tape(0.3) > saturate(2) > master"], [" level 0.4", ""]);
  const base = lee(BASE);
  assert.equal(comparar(base, lee(ahora), cat).length, 4);
  const vuelto = volverTodo(base, ahora, cat, () => true);
  assert.deepEqual(comparar(base, lee(vuelto), cat), []);
  assert.ok(cmd({ op: "text", source: vuelto }).ok);
});

test("a change in any example is found and undone", () => {
  const DIR = new URL("../../examples/", import.meta.url);
  let vistos = 0;
  for (const f of readdirSync(DIR).filter((x) => x.endsWith(".synth"))) {
    const texto = readFileSync(new URL(f, DIR), "utf8");
    if (/^\s*use\s+"/m.test(texto)) continue;
    const base = lee(texto);
    assert.deepEqual(comparar(base, base, cat), [], f);
    const q = base.partes[0];
    const l = base.lineas.find((x) => x.tramos[0]);
    if (!q || !l) continue;
    const otro = aplicar(texto, ed.ponerCurva(base, l, q, l.tramos[0].puntos.map((x) => x * 0.5 + l.escala.max * 0.25)));
    const ds = comparar(base, lee(otro), cat);
    assert.equal(ds.length, 1, f);
    assert.equal(aplicar(otro, ds[0].volver), texto, f);
    vistos++;
  }
  assert.ok(vistos > 3);
});

test("one turn over many parts is told on one line, and all of it goes back", () => {
  const d = (voz, parte, que) => ({ id: `${parte}/${que}`, voz, parte, que, dice: "", volver: [] });
  const r = juntar([d("a", null, "x"), d("a", null, "y"), ...["p", "q", "r", "s"].map((p) => d("a", p, "y")), d("a", "p", "z"), d("b", "p", "y")]);
  assert.deepEqual(r.map((x) => [x.voz, x.parte, x.que, x.ds.length]), [["a", null, "x", 1], ["a", null, "y", 5], ["a", "p", "z", 1], ["b", "p", "y", 1]]);
});
