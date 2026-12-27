// The helps: one knob for a word, and other versions of a sound to hear in
// its place. Each is made of the controls that are already there, says which
// ones, and leaves them where the hand can go on.

import { createEffect, createRoot, createSignal } from "solid-js";
import { aplicar, type Cambio } from "./archivo";
import { PIEZAS, ajustesDeModulo, ajustesDeNodo, ajustesDePista, numeroDe, type Ajuste, type Sitio } from "./ajustables";
import { aLugar, deLugar, enCurva, enParte, nodoDe, pasosDe, patronDe, sonidoDe, type Escala, type Parte } from "./cancion";
import { alDia, cadenasDe, ponerCurva, ponerEnLaPista, quitarCurva } from "./ediciones";
import { cambiar, cancion, catalogo, compas, nombre, parteDe, texto, tocando } from "./motor";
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
  // An FM sound whose operators have shapes of their own does not hear the general one.
  const propias = s?.clase === "modulo" && s.tipo === "fm" && ajustesDeModulo(sonido, "op1").some((a) => /attack|decay/.test(a.id) && a.puesto());
  return [
    ...(s?.clase === "grafo" ? s.nodos.flatMap((n) => de({ tipo: "sonido", dueno: sonido, alias: n.alias }, n.tipo, n.conAlias)) : []),
    ...(s?.clase === "modulo" ? (PIEZAS[s.tipo] ?? []).flatMap((z) => ajustesDeModulo(sonido, z.id).map((a) => ({ a, tipo: "modulo", donde: z.nombre }))) : []),
    ...(conCadena ? (cadenasDe(c, voz)[0] ?? []).flatMap((n) => de({ tipo: "cadena", dueno: voz, alias: n.alias }, n.tipo, n.conAlias)) : []),
    ...(conCadena ? ajustesDePista(voz).map((a) => ({ a, tipo: "pista", donde: "mezcla" })) : []),
  ].filter((m) => !m.a.opciones && !(/^op\d_/.test(m.a.id) && !m.a.puesto()) && !(propias && m.tipo === "modulo" && /^(attack|decay|release)$/.test(m.a.id)));
}

/**
 * What each word moves: which argument of which node, and how much. No control
 * answers to two words. The resonance goes with the filter: alone, a filter
 * closed in front of a distortion gives more highs, not fewer.
 */
