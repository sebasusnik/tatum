// One thing to adjust, wherever it is written: an argument of a node, a
// module's parameter, a track's option. Each knows its range, its unit, how
// to be heard while it moves and how to be written.

import type { CatalogArg, CatalogParam } from "@tatum/engine";
import type { Cambio, Nodo } from "./archivo";
import {
  ESCALA_LADO, ESCALA_NIVEL, ESCALA_PARTE, aLugar, aReal, argsDe, deLugar, deReal, enCurva, escalaDeArg, escalaDeModulo, escrito, nodoDe, pistaDe,
  sonidoDe, valorDe, type Escala, type Lugar, enParte,
} from "./cancion";
import { cadenasDe, desplegar, nombrarNodo, ponerArg, ponerCurva, ponerEnPista, ponerOpcion, ponerPalabra, decirEn, dichoEn } from "./ediciones";
import { leer, type Opcion } from "./archivo";
import { cambiar, cancion, catalogo, compas, oir, parteDe } from "./motor";
import { decirDestino, palabra } from "./palabras";

export interface Ajuste {
  id: string;
  nombre: string;
  que: string;
  escala: Escala;
  /** The value where it is written, or where its curve is now. */
  valor: () => number;
  /** In its unit: what a graph is drawn with. */
  real: () => number;
  deReal: (r: number) => number;
  /** The line that moves it in this part, if there is one. */
  curva: () => Lugar | null;
  destino: string | null;
  /** Heard under the hand, but the engine takes no curve of it: a part says it on its own line of the voice. */
  sinCurva?: boolean;
  /** What it is where no curve moves it. */
  fijo?: { valor: () => number; poner: (v: number) => Cambio[] };
  /** One that moves several at once: where it puts each. */
  varios?: (v: number) => [Ajuste, number][];
  /** The words it takes, when it is not a number. */
  opciones: string[] | null;
  elegida: () => string;
  elegir: (o: string) => void;
  puesto: () => boolean;
  /** Heard now; written when the hand lets go. */
  oir: (v: number) => void;
  poner: (v: number) => Cambio[];
}

const lugarDe = (destino: string | null): Lugar | null => {
  const q = destino && parteDe();
  return (q && cancion().lineas.find((l) => l.destino === destino)?.tramos.find((t) => t?.parte.k === q.k)) || null;
};

/** What every number shares: it follows its curve where it has one. */
function numerico(p: {
  id: string; nombre?: string; que: string; escala: Escala; destino: string | null; escrita: () => number; puesto: () => boolean;
  escribir: (v: number) => Cambio[]; param?: CatalogParam;
}): Ajuste {
  const curva = () => lugarDe(p.destino);
  const valor = () => {
    const l = curva();
    if (!l) return p.escrita();
    return enCurva(l.puntos, Math.max(0, Math.min(1, (compas() - l.parte.desde) / l.parte.compases)));
  };
  const a = p.param ? aReal(p.param) : (v: number) => v;
  return {
    id: p.id, nombre: p.nombre ?? palabra(p.id), que: p.que, escala: p.escala, destino: p.destino, curva, valor, puesto: p.puesto,
    real: () => a(valor()), deReal: p.param ? deReal(p.param) : (r) => r,
    opciones: null, elegida: () => "", elegir: () => {},
    fijo: { valor: p.escrita, poner: p.escribir },
    oir: (v) => p.destino && oir(p.destino, v),
    poner: (v) => {
      const l = curva();
      if (!l) return p.escribir(v);
      // On a curve, the hand moves the whole stretch of this part with it.
      const d = aLugar(p.escala, v) - aLugar(p.escala, valor());
      return ponerCurva(cancion(), { destino: p.destino! }, l.parte, l.puntos.map((x) => deLugar(p.escala, aLugar(p.escala, x) + d)));
    },
  };
}
/** What is picked from a list. */
function deLista(p: { id: string; nombre?: string; que: string; opciones: string[]; elegida: () => string; elegir: (o: string) => void }): Ajuste {
  const e: Escala = { min: 0, max: Math.max(1, p.opciones.length - 1), log: false, decir: (v) => p.opciones[Math.round(v)] ?? "", escribir: String, leer: (n) => n, que: p.que };
  const i = () => Math.max(0, p.opciones.indexOf(p.elegida()));
  return {
    id: p.id, nombre: p.nombre ?? palabra(p.id), que: p.que, escala: e, destino: null, curva: () => null, valor: i, real: i, deReal: (r) => r, puesto: () => true,
    opciones: p.opciones, elegida: p.elegida, elegir: p.elegir, oir: () => {}, poner: () => [],
  };
}

