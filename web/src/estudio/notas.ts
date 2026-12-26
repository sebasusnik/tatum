// A pattern's tokens as notes one can draw and take with the hand, and back
// as the token the file writes.

import type { Patron } from "./archivo.ts";

export interface Escalera {
  root: number;
  intervals: number[];
}
export const CROMATICA: Escalera = { root: 0, intervals: [0, 2, 4, 5, 7, 9, 11] };

/** One event of a pattern: what sounds, from which step and for how long. */
export interface Nota {
  carril: number;
  paso: number;
  /** Steps it is held, its own included. */
  dura: number;
  /** MIDI notes: one, a chord's, or a run's in order; empty for a drum. */
  midis: number[];
  /** They sound one after the other inside the step. */
  corrida: boolean;
  fuerza: number;
  desliza: boolean;
  chance: number;
  /** Times it repeats inside its step. */
  repite: number;
  /** What it was written with, whole. */
  t: string;
}

const SEMIS: Record<string, number> = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const NOMBRES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const LATINOS = ["do", "do#", "re", "re#", "mi", "fa", "fa#", "sol", "sol#", "la", "la#", "si"];
export const nombreNota = (m: number) => `${NOMBRES[((m % 12) + 12) % 12]}${Math.floor(m / 12) - 1}`;
export const decirNota = (m: number) => `${LATINOS[((m % 12) + 12) % 12]} ${Math.floor(m / 12) - 1}`;

