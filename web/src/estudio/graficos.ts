// The picture each thing is best understood by, and what a hand on it moves.
// A picture is drawn from the same numbers the knobs show; dragging one of
// its handles says what those numbers become. All in 0..1, the top at 1.

export type Pts = [number, number][];
export interface Asa {
  x: number;
  y: number;
  nombre: string;
  /** What a drag to (x, y) makes of the values, in their units. */
  mover: (x: number, y: number) => Record<string, number>;
}
export interface Grafico {
  curvas: { p: Pts; clase?: "sombra" | "relleno" | "segunda" | "guia" }[];
  asas: Asa[];
  ejes?: { x: number; t: string }[];
  /** A line under it, saying what it is. */
  pie: string;
  /** Hz across, so what sounds can be drawn behind. */
  espectro?: boolean;
}
export type Lee = (id: string) => number;

const N = 160;
const curva = (f: (x: number) => number, n = N): Pts => Array.from({ length: n + 1 }, (_, i) => [i / n, Math.max(-0.05, Math.min(1.05, f(i / n)))]);
const lim = (v: number, a: number, b: number) => Math.max(a, Math.min(b, v));

// ── Frequency ───────────────────────────────────────────────────────

const LO = 20;
const HI = 20000;
export const hzDe = (x: number) => LO * (HI / LO) ** x;
export const deHz = (f: number) => Math.log(lim(f, LO, HI) / LO) / Math.log(HI / LO);
const EJE_HZ = [50, 100, 200, 500, 1000, 2000, 5000, 10000].map((f) => ({ x: deHz(f), t: f >= 1000 ? `${f / 1000}k` : String(f) }));

/** dB of a resonant two-pole at `f`; the four-pole is two of its slopes. */
function filtroDb(modo: string, f: number, fc: number, res: number): number {
  const w = f / Math.max(fc, 1);
  const q = 0.55 + 14 * res ** 2.2;
  const den = Math.sqrt((1 - w * w) ** 2 + (w / q) ** 2) + 1e-9;
  const base = -10 * Math.log10(1 + w ** 4) / 2;
  if (modo === "ladder") return -20 * Math.log10(den) + 2 * base;
  if (modo === "highpass") return 20 * Math.log10((w * w) / den + 1e-9);
  if (modo === "bandpass") return 20 * Math.log10(w / q / den + 1e-9);
  if (modo === "notch") return 20 * Math.log10(Math.abs(1 - w * w) / den + 1e-4);
  return -20 * Math.log10(den);
}
/** `morph` goes from low to band to high. */
function svfDb(f: number, fc: number, res: number, morph: number): number {
  const g = (m: string) => 10 ** (filtroDb(m, f, fc, res) / 20);
  const m = lim(morph, 0, 1) * 2;
  const v = m <= 1 ? g("lowpass") * (1 - m) + g("bandpass") * 2 * m : g("bandpass") * 2 * (2 - m) + g("highpass") * (m - 1);
  return 20 * Math.log10(v + 1e-6);
}
const yDb = (db: number, arriba = 24, abajo = -48) => (db - abajo) / (arriba - abajo);

export function filtro(modo: string, v: Lee, ids = { corte: "cutoff", res: "resonance", env: "edepth" }): Grafico {
  const fc = v(ids.corte);
  const res = lim(v(ids.res), 0, 1);
  const env = v(ids.env) || 0;
  const db = (f: number, c: number) => (modo === "svf" ? svfDb(f, c, res, v("morph") || 0) : filtroDb(modo, f, c, res));
  const sube = lim(fc + env, LO, HI);
  return {
    espectro: true,
    curvas: [
      ...(Math.abs(env) > 1 ? [{ p: curva((x) => yDb(db(hzDe(x), sube))), clase: "sombra" as const }] : []),
      { p: curva((x) => yDb(db(hzDe(x), fc))), clase: "relleno" },
    ],
    asas: [
      { x: deHz(fc), y: lim(yDb(db(fc, fc)), 0.05, 0.98), nombre: "Filtro", mover: (x, y) => ({ [ids.corte]: hzDe(x), [ids.res]: lim((y - 0.5) / 0.48, 0, 1) }) },
      ...(env || ids.env === "cutoff_env"
        ? [{ x: deHz(sube), y: 0.12, nombre: "Hasta dónde abre cada nota", mover: (x: number) => ({ [ids.env]: ids.env === "cutoff_env" ? Math.max(20, hzDe(x) - fc) : hzDe(x) - fc }) }]
        : []),
    ],
    ejes: EJE_HZ,
    pie: Math.abs(env) > 1 ? "De izquierda a derecha, de grave a agudo. La sombra es hasta dónde abre cada nota." : "De izquierda a derecha, de grave a agudo. Lo que queda bajo la línea pasa.",
  };
}

