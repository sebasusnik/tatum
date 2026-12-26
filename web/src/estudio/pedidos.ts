// What is asked for in words, turned into the same text the hands write:
// whole blocks of the file, put where the ones of their name are. Here is
// what is sent with a request and how an answer goes into the song; nothing
// of the page or the engine, so Node can test it.

import type { Catalog } from "@tatum/engine";
import { aplicar, leer, type Archivo, type Cambio } from "./archivo.ts";

export interface Opcion {
  nombre: string;
  /** What it does, in words. */
  que: string;
  /** Whole blocks: `pattern x { … }`, `instrument y { … }`, `track z { … }`. */
  bloques: string[];
  /** Lines inside parts: a voice coming in, a curve. */
  partes: { escena: string; linea: string }[];
}
export interface Contestado {
  resumen: string;
  opciones: Opcion[];
}

const tipoDe = (t: string) => /^\s*(?:#.*\n\s*)*([a-z_]+)/.exec(t)?.[1] ?? "";
interface Puesto {
  nombre: string;
  i: number;
  f: number;
}
function delTipo(a: Archivo, t: string): Puesto[] | null {
  if (t === "pattern") return a.patrones;
  if (t === "track") return a.pistas;
  if (t === "scene") return a.escenas;
  if (t === "instrument" || t === "module") return a.sonidos;
  if (t === "bus" || t === "master" || t.endsWith("_return")) return a.cadenas;
  return null;
}
const finDe = (a: Archivo, t: string): number => {
  const de = delTipo(a, t)?.at(-1);
  if (de) return de.f;
  // Nothing of its kind yet: before the parts, or at the end.
  const e = a.escenas[0]?.i ?? a.arreglo?.dentro.i;
  return e === undefined ? a.texto.length : a.texto.lastIndexOf("\n", a.texto.lastIndexOf("scene", e) < 0 ? e : e - 1);
};

/** The song with an answer in it. Throws with the reason when it does not fit. */
export function meter(texto: string, o: Opcion): string {
  let t = texto;
  for (const b of o.bloques) {
    const bloque = b.trim();
    const tipo = tipoDe(bloque);
    const nuevo = leer(bloque);
    const suyos = delTipo(nuevo, tipo);
    if (suyos?.length !== 1) throw new Error(`no es un bloque entero: ${bloque.slice(0, 40)}`);
    const a = leer(t);
    const ya = delTipo(a, tipo)!.findLast((x) => x.nombre === suyos[0].nombre);
    if (ya) t = aplicar(t, [{ i: ya.i, f: ya.f, por: bloque }]);
    else {
      const f = finDe(a, tipo);
      t = aplicar(t, [{ i: f, f, por: `\n${bloque}\n` }]);
    }
  }
  for (const { escena, linea } of o.partes) {
    const a = leer(t);
    const e = a.escenas.findLast((x) => x.nombre === escena);
    if (!e) throw new Error(`no hay una parte que se llame ${escena}`);
    const l = linea.trim();
    const [tipo, nombre, algo] = l.split(/[\s{]+/);
    if (tipo !== "track" && tipo !== "auto") throw new Error(`en una parte va una voz o una curva: ${l.slice(0, 40)}`);
    const ya: { i: number; f: number } | undefined =
      tipo === "track" ? e.pistas.findLast((x) => x.nombre === nombre) : e.curvas.findLast((x) => x.destino === `${nombre}.${algo}` || x.destino === nombre);
    const c: Cambio = ya ? { i: ya.i, f: ya.f, por: l } : { i: e.dentro.f, f: e.dentro.f, por: `${/\n\s*$/.test(t.slice(e.dentro.i, e.dentro.f)) ? "  " : "\n  "}${l}\n` };
    t = aplicar(t, [c]);
  }
  return t;
}

/** What was written over `base`, put into the text it has since become. */
export function fundir(base: string, mio: string, ahora: string): string {
  if (ahora === base) return mio;
  const cambio = (t: string): Cambio => {
    let i = 0;
    while (i < base.length && i < t.length && base[i] === t[i]) i++;
    let k = 0;
    while (k < base.length - i && k < t.length - i && base.at(-1 - k) === t.at(-1 - k)) k++;
    return { i, f: base.length - k, por: t.slice(i, t.length - k) };
  };
  const [a, b] = [cambio(mio), cambio(ahora)];
  if (a.f >= b.i && b.f >= a.i) throw new Error("La canción cambió en el mismo lugar mientras escribías: copiá lo tuyo, cerrá y volvé a abrir el texto");
  return aplicar(base, [a, b]);
}

/** Lines out and lines in, for reading before saying yes. */
export function diferencia(a: string, b: string): { sale: string[]; entra: string[] } {
  const [x, y] = [a.split("\n"), b.split("\n")];
  const cuenta = (ls: string[]) => ls.reduce((m, l) => m.set(l, (m.get(l) ?? 0) + 1), new Map<string, number>());
  const falta = (ls: string[], otras: Map<string, number>) =>
    ls.filter((l) => {
      const n = otras.get(l) ?? 0;
      if (n > 0) otras.set(l, n - 1);
      return n === 0 && l.trim() !== "";
    });
  return { sale: falta(x, cuenta(y)), entra: falta(y, cuenta(x)) };
}

/** What came back, kept to its shape. */
export function revisar(r: unknown): Contestado {
  const x = r as { resumen?: unknown; opciones?: unknown };
  if (!x || !Array.isArray(x.opciones)) throw new Error("la respuesta no trae opciones");
  const lineas = (v: unknown) => (Array.isArray(v) ? v : []);
  return {
    resumen: String(x.resumen ?? "").slice(0, 400),
    opciones: x.opciones.slice(0, 3).map((o: Record<string, unknown>, i) => ({
      nombre: String(o.nombre ?? `Opción ${i + 1}`).slice(0, 40),
      que: String(o.que ?? "").slice(0, 300),
      bloques: lineas(o.bloques).filter((b): b is string => typeof b === "string"),
      partes: lineas(o.partes)
        .filter((q): q is { escena: string; linea: string } => typeof q?.escena === "string" && typeof q?.linea === "string")
        .map(({ escena, linea }) => ({ escena, linea })),
    })),
  };
}

/** The engine's own list, short: what a node takes and between what. */
export function vocabulario(c: Catalog): string {
  // Only what says its unit first takes one: `800hz`; the rest are plain numbers.
  const unidad = (doc: string) => /^(Hz|ms|dB)\b/.exec(doc)?.[1].toLowerCase() ?? (/^seconds/.test(doc) ? " segundos" : "");
  const arg = (a: { name: string; min: number; max: number; doc: string }) => `${a.name} ${a.min}..${a.max}${unidad(a.doc)}`;
  const nodos = c.nodes.filter((n) => n.name !== "mix").map((n) => {
    const antes = [n.waveform ? "onda" : "", n.rhythm ? "1/8" : ""].filter(Boolean);
    const args = [...antes, ...n.positional.map(arg), ...n.named.map((a) => `${a.name}= ${a.min}..${a.max}${unidad(a.doc)}`)].join(", ");
    return `${n.name}${args ? `(${args})` : " (sin paréntesis)"}${n.in_chains ? "" : " [solo en instrumentos]"}${n.ports.length ? ` puertos: ${n.ports.map((p) => p.name).join(" ")}` : ""}`;
  });
  const modulos = Object.entries(c.modules).map(([m, ps]) => `module ${m}: ${ps.map((p) => `${p.name}${p.choices ? ` [${p.choices.join("|")}]` : p.unit ? ` (${p.unit})` : ""}`).join(", ")}`);
  return [...nodos, ...modulos].join("\n");
}

/** The part of the song a request is about, whole; of the rest, the names. */
export function contexto(a: Archivo, foco: { voz: string | null; escena: string | null; sonido: string | null }): string {
  const t = (x?: { i: number; f: number }) => (x ? a.texto.slice(x.i, x.f) : "");
  const e = a.escenas.findLast((x) => x.nombre === foco.escena);
  const pistas = a.pistas.filter((p) => p.nombre === foco.voz);
  const tocan = new Set([...pistas, ...(e?.pistas.filter((p) => !foco.voz || p.nombre === foco.voz) ?? [])].flatMap((p) => p.toca.map((x) => x.t)));
  const nombres = (l: { nombre: string }[]) => [...new Set(l.map((x) => x.nombre))].join(" ");
  return [
    "AJUSTES", ...a.ajustes.map(t),
    `SONIDOS QUE HAY: ${nombres(a.sonidos)}`, `PATRONES QUE HAY: ${nombres(a.patrones)}`, `VOCES QUE HAY: ${nombres(a.pistas)}`, `PARTES EN ORDEN: ${a.arreglo?.entradas.map((x) => `${x.escena} x${x.veces}`).join(" ") ?? ""}`,
    foco.voz ? `VOZ ELEGIDA: ${foco.voz}` : "NINGUNA VOZ ELEGIDA",
    ...pistas.map(t), t(a.sonidos.findLast((s) => s.nombre === foco.sonido)), ...a.patrones.filter((p) => tocan.has(p.nombre)).map(t),
    foco.escena ? `PARTE ELEGIDA: ${foco.escena}` : "", t(e),
  ].filter(Boolean).join("\n");
}
