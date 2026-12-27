// What a song's text means on the timeline: its parts one after the other,
// who plays in each, and every automation as one line from the first bar to
// the last, whatever scenes it is written across.

import type { Catalog, CatalogArg, CatalogNode, CatalogParam } from "@tatum/engine";
import { leer, type Archivo, type Argumento, type Curva, type Escena, type Nodo, type Patron, type Pista, type Sonido } from "./archivo.ts";

/** One turn of a scene in the arrangement. */
export interface Parte {
  /** Its place in the arrangement. */
  k: number;
  escena: Escena;
  desde: number;
  compases: number;
  /** The section it belongs to: `golpe` for `golpe1`, `golpe2`. */
  seccion: string;
}
export interface Seccion {
  nombre: string;
  desde: number;
  compases: number;
  partes: Parte[];
}

export interface Lugar {
  parte: Parte;
  curva: Curva;
  /** Its points, in the scale's own unit. */
  puntos: number[];
}
/** One target across the song. */
export interface Linea {
  destino: string;
  /** The track or sound it belongs to; `master` for the whole mix. */
  de: string;
  /** A part may have none: there the value is the text's own. */
  tramos: (Lugar | null)[];
  escala: Escala;
  se_mueve: boolean;
}

export interface Cancion {
  a: Archivo;
  tempo: number;
  partes: Parte[];
  secciones: Seccion[];
  compases: number;
  lineas: Linea[];
}

// ── Values and their units ──────────────────────────────────────────

/** How a value goes on a control: 0 to 1 along it, and how it is said. */
export interface Escala {
  min: number;
  max: number;
  log: boolean;
  /** How the value in the file reads. */
  decir: (v: number) => string;
  /** What was written, with its unit or without, as the value this counts in. */
  leer: (n: number, unidad: string) => number;
  /** The value, written where an argument goes. A curve takes it plain. */
  escribir: (v: number) => string;
  que: string;
}

const corto = (v: number) => {
  const a = Math.abs(v);
  return String(Number(v.toFixed(a >= 100 ? 0 : a >= 10 ? 1 : 2)));
};
export const decirHz = (v: number) => (v >= 1000 ? `${corto(v / 1000)} kHz` : `${corto(v)} Hz`);
export const decirMs = (v: number) => (v >= 1000 ? `${corto(v / 1000)} s` : `${corto(v)} ms`);
const decirPct = (v: number) => `${Math.round(v * 100)} %`;
export const enDb = (v: number) => (v <= 0.0001 ? "nada" : `${v >= 1 ? "+" : ""}${(20 * Math.log10(v)).toFixed(1)} dB`);

export const plano = (n: number) => {
  const s = Number(n.toPrecision(4));
  return Math.abs(s) < 1e-6 ? "0" : Math.abs(s) < 1e-3 ? s.toFixed(6) : String(s);
};

export type Unidad = "hz" | "ms" | "s" | "db" | "%" | "";
export function unidadDe(a: CatalogArg): Unidad {
  if (/^(Hz|base frequency in Hz)/.test(a.doc)) return "hz";
  if (/^ms/.test(a.doc)) return "ms";
  if (/^seconds|^envelope (attack|decay|release)/.test(a.doc)) return "s";
  if (/^dB/.test(a.doc)) return "db";
  return a.min >= -1 && a.max <= 1 && !a.whole ? "%" : "";
}

export function escalaDeArg(a: CatalogArg): Escala {
  const u = unidadDe(a);
  const log = a.min > 0 && a.max / a.min >= 50;
  // An oscillator that notes retune has no pitch of its own to show.
  const decir = /notes retune it/.test(a.doc) ? () => "la de la nota" : { hz: decirHz, ms: decirMs, s: (v: number) => decirMs(v * 1000), db: (v: number) => `${v > 0 ? "+" : ""}${corto(v)} dB`, "%": decirPct, "": corto }[u];
  const escribir = (v: number) => (a.whole ? String(Math.round(v)) : u === "hz" && a.doc.startsWith("Hz") && !/note name/.test(a.doc) ? `${plano(v)}hz` : u === "ms" ? `${plano(v)}ms` : u === "db" ? `${plano(v)}db` : plano(v));
  return { min: a.min, max: a.max, log, decir, escribir, leer: (n, w) => enSuUnidad(n, w, u), que: a.doc };
}