/** One band of an equalizer, wherever it is written. */
export interface Banda {
  tipo: string;
  v: Lee;
}
export function bandaDb({ tipo, v }: Banda, f: number): number {
  const estante = (fc: number, g: number, alto: boolean) => g / (1 + (alto ? fc / f : f / fc) ** 2);
  const pico = (fc: number, g: number, q: number) => {
    const w = f / fc;
    return g / (1 + (q * (w - 1 / w)) ** 2);
  };
  if (tipo === "eq") return estante(200, v("low"), false) + pico(1000, v("mid"), 0.8) + estante(8000, v("high"), true);
  if (tipo === "bell") return pico(v("freq"), v("gain"), v("q") || 1);
  if (tipo === "lowshelf") return estante(v("freq"), v("gain"), false);
  if (tipo === "highshelf") return estante(v("freq"), v("gain"), true);
  if (tipo === "tilt") return -v("amount") * 6 * lim(Math.log2(f / 700) / 3, -1, 1);
  if (tipo === "highpass" || tipo === "lowpass") return filtroDb(tipo, f, v("cutoff"), v("resonance"));
  return 0;
}
export const ES_EQ = /^(eq|bell|lowshelf|highshelf|tilt)$/;
export function ecualizador(propia: Banda, todas: Banda[]): Grafico {
  const Y = (db: number) => 0.5 + db / 36;
  const suma = (f: number) => todas.reduce((s, b) => s + bandaDb(b, f), 0);
  const { tipo, v } = propia;
  const g = (id: string, y: number) => ({ [id]: lim((y - 0.5) * 36, -24, 24) });
  const asas: Asa[] =
    tipo === "eq"
      ? [["low", 90], ["mid", 1000], ["high", 11000]].map(([id, f]) => ({ x: deHz(f as number), y: Y(v(id as string)), nombre: { low: "Graves", mid: "Medios", high: "Agudos" }[id as "low"], mover: (_x: number, y: number) => ({ [id]: lim((y - 0.5) * 36, -12, 12) }) }))
      : tipo === "tilt"
        ? [{ x: 0.85, y: Y(bandaDb(propia, hzDe(0.85))), nombre: "Inclinación", mover: (_x, y) => ({ amount: lim(-(y - 0.5) * 6, -1, 1) }) }]
        : [{ x: deHz(v("freq")), y: Y(v("gain")), nombre: "Banda", mover: (x, y) => ({ freq: hzDe(x), ...g("gain", y) }) }];
  return {
    espectro: true,
    curvas: [
      { p: [[0, 0.5], [1, 0.5]], clase: "guia" },
      { p: curva((x) => Y(suma(hzDe(x)))), clase: "relleno" },
      ...(todas.length > 1 ? [{ p: curva((x) => Y(bandaDb(propia, hzDe(x)))), clase: "segunda" as const }] : []),
    ],
    asas,
    ejes: EJE_HZ,
    pie: todas.length > 1 ? `La línea llena suma los ${todas.length} ecualizadores de esta voz; la fina es este.` : "Hacia arriba sube esa zona, hacia abajo la baja.",
  };
}

// ── Shapes in time ──────────────────────────────────────────────────

/** Times on an axis where short ones have room: 0 at 0, 1 at `max`. */
const raiz = (t: number, max: number) => Math.sqrt(lim(t, 0, max) / max);
const deRaiz = (x: number, max: number) => lim(x, 0, 1) ** 2 * max;