/** `F#2` or the scale's `1.2`, as a MIDI note. */
export function aMidi(t: string, e: Escalera): number | null {
  const n = /^([A-G])([#b]?)(\d)$/.exec(t);
  if (n) return SEMIS[n[1]] + (n[2] === "#" ? 1 : n[2] === "b" ? -1 : 0) + 12 * (Number(n[3]) + 1);
  const g = /^(\d+)\.(\d)$/.exec(t);
  if (!g) return null;
  const d = Number(g[1]) - 1;
  if (d < 0) return null;
  const k = e.intervals.length;
  return e.root + e.intervals[d % k] + 12 * (Math.floor(d / k) + Number(g[2]) + 1);
}

const ACORDES: Record<string, number[]> = {
  "": [0, 4, 7], maj: [0, 4, 7], m: [0, 3, 7], "7": [0, 4, 7, 10], maj7: [0, 4, 7, 11], m7: [0, 3, 7, 10],
  "9": [0, 4, 7, 10, 14], maj9: [0, 4, 7, 11, 14], m9: [0, 3, 7, 10, 14], add9: [0, 4, 7, 14], madd9: [0, 3, 7, 14],
  "6": [0, 4, 7, 9], m6: [0, 3, 7, 9], sus2: [0, 2, 7], sus4: [0, 5, 7], "7sus4": [0, 5, 7, 10], dim: [0, 3, 6],
  dim7: [0, 3, 6, 9], m7b5: [0, 3, 6, 10], aug: [0, 4, 8], "11": [0, 4, 7, 10, 14, 17], m11: [0, 3, 7, 10, 14, 17],
  "13": [0, 4, 7, 10, 14, 21], maj13: [0, 4, 7, 11, 14, 21], m13: [0, 3, 7, 10, 14, 21], "5": [0, 7], mmaj7: [0, 3, 7, 11],
};

export interface Token {
  /** The note, the chord or the run, alone. */
  que: string;
  fuerza: number | null;
  chance: number | null;
  repite: number;
  desliza: boolean;
  /** `(cutoff=0.4)`, as written. */
  trabas: string;
}
/** A token in its pieces; `desarmar` and `armar` undo each other. */
export function desarmar(t: string): Token {
  let s = t;
  const desliza = s.startsWith("~");
  if (desliza) s = s.slice(1);
  let que = "";
  if (s[0] === "[" || s[0] === "<") {
    const f = s.indexOf(s[0] === "[" ? "]" : ">") + 1;
    que = s.slice(0, f);
    s = s.slice(f);
  } else {
    que = /^[A-Z][#b]?[A-Za-z0-9]*(\/\d)?|^\d+\.\d+|^[xXog]|^\.\.|^-/.exec(s)?.[0] ?? s;
    s = s.slice(que.length);
  }
  const trabas = /\([^)]*\)/.exec(s)?.[0] ?? "";
  s = s.replace(trabas, "");
  const num = (re: RegExp) => {
    const m = re.exec(s);
    return m ? (m[2] === "%" ? Number(m[1]) / 100 : Number(m[1])) : null;
  };
  return { que, fuerza: num(/:([\d.]+)(%?)/), chance: num(/\?([\d.]+)(%?)/), repite: num(/\*(\d+)/) ?? 1, desliza, trabas };
}
const dos = (n: number) => String(Number(n.toFixed(2)));
export function armar(k: Token): string {
  return `${k.desliza ? "~" : ""}${k.que}${k.fuerza === null ? "" : `:${dos(k.fuerza)}`}${k.repite > 1 ? `*${k.repite}` : ""}${k.trabas}${k.chance === null || k.chance >= 1 ? "" : `?${dos(k.chance)}`}`;
}

function sonidos(que: string, e: Escalera): number[] {
  if (que[0] === "[" || que[0] === "<")
    return que.slice(1, -1).trim().split(/\s+/).map((x) => aMidi(desarmar(x).que, e)).filter((x) => x !== null);
  const uno = aMidi(que, e);
  // `E7` is a chord: no pattern writes a note that high.
  const m = /^([A-G])([#b]?)(.*?)(?:\/(\d))?$/.exec(que);
  if (uno !== null && !(m && /^[A-G]/.test(que) && Number(/\d$/.exec(que)?.[0]) >= 7)) return [uno];
  const forma = m && ACORDES[m[3]];
  if (!m || !forma) return uno === null ? [] : [uno];
  const raiz = SEMIS[m[1]] + (m[2] === "#" ? 1 : m[2] === "b" ? -1 : 0) + 12 * (Number(m[4] ?? 3) + 1);
  return forma.map((i) => raiz + i);
}

const GOLPE: Record<string, number> = { x: 0.8, X: 1, o: 0.35, g: 0.35 };

/** The events of a pattern, ties counted into the note they hold. */
export function eventos(p: Patron, e: Escalera): Nota[] {
  const out: Nota[] = [];
  p.carriles.forEach((c, carril) => {
    let ultima: Nota | null = null;
    c.pasos.forEach((s, paso) => {
      if (s.t === "..") {
        if (ultima) ultima.dura++;
        return;
      }
      if (s.t === "-") {
        ultima = null;
        return;
      }
      const k = desarmar(s.t);
      ultima = {
        carril, paso, dura: 1, midis: c.etiqueta ? [] : sonidos(k.que, e), corrida: k.que[0] === "<",
        fuerza: k.fuerza ?? GOLPE[k.que] ?? 0.8, desliza: k.desliza, chance: k.chance ?? 1, repite: k.repite, t: s.t,
      };
      out.push(ultima);
    });
  });
  return out;
}

/** A MIDI note as a pattern in degrees writes it, when the scale has it. */
export function comoGrado(midi: number, e: Escalera): string | null {
  const k = (((midi - e.root) % 12) + 12) % 12;
  const i = e.intervals.indexOf(k);
  if (i < 0) return null;
  const oct = (midi - e.root - k) / 12 - 1;
  return oct >= 0 && oct <= 8 ? `${i + 1}.${oct}` : null;
}
export const enEscala = (midi: number, e: Escalera) => e.intervals.includes((((midi - e.root) % 12) + 12) % 12);

/** Every event of a lane as the steps it is written with. */
export function aPasos(ns: Nota[], largo: number): string[] {
  const out: string[] = Array.from({ length: largo }, () => "-");
  const o = [...ns].sort((a, b) => a.paso - b.paso);
  o.forEach((n, i) => {
    if (n.paso < 0 || n.paso >= largo) return;
    out[n.paso] = n.t;
    const hasta = Math.min(largo, n.paso + n.dura, o[i + 1]?.paso ?? largo);
    for (let k = n.paso + 1; k < hasta; k++) out[k] = "..";
  });
  return out;
}