// ── Nodes ───────────────────────────────────────────────────────────

const ONDAS = ["sine", "triangle", "saw", "square", "pulse"];
export const VOCALES = ["a", "e", "i", "o", "u"];
export const FIGURAS = ["1/32", "1/16", "1/12", "3/32", "1/8", "3/16", "1/4", "3/8", "1/2", "3/4", "1/1"];

/** Where a node is: in a sound's graph, or in a voice's or a bus's chain. */
export interface Sitio {
  tipo: "sonido" | "cadena";
  dueno: string;
  alias: string;
}
export function nodoEn(s: Sitio): Nodo | undefined {
  if (s.tipo === "sonido") {
    const x = sonidoDe(cancion(), s.dueno);
    return x?.clase === "grafo" ? x.nodos.find((n) => n.alias === s.alias) : undefined;
  }
  return cadenasDe(cancion(), s.dueno)[0]?.find((n) => n.alias === s.alias);
}
/** The same node in every place it is written. */
const todosLos = (s: Sitio): Nodo[] =>
  s.tipo === "sonido" ? [nodoEn(s)].filter((n) => n !== undefined) : cadenasDe(cancion(), s.dueno).flatMap((k) => k.filter((n) => n.alias === s.alias));

export function ajustesDeNodo(s: Sitio): Ajuste[] {
  const n = nodoEn(s);
  const def = nodoDe(catalogo(), n?.tipo ?? "");
  if (!n || !def) return [];
  const out: Ajuste[] = [];
  const ahora = () => nodoEn(s) ?? n;
  const palabras = () => ahora().args.filter((a) => !a.nombre && !a.valor).map((a) => a.palabra);
  const lista = (id: string, nombre: string, que: string, opciones: string[], i: number, nueva?: (o: string) => string) =>
    out.push(
      deLista({
        id, nombre, que, opciones,
        elegida: () => palabras().filter((w) => opciones.includes(w))[i] ?? "",
        elegir: (o) =>
          void cambiar(`${s.alias}: ${nombre}`, () =>
            todosLos(s).flatMap((x) => {
              const w = x.args.filter((a) => !a.nombre && opciones.includes(a.palabra))[i]?.palabra ?? "";
              return ponerPalabra(x, w, nueva ? nueva(o) : o);
            }),
          ),
      }),
    );
  if (/^(osc|fixosc|pitch_osc|lfo)$/.test(def.name)) lista("onda", "onda", "La forma de la onda", def.name === "lfo" ? [...ONDAS.slice(0, 4), "random"] : ONDAS, 0);
  if (def.name === "vowel") VOCALES.length && palabras().forEach((_, i) => lista(`vocal${i}`, i ? "hasta la vocal" : "vocal", "Las vocales entre las que se mueve", VOCALES, i));
  if (def.rhythm) lista("figura", "cada cuánto", "La figura del tempo en la que repite", [...new Set([...FIGURAS, ...palabras().filter((w) => /^\d+\/\d+$/.test(w))])], 0);
  if (def.name === "svf") {
    const [barre, medio] = ["de graves a agudos", "deja un medio"];
    out.push(
      deLista({
        id: "modo", nombre: "modo", que: "Con el tipo de filtro que se gira, o siempre una banda", opciones: [barre, medio],
        elegida: () => (palabras().includes("bandpass") ? medio : barre),
        elegir: (o) =>
          void cambiar(`${s.alias}: modo`, (t) =>
            todosLos(s).flatMap((x) => {
              const w = x.args.find((a) => !a.nombre && a.palabra === "bandpass");
              if (o === medio) return w ? [] : ponerPalabra(x, "", "bandpass");
              return w ? [{ i: w.i, f: w.f + (/^\s*,\s*/.exec(t.slice(w.f))?.[0].length ?? 0), por: "" }] : [];
            }),
          ),
      }),
    );
  }
  // A pulse is the only wave with a width.
  const sobra = (a: CatalogArg) => a.name === "width" && /osc$/.test(def.name) && !palabras().includes("pulse");
  for (const a of argsDe(def, s.tipo === "cadena" && def.in_chains)) {
    // The band filter has no way to turn into another: the engine refuses the two together.
    if (a.name === "morph" && palabras().some((w) => /^(bandpass|bp)$/.test(w))) continue;
    if (!sobra(a)) out.push(deArg(s, a, ahora));
  }
  return out;
}
function deArg(s: Sitio, a: CatalogArg, ahora: () => Nodo): Ajuste {
  const def = () => nodoDe(catalogo(), ahora().tipo);
  const mueve = a.name === "wet" || (def()?.moves?.includes(a.name) ?? false);
  return numerico({
    id: a.name, que: a.doc, escala: escalaDeArg(a),
    destino: mueve && ahora().conAlias ? `${s.dueno}.${s.alias}.${a.name}` : null,
    escrita: () => valorDe(ahora(), def(), a.name),
    puesto: () => !!escrito(ahora(), def(), a.name),
    escribir: (v) => todosLos(s).flatMap((n) => ponerArg(n, catalogo(), a.name, escalaDeArg(a).escribir(v))),
  });
}
/** Whether a node's argument could have a curve, once the node has a name. */
export const puedeMoverse = (s: Sitio, id: string) => {
  const def = nodoDe(catalogo(), nodoEn(s)?.tipo ?? "");
  return id === "wet" || (def?.moves?.includes(id) ?? false);
};