/** Attack, decay, sustain, release; every time in ms. */
export function forma(v: Lee, ids = { a: "attack", d: "decay", s: "sustain", r: "release" }, k = 1): Grafico {
  const M = 4000;
  const A = 0.24;
  const [a, d, r] = [v(ids.a) * k, v(ids.d) * k, v(ids.r) * k];
  const s = lim(v(ids.s), 0, 1);
  const xa = A * raiz(a, M);
  const xd = xa + 0.3 * raiz(d, M);
  const xs = Math.max(xd + 0.08, 0.66);
  const xr = xs + 0.32 * raiz(r, M);
  const cae = (x0: number, x1: number, y0: number, y1: number): Pts => Array.from({ length: 24 }, (_, i) => [x0 + ((x1 - x0) * i) / 23, y1 + (y0 - y1) * Math.exp((-4 * i) / 23)]);
  return {
    curvas: [{ p: [[0, 0], [xa, 0.94], ...cae(xa, xd, 0.94, s * 0.94), [xs, s * 0.94], ...cae(xs, xr, s * 0.94, 0), [xr, 0]], clase: "relleno" }],
    asas: [
      { x: xa, y: 0.94, nombre: "Entrada", mover: (x) => ({ [ids.a]: deRaiz(x / A, M) / k }) },
      { x: xd, y: s * 0.94, nombre: "Largo y sostén", mover: (x, y) => ({ [ids.d]: deRaiz((x - xa) / 0.3, M) / k, [ids.s]: lim(y / 0.94, 0, 1) }) },
      { x: xr, y: 0.02, nombre: "Cola", mover: (x) => ({ [ids.r]: deRaiz((x - xs) / 0.32, M) / k }) },
    ],
    pie: "Cómo entra la nota, cuánto baja, dónde se sostiene y cómo se va al soltarla.",
  };
}
export function golpe(v: Lee, k = 1000): Grafico {
  const M = 4000;
  const [a, d] = [v("attack") * k, v("decay") * k];
  const xa = 0.2 * raiz(a, M);
  const xd = xa + 0.8 * raiz(d, M);
  return {
    curvas: [{ p: [[0, 0], [xa, 0.94], ...Array.from({ length: 30 }, (_, i): [number, number] => [xa + ((xd - xa) * i) / 29, 0.94 * Math.exp((-4.6 * i) / 29)]), [xd, 0]], clase: "relleno" }],
    asas: [
      { x: xa, y: 0.94, nombre: "Entrada", mover: (x) => ({ attack: deRaiz(x / 0.2, M) / k }) },
      { x: xd, y: 0.02, nombre: "Largo", mover: (x) => ({ decay: deRaiz((x - xa) / 0.8, M) / k }) },
    ],
    pie: "Sube y cae sola, sin importar cuánto dure la nota.",
  };
}