/** A module's parameter: 0 to 1 in the file, its unit on the screen. */
export function escalaDeModulo(p: CatalogParam): Escala {
  const real = aReal(p);
  const decir =
    p.unit === "hz" ? (v: number) => decirHz(real(v))
    : p.unit === "ms" ? (v: number) => decirMs(real(v))
    : p.unit === "st" ? (v: number) => `${corto(real(v))} semitonos`
    : p.unit === "x" ? (v: number) => `× ${corto(real(v))}`
    : p.type === "gain" ? enDb
    : decirPct;
  const lugar = deReal(p);
  const leer = (n: number, w: string) =>
    w === "%" ? n / 100 : w === "db" ? 10 ** (n / 20) : w ? lugar(n * (w === "khz" || w === "s" || w === "sec" ? 1000 : 1)) : n;
  return { min: p.min, max: p.max, log: false, decir, escribir: plano, leer, que: p.doc };
}

/** A parameter's 0 to 1 as its unit reads it, and back. */
export function aReal(p: CatalogParam): (v: number) => number {
  const { from: lo, to: hi } = p;
  if (lo === undefined || hi === undefined) return (v) => v;
  return p.curve === "exp" ? (v) => lo * (hi / lo) ** v : (v) => lo + v * (hi - lo);
}
export function deReal(p: CatalogParam): (r: number) => number {
  const { from: lo, to: hi } = p;
  if (lo === undefined || hi === undefined) return (r) => r;
  return p.curve === "exp" ? (r) => Math.log(Math.max(r, 1e-6) / lo) / Math.log(hi / lo) : (r) => (r - lo) / (hi - lo);
}

const simple = (n: number, w: string) => (w === "%" ? n / 100 : w === "db" ? 10 ** (n / 20) : n);
export const ESCALA_NIVEL: Escala = { min: 0, max: 2, log: false, decir: enDb, escribir: plano, leer: simple, que: "Cuánto se oye" };
export const ESCALA_PARTE: Escala = { min: 0, max: 1, log: false, decir: decirPct, escribir: plano, leer: simple, que: "Cuánto entra" };
export const ESCALA_LADO: Escala = {
  min: -1, max: 1, log: false,
  decir: (v) => (Math.abs(v) < 0.005 ? "al centro" : `${Math.round(Math.abs(v) * 100)} % a la ${v < 0 ? "izquierda" : "derecha"}`),
  escribir: plano, leer: simple, que: "De qué lado suena",
};
const LIBRE: Escala = { min: 0, max: 1, log: false, decir: corto, escribir: plano, leer: simple, que: "" };

export const aLugar = (e: Escala, v: number) => {
  const x = e.log ? Math.log(Math.max(v, e.min) / e.min) / Math.log(e.max / e.min) : (v - e.min) / (e.max - e.min);
  return Math.max(0, Math.min(1, x));
};
export const deLugar = (e: Escala, x: number) => {
  const q = Math.max(0, Math.min(1, x));
  return e.log ? e.min * (e.max / e.min) ** q : e.min + q * (e.max - e.min);
};

// ── The catalogue, asked by name ────────────────────────────────────