// ── Modules ─────────────────────────────────────────────────────────

/** A module's parameters in the pieces it is made of, in the order it sounds. */
export const PIEZAS: Record<string, { id: string; nombre: string; tipo: string; params: RegExp }[]> = {
  bass: [
    { id: "ondas", nombre: "ondas", tipo: "ondas", params: /^osc\d_|^glide$|^analog$/ },
    { id: "filtro", nombre: "filtro ácido", tipo: "filtro-modulo", params: /^(cutoff|resonance|cutoff_env|vel_env|keytrack)$/ },
    { id: "volumen", nombre: "volumen", tipo: "adsr", params: /^(attack|decay|sustain|release)$/ },
    { id: "vaiven", nombre: "vaivén", tipo: "lfo-modulo", params: /^(lfo_|vibrato_)/ },
  ],
  fm: [
    { id: "op1", nombre: "operador 1", tipo: "op", params: /^op0_/ },
    { id: "op2", nombre: "operador 2", tipo: "op", params: /^op1_/ },
    { id: "op3", nombre: "operador 3", tipo: "op", params: /^op2_/ },
    { id: "op4", nombre: "operador 4", tipo: "op", params: /^op3_/ },
    { id: "metal", nombre: "metal", tipo: "fm", params: /^(algorithm|mod_index|feedback|waveform|level|chorus_mix|analog|spread)$/ },
    { id: "volumen", nombre: "volumen", tipo: "adsr", params: /^(attack|decay|sustain|release)$/ },
    { id: "vaiven", nombre: "vaivén", tipo: "lfo-modulo", params: /^(lfo_|vibrato_)/ },
  ],
  keys: [
    { id: "ondas", nombre: "ondas", tipo: "ondas", params: /^(voice_mode|detune|chorus_mix|level|analog|spread)$/ },
    { id: "filtro", nombre: "filtro", tipo: "filtro-modulo", params: /^(cutoff|resonance)$/ },
    { id: "volumen", nombre: "volumen", tipo: "adsr", params: /^(attack|decay|sustain|release)$/ },
    { id: "vaiven", nombre: "vaivén", tipo: "lfo-modulo", params: /^(lfo_|vibrato_)/ },
  ],
  beats: [
    { id: "bombo", nombre: "bombo", tipo: "tambor", params: /^kick_/ },
    { id: "redoblante", nombre: "redoblante", tipo: "tambor", params: /^snare_/ },
    { id: "platillo", nombre: "platillo", tipo: "tambor", params: /^hihat_/ },
    { id: "palmas", nombre: "palmas, tom y crash", tipo: "tambor", params: /^(clap|tom|crash)_/ },
    { id: "todo", nombre: "la batería", tipo: "tambor", params: /^(level|stutter_)/ },
  ],
};