/** The pitch falling onto the note, and the level under it. */
export function bombo(v: Lee): Grafico {
  const T = 500;
  const [nota, inicio, snap, hold, rel] = [v("note"), Math.max(v("start"), v("note")), v("snap"), v("hold"), v("release")];
  const X = (ms: number) => Math.sqrt(ms / T);
  const ms = (x: number) => x * x * T;
  const Y = (f: number) => 0.06 + 0.9 * (Math.log(lim(f, 25, 5000) / 25) / Math.log(200));
  const f = (y: number) => 25 * 200 ** lim((y - 0.06) / 0.9, 0, 1);
  const fin = hold + rel;
  return {
    curvas: [
      { p: curva((x) => { const t = ms(x); return 0.9 * (t < hold ? 1 : Math.exp((-4.6 * (t - hold)) / Math.max(5, rel))); }), clase: "sombra" },
      { p: curva((x) => Y(nota + (inicio - nota) * Math.exp((-3 * ms(x)) / Math.max(0.5, snap)))) },
    ],
    asas: [
      { x: 0.008, y: Y(inicio), nombre: "De dónde cae", mover: (_x, y) => ({ start: Math.max(f(y), nota) }) },
      { x: X(snap), y: Y(nota + (inicio - nota) * 0.05), nombre: "Qué tan rápido cae", mover: (x) => ({ snap: Math.max(0.3, ms(x)) }) },
      { x: 0.97, y: Y(nota), nombre: "Nota", mover: (_x, y) => ({ note: lim(f(y), 20, 200) }) },
      { x: X(Math.min(T, hold)), y: 0.9, nombre: "Cuánto aguanta", mover: (x) => ({ hold: ms(x) }) },
      { x: Math.min(0.99, X(Math.min(T, fin))), y: 0.02, nombre: "Cola", mover: (x) => ({ release: Math.max(5, ms(x) - hold) }) },
    ],
    ejes: [10, 50, 100, 200, 400].map((t) => ({ x: X(t), t: `${t} ms` })),
    pie: "La línea es el tono, que cae hasta la nota. La sombra es el volumen.",
  };
}
export function tambor(v: Lee, largo: string, banda: string | null): Grafico {
  const T = 1500;
  const d = v(largo);
  const X = (ms: number) => Math.sqrt(ms / T);
  return {
    curvas: [{ p: curva((x) => (banda ? 0.35 + 0.6 * deHz(v(banda)) : 0.94) * Math.exp((-4.6 * x * x * T) / Math.max(5, d))), clase: "relleno" }],
    asas: [
      { x: X(d), y: 0.03, nombre: "Largo", mover: (x) => ({ [largo]: Math.max(5, x * x * T) }) },
      ...(banda ? [{ x: 0.01, y: 0.35 + 0.6 * deHz(v(banda)), nombre: "Qué tan agudo", mover: (_x: number, y: number) => ({ [banda]: hzDe((y - 0.35) / 0.6) }) }] : []),
    ],
    ejes: [50, 200, 500, 1000].map((t) => ({ x: X(t), t: `${t} ms` })),
    pie: banda ? "El largo de la cola, y a la izquierda qué tan agudo es." : "El largo de la cola.",
  };
}

// ── What moves by itself ────────────────────────────────────────────

const azar = (i: number) => {
  const s = Math.sin(i * 127.1 + 11.7) * 43758.5453;
  return (s - Math.floor(s)) * 2 - 1;
};
export const onda = (tipo: string, f: number, ancho = 0.5): number => {
  const t = f - Math.floor(f);
  if (tipo === "saw") return 1 - 2 * t;
  if (tipo === "square") return t < 0.5 ? 1 : -1;
  if (tipo === "pulse") return t < ancho ? 1 : -1;
  if (tipo === "triangle") return t < 0.25 ? 4 * t : t < 0.75 ? 2 - 4 * t : 4 * t - 4;
  if (tipo === "random") return azar(Math.floor(f));
  return Math.sin(2 * Math.PI * t);
};
const compases = (n: number) => Array.from({ length: n }, (_, i) => ({ x: i / n, t: i === 0 ? "compás 1" : String(i + 1) })).filter((_, i) => i % Math.ceil(n / 8) === 0);

