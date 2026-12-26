// The helps: one knob for a word, and other versions of a sound to hear in
// its place. Each is made of the controls that are already there, says which
// ones, and leaves them where the hand can go on.

import type { Cambio } from "./archivo";
import { PIEZAS, ajustesDeModulo, ajustesDeNodo, ajustesDePista, type Ajuste, type Sitio } from "./ajustables";
import { aLugar, deLugar, nodoDe, sonidoDe } from "./cancion";
import { cadenasDe } from "./ediciones";
import { cancion, catalogo } from "./motor";
import { juntar } from "./Nodo";
import { tipoEnPalabras } from "./palabras";

export interface Mueve {
  a: Ajuste;
  /** Where it is: the node's name, for reading. */
  donde: string;
  /** Which node it is of, by the engine's name; a module's piece, or `pista`. */
  tipo: string;
  /** How far of its range the whole turn of the word takes it, and which way. */
  peso: number;
}

/** Every number of a voice: its sound's, its effects', its place in the mix. */
function todos(voz: string, sonido: string, conCadena = true): Omit<Mueve, "peso">[] {
  const c = cancion();
  const s = sonidoDe(c, sonido);
  const de = (sitio: Sitio, tipo: string, con: boolean): Omit<Mueve, "peso">[] => {
    const t = nodoDe(catalogo(), tipo)?.name ?? tipo;
    return ajustesDeNodo(sitio).map((a) => ({ a, tipo: t, donde: con ? sitio.alias : tipoEnPalabras(t) }));
  };
  return [
    ...(s?.clase === "grafo" ? s.nodos.flatMap((n) => de({ tipo: "sonido", dueno: sonido, alias: n.alias }, n.tipo, n.conAlias)) : []),
    ...(s?.clase === "modulo" ? (PIEZAS[s.tipo] ?? []).flatMap((z) => ajustesDeModulo(sonido, z.id).map((a) => ({ a, tipo: "modulo", donde: z.nombre }))) : []),
    ...(conCadena ? (cadenasDe(c, voz)[0] ?? []).flatMap((n) => de({ tipo: "cadena", dueno: voz, alias: n.alias }, n.tipo, n.conAlias)) : []),
    ...(conCadena ? ajustesDePista(voz).map((a) => ({ a, tipo: "pista", donde: "mezcla" })) : []),
  ].filter((m) => !m.a.opciones);
}

/** What each word moves: which argument of which node, and how much. */
const REGLAS: { palabra: string; menos: string; mas: string; mueve: [RegExp, RegExp, number][] }[] = [
  { palabra: "brillo", menos: "oscuro", mas: "brillante", mueve: [[/^(lowpass|ladder|svf)$/, /^cutoff$/, 0.3], [/^modulo$/, /^cutoff$/, 0.3], [/^modulo$/, /^mod_index$/, 0.2], [/^tilt$/, /^(amount|db|gain)$/, 0.25], [/^highshelf$/, /^gain$/, 0.2]] },
  { palabra: "golpe", menos: "blando", mas: "mordido", mueve: [[/^(lowpass|ladder|svf)$/, /^edepth$/, 0.25], [/^modulo$/, /^cutoff_env$/, 0.3], [/^(adsr|perc)$/, /^attack$/, -0.2], [/^modulo$/, /^attack$/, -0.2], [/^kick$/, /^click$/, 0.25], [/^transient$/, /^attack$/, 0.25]] },
  { palabra: "largo", menos: "corto", mas: "largo", mueve: [[/^(adsr|perc)$/, /^(decay|release)$/, 0.25], [/^modulo$/, /^(decay|release)$/, 0.25], [/^kick$/, /^(hold|release)$/, 0.25], [/^(tom|hat|snare|clap)$/, /^(decay|release|tail|wires)$/, 0.25]] },
  { palabra: "suciedad", menos: "limpio", mas: "sucio", mueve: [[/^(saturate|tape|clip|kick)$/, /^drive$/, 0.35], [/^bitcrush$/, /^wet$/, 0.3], [/^modulo$/, /^(feedback|resonance)$/, 0.15]] },
  { palabra: "espacio", menos: "cerca", mas: "lejos", mueve: [[/^(reverb|hall|delay)$/, /^wet$/, 0.35], [/^pista$/, /^(reverb_send|delay_send)$/, 0.3]] },
  { palabra: "movimiento", menos: "quieto", mas: "inquieto", mueve: [[/^(lfo|wander|rand)$/, /^(depth|spread)$/, 0.3], [/^modulo$/, /^(lfo_depth|vibrato_depth)$/, 0.3], [/^(chorus|phaser|autopan)$/, /^(depth|wet)$/, 0.25]] },
  { palabra: "imperfección", menos: "exacto", mas: "gastado", mueve: [[/^modulo$/, /^(analog|glide)$/, 0.3], [/^tape$/, /^(wow|flutter|hiss)$/, 0.25], [/^kick$/, /^(vary|vary_pitch)$/, 0.3]] },
];
export interface Palabra {
  palabra: string;
  menos: string;
  mas: string;
  mueve: Mueve[];
}
/** The words that have something to move in this voice. */
export function palabrasDe(voz: string, sonido: string): Palabra[] {
  const ts = todos(voz, sonido);
  return REGLAS.map((r) => ({
    palabra: r.palabra, menos: r.menos, mas: r.mas,
    mueve: ts.flatMap((m) => {
      const x = r.mueve.find(([t, id]) => t.test(m.tipo) && id.test(m.a.id));
      return x ? [{ ...m, peso: x[2] }] : [];
    }),
  })).filter((p) => p.mueve.length > 0);
}
/** Each control where the word turned by `q` (-1 to 1) puts it. */
export const adonde = (p: Palabra, q: number): [Ajuste, number][] =>
  p.mueve.map(({ a, peso }) => [a, deLugar(a.escala, Math.max(0, Math.min(1, aLugar(a.escala, a.valor()) + q * peso)))]);
export const ponerPalabraEntera = (p: Palabra, q: number): Cambio[] => juntar(adonde(p, q).flatMap(([a, v]) => a.poner(v)));

/** Another version of a sound: some of its numbers, some way off. The same seed, the same one. */
export function variante(sonido: string, cuanto: number, semilla: number): Cambio[] {
  let n = semilla * 7919 + 17;
  const azar = () => ((n = (n * 48271) % 2147483647) / 2147483647);
  const movibles = todos("", sonido, false).filter(({ a, tipo }) => a.puesto() && !a.curva() && !/^(note|level|gain|amount|freq|heard|bars|spread|mix)$/.test(a.id) && !/^(gain|mix|mono|pan|limiter)$/.test(tipo) && !(/osc/.test(tipo) && a.id !== "width"));
  const cambios = movibles.flatMap(({ a }) => {
    if (azar() > 0.35 + cuanto * 0.4) return [];
    const d = (azar() * 2 - 1) * cuanto;
    return a.poner(deLugar(a.escala, Math.max(0, Math.min(1, aLugar(a.escala, a.valor()) + d))));
  });
  return juntar(cambios);
}