export function ajustesDeModulo(sonido: string, pieza: string): Ajuste[] {
  const m = sonidoDe(cancion(), sonido);
  if (m?.clase !== "modulo") return [];
  const cuales = PIEZAS[m.tipo]?.find((x) => x.id === pieza)?.params;
  const lista = catalogo()?.modules[m.tipo] ?? [];
  // A parameter no piece claims still has its place: in the last one.
  const sueltos = (p: CatalogParam) => !PIEZAS[m.tipo]?.some((x) => x.params.test(p.name));
  const ultima = PIEZAS[m.tipo]?.at(-1)?.id === pieza;
  return lista.filter((p) => cuales?.test(p.name) || (ultima && sueltos(p))).map((p) => {
    const mod = () => {
      const x = sonidoDe(cancion(), sonido);
      return x?.clase === "modulo" ? x : m;
    };
    // `op0_envelope a d s r` says four at once, and is the one the engine hears where it is written.
    const [, op, trozo] = /^(op\d)_(attack|decay|sustain|release)$/.exec(p.name) ?? [];
    const junta = () => {
      const o = op ? mod().ajustes.findLast((x) => x.clave === `${op}_envelope`) : undefined;
      return o?.valores.length === 4 ? o.valores[["attack", "decay", "sustain", "release"].indexOf(trozo)] : undefined;
    };
    const opcion = () => junta() ?? mod().ajustes.findLast((o) => o.clave === p.name);
    const escala = escalaDeModulo(p);
    const nombre = /^op\d_/.test(p.name) ? palabra(p.name).replace(/^operador \d: /, "") : palabra(p.name).replace(/^[^:]+: (?=.)/, (x) => (cuales && PIEZAS[m.tipo].length > 1 && !/^vibrato/.test(p.name) ? "" : x));
    const texto = () => {
      const j = junta();
      // Its times are in seconds where they are bare.
      if (j) return trozo !== "sustain" && /^[\d.]+$/.test(j.t) ? `${j.t}s` : j.t;
      const o = mod().ajustes.findLast((x) => x.clave === p.name);
      return o?.valores.length ? cancion().a.texto.slice(o.valores[0].i, o.valores.at(-1)!.f) : "";
    };
    const escribir = (t: string) => ponerOpcion(cancion().a.texto, mod(), mod().ajustes, p.name, t);
    if (p.choices)
      return deLista({
        id: p.name, nombre, que: p.doc, opciones: p.choices,
        elegida: () => (p.choices!.includes(texto()) ? texto() : p.choices![Math.round((Number(texto()) || p.default) * (p.choices!.length - 1))]),
        elegir: (o) => void cambiar(`${sonido}: ${nombre}`, () => escribir(o)),
      });
    return numerico({
      id: p.name, nombre, que: p.doc, escala, param: p, destino: `${sonido}.${p.name}`,
      escrita: () => {
        const v = /^(-?[\d.]+)\s*([a-z%]*)$/i.exec(texto());
        return v ? escala.leer(Number(v[1]), v[2].toLowerCase()) : p.default;
      },
      puesto: () => !!opcion(),
      escribir: (v) => {
        const j = junta();
        if (!j) return escribir(escala.escribir(v));
        return [{ i: j.i, f: j.f, por: trozo === "sustain" ? escala.escribir(v) : String(Number((aReal(p)(v) / 1000).toPrecision(4))) }];
      },
    });
  });
}

