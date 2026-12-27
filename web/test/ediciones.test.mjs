// Every change the screen can make, made on real songs: the engine takes the
// text that comes out, and what was not touched reads as it did.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { aplicar } from "../src/estudio/archivo.ts";
import * as ed from "../src/estudio/ediciones.ts";
import { argsDe, enCurva, enParte, entender, escalaDeArg, nodoDe, patronDe, valorDe } from "../src/estudio/cancion.ts";

const { initSync, Tatum } = await import("../../wasm/js/pkg/tatum_wasm.js");
initSync({ module: readFileSync(new URL("../../wasm/js/pkg/tatum_wasm_bg.wasm", import.meta.url)) });
const motor = () => {
  const t = new Tatum();
  const cmd = (m) => JSON.parse(t.command(JSON.stringify(m)));
  cmd({ op: "output_gain", gain: 1 });
  return cmd;
};
const cat = motor()({ op: "catalog" });

// A song of one's own beside the examples, when this machine has it.
const propia = process.env.TATUM_CANCION_PRUEBA;
const canciones = [
  ...["warp_drive", "dark_techno", "liquid_dnb", "techno_robot", "psytech_goa"].map((n) => new URL(`../../examples/${n}.synth`, import.meta.url)),
  ...(propia && existsSync(propia) ? [propia] : []),
].map((f) => ({ f: String(f).split("/").pop(), texto: readFileSync(f, "utf8") }));

const cmd = motor();
function probar(que, texto, cambios) {
  assert.ok(cambios.length, `${que}: no cambió nada`);
  const nuevo = aplicar(texto, cambios);
  const r = cmd({ op: "text", source: nuevo });
  assert.equal(r.ok, true, `${que}: ${JSON.stringify(r.errors ?? r.error)?.slice(0, 300)}`);
  return entender(nuevo, cat);
}