/** A movement over the bars it takes to see it turn. */
export function movimiento(o: { forma: string; bars: number; hz: number; cuanto: number; fase?: number; tempo: number; idCuanto: string; idHz: string | null; idBars: string | null; maxCuanto: number }): Grafico {
  const seg = 240 / o.tempo;
  const vuelta = o.bars > 0 ? o.bars : 1 / Math.max(0.005, o.hz) / seg;
  const n = [1, 2, 4, 8, 16, 32, 64].find((x) => x >= vuelta * 1.5) ?? 64;
  const alto = lim(Math.abs(o.cuanto) / o.maxCuanto, 0, 1);
  const signo = o.cuanto < 0 ? -1 : 1;
  return {
    curvas: [
      { p: [[0, 0.5], [1, 0.5]], clase: "guia" },
      { p: curva((x) => 0.5 + signo * 0.46 * alto * onda(o.forma, (x * n) / vuelta + (o.fase ?? 0)), 480) },
    ],
    asas: [{
      x: lim(vuelta / n, 0.02, 0.98), y: 0.5 + 0.46 * alto, nombre: "Cuánto y qué tan lento",
      mover: (x, y) => {
        const b = Math.max(0.05, x * n);
        return {
          [o.idCuanto]: signo * lim(Math.abs(y - 0.5) / 0.46, 0, 1) * o.maxCuanto,
          ...(o.bars > 0 && o.idBars ? { [o.idBars]: Math.max(0.25, Math.round(b * 4) / 4) } : o.idHz ? { [o.idHz]: 1 / (b * seg) } : {}),
        };
      },
    }],
    ejes: compases(n),
    pie: `Da una vuelta en ${vuelta >= 0.95 ? `${Number(vuelta.toFixed(1))} compases` : `${Math.round(vuelta * seg * 1000)} ms`}. Arrastrá el punto: arriba mueve más, a la derecha más lento.`,
  };
}
export function deriva(v: Lee, cuanto: string, max: number, hz: number, pie: string): Grafico {
  const a = lim(Math.abs(v(cuanto)) / max, 0, 1);
  const n = Math.max(3, Math.min(60, hz * 8));
  const suave = (x: number) => {
    const i = Math.floor(x);
    const t = (1 - Math.cos(Math.PI * (x - i))) / 2;
    return azar(i) * (1 - t) + azar(i + 1) * t;
  };
  return {
    curvas: [{ p: [[0, 0.5], [1, 0.5]], clase: "guia" }, { p: curva((x) => 0.5 + 0.46 * a * suave(x * n), 320) }],
    asas: [{ x: 0.5, y: 0.5 + 0.46 * a, nombre: "Cuánto", mover: (_x, y) => ({ [cuanto]: lim(Math.abs(y - 0.5) / 0.46, 0, 1) * max }) }],
    pie,
  };
}
export function porNota(v: Lee, cuanto: string, max: number, pie: string, puntos: (i: number) => number): Grafico {
  const a = lim(Math.abs(v(cuanto)) / max, 0, 1);
  const y = (i: number) => 0.5 + 0.46 * a * puntos(i);
  return {
    curvas: [{ p: [[0, 0.5], [1, 0.5]], clase: "guia" }, { p: Array.from({ length: 32 }, (_, i) => [[i / 32, y(i)], [(i + 0.8) / 32, y(i)]] as Pts).flat() }],
    asas: [{ x: 0.97, y: 0.5 + 0.46 * a, nombre: "Cuánto", mover: (_x, yy) => ({ [cuanto]: lim(Math.abs(yy - 0.5) / 0.46, 0, 1) * max }) }],
    pie,
  };
}

// ── Echoes and rooms ────────────────────────────────────────────────

export const fraccion = (t: string) => {
  const m = /^(\d+)\/(\d+)$/.exec(t);
  return m ? Number(m[1]) / Number(m[2]) : 0.25;
};
export function eco(v: Lee, figura: string): Grafico {
  const d = fraccion(figura) * (1 + (v("offset") || 0));
  const fb = v("feedback");
  const damp = v("damp") || 0;
  const n = Math.max(1, Math.ceil(d * 6));
  const k = Math.min(60, Math.floor(n / d));
  const palos: Pts[] = Array.from({ length: k }, (_, i) => {
    const x = ((i + 1) * d) / n;
    const h = 0.92 * fb ** i;
    return [[x - 0.004, 0], [x - 0.004, h], [x + 0.004, h], [x + 0.004, 0]];
  });
  const x2 = (2 * d) / n;
  return {
    curvas: [
      { p: [[0, 0], [0, 1], [0.008, 1], [0.008, 0]], clase: "sombra" },
      ...palos.map((p) => ({ p, clase: "relleno" as const })),
      ...(damp ? [{ p: curva((x) => 0.92 * fb ** Math.max(0, (x * n) / d - 1) * (1 - damp) ** Math.max(0, ((x * n) / d - 1) * 0.5)), clase: "segunda" as const }] : []),
    ],
    asas: x2 < 1 ? [{ x: x2, y: 0.92 * fb, nombre: "Repeticiones", mover: (_x, y) => ({ feedback: lim(y / 0.92, 0, 0.95) }) }] : [],
    ejes: Array.from({ length: n * 4 }, (_, i) => ({ x: i / (n * 4), t: i % 4 === 0 ? `compás ${i / 4 + 1}` : "" })),
    pie: `Cada palo es una repetición sobre la grilla${damp ? "; la línea fina, cuánto brillo le queda" : ""}.`,
  };
}
export function sala(v: Lee): Grafico {
  const t60 = 0.6 * 20 ** lim(v("size"), 0, 1);
  const pre = v("predelay") || 0;
  const att = v("attack") || 0;
  const T = 12;
  const X = (s: number) => Math.sqrt(s / T);
  const s = (x: number) => x * x * T;
  const damp = v("damp") || 0;
  const nivel = (t: number, r: number) => {
    const u = t - pre / 1000;
    if (u < 0) return 0;
    return 0.92 * Math.min(1, att ? u / (att / 1000) : 1) * Math.exp((-4.6 * u) / r);
  };
  return {
    curvas: [{ p: curva((x) => nivel(s(x), t60)), clase: "relleno" }, { p: curva((x) => nivel(s(x), t60 * (1 - 0.8 * damp))), clase: "segunda" }],
    asas: [
      { x: lim(X(t60), 0, 0.98), y: 0.03, nombre: "Tamaño", mover: (x) => ({ size: lim(Math.log(Math.max(0.6, s(x)) / 0.6) / Math.log(20), 0, 1) }) },
      { x: 0.6, y: lim(1 - damp, 0.04, 0.96), nombre: "Se apaga", mover: (_x, y) => ({ damp: lim(1 - y, 0, 1) }) },
    ],
    ejes: [0.2, 0.5, 1, 2, 4, 8].map((t) => ({ x: X(t), t: `${t} s` })),
    pie: "La cola de la sala. La línea fina son los agudos, que se apagan antes.",
  };
}

