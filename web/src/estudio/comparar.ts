// What is different from where one began, place by place: each thing on its
// own, whose it is, which part it is in, and how to put that one back
// without touching the rest. It is read from the two texts and from nothing
// else, so it holds however the change was made and whenever.

import type { Catalog } from "@tatum/engine";
import { aplicar, fichas, type Archivo, type Cambio, type Cadena, type Curva, type Nodo, type Opcion, type Pista, type Sonido, type Tramo } from "./archivo.ts";
import { SALIDA, entender, escalaDe, escalaDeModulo, type Cancion, type Escala } from "./cancion.ts";
import { lineaEntera, meterEnBloque, ponerEnLaPista, ponerEnPista, ponerOpcion } from "./ediciones.ts";
import { decirDestino, palabra, tipoEnPalabras } from "./palabras.ts";

export interface Diferencia {
  id: string;
  /** Whose it is; null for the whole song's. */
  voz: string | null;
  /** The part it is in; null when it holds everywhere. */
  parte: string | null;
  que: string;
  /** From what to what. */
  dice: string;
  volver: Cambio[];
}

const UNIDAD: Record<string, number> = { "%": 0.01, khz: 1000, ms: 0.001 };
const numero = (t: string): number | null => {
  const m = /^(\d*\.?\d+)([a-z%]*)$/i.exec(t);
  return m ? Number(m[1]) * (UNIDAD[m[2].toLowerCase()] ?? 1) : null;
};
const cerca = (a: number, b: number) => Math.abs(a - b) <= Math.max(0.0015, Math.abs(a) * 0.002);
/** The same said another way: `1.0` and `1`, `30%` and `0.3`. */
function igual(a: string, b: string): boolean {
  if (a === b) return true;
  const [x, y] = [a, b].map((t) => fichas(t).filter((f) => f.k !== "l"));
  return x.length === y.length && x.every((f, i) => {
    if (f.t === y[i].t) return true;
    const [n, m] = [numero(f.t), numero(y[i].t)];
    return n !== null && m !== null && cerca(n, m);
  });
}
const plano = (t: string) => t.replace(/\s+/g, " ").trim();
const corte = (t: string) => (t.length > 34 ? `${t.slice(0, 33)}…` : t);