const REGLAS: { palabra: string; menos: string; mas: string; mueve: [RegExp, RegExp, number][] }[] = [
  { palabra: "brillo", menos: "oscuro", mas: "brillante", mueve: [[/^(lowpass|ladder|svf)$/, /^cutoff$/, 0.3], [/^modulo$/, /^cutoff$/, 0.3], [/^modulo$/, /^resonance$/, 0.35], [/^modulo$/, /^mod_index$/, 0.2], [/^tilt$/, /^amount$/, -0.35], [/^highshelf$/, /^gain$/, 0.2]] },
  { palabra: "golpe", menos: "blando", mas: "mordido", mueve: [[/^(lowpass|ladder|svf)$/, /^edepth$/, 0.25], [/^modulo$/, /^cutoff_env$/, 0.3], [/^(adsr|perc)$/, /^attack$/, -0.2], [/^modulo$/, /^(op\d_)?attack$/, -0.2], [/^kick$/, /^click$/, 0.25], [/^transient$/, /^attack$/, 0.25]] },
  { palabra: "largo", menos: "corto", mas: "largo", mueve: [[/^(adsr|perc)$/, /^(decay|release)$/, 0.25], [/^modulo$/, /^(op\d_)?(decay|release)$/, 0.25], [/^pista$/, /^gate$/, 0.4], [/^kick$/, /^(hold|release)$/, 0.1], [/^(tom|hat|snare|clap)$/, /^(decay|release|tail|wires)$/, 0.25]] },
  { palabra: "suciedad", menos: "limpio", mas: "sucio", mueve: [[/^(saturate|tape|clip|kick)$/, /^drive$/, 0.35], [/^bitcrush$/, /^wet$/, 0.3], [/^modulo$/, /^feedback$/, 0.15]] },
  { palabra: "espacio", menos: "cerca", mas: "lejos", mueve: [[/^(reverb|hall|delay)$/, /^wet$/, 0.35], [/^pista$/, /^(reverb_send|delay_send)$/, 0.4]] },
  { palabra: "movimiento", menos: "quieto", mas: "inquieto", mueve: [[/^(lfo|wander|rand)$/, /^(depth|spread)$/, 0.3], [/^modulo$/, /^(lfo_depth|vibrato_depth)$/, 0.3], [/^(chorus|phaser|autopan)$/, /^(depth|wet)$/, 0.25]] },
  { palabra: "imperfección", menos: "exacto", mas: "gastado", mueve: [[/^modulo$/, /^(analog|glide)$/, 0.6], [/^tape$/, /^(wow|flutter)$/, 0.5], [/^kick$/, /^(vary|vary_pitch)$/, 0.3]] },
  { palabra: "volumen", menos: "más bajo", mas: "más fuerte", mueve: [[/^pista$/, /^level$/, 1]] },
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

// ── Eight knobs that are always the same ────────────────────────────

const OIR: Record<string, string> = {
  brillo: "A la derecha aparecen los agudos. A la izquierda queda tapado, como detrás de una puerta.",
  golpe: "Cómo arranca cada nota: a la izquierda, suave; a la derecha, con mordida.",
  largo: "Cuánto dura cada nota antes de apagarse.",
  suciedad: "A la derecha se rompe y raspa.",
  espacio: "A la derecha se aleja, con eco y cola.",
  movimiento: "Cuánto cambia solo, sin que toques nada.",
  "imperfección": "A la derecha se desafina y tiembla, como una máquina vieja.",
  volumen: "Qué tan fuerte está frente a las demás voces.",
};
/** What a word did to one control in one place: where it was before, from 0 to 1 (a curve has several points), and its last turns. */
interface Rastro {
  de: number[];
  /** Undone or done again, the knob goes back with them. */
  fue: number[];
  /** The part had no curve of its own: back at the middle, it has none again. */
  nueva?: boolean;
}
/** Whether the knobs change the voice everywhere it plays, or in this part alone. */
const [soloParte, setSoloParte] = createSignal(true);
export { setSoloParte, soloParte };
/** The part a hand began in: the song may have gone on to the next before it lets go. */
let sujeta: Parte | undefined;
export function enLaParte<T>(q: Parte | undefined, f: () => T): T {
  sujeta = q;
  try {
    return f();
  } finally {
    sujeta = undefined;
  }
}
const LLAVE = "tatum.perillas.";
const [rastros, setRastros] = createSignal<Readonly<Record<string, Rastro>>>({});
// They outlive the page: the middle of a knob is the sound as it was found, not as it was last left.
createRoot(() =>
  createEffect(() => {
    try {
      setRastros(JSON.parse(localStorage.getItem(LLAVE + nombre()) ?? "{}"));
    } catch {
      setRastros({});
    }
  }),
);
function anotarRastros(nuevos: Record<string, Rastro>): void {
  setRastros({ ...rastros(), ...nuevos });
  try {
    localStorage.setItem(LLAVE + nombre(), JSON.stringify(rastros()));
  } catch {
    // Kept until the page is closed.
  }
}
const mismos = (a: number[], b: number[]) => a.length === b.length && a.every((x, i) => Math.abs(x - b[i]) < 0.006);
const MEDIO: Escala = {
  min: -1, max: 1, log: false, que: "", escribir: String, leer: (n) => n,
  decir: (v) => (Math.abs(v) < 0.015 ? "como estaba" : `${v > 0 ? "+" : "-"}${Math.round(Math.abs(v) * 100)}`),
};
const EN_DB: Escala = { ...MEDIO, decir: (v) => (Math.abs(v) < 0.015 ? "como estaba" : `${v > 0 ? "+" : "-"}${Math.abs(v * DB).toFixed(1)} dB`) };
/** What the whole turn of `volumen` is. */
const DB = 12;
const topado = (x: number) => Math.max(0, Math.min(1, x));
/** Where a control lands with its word turned by `q`, from the place `de`: a time in seconds by times itself, the rest by a stretch of its range. */
function llega(m: Mueve, de: number, q: number): number {
  if (q === 0) return de;
  if (m.a.id === "level") return topado(aLugar(m.a.escala, deLugar(m.a.escala, de) * 10 ** ((q * DB) / 20)));
  if (!/^(adsr|perc)$/.test(m.tipo)) return topado(de + q * m.peso);
  const v = deLugar(m.a.escala, de);
  return topado(aLugar(m.a.escala, Math.max(v, q * m.peso > 0 ? 0.004 : 0) * 8 ** (q * Math.sign(m.peso))));
}
/** What one part can have its own of. A filter no blow opens has nothing for a curve to move. */
const porPartes = (m: Mueve) => m.a.sinCurva || (!!m.a.destino && !(m.a.id === "edepth" && !m.a.puesto()));
function comoAjuste(voz: string, p: Palabra, que: string): Ajuste {
  const k = `palabra/${voz}/${p.palabra}`;
  interface Lugarcito {
    m: Mueve;
    llave: string;
    /** The part whose curve it is; null for the value that holds wherever there is none. */
    parte: Parte | null;
    /** Before any turn. What something else moved since begins from where it is. */
    de: number[];
    q: number;
    fue: number[];
    nueva: boolean;
  }
  /** Every place that says a control: its value, and its curve in each part that has one. */
  const cosas = (): Lugarcito[] => {
    const vistos = new Map<string, number>();
    const c = cancion();
    const aca = sujeta ?? parteDe();
    return p.mueve.flatMap((m) => {
      const cual = `${m.donde}/${m.a.id}`;
      const vez = vistos.get(cual) ?? 0;
      vistos.set(cual, vez + 1);
      const uno = (parte: Parte | null, valores: number[], nueva = false): Lugarcito => {
        const llave = `${k}/${cual}/${vez}/${parte?.escena.nombre ?? ""}`;
        const ahora = valores.map((v) => aLugar(m.a.escala, v));
        const r = rastros()[llave];
        const q = !r ? undefined : (r.fue.findLast((x) => mismos(r.de.map((y) => llega(m, y, x)), ahora)) ?? (mismos(r.de, ahora) ? 0 : undefined));
        return { m, llave, parte, de: q === undefined ? ahora : r.de, q: q ?? 0, fue: q === undefined ? [] : r.fue, nueva: q === undefined ? nueva : !!r.nueva };
      };
      const fijo = m.a.fijo?.valor() ?? m.a.valor();
      if (m.a.sinCurva) {
        // Said on the part's own line of the voice, where it has one.
        const enEsta = (q: Parte) => q.escena.pistas.findLast((t) => t.nombre === voz);
        const dicho = (q: Parte) => numeroDe(enEsta(q)?.opciones.findLast((o) => o.clave === m.a.id), m.a.escala);
        if (soloParte()) return aca && enEsta(aca) ? [uno(aca, [dicho(aca) ?? fijo], dicho(aca) === null)] : [];
        const suyas = c.partes.filter((q, i) => dicho(q) !== null && c.partes.findIndex((x) => x.escena.nombre === q.escena.nombre) === i);
        return [uno(null, [fijo]), ...suyas.map((q) => uno(q, [dicho(q)!]))];
      }
      const tramos = (m.a.destino ? c.lineas.find((l) => l.destino === m.a.destino)?.tramos : undefined) ?? [];
      const suyos = tramos.filter((t) => t !== null);
      if (soloParte()) {
        if (!aca || !porPartes(m)) return [];
        const suya = suyos.find((t) => t.parte.escena.nombre === aca.escena.nombre);
        return [uno(aca, suya?.puntos ?? [fijo, fijo], !suya)];
      }
      const distintos = suyos.filter((t, i) => suyos.findIndex((x) => x.parte.escena.nombre === t.parte.escena.nombre) === i);
      return [uno(null, [fijo]), ...distintos.map((t) => uno(t.parte, t.puntos))];
    });
  };
  /** Of those, the one that says each control in a part. */
  const en = (cs: Lugarcito[], q: Parte | undefined) => {
    const de = new Map<Mueve, Lugarcito>();
    for (const x of cs) if (!x.parte || x.parte.escena.nombre === q?.escena.nombre) de.set(x.m, x);
    return [...de.values()];
  };
  const puesto = () => {
    const cs = en(cosas(), parteDe());
    return (cs.find((x) => x.parte && x.q !== 0) ?? cs.find((x) => x.q !== 0))?.q ?? 0;
  };
  const adonde = (q: number): [Ajuste, number][] => {
    const suena = tocando() ? cancion().partes.findLast((x) => x.desde <= compas()) : parteDe();
    return en(cosas(), suena).map(({ m, de }) => {
      const x = de.length > 1 && suena ? enCurva(de, (compas() - suena.desde) / suena.compases) : de[0];
      return [m.a, deLugar(m.a.escala, llega(m, x, q))];
    });
  };
  return {
    id: k, nombre: p.palabra, que, escala: p.palabra === "volumen" ? EN_DB : MEDIO, destino: null, curva: () => null,
    valor: puesto, real: puesto, deReal: (r) => r, puesto: () => puesto() !== 0,
    opciones: null, elegida: () => "", elegir: () => {},
    varios: adonde,
    oir: (q) => adonde(q).forEach(([a, v]) => a.oir(v)),
    poner: (q0) => {
      const q = Math.abs(q0) < 0.015 ? 0 : q0;
      const nuevos: Record<string, Rastro> = {};
      const cambios = cosas().flatMap(({ m, llave, parte, de, fue, nueva }) => {
        nuevos[llave] = { de, fue: [...fue.filter((x) => x !== q), q].slice(-12), nueva };
        const valores = de.map((x) => deLugar(m.a.escala, llega(m, x, q)));
        if (parte && m.a.sinCurva) {
          const t = alDia(cancion(), parte).escena.pistas.findLast((x) => x.nombre === voz);
          return t ? ponerEnLaPista(t, m.a.id, nueva && q === 0 ? null : m.a.escala.escribir(valores[0])) : [];
        }
        if (parte && nueva && q === 0) return quitarCurva(cancion(), m.a.destino!, parte);
        // A default no word moved stays unwritten.
        if (!parte && q === 0 && !m.a.puesto()) return [];
        return parte ? ponerCurva(cancion(), { destino: m.a.destino! }, parte, valores) : (m.a.fijo?.poner ?? m.a.poner)(valores[0]);
      });
      anotarRastros(nuevos);
      return juntar(cambios);
    },
  };
}
/** Whether any word of this voice is turned. */
export const girada = (voz: string, sonido: string): boolean => fijas(voz, sonido).some((f) => !!f.a?.id.startsWith("palabra/") && f.a.valor() !== 0);
/** What this part has turned, taken to the whole song: the part back at its middle, and all of it turned as much. */
export async function llevarATodo(voz: string, sonido: string): Promise<void> {
  const giradas = fijas(voz, sonido).flatMap((f) => (f.a?.id.startsWith("palabra/") && f.a.valor() !== 0 ? [{ k: f.palabra, q: f.a.valor() }] : []));
  const de = (k: string) => fijas(voz, sonido).find((f) => f.palabra === k)?.a;
  const aca = parteDe();
  const que = `${voz}: ${giradas.map((g) => g.k).join(", ")} en toda la canción`;
  for (const { k, q } of giradas) {
    await cambiar(que, () => enLaParte(aca, () => (setSoloParte(true), de(k)?.poner(0) ?? [])));
    await cambiar(que, () => enLaParte(aca, () => (setSoloParte(false), de(k)?.poner(q) ?? [])));
  }
  setSoloParte(false);
}
/** The song with every word of this voice back at its middle, in this part; null when they are. */
export function comoEra(voz: string, sonido: string): string | null {
  const giradas = fijas(voz, sonido).filter((f) => f.a?.id.startsWith("palabra/") && f.a.valor() !== 0);
  return giradas.length ? aplicar(texto(), juntar(giradas.flatMap((f) => f.a!.poner(0)))) : null;
}
export interface Fija {
  palabra: string;
  menos: string;
  mas: string;
  oir: string;
  /** Null where this voice has nothing the word could move. */
  a: Ajuste | null;
  mueve: Mueve[];
  /** Where there is none: the effect that would give it one. */
  agrega: { tipo: string; escrito: string; que: string } | null;
  /** It has what to move, but not in one part alone. */
  soloEntera: boolean;
}
/** What answers a word in a voice that has nothing to. Each begins gentle, and none adds hiss. */
const AGREGA: Record<string, Fija["agrega"]> = {
  brillo: { tipo: "tilt", escrito: "tilt(0)", que: "un control de tono" },
  suciedad: { tipo: "saturate", escrito: "saturate(1)", que: "una saturación" },
  movimiento: { tipo: "phaser", escrito: "phaser(0.3, bars=8)", que: "un barrido lento" },
  "imperfección": { tipo: "tape", escrito: "tape(0.3, hiss=-100)", que: "una cinta" },
};
/** How loud a voice is, beside how it was: what a fader moves. */
export function volumenDe(voz: string, sonido: string): Ajuste | null {
  return fijas(voz, sonido).at(-1)?.a ?? null;
}
/** The knobs of a voice, one to eight, in the same place for every voice. */
export function fijas(voz: string, sonido: string): Fija[] {
  const hay = palabrasDe(voz, sonido);
  // A note held from end to end has neither a blow to hear nor an end to move.
  const q = parteDe();
  const pasos = q && patronDe(cancion(), enParte(q, voz)?.toca[0]?.t ?? "");
  const notas = pasos ? Math.max(0, ...pasos.carriles.map((k) => k.pasos.filter((x) => !/^[-_.~|]*$/.test(x.t)).length)) : 0;
  const sostenida = "Acá esta voz es una nota larga y sostenida: esto casi no se va a oír.";
  const tenida = !!pasos && notas > 0 && pasosDe(pasos) / notas >= 16;
  const s = sonidoDe(cancion(), sonido);
  // A kick that sweeps loses its blow: that one is not offered.
  const conKick = s?.clase === "grafo" && s.nodos.some((n) => n.tipo === "kick");
  return REGLAS.map((r): Fija => {
      const p = hay.find((x) => x.palabra === r.palabra);
      const oir = tenida && /^(golpe|largo)$/.test(r.palabra) ? sostenida : (OIR[r.palabra] ?? "");
      const soloEntera = !!p && soloParte() && !p.mueve.some((m) => porPartes(m) && !(conKick && m.a.id === "gate"));
      return { palabra: r.palabra, menos: r.menos, mas: r.mas, oir, soloEntera, a: p && !soloEntera ? comoAjuste(voz, p, oir) : null, mueve: p?.mueve ?? [], agrega: p || (r.palabra === "movimiento" && conKick) ? null : (AGREGA[r.palabra] ?? null) };
    });
}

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