// ── What bends the wave ─────────────────────────────────────────────

export function deforma(f: (x: number) => number, asas: Asa[], pie: string): Grafico {
  return {
    curvas: [
      { p: curva((x) => 0.5 + 0.44 * Math.sin(4 * Math.PI * x)), clase: "sombra" },
      { p: curva((x) => 0.5 + 0.44 * lim(f(Math.sin(4 * Math.PI * x)), -1.1, 1.1), 320) },
    ],
    asas, pie,
  };
}
export const satura = (id: string, k: number, max: number) => (v: Lee): Grafico =>
  deforma((x) => Math.tanh(x * Math.max(0.2, v(id) * k)) / Math.tanh(Math.max(0.2, v(id) * k)),
    [{ x: 0.5, y: lim(Math.sqrt(v(id) / max), 0.03, 0.97), nombre: "Empuje", mover: (_x, y) => ({ [id]: lim(y, 0, 1) ** 2 * max }) }],
    "La sombra es la onda como entra; la línea, cómo sale.");
export function rompe(v: Lee): Grafico {
  const pasos = 2 ** (lim(v("bits"), 1, 16) - 1);
  const salto = 1 + Math.round((v("rate") || 0) * 30);
  return {
    curvas: [
      { p: curva((x) => 0.5 + 0.44 * Math.sin(4 * Math.PI * x)), clase: "sombra" },
      { p: curva((x) => { const q = Math.floor((x * 320) / salto) * salto / 320; return 0.5 + (0.44 * Math.round(Math.sin(4 * Math.PI * q) * pasos)) / pasos; }, 640) },
    ],
    asas: [{ x: lim(v("rate") || 0, 0.02, 0.98), y: lim((v("bits") - 1) / 15, 0.03, 0.97), nombre: "Escalones", mover: (x, y) => ({ rate: lim(x, 0, 1), bits: 1 + lim(y, 0, 1) * 15 }) }],
    pie: "Hacia abajo, menos escalones de volumen. Hacia la derecha, menos detalle en los agudos.",
  };
}
export function aprieta(umbral: number, ratio: number, asa: (x: number, y: number) => Record<string, number>, nombre: string): Grafico {
  const X = (db: number) => (db + 60) / 60;
  const sale = (db: number) => (db < umbral ? db : umbral + (db - umbral) / ratio);
  return {
    curvas: [{ p: [[0, 0], [1, 1]], clase: "guia" }, { p: curva((x) => X(sale(x * 60 - 60))), clase: "relleno" }],
    asas: [{ x: X(umbral), y: X(umbral), nombre, mover: asa }],
    ejes: [-48, -36, -24, -12].map((d) => ({ x: X(d), t: `${d} dB` })),
    pie: "Lo que entra, a lo ancho; lo que sale, a lo alto. Donde se dobla, empieza a apretar.",
  };
}