/** What a graph says of itself as a whole, outside its nodes. */
const DEL_SONIDO: [string, string, number, Escala][] = [
  ["gain", "volumen del sonido", 1, { ...ESCALA_NIVEL, max: 4, que: "Cuán fuerte sale el sonido antes de la mezcla" }],
  ["analog", "imperfección", 0, { ...ESCALA_PARTE, que: "Cuánto se aparta cada nota de la exacta, como un sinte analógico" }],
  ["spread", "apertura", 0, { ...ESCALA_PARTE, que: "Cuánto se reparten a los lados las notas de un acorde" }],
];
export function ajustesDeSonido(sonido: string): Ajuste[] {
  const s = () => {
    const x = sonidoDe(cancion(), sonido);
    return x?.clase === "grafo" ? x : null;
  };
  if (!s()) return [];
  return DEL_SONIDO.map(([clave, nombre, defecto, escala]) => {
    const o = () => s()?.ajustes.findLast((x) => x.clave === clave);
    return numerico({
      id: clave, nombre, que: escala.que, escala, destino: null,
      escrita: () => {
        const m = /([\d.]+)\s*(%?)/.exec(o() ? cancion().a.texto.slice(o()!.valores[0].i, o()!.f) : "");
        return m ? Number(m[1]) * (m[2] ? 0.01 : 1) : defecto;
      },
      puesto: () => !!o(),
      escribir: (v) => (s() ? ponerOpcion(cancion().a.texto, s()!, s()!.ajustes, clave, escala.escribir(v)) : []),
    });
  });
}

// ── The track ───────────────────────────────────────────────────────

