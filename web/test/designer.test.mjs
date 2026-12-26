// The designer without a page: its knobs, words, connections and files.
// `npm test`, after `npm run build` in wasm/js.

import { test } from "node:test";
import assert from "node:assert/strict";
import { CC_CONEXION, DESTINOS, FUENTES } from "../src/designer/conexiones.ts";
import { aplicar, leerSolo, revisar } from "../src/designer/pedidos.ts";
import { IDS, MAX, PERILLAS, enEscala, enPalabras, iguales, seguir, variantes } from "../src/designer/perillas.ts";
import { CC_NIVEL, PAD_ENTRA, PAD_VOZ, estadoDe, textoGuardado, textoVivo } from "../src/designer/texto.ts";
import { EDITABLES, VOCES, voz } from "../src/designer/voces.ts";
import { DE_FABRICA, PARTES, SIN, cargar, db, distinto, solo, vivo } from "./motor.mjs";

test("a connection at 0% is not there, and every one of them compiles", () => {
  const con = (id, fuente, destino, cuanto) => ({ ...SIN, [id]: [{ id: 0, fuente, destino, cuanto, control: null }] });
  const sin = solo({});
  for (const destino of Object.keys(DESTINOS)) {
    assert.deepEqual(solo({ con: con("bajo", "golpe", destino, 0) }), sin, `${destino} at 0% changes the sound`);
    assert.ok(distinto(solo({ con: con("bajo", "golpe", destino, MAX) }), sin) > -20, `${destino} at 100% is not heard`);
  }
  for (const id of EDITABLES)
    for (const f of Object.keys(FUENTES))
      for (const d of Object.keys(DESTINOS)) cargar(textoVivo(PARTES, con(id, f, d, 64)));
});

test("the keys play the voice in hand with its line out, and with everything muted", () => {
  const m = vivo();
  const niveles = (v) => VOCES.forEach(({ id }) => m.cmd({ op: "knob", cc: CC_NIVEL(id), value: v }));
  niveles(0);
  m.pad(PAD_ENTRA("aire"));
  m.cmd({ op: "start" });
  m.tocar(2);
  assert.ok(db(m.tocar(0.5)) < -90, "something sounds while paused");
  for (const id of EDITABLES) {
    m.cmd({ op: "scene", name: id });
    m.cmd({ op: "midi", bytes: [0x90, 48, 110] });
    assert.ok(db(m.tocar(0.6)) > -50, `${id} is mute under the keys`);
    m.cmd({ op: "midi", bytes: [0x80, 48, 0] });
    m.tocar(4);
  }
  // The pause gone, the voice that went out meanwhile is still out.
  for (const { id } of VOCES) if (id === "aire") m.cmd({ op: "knob", cc: CC_NIVEL(id), value: MAX });
  assert.ok(db(m.tocar(1)) < -60, "the pause brought back a voice that was out");
});

test("a voice goes out and comes in on the bar", () => {
  const m = vivo();
  for (const { id } of VOCES) if (id !== "pum") m.cmd({ op: "mute", track: id });
  m.cmd({ op: "start" });
  const compas = (60 / 126) * 4;
  m.tocar(compas * 0.5);
  m.pad(PAD_ENTRA("pum"));
  assert.ok(db(m.tocar(compas * 0.45)) > -40, "it left before the bar");
  m.tocar(compas * 0.6);
  assert.ok(db(m.tocar(compas * 0.4)) < -60, "it did not leave");
});

test("a saved rig is the sound that was heard, and opens again", () => {
  const con = DE_FABRICA;
  const m = vivo({ con });
  m.cmd({ op: "start" });
  m.tocar(0.5);
  const suena = Object.fromEntries(VOCES.map((v) => [v.id, true]));
  const estado = { mesa: { bajo: { sonido: voz("bajo").original } }, suena };
  const texto = textoGuardado(PARTES, con, m.lecturas, suena, estado);
  const g = cargar(texto);
  g.cmd({ op: "start" });
  g.tocar(0.5);
  assert.ok(distinto(m.tocar(4), g.tocar(4), true) < -20, "it is another sound");
  assert.deepEqual(estadoDe(texto), estado);
  // Saved with a voice out, it starts out, and a pad brings it in.
  const fuera = cargar(textoGuardado(PARTES, con, m.lecturas, Object.fromEntries(VOCES.map((v) => [v.id, false])), {}));
  fuera.cmd({ op: "start" });
  assert.ok(db(fuera.tocar(1)) < -90, "a voice that was out sounds");
  fuera.pad(PAD_VOZ);
  fuera.tocar(2);
  assert.ok(db(fuera.tocar(1)) > -40, "its pad does not bring it in");
});