export function nodoDe(c: Catalog | null, tipo: string): CatalogNode | undefined {
  return c?.nodes.find((n) => n.name === tipo || n.aliases.includes(tipo));
}
/** `wet` is every chain node's, so the catalogue leaves it out. */
export const WET: CatalogArg = { name: "wet", min: 0, max: 1, default: 1, doc: "share of the effect that is heard" };
export function argDe(n: CatalogNode | undefined, nombre: string): CatalogArg | undefined {
  return n?.positional.find((a) => a.name === nombre) ?? n?.named.find((a) => a.name === nombre) ?? (nombre === "wet" ? WET : undefined);
}
/** Every argument of a node, each once. */
export function argsDe(n: CatalogNode | undefined, enCadena: boolean): CatalogArg[] {
  if (!n) return [];
  const todos = [...n.positional, ...n.named.filter((a) => !n.positional.some((p) => p.name === a.name))];
  return enCadena ? [...todos, WET] : todos;
}
/** Where an argument is written, by its name or by its place. */
export function escrito(n: Nodo, def: CatalogNode | undefined, nombre: string): Argumento | undefined {
  const porNombre = n.args.find((a) => a.nombre === nombre);
  if (porNombre) return porNombre;
  const lugar = def?.positional.findIndex((p) => p.name === nombre) ?? -1;
  if (lugar < 0) return undefined;
  return n.args.filter((a) => !a.nombre && (a.valor || ES_NOTA.test(a.palabra)))[lugar];
}
const ES_NOTA = /^([A-G])([#b]?)(-?\d)$/;
/** An argument's value as the engine reads it. */
export function valorDe(n: Nodo, def: CatalogNode | undefined, nombre: string): number {
  const arg = argDe(def, nombre);
  const x = escrito(n, def, nombre)?.valor;
  if (!x) {
    const nota = escritaNota(n, def, nombre);
    return nota ?? arg?.default ?? 0;
  }
  return enSuUnidad(x.n, x.unidad, arg ? unidadDe(arg) : "");
}
export function enSuUnidad(n: number, escrita: string, es: Unidad): number {
  if (escrita === "khz") return n * 1000;
  if (escrita === "%") return n / 100;
  if (es === "s" && escrita === "ms") return n / 1000;
  if (es === "ms" && (escrita === "s" || escrita === "sec")) return n * 1000;
  return n;
}
/** `kick(F#1)`: a note where a frequency goes. */
function escritaNota(n: Nodo, def: CatalogNode | undefined, nombre: string): number | null {
  const lugar = def?.positional.findIndex((p) => p.name === nombre) ?? -1;
  const a = n.args.find((x) => x.nombre === nombre) ?? (lugar >= 0 ? n.args.filter((x) => !x.nombre && !/^(sine|saw|square|triangle|pulse|noise)$/.test(x.palabra))[lugar] : undefined);
  const m = a && ES_NOTA.exec(a.palabra);
  if (!m) return null;
  const semis = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 }[m[1] as "C"] + (m[2] === "#" ? 1 : m[2] === "b" ? -1 : 0);
  return 440 * 2 ** ((semis + 12 * (Number(m[3]) + 1) - 69) / 12);
}

// ── The song ────────────────────────────────────────────────────────

export const pistaDe = (c: Cancion, nombre: string) => c.a.pistas.findLast((p) => p.nombre === nombre);
export const sonidoDe = (c: Cancion, nombre: string): Sonido | undefined => c.a.sonidos.findLast((s) => s.nombre === nombre);
export const patronDe = (c: Cancion, nombre: string): Patron | undefined => c.a.patrones.findLast((p) => p.nombre === nombre);
export const enParte = (p: Parte, voz: string): Pista | undefined => p.escena.pistas.findLast((t) => t.nombre === voz);

const seccionDe = (n: string) => n.replace(/[_-]?\d+[a-z]?$/i, "") || n;

export function pasosDe(p: Patron | undefined): number {
  return Math.max(1, ...(p?.carriles.map((c) => c.pasos.length) ?? [1]));
}

/** Where a target gets its range and its unit from. */
export function escalaDe(a: Archivo, c: Catalog | null, destino: string): Escala {
  const [de, x, y] = destino.split(".");
  if (/^(reverb|delay)_mix$|^reverb_freeze$/.test(destino)) return ESCALA_PARTE;
  const cadena = de === "master" ? a.cadenas.find((k) => k.nombre === "master") : a.cadenas.find((k) => k.nombre === de);
  const pista = a.pistas.findLast((p) => p.nombre === de);
  const sonido = a.sonidos.findLast((s) => s.nombre === (pista && !y ? (pista.usa?.t ?? de) : de));
  if (y) {
    const nodos = [...(pista?.cadena ?? []), ...(cadena?.nodos ?? []), ...(sonido?.clase === "grafo" ? sonido.nodos : [])];
    const arg = argDe(nodoDe(c, nodos.find((n) => n.alias === x)?.tipo ?? ""), y);
    return arg ? escalaDeArg(arg) : y === "wet" ? ESCALA_PARTE : LIBRE;
  }
  if (pista && x === "level") return ESCALA_NIVEL;
  if (pista && x === "pan") return ESCALA_LADO;
  if (sonido?.clase === "modulo") {
    const p = c?.modules[sonido.tipo]?.find((q) => q.name === x);
    if (p) return escalaDeModulo(p);
  }
  if (cadena || pista) {
    const nodo = [...(cadena?.nodos ?? []), ...(pista?.cadena ?? [])].find((n) => argDe(nodoDe(c, n.tipo), x) && x !== "wet");
    const arg = nodo && argDe(nodoDe(c, nodo.tipo), x);
    if (arg) return escalaDeArg(arg);
  }
  return x === "level" ? ESCALA_NIVEL : LIBRE;
}

export function entender(texto: string, cat: Catalog | null): Cancion {
  const a = leer(texto);
  const partes: Parte[] = [];
  let bar = 0;
  a.arreglo?.entradas.forEach((e, k) => {
    const escena = a.escenas.findLast((s) => s.nombre === e.escena);
    if (!escena) return;
    partes.push({ k, escena, desde: bar, compases: e.veces, seccion: seccionDe(e.escena) });
    bar += e.veces;
  });
  const secciones: Seccion[] = [];
  for (const p of partes) {
    const s = secciones.at(-1);
    if (s?.nombre === p.seccion) {
      s.partes.push(p);
      s.compases += p.compases;
    } else secciones.push({ nombre: p.seccion, desde: p.desde, compases: p.compases, partes: [p] });
  }
  const destinos = new Map<string, (Lugar | null)[]>();
  const escalas = new Map<string, Escala>();
  partes.forEach((parte, i) => {
    for (const curva of parte.escena.curvas) {
      let t = destinos.get(curva.destino);
      if (!t) {
        destinos.set(curva.destino, (t = partes.map(() => null)));
        escalas.set(curva.destino, escalaDe(a, cat, curva.destino));
      }
      const { leer } = escalas.get(curva.destino)!;
      t[i] = { parte, curva, puntos: curva.puntos.map((p) => leer(p.n, p.unidad)) };
    }
  });
  const lineas = [...destinos].map(([destino, tramos]): Linea => {
    const usados = tramos.filter((t) => t !== null);
    const primero = usados[0]?.puntos[0];
    return {
      destino,
      de: destino.split(".")[0],
      tramos,
      escala: escalas.get(destino)!,
      se_mueve: usados.some((t) => t.puntos.some((v) => Math.abs(v - primero) > 1e-6)),
    };
  });
  const t = a.ajustes.findLast((o) => o.clave === "tempo")?.valores[0]?.t;
  return { a, tempo: Number(t) || 120, partes, secciones, compases: Math.max(bar, 1), lineas };
}

/** The value of a curve at a share of its part. */
export function enCurva(puntos: number[], x: number): number {
  if (puntos.length < 2) return puntos[0] ?? 0;
  const q = Math.max(0, Math.min(1, x)) * (puntos.length - 1);
  const i = Math.min(puntos.length - 2, Math.floor(q));
  return puntos[i] + (puntos[i + 1] - puntos[i]) * (q - i);
}

/** Where everything goes: the master, the returns, the buses. Not a track's name. */
export const SALIDA = "@salida";
/** Every line that moves this voice: its own, and its sound's. */
export function lineasDe(c: Cancion, voz: string): Linea[] {
  if (voz === SALIDA) {
    const deVoz = new Set([...c.a.pistas.map((p) => p.nombre), ...c.a.sonidos.map((s) => s.nombre)]);
    return c.lineas.filter((l) => !deVoz.has(l.de));
  }
  const usa = new Set([voz, pistaDe(c, voz)?.usa?.t]);
  for (const p of c.partes) usa.add(enParte(p, voz)?.usa?.t);
  return c.lineas.filter((l) => usa.has(l.de));
}

export const minutos = (c: Cancion, bar: number) => {
  const s = Math.floor((bar * 240) / c.tempo + 0.001);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};