const DE_PISTA: Record<string, { escala: Escala; defecto: number }> = {
  level: { escala: ESCALA_NIVEL, defecto: 0.8 },
  pan: { escala: ESCALA_LADO, defecto: 0 },
  reverb_send: { escala: { ...ESCALA_PARTE, que: "Cuánto va a la sala de la canción" }, defecto: 0 },
  delay_send: { escala: { ...ESCALA_PARTE, que: "Cuánto va al eco de la canción" }, defecto: 0 },
  sidechain: { escala: { ...ESCALA_PARTE, que: "Cuánto baja cuando pega el bombo" }, defecto: 0 },
  gate: { escala: { ...ESCALA_PARTE, que: "Qué parte de su paso dura cada nota" }, defecto: 0.85 },
  velocity: { escala: { ...ESCALA_PARTE, que: "Multiplica la fuerza de todas las notas" }, defecto: 0.8 },
};
const BOMBO = "el bombo";
/** Who a voice ducks under, when it ducks. */
function empuja(voz: string): Ajuste[] {
  const o = () => pistaDe(cancion(), voz)?.opciones.findLast((x) => x.clave === "sidechain");
  const dicho = () => (o() ? cancion().a.texto.slice(o()!.i, o()!.f) : "");
  if (!(Number(/^sidechain\s+([\d.]+)/.exec(dicho())?.[1]) > 0)) return [];
  return [
    deLista({
      id: "empuja", nombre: "quién la empuja", que: "La voz que la hace bajar cada vez que pega",
      opciones: [BOMBO, ...new Set(cancion().a.pistas.map((p) => p.nombre).filter((n) => n !== voz))],
      elegida: () => /from\s*=\s*(\w+)/.exec(dicho())?.[1] ?? BOMBO,
      elegir: (x) => void cambiar(`${voz}: quién la empuja`, () => {
        const n = /^sidechain\s+([\d.]+)/.exec(dicho())![1];
        return [{ i: o()!.i, f: o()!.f, por: `sidechain ${n}${x === BOMBO ? "" : ` from=${x}`}` }];
      }),
    }),
  ];
}
export function ajustesDePista(voz: string): Ajuste[] {
  return [...deLaPista(voz), ...empuja(voz)];
}
/** An option's number, sign and unit read. */
export function numeroDe(o: Opcion | undefined, e: Escala): number | null {
  const m = /^(-?)([\d.]+)([a-z%]*)$/i.exec((o?.valores ?? []).filter((v, i) => i < 2 || v.k === "n").map((v) => v.t).slice(0, o?.valores[0]?.t === "-" ? 2 : 1).join(""));
  const n = m ? e.leer(Number(m[2]) * (m[1] ? -1 : 1), m[3].toLowerCase()) : NaN;
  return Number.isFinite(n) ? n : null;
}
function deLaPista(voz: string): Ajuste[] {
  return Object.entries(DE_PISTA).map(([clave, d]) => {
    const o = () => pistaDe(cancion(), voz)?.opciones.findLast((x) => x.clave === clave);
    const a = numerico({
      id: clave, que: d.escala.que, escala: d.escala, destino: /^(level|pan|reverb_send|delay_send)$/.test(clave) ? `${voz}.${clave}` : null,
      escrita: () => numeroDe(o(), d.escala) ?? d.defecto,
      puesto: () => !!o(),
      escribir: (v) => {
        const resto = clave === "sidechain" ? (/\s(from=.*)$/.exec(cancion().a.texto.slice(o()?.i ?? 0, o()?.f ?? 0))?.[1] ?? "") : "";
        return ponerEnPista(cancion(), voz, clave, d.escala.escribir(v) + (resto && ` ${resto}`));
      },
    });
    return { ...a, sinCurva: clave !== "level" };
  });
}

/** What eight or nine knobs should be when no node is open: first what moves here, then its place in the mix. */
export function aMano(voz: string): Ajuste[] {
  const q = parteDe();
  const c = cancion();
  const usa = (q && enParte(q, voz)?.usa?.t) ?? pistaDe(c, voz)?.usa?.t ?? "";
  const lineas = c.lineas.filter((l) => (l.de === voz || l.de === usa) && l.tramos.some((t) => t && t.parte.k === q?.k));
  const mueven = [...lineas].sort((a, b) => Number(b.se_mueve) - Number(a.se_mueve)).map((l) =>
    numerico({
      id: l.destino, nombre: decirDestino(l.destino), que: l.escala.que, escala: l.escala, destino: l.destino,
      escrita: () => l.escala.min, puesto: () => true, escribir: () => [],
    }),
  );
  const s = sonidoDe(c, usa);
  const suyos = s?.clase === "modulo" ? PIEZAS[s.tipo]?.flatMap((z) => ajustesDeModulo(usa, z.id)).filter((a) => !a.opciones && /cutoff|resonance|decay|release|mod_index|op1_ratio|pitch/.test(a.id)) ?? [] : [];
  const ya = new Set(mueven.map((a) => a.destino));
  return [...mueven, ...[...suyos, ...deLaPista(voz)].filter((a) => !a.destino || !ya.has(a.destino))];
}

// ── The whole song ──────────────────────────────────────────────────