for (const { f, texto } of canciones) {
  const c = entender(texto, cat);
  const p = c.partes.find((x) => x.compases >= 4 && x.escena.pistas.length > 1) ?? c.partes[0];

  test(`${f}: parts are copied, split, moved, stretched and taken out`, () => {
    const total = c.compases;
    assert.equal(probar("duplicar", texto, ed.duplicarParte(c, p).cambios).compases, total + p.compases);
    const { cambios, nombre } = ed.partirParte(c, p, p.compases / 2);
    const partida = probar("partir", texto, cambios);
    assert.equal(partida.compases, total);
    // The two halves draw the line the whole drew.
    const media = partida.partes.find((x) => x.escena.nombre === nombre);
    const corte = media.desde - p.desde;
    for (const k of p.escena.curvas) {
      const antes = k.puntos.map((x) => x.n);
      const despues = media.escena.curvas.find((x) => x.destino === k.destino).puntos.map((x) => x.n);
      const rango = Math.max(...antes.map(Math.abs)) || 1;
      assert.ok(Math.abs(enCurva(despues, 0.5) - enCurva(antes, (corte + (p.compases - corte) / 2) / p.compases)) < rango * 0.03, k.destino);
    }
    assert.equal(probar("estirar", texto, ed.largoParte(c, p, p.compases + 4)).compases, total + 4);
    if (c.partes.length > 2) {
      const movida = probar("mover", texto, ed.moverParte(c, c.partes[0], 2));
      assert.equal(movida.partes[1].escena.nombre, c.partes[0].escena.nombre);
      assert.equal(probar("quitar", texto, ed.quitarParte(c, p)).compases, total - p.compases);
    }
    probar("separar", texto, ed.separarParte(c, p));
  });

  test(`${f}: a curve is drawn, and one is started where there was none`, () => {
    for (const l of c.lineas) {
      const lugar = l.tramos.find(Boolean);
      if (l.escala.max === l.escala.min) continue;
      const v = [0.2, 0.7, 0.4].map((x) => l.escala.min + x * (l.escala.max - l.escala.min));
      const d = probar(`curva ${l.destino}`, texto, ed.ponerCurva(c, l, lugar.parte, v));
      const n = d.lineas.find((x) => x.destino === l.destino).tramos.find((t) => t?.parte.k === lugar.parte.k).puntos;
      n.forEach((x, i) => assert.ok(Math.abs(x - v[i]) <= Math.abs(v[i]) * 0.001 + 1e-6));
    }
    const voz = p.escena.pistas[0].nombre;
    if (!p.escena.curvas.some((k) => k.destino === `${voz}.level`))
      probar("curva nueva", texto, ed.ponerCurva(c, { destino: `${voz}.level` }, p, [0.2, 0.6]));
  });

  test(`${f}: voices come and go, and a pattern is one's own`, () => {
    const voz = p.escena.pistas[0].nombre;
    const sin = probar("sacar", texto, ed.sacarVoz(c, p, voz));
    assert.equal(enParte(sin.partes[p.k], voz), undefined);
    const falta = c.a.pistas.find((t) => !enParte(p, t.nombre));
    if (falta) assert.ok(enParte(probar("meter", texto, ed.meterVoz(c, p, falta.nombre)).partes[p.k], falta.nombre));
    probar("transformar", texto, ed.ponerCambios(c, p, voz, "every 4 rev"));
    const propio = ed.patronPropio(c, p, voz);
    const d = probar("patrón propio", texto, propio.cambios);
    const pat = patronDe(d, propio.nombre);
    const t = pat.carriles[0].pasos[0].t === "-" ? (pat.carriles[0].etiqueta ? "x" : "1.2") : "-";
    const e = probar("paso", d.a.texto, ed.ponerPasos(d, propio.nombre, [{ carril: 0, paso: 0, t }]));
    assert.equal(patronDe(e, propio.nombre).carriles[0].pasos[0].t, t);
    const largo = pat.carriles[0].pasos.length;
    for (const n of [largo + 5, Math.max(1, largo - 3)]) {
      const g = probar(`largo ${n}`, d.a.texto, ed.largoPatron(d, propio.nombre, n));
      assert.ok(patronDe(g, propio.nombre).carriles.every((k) => k.pasos.length === n));
    }
  });

  test(`${f}: every argument of every node takes a value`, () => {
    const cadenas = [...c.a.pistas.map((x) => [x.cadena, true]), ...c.a.cadenas.map((x) => [x.nodos, true]), ...c.a.sonidos.filter((s) => s.clase === "grafo").map((s) => [s.nodos, false])];
    const vistos = new Set();
    for (const [nodos, enCadena] of cadenas)
      for (const n of nodos) {
        const def = nodoDe(cat, n.tipo);
        if (!def || vistos.has(n.tipo + enCadena)) continue;
        vistos.add(n.tipo + enCadena);
        for (const a of argsDe(def, enCadena)) {
          // One that asks for others beside it is refused with its reason.
          if (a.name === "width" && !n.args.some((x) => x.palabra === "pulse")) continue;
          if (/^(e[adsr]|edepth|lfo_\w+|makeup|bars|hz|sag|knee|fast|mid|chirp)$/.test(a.name)) continue;
          const v = a.whole ? Math.round((a.min + a.max) / 2) : a.min + (Math.min(a.max, a.min > 0 ? a.min * 8 : a.min + 4) - a.min) / 2;
          const x = escalaDeArg(a).escribir(v);
          const d = probar(`${n.tipo}.${a.name} = ${x}`, texto, ed.ponerArg(n, cat, a.name, x));
          const todos = [...d.a.pistas.flatMap((y) => y.cadena), ...d.a.cadenas.flatMap((y) => y.nodos), ...d.a.sonidos.flatMap((s) => (s.clase === "grafo" ? s.nodos : []))];
          const mismo = todos.find((y) => y.i === n.i);
          assert.ok(Math.abs(valorDe(mismo, def, a.name) - v) <= Math.abs(v) * 0.001 + 1e-6, `${n.tipo}.${a.name}: ${valorDe(mismo, def, a.name)} por ${v}`);
        }
      }
  });

  test(`${f}: effects go in, out and around; a graph is opened, wired and grown`, () => {
    for (const def of cat.nodes.filter((n) => n.in_chains)) probar(`meter ${def.name}`, texto, ed.meterEfecto(c, cat, c.a.pistas[0].nombre, 0, def.name));
    const t = c.a.pistas.find((x) => x.cadena.length > 3);
    if (t) {
      t.cadena.slice(0, -1).forEach((n, k) => probar(`sacar ${n.tipo}`, texto, ed.sacarEfecto(c, t.nombre, k)));
      probar("sacar efecto", texto, ed.sacarEfecto(c, t.nombre, 0));
      const d = probar("mover efecto", texto, ed.cadenasDe(c, t.nombre).flatMap((k) => ed.moverEfecto(c, k, 0, 1)));
      assert.equal(d.a.pistas.find((x) => x.nombre === t.nombre).cadena[1].tipo, t.cadena[0].tipo);
    }
    for (const s of c.a.sonidos.filter((x) => x.clase === "grafo")) {
      const d = probar(`desplegar ${s.nombre}`, texto, ed.desplegar(c, s.nombre).cambios);
      const n = d.a.sonidos.find((x) => x.nombre === s.nombre);
      assert.equal(n.nodos.length, s.nodos.length, s.nombre);
      assert.equal(n.cables.length, s.cables.length, s.nombre);
      const { cambios, alias } = ed.meterNodo(d, cat, s.nombre, "gain");
      const e = entender(aplicar(d.a.texto, cambios), cat);
      const fuente = e.a.sonidos.find((x) => x.nombre === s.nombre).cables.find((k) => k.a === "out")?.de;
      if (fuente) probar("conectar", e.a.texto, [...ed.conectar(e, s.nombre, fuente, alias, "")]);
    }
    const s = c.a.sonidos.find((x) => x.clase === "grafo");
    if (s)
      for (const def of cat.nodes.filter((n) => n.category !== "instrument setting")) {
        probar(`agregar ${def.name}`, texto, ed.meterNodo(c, cat, s.nombre, def.name).cambios);
        if (!ed.FUENTES.test(def.name)) probar(`en un cable ${def.name}`, texto, ed.meterEnCable(c, cat, s.nombre, s.cables[0], def.name).cambios);
      }
    for (const g of c.a.sonidos.filter((x) => x.clase === "grafo"))
      for (const n of g.nodos.slice(0, 6)) probar(`sacar ${g.nombre}.${n.alias}`, texto, ed.sacarNodo(c, g.nombre, n.alias));
  });
}
