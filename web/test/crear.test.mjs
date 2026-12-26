import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { initSync, Tatum } from "@tatum/engine/core";
import { aplicar } from "../src/estudio/archivo.ts";
import { entender } from "../src/estudio/cancion.ts";
import { CLASES, borrarVoz, nombreValido, ponerSonido, renombrarVoz, sonidoPropio, vozNueva } from "../src/estudio/crear.ts";

initSync({ module: readFileSync(new URL("../../wasm/js/pkg/tatum_wasm_bg.wasm", import.meta.url)) });
const motor = new Tatum();
const cat = JSON.parse(motor.command('{"op":"catalog"}'));
const vale = (que, t) => {
  const r = JSON.parse(motor.command(JSON.stringify({ op: "text", source: t })));
  assert.ok(r.ok, `${que}: ${JSON.stringify(r.errors)}`);
  return entender(t, cat);
};
const textos = { dark_techno: readFileSync(new URL("../../examples/dark_techno.synth", import.meta.url), "utf8") };
if (process.env.TATUM_CANCION_PRUEBA) textos.prueba = readFileSync(process.env.TATUM_CANCION_PRUEBA, "utf8");
textos.minima = "tempo 124\nscale F# phrygian\ninstrument golpe { kick(F#1) as k  k > out }\npattern cuatro { x - - - }\ntrack bum { play cuatro using golpe level 0.9 }\nscene inicio { track bum { play cuatro using golpe } }\narrange { inicio x8 }\n";

for (const [n, t] of Object.entries(textos)) {
  test(`${n}: a voice of each kind comes in, sounds in its part, and goes`, () => {
    let c = vale("como es", t);
    for (const k of CLASES) {
      const r = vozNueva(c, c.partes.at(-1), k.id);
      const d = vale(k.id, r.texto);
      assert.ok(d.partes.at(-1).escena.pistas.some((x) => x.nombre === r.nombre), k.id);
      assert.equal(d.a.pistas.length, c.a.pistas.length + 1);
      const e = vale(`borrar ${k.id}`, aplicar(r.texto, borrarVoz(d, r.nombre)));
      assert.ok(!e.a.pistas.some((x) => x.nombre === r.nombre));
    }
  });
  test(`${n}: every voice takes another name, another sound, and a sound of its own`, () => {
    const c = vale("como es", t);
    for (const p of c.a.pistas) {
      const d = vale(`renombrar ${p.nombre}`, aplicar(t, renombrarVoz(c, p.nombre, "otra cosa")));
      assert.equal(d.a.escenas.flatMap((e) => e.pistas).filter((x) => x.nombre === "otra_cosa").length, c.a.escenas.flatMap((e) => e.pistas).filter((x) => x.nombre === p.nombre).length);
      if (!p.usa) continue;
      const q = c.partes.find((x) => x.escena.pistas.some((y) => y.nombre === p.nombre));
      for (const donde of [null, q ?? null]) {
        const r = sonidoPropio(c, p.nombre, p.usa.t, donde);
        const e = vale(`propio ${p.nombre}`, aplicar(t, r.cambios));
        assert.ok(e.a.sonidos.some((x) => x.nombre === r.nombre));
      }
      vale(`sonido ${p.nombre}`, aplicar(t, ponerSonido(c, p.nombre, p.usa.t)));
    }
  });
}
test("a name is letters and not the language's", () => {
  assert.equal(nombreValido("Mí Bombo 2"), "mi_bombo_2");
  for (const x of ["kick", "g", "c2", "123", " ", "x4"]) assert.equal(nombreValido(x), null, x);
});