test("a knob of the keyboard never jumps the screen, nor goes dead", () => {
  assert.equal(seguir(42, undefined, 100), 42, "the first message only says where it is");
  assert.ok(seguir(42, 100, 101) > 42 && seguir(42, 100, 101) < 46);
  assert.ok(seguir(42, 100, 99) < 42);
  for (const [pantalla, metal, hasta] of [[42, 100, 127], [90, 30, 0], [0, 60, 127], [127, 60, 0]]) {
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

test("a knob resting by its end does not jump the sound", () => {
  for (const [v, a, b] of [[42, 126, 127], [42, 127, 127], [90, 2, 1], [90, 1, 0]])
    assert.ok(Math.abs(seguir(v, a, b) - v) <= 4, `${a} to ${b}`);
});

/** What the page sends for every voice, in its order. */
function mandarTodo(m, con) {
  for (const v of EDITABLES) {
    m.cmd({ op: "voice", to: v });
    for (const p of PERILLAS) m.cmd({ op: "knob", cc: p.cc, value: voz(v).original[p.id] });
    for (const c of con[v]) m.cmd({ op: "knob", cc: CC_CONEXION + c.id, value: c.cuanto });
  }
}

test("a connection added while it plays leaves every voice where it was", () => {
  const con = { ...SIN, bajo: [{ id: 0, fuente: "lento", destino: "brillo", cuanto: 0, control: null }] };
  const [a, b] = [0, 1].map((nueva) => {
    const m = vivo();
    m.cmd({ op: "voice", to: "bajo" });
    m.cmd({ op: "start" });
    m.tocar(1);
    m.cmd({ op: "text", source: textoVivo(PARTES, nueva ? con : SIN) });
    mandarTodo(m, nueva ? con : SIN);
    m.tocar(4);
    return m.tocar(2);
  });
  const fijo = vivo();
  fijo.cmd({ op: "start" });
  fijo.tocar(1);
  fijo.tocar(4);
  assert.ok(Math.abs(db(b) - db(fijo.tocar(2))) < 0.3, "the swap changed the level");
  assert.ok(distinto(a, b) < -40, "0% is heard");
});

test("a voice asked out before a pause is out after it", () => {
  const m = vivo();
  for (const { id } of VOCES) if (id !== "pum") m.cmd({ op: "knob", cc: CC_NIVEL(id), value: 0 });
  m.cmd({ op: "start" });
  m.tocar(0.3);
  m.pad(PAD_ENTRA("pum"));
  m.tocar(0.1);
  m.cmd({ op: "stop" });
  for (const { id } of VOCES) for (let i = 0; i < 2; i++) m.pad(PAD_ENTRA(id));
  m.cmd({ op: "start" });
  m.tocar(2);
  assert.ok(db(m.tocar(1)) < -90, "it still sounds");
});

test("the variants differ from the sound they start at", () => {
  const bases = [...EDITABLES.map((i) => voz(i).original), ...[0, MAX].map((v) => Object.fromEntries(IDS.map((i) => [i, v])))];
  for (const base of bases) {
    for (const vuelta of [0, 1, 2]) {
      const vs = variantes(base, vuelta);
      assert.ok(vs.length >= 2);
      assert.equal(new Set(vs.map((v) => v.nombre)).size, vs.length);
      for (const v of vs) assert.ok(!iguales(v.sonido, base), v.nombre);
    }
  }
});

test("plain words are read here; anything else is left for who understands it", () => {
  const r = leerSolo("Más oscuro y un poco más sucio");
  assert.ok(r.propuestas[1].cambios.brillo < 0 && r.propuestas[1].cambios.suciedad > 0);
  assert.ok(leerSolo("menos eco").propuestas[1].cambios.espacio < 0);
  assert.equal(leerSolo("más oscuro, pero que no pierda golpe"), null);
  assert.equal(leerSolo("que la velocity abra el filtro"), null);
});

test("an answer is kept to what the page can do, and put on the sound", () => {
  const r = revisar({
    resumen: "x",
    propuestas: [
      {
        nombre: "Claro",
        cambios: [{ perilla: "brillo", cuanto: 9999 }, { perilla: "volar", cuanto: 5 }],
        conexiones: [
          { fuente: "golpe", destino: "suciedad", cuanto: 50, control: true },
          { fuente: "golpe", destino: "luna", cuanto: 50, control: true },
        ],
      },
      { nombre: "Nada", cambios: [], conexiones: [] },
    ],
  });
  assert.equal(r.propuestas.length, 1);
  const { sonido, conexiones } = aplicar(voz("bajo").original, voz("bajo").conexiones, r.propuestas[0], [17, 73]);
  assert.equal(sonido.brillo, MAX);
  assert.deepEqual(conexiones[1], { id: 1, fuente: "golpe", destino: "suciedad", cuanto: 64, control: 73 });
  assert.throws(() => revisar({ otra: "cosa" }));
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