/** Every difference, in the order of the song. */
export function comparar(base: Cancion, ahora: Cancion, cat: Catalog | null): Diferencia[] {
  const [B, A] = [base.a, ahora.a];
  const out: Diferencia[] = [];
  const de = (a: Archivo, t: Tramo) => a.texto.slice(t.i, t.f);
  const suma = (x: Diferencia) => out.push(x);
  /** Whose a sound or a chain is: the voice that plays it, when it is one's alone. */
  const duenos = (sonido: string) => [...new Set(A.pistas.filter((p) => p.usa?.t === sonido).map((p) => p.nombre))];
  const vozDe = (sonido: string) => duenos(sonido)[0] ?? (A.pistas.some((p) => p.nombre === sonido) ? sonido : null);
  const cambia = (id: string, voz: string | null, parte: string | null, que: string, b: Tramo, a: Tramo, dice?: string) => {
    const [tb, ta] = [de(B, b), de(A, a)];
    if (igual(tb, ta)) return;
    suma({ id, voz, parte, que, dice: dice ?? "", volver: [{ i: a.i, f: a.f, por: tb }] });
  };

  /** `key value` pairs of a block. */
  const opciones = (id: string, voz: string | null, parte: string | null, b: Opcion[], a: Opcion[], escalaDeClave: (k: string) => Escala | null, poner: (k: string, v: string) => Cambio[]) => {
    const [ub, ua] = [b, a].map((l) => new Map(l.map((o) => [o.clave, o])));
    for (const k of new Set([...ub.keys(), ...ua.keys()])) {
      const [ob, oa] = [ub.get(k), ua.get(k)];
      const valor = (x: Archivo, o: Opcion | undefined) => (o?.valores.length ? x.texto.slice(o.valores[0].i, o.valores.at(-1)!.f) : "");
      const [vb, va] = [valor(B, ob), valor(A, oa)];
      if (ob && oa && igual(vb, va)) continue;
      const e = escalaDeClave(k);
      const leer = (t: string) => {
        const m = /^(-?)\s*(\d*\.?\d+)\s*([a-z%]*)$/i.exec(t.trim());
        return e && m ? e.leer(Number(m[2]) * (m[1] ? -1 : 1), m[3].toLowerCase()) : null;
      };
      const [nb, na] = [leer(vb), leer(va)];
      if (nb !== null && na !== null && cerca(nb, na)) continue;
      const dicho = (n: number | null, t: string) => (t ? (n !== null ? e!.decir(n) : corte(plano(t))) : "sin poner");
      suma({
        id: `${id}/${k}`, voz, parte, que: palabra(k), dice: `${dicho(nb, vb)} → ${dicho(na, va)}`,
        volver: !oa ? poner(k, vb) : !ob ? [lineaEntera(A.texto, oa)] : [{ i: oa.i, f: oa.f, por: de(B, ob) }],
      });
    }
  };

  const escalaDePista = (v: string) => (k: string) => (k === "level" || k === "pan" || k.endsWith("_send") ? escalaDe(A, cat, `${v}.${k}`) : null);

  /** Nodes one by one where they are the same ones; else the whole that holds them. */
  const nodos = (id: string, voz: string | null, que: string, b: Nodo[], a: Nodo[], todoB: Tramo | null, todoA: Tramo | null, resto = true) => {
    const mismos = resto && b.length === a.length && b.every((n, i) => n.tipo === a[i].tipo && n.conAlias === a[i].conAlias && (!n.conAlias || n.alias === a[i].alias));
    if (!mismos) {
      if (todoB && todoA) cambia(id, voz, null, que, todoB, todoA, b.length < a.length ? "tiene algo más" : b.length > a.length ? "tiene algo menos" : "armado distinto");
      else if (todoA) suma({ id, voz, parte: null, que, dice: "tiene efectos y antes no", volver: [lineaEntera(A.texto, todoA)] });
      else if (todoB) suma({ id, voz, parte: null, que, dice: "ya no tiene efectos", volver: [] });
      return;
    }
    b.forEach((n, i) => {
      const m = a[i];
      if (igual(de(B, n), de(A, m))) return;
      const partes = (x: Archivo, y: Nodo) => (y.dentro ? plano(de(x, y.dentro)).split(/\s*,\s*/) : []);
      const dicho = (x: Archivo, y: Nodo, otro: string[]) => corte(partes(x, y).filter((p) => !otro.includes(p)).join(", ").replace(/([a-z_]+)=/g, (_, k: string) => `${palabra(k)} `) || "como venía");
      cambia(`${id}/${i}`, voz, null, n.conAlias ? `${n.alias} (${tipoEnPalabras(n.tipo)})` : tipoEnPalabras(n.tipo), n, m, `${dicho(B, n, partes(A, m))} → ${dicho(A, m, partes(B, n))}`);
    });
  };

  const curvas = (id: string, parte: string | null, b: Curva[], a: Curva[], dentro: Tramo | null) => {
    for (const d of new Set([...b, ...a].map((x) => x.destino))) {
      const [cb, ca] = [b, a].map((l) => l.findLast((x) => x.destino === d));
      const e = escalaDe(A, cat, d);
      const nums = (k: Curva) => k.puntos.map((p) => e.leer(p.n, p.unidad));
      if (cb && ca && cb.puntos.length === ca.puntos.length && nums(cb).every((x, i) => cerca(x, nums(ca)[i]))) continue;
      const dicho = (k: Curva | undefined) => {
        if (!k) return "quieto";
        const v = nums(k);
        const [lo, hi] = [e.decir(Math.min(...v)), e.decir(Math.max(...v))];
        return lo === hi ? lo : `entre ${lo} y ${hi}`;
      };
      const [quien] = d.split(".");
      suma({
        id: `${id}/~${d}`, voz: quien === "master" ? null : vozDe(quien), parte, que: decirDestino(d), dice: `${dicho(cb)} → ${dicho(ca)}`,
        volver: ca && cb ? [{ i: ca.i, f: ca.f, por: de(B, cb) }] : ca ? [lineaEntera(A.texto, ca)] : dentro ? [meterEnBloque(A.texto, dentro, de(B, cb!), a.at(-1))] : [],
      });
    }
  };

  /** Blocks by name: those in both, and those that came or went. */
  const bloques = <T extends Tramo & { nombre: string }>(tipo: string, b: T[], a: T[], voz: (x: T) => string | null, que: (x: T) => string, dentro: (b: T, a: T) => void) => {
    const [ub, ua] = [b, a].map((l) => new Map(l.map((x) => [x.nombre, x])));
    for (const n of new Set([...ub.keys(), ...ua.keys()])) {
      const [x, y] = [ub.get(n), ua.get(n)];
      if (x && y) dentro(x, y);
      else if (y) suma({ id: `${tipo}/${n}`, voz: voz(y), parte: null, que: que(y), dice: "es nuevo", volver: [lineaEntera(A.texto, y)] });
      else {
        const antes = A.escenas[0]?.i ?? A.texto.length;
        suma({ id: `${tipo}/${n}`, voz: voz(x!), parte: null, que: que(x!), dice: "ya no está", volver: [{ i: antes, f: antes, por: `${de(B, x!)}\n\n` }] });
      }
    }
  };

  opciones("cancion", null, null, B.ajustes, A.ajustes, () => null, (k, v) => {
    const u = A.ajustes.at(-1);
    return [{ i: u?.f ?? 0, f: u?.f ?? 0, por: `${u ? "\n" : ""}${k} ${v}${u ? "" : "\n"}` }];
  });
  if (B.arreglo && A.arreglo) cambia("orden", null, null, "el orden de las partes", B.arreglo.dentro, A.arreglo.dentro, `${B.arreglo.entradas.length} → ${A.arreglo.entradas.length} partes`);

  bloques<Sonido>("sonido", B.sonidos, A.sonidos, (s) => vozDe(s.nombre), (s) => `el sonido ${s.nombre}`, (b, a) => {
    const voz = vozDe(a.nombre);
    const id = `sonido/${a.nombre}`;
    if (b.clase !== a.clase || (b.clase === "modulo" && a.clase === "modulo" && b.tipo !== a.tipo)) return cambia(id, voz, null, `el sonido ${a.nombre}`, b, a, "es de otra clase");
    const lista = a.clase === "modulo" ? (cat?.modules[a.tipo] ?? []) : [];
    const escala = (k: string) => {
      const p = lista.find((x) => x.name === k);
      return p && !p.choices ? escalaDeModulo(p) : null;
    };
    const poner = (k: string, v: string) => ponerOpcion(A.texto, a, a.ajustes, k, v);
    if (a.clase === "modulo" || b.clase === "modulo") return opciones(id, voz, null, b.ajustes, a.ajustes, escala, poner);
    // The wires, and whatever else is not a node: the same, or the sound goes back whole.
    const resto = (x: Archivo, s: typeof a) => {
      let t = "";
      let i = s.dentro.i;
      for (const n of [...s.nodos, ...s.ajustes].sort((p, q) => p.i - q.i)) {
        t += x.texto.slice(i, n.i);
        i = Math.max(i, n.f);
      }
      return plano((t + x.texto.slice(i, s.dentro.f)).replace(/#.*$/gm, ""));
    };
    const iguales = resto(B, b) === resto(A, a);
    nodos(id, voz, `el sonido ${a.nombre}`, b.nodos, a.nodos, b, a, iguales);
    if (iguales) opciones(id, voz, null, b.ajustes, a.ajustes, () => null, poner);
  });

  bloques<Pista>("voz", B.pistas, A.pistas, (p) => p.nombre, (p) => `la voz ${p.nombre}`, (b, a) => {
    const v = a.nombre;
    const cabeza = (x: Archivo, p: Pista) => plano([...p.toca.map((t) => t.t), p.cambios ? de(x, p.cambios) : "", p.usa?.t ?? ""].join(" "));
    if (cabeza(B, b) !== cabeza(A, a)) return cambia(`voz/${v}`, v, null, `la voz ${v}`, b, a, "toca otra cosa o con otro sonido");
    opciones(`voz/${v}`, v, null, b.opciones, a.opciones, escalaDePista(v), (k, x) => ponerEnPista(ahora, v, k, x));
    nodos(`efectos/${v}`, v, `los efectos de ${v}`, b.cadena, a.cadena, b.salida, a.salida);
  });
  bloques<Cadena>("cadena", B.cadenas, A.cadenas, () => null, (k) => `los efectos de ${k.nombre}`, (b, a) => nodos(`cadena/${a.nombre}`, null, `los efectos de ${a.nombre}`, b.nodos, a.nodos, b, a));

  /** Who plays a pattern, and in which parts. */
  const quienToca = (n: string) => {
    for (const p of A.pistas) if (p.toca.some((t) => t.t === n)) return { voz: p.nombre, parte: null };
    const en = A.escenas.flatMap((e) => e.pistas.filter((p) => p.toca.some((t) => t.t === n)).map((p) => ({ voz: p.nombre, parte: e.nombre })));
    return en.length === 1 ? en[0] : { voz: en[0]?.voz ?? null, parte: null };
  };
  bloques("notas", B.patrones, A.patrones, (p) => quienToca(p.nombre).voz, (p) => `las notas ${p.nombre}`, (b, a) => {
    const q = quienToca(a.nombre);
    cambia(`notas/${a.nombre}`, q.voz, q.parte, "las notas", b, a, a.nombre);
  });

  bloques("parte", B.escenas, A.escenas, () => null, (e) => `la parte ${e.nombre}`, (b, a) => {
    const n = a.nombre;
    curvas(`parte/${n}`, n, b.curvas, a.curvas, a.dentro);
    opciones(`parte/${n}`, null, n, b.opciones, a.opciones, () => null, (k, v) => [meterEnBloque(A.texto, a.dentro, `${k} ${v}`, a.opciones.at(-1))]);
    const [ub, ua] = [b.pistas, a.pistas].map((l) => new Map(l.map((p) => [p.nombre, p])));
    for (const v of new Set([...ub.keys(), ...ua.keys()])) {
      const [x, y] = [ub.get(v), ua.get(v)];
      const id = `parte/${n}/${v}`;
      const cabeza = (z: Archivo, p: Pista) => plano([...p.toca.map((t) => t.t), p.cambios ? de(z, p.cambios) : "", p.usa?.t ?? "", p.salida ? de(z, p.salida) : ""].join(" "));
      if (x && y && cabeza(B, x) === cabeza(A, y)) opciones(id, v, n, x.opciones, y.opciones, escalaDePista(v), (k, t) => ponerEnLaPista(y, k, t));
      else if (x && y) cambia(id, v, n, "qué toca", x, y, `${x.toca.map((t) => t.t).join(" ") || "lo suyo"} → ${y.toca.map((t) => t.t).join(" ") || "lo suyo"}`);
      else if (y) suma({ id, voz: v, parte: n, que: "entra en esta parte", dice: "", volver: [lineaEntera(A.texto, y)] });
      else suma({ id, voz: v, parte: n, que: "ya no suena en esta parte", dice: "", volver: [meterEnBloque(A.texto, a.dentro, de(B, x!), a.pistas.at(-1) ?? a.curvas.at(-1))] });
    }
  });
  curvas("cancion", null, B.curvas, A.curvas, null);
  return out;
}

/** What is told on one line: a change, or the same thing changed in many parts. */
export interface Renglon {
  voz: string | null;
  parte: string | null;
  que: string;
  dice: string;
  ds: Diferencia[];
}
const MUCHAS = 4;
/** One hand's turn over the whole song is one change, however many parts it is written in. */
export function juntar(ds: Diferencia[]): Renglon[] {
  const clave = (d: Diferencia) => `${d.voz}/${d.que}`;
  const por = new Map<string, Diferencia[]>();
  for (const d of ds) por.set(clave(d), [...(por.get(clave(d)) ?? []), d]);
  const vistos = new Set<string>();
  return ds.flatMap((d) => {
    const g = por.get(clave(d))!;
    const partes = new Set(g.flatMap((x) => x.parte ?? [])).size;
    if (partes < MUCHAS) return [{ voz: d.voz, parte: d.parte, que: d.que, dice: d.dice, ds: [d] }];
    if (vistos.has(clave(d))) return [];
    vistos.add(clave(d));
    return [{ voz: d.voz, parte: null, que: d.que, dice: `en ${partes} partes`, ds: g }];
  });
}

/** The text with these put back. What cannot go in one step goes in the next. */
export function volverTodo(base: Cancion, texto: string, cat: Catalog | null, cuales: (d: Diferencia) => boolean): string {
  for (let vez = 0; vez < 8; vez++) {
    const c = entender(texto, cat);
    const lugares = new Set<number>();
    const cs = comparar(base, c, cat).filter(cuales).flatMap((d) => {
      if (!d.volver.length || d.volver.some((x) => lugares.has(x.i))) return [];
      d.volver.forEach((x) => lugares.add(x.i));
      return d.volver;
    });
    if (!cs.length) break;
    const t = aplicar(texto, cs);
    if (t === texto) break;
    texto = t;
  }
  return texto;
}
/** Whose the ones without a voice are, for a list by voice. */
export const DE_TODOS = SALIDA;