// ── Waves and operators ─────────────────────────────────────────────

export const formas = (tipos: { t: string; st: number; ancho?: number }[]): Grafico => ({
  curvas: [
    ...(tipos.length > 1 ? tipos.map((o) => ({ p: curva((x) => 0.5 + 0.4 * onda(o.t, x * 2 * 2 ** (o.st / 12), o.ancho), 400), clase: "sombra" as const })) : []),
    { p: curva((x) => 0.5 + (0.46 * tipos.reduce((s, o) => s + onda(o.t, x * 2 * 2 ** (o.st / 12), o.ancho), 0)) / tipos.length, 640) },
  ],
  asas: [],
  pie: tipos.length > 1 ? "Las ondas en sombra, y la suma de todas en la línea." : "La onda que sale de acá.",
});
const bessel = (n: number, x: number) => {
  let s = 0;
  for (let k = 0; k < 40; k++) s += Math.cos(n * ((k + 0.5) * Math.PI) / 40 - x * Math.sin(((k + 0.5) * Math.PI) / 40));
  return s / 40;
};
/** The partials two operators make, on a note of 92 Hz. */
export function fm(portadora: number, moduladora: number, indice: number, ids: { ratio: string; indice: string }): Grafico {
  const f0 = 92.5;
  const I = indice * 8;
  const palos: Pts[] = [];
  for (let n = -10; n <= 10; n++) {
    const f = Math.abs(portadora + n * moduladora) * f0;
    const h = Math.abs(bessel(n, I));
    if (f > LO && f < HI && h > 0.01) palos.push([[deHz(f) - 0.003, 0], [deHz(f) - 0.003, h * 0.95], [deHz(f) + 0.003, h * 0.95], [deHz(f) + 0.003, 0]]);
  }
  return {
    curvas: palos.map((p) => ({ p, clase: "relleno" as const })),
    asas: [{ x: lim(Math.log(moduladora / 0.5) / Math.log(32), 0, 1), y: lim(indice, 0.03, 0.97), nombre: "Metal", mover: (x, y) => ({ [ids.ratio]: 0.5 * 32 ** lim(x, 0, 1), [ids.indice]: lim(y, 0, 1) }) }],
    ejes: EJE_HZ,
    pie: "Cada palo es un sonido dentro de la nota. Hacia arriba, más metal; a los costados cambia cuál.",
  };
}
export function lados(v: Lee, tempo: number): Grafico {
  const g = movimiento({ forma: "sine", bars: v("bars"), hz: v("hz"), cuanto: v("depth"), tempo, idCuanto: "depth", idHz: "hz", idBars: "bars", maxCuanto: 1 });
  return { ...g, pie: `Arriba es la izquierda, abajo la derecha. ${g.pie}` };
}
/** Impulses thrown over a second. */
export function polvo(v: Lee): Grafico {
  const n = Math.min(120, Math.max(1, Math.round(v("density"))));
  const j = v("jitter");
  const abre = v("spread") / 60;
  return {
    curvas: Array.from({ length: n }, (_, i) => {
      const x = lim((i + 0.5 + azar(i) * 0.5 * j) / n, 0, 1);
      const h = 0.9 * (1 - abre * Math.abs(azar(i + 500)));
      return { p: [[x - 0.0015, 0], [x - 0.0015, h], [x + 0.0015, h], [x + 0.0015, 0]] as Pts, clase: "relleno" as const };
    }),
    asas: [{ x: lim(Math.log(v("density") / 0.5) / Math.log(4000), 0.02, 0.98), y: lim(j, 0.04, 0.96), nombre: "Cuántos y qué tan irregulares", mover: (x, y) => ({ density: 0.5 * 4000 ** x, jitter: lim(y, 0, 1) }) }],
    pie: "Un segundo de impulsos. A la derecha caen más; hacia arriba, más irregulares.",
  };
}