const pct = (que: string, max = 1): Escala => ({ ...ESCALA_PARTE, max, que });
const llano = (min: number, max: number, que: string, decir: (v: number) => string, log = false): Escala => ({ min, max, log, decir, escribir: (v) => String(Number(v.toPrecision(4))), leer: (n) => n, que });
const enMs = (max: number, que: string): Escala => llano(0, max, que, (v) => `${Math.round(v)} ms`);
type General = { sub: string; nombre: string; defecto: number; escala: Escala; ms?: boolean } | { sub: string; nombre: string; lista: string[]; defecto: string; que: string };
export const GENERALES: { clave: string; titulo: string; hay: General[] }[] = [
  { clave: "tempo", titulo: "Pulso", hay: [{ sub: "", nombre: "tempo", defecto: 120, escala: llano(60, 200, "Pulsos por minuto", (v) => `${Number(v.toFixed(1))} BPM`) }] },
  { clave: "meter", titulo: "Pulso", hay: [{ sub: "", nombre: "tiempos por compás", lista: ["2/4", "3/4", "4/4", "5/4", "6/4", "7/4", "8/4"], defecto: "4/4", que: "Cuántos tiempos tiene un compás" }] },
  { clave: "swing", titulo: "Pulso", hay: [{ sub: "", nombre: "balanceo", defecto: 0.5, escala: llano(0.5, 0.75, "0,5 es derecho; más alto, la segunda semicorchea llega tarde", (v) => (v <= 0.501 ? "derecho" : `${Math.round((v - 0.5) * 400)} %`)) }] },
  { clave: "humanize", titulo: "Pulso", hay: [
    { sub: "", nombre: "fuerza despareja", defecto: 0, escala: pct("Cuánto varía la fuerza de cada golpe") },
    { sub: "timing", nombre: "tiempo desparejo", defecto: 0, escala: pct("Cuánto se corre cada golpe de su lugar") } ] },
  { clave: "sidechain", titulo: "El bombo empuja", hay: [
    { sub: "", nombre: "todas se agachan", defecto: 0, escala: pct("Cuánto bajan las voces que no dicen otra cosa cuando pega el bombo") },
    { sub: "attack", nombre: "tarda en bajar", defecto: 1, ms: true, escala: enMs(50, "Lo que tarda en bajar cuando pega el bombo") },
    { sub: "release", nombre: "tarda en volver", defecto: 120, ms: true, escala: enMs(600, "Lo que tarda en volver") } ] },
  { clave: "reverb", titulo: "La sala de la canción", hay: [
    { sub: "size", nombre: "tamaño", defecto: 0.3, escala: pct("Cuánto dura la cola: medio segundo a 0, más de catorce a 100 %") },
    { sub: "damp", nombre: "se apaga", defecto: 0.6, escala: pct("Cuánto antes se van los agudos") },
    { sub: "predelay", nombre: "aire antes", defecto: 0, escala: enMs(100, "Silencio entre el golpe y la sala") },
    { sub: "low", nombre: "graves más cortos", defecto: 0, escala: pct("Cuánto antes se van los graves") },
    { sub: "mod", nombre: "movimiento", defecto: 0.3, escala: pct("Cuánto se mueve la cola") },
    { sub: "attack", nombre: "tarda en crecer", defecto: 0, escala: enMs(300, "La cola crece en vez de aparecer entera") },
    { sub: "air", nombre: "aire", defecto: 0, escala: pct("Cuánto duran de más los agudos") },
    { sub: "grain", nombre: "grano", defecto: 0, escala: pct("Cuánto suena a máquina digital vieja") },
    { sub: "sidechain", nombre: "se agacha con el bombo", defecto: 0, escala: pct("Cuánto baja la sala cuando pega el bombo") } ] },
  { clave: "delay", titulo: "El eco de la canción", hay: [
    { sub: "sync", nombre: "cada cuánto", lista: ["quarter", "dotted_eighth", "eighth", "triplet_eighth", "sixteenth", "free"], defecto: "sixteenth", que: "La figura del eco" },
    { sub: "feedback", nombre: "repeticiones", defecto: 0.4, escala: pct("Cuánto vuelve de cada repetición", 0.95) },
    { sub: "filter", nombre: "se apaga", defecto: 0.5, escala: pct("Cuánto brillo pierde en cada vuelta") },
    { sub: "wow", nombre: "vaivén lento de cinta", defecto: 0, escala: pct("Vaivén lento de afinación") },
    { sub: "flutter", nombre: "temblor de cinta", defecto: 0, escala: pct("Vaivén rápido de afinación") },
    { sub: "sidechain", nombre: "se agacha con el bombo", defecto: 0, escala: pct("Cuánto baja el eco cuando pega el bombo") } ] },
];
const TONICAS = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
/** The settings written once for the whole song. */
export function ajustesGenerales(titulo: string): Ajuste[] {
  return GENERALES.filter((g) => g.titulo === titulo).flatMap((g) =>
    g.hay.map((h): Ajuste => {
      const ya = () => dichoEn(cancion(), g.clave, h.sub);
      const id = `${g.clave} ${h.sub}`;
      if ("lista" in h)
        return deLista({ id, nombre: h.nombre, que: h.que, opciones: h.lista, elegida: () => ya()?.t ?? h.defecto, elegir: (o) => void cambiar(h.nombre, () => decirEn(cancion(), g.clave, h.sub, o)) });
      return numerico({
        id, nombre: h.nombre, que: h.escala.que, escala: h.escala, destino: null,
        escrita: () => {
          const m = /^(-?[\d.]+)(%|ms|s)?$/.exec(ya()?.t ?? "");
          return m ? Number(m[1]) * (m[2] === "%" ? 0.01 : m[2] === "s" ? 1000 : 1) : h.defecto;
        },
        puesto: () => !!ya(),
        escribir: (v) => decirEn(cancion(), g.clave, h.sub, h.escala.escribir(v) + (h.ms ? "ms" : "")),
      });
    }),
  );
}
export function ajustesDeEscala(): Ajuste[] {
  const v = () => cancion().a.ajustes.findLast((o) => o.clave === "scale")?.valores.map((x) => x.t) ?? [];
  const poner = (r: string, m: string) => void cambiar("la escala", () => {
    const o = cancion().a.ajustes.findLast((x) => x.clave === "scale");
    return o?.valores.length ? [{ i: o.valores[0].i, f: o.valores.at(-1)!.f, por: `${r} ${m}` }] : decirEn(cancion(), "scale", "", `${r} ${m}`);
  });
  return [
    deLista({ id: "tonica", nombre: "nota de base", que: "La nota de la que sale todo", opciones: TONICAS, elegida: () => v()[0] ?? "", elegir: (o) => poner(o, v()[1] ?? "minor") }),
    deLista({ id: "modo", nombre: "escala", que: "Qué notas se usan", opciones: ESCALAS_DEL_MOTOR, elegida: () => v()[1] ?? "", elegir: (o) => poner(v()[0] ?? "C", o) }),
  ];
}
const ESCALAS_DEL_MOTOR = ["minor", "phrygian", "dorian", "locrian", "major", "lydian", "mixolydian"];

/** A flat curve for a value that had none, from here on one can draw on it. */
export function empezarCurva(a: Ajuste, s: Sitio | null): void {
  const q = parteDe();
  if (!q) return;
  void cambiar(`curva de ${a.nombre}`, (t) => {
    const v = a.valor();
    if (a.destino) return ponerCurva(cancion(), { destino: a.destino }, q, [v, v]);
    const n = s && nodoEn(s);
    if (!s || !n) return [];
    // An unnamed node gets a name first, everywhere its chain is written.
    const { alias } = nombrarNodo(cancion(), n);
    return [
      ...todosLos(s).map((x) => ({ i: x.f, f: x.f, por: ` as ${alias}` })),
      ...ponerCurva({ ...cancion(), a: leer(t) }, { destino: `${s.dueno}.${alias}.${a.id}` }, q, [v, v]),
    ];
  });
}
export { desplegar };
