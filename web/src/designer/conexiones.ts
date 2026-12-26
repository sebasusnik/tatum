// What moves what: how hard a key is struck, a slow turn, chance or the note
// itself, onto a quality of the voice, by an amount that starts at nothing.
// At 0% the sound is the one without the connection. Each is two nodes of the
// voice's instrument, so a saved file carries it as any other.

import type { VozId } from "./voces.ts";

export const FUENTES = {
  golpe: { nombre: "Fuerza del golpe", nodo: "vel(1)" },
  lento: { nombre: "Movimiento lento", nodo: "lfo(1, 1, bars=4)" },
  azar: { nombre: "Azar en cada nota", nodo: "rand(1)" },
  nota: { nombre: "Altura de la nota", nodo: "key(1, from=F#2)" },
} as const;
export type Fuente = keyof typeof FUENTES;

export const DESTINOS = {
  brillo: { nombre: "Brillo", tope: 4 },
  largo: { nombre: "Largo", tope: 2 },
  suciedad: { nombre: "Suciedad", tope: 4 },
  altura: { nombre: "Afinación", tope: 1 },
  volumen: { nombre: "Volumen", tope: 1 },
} as const;
export type Destino = keyof typeof DESTINOS;

/** The ports each quality is, in each voice's instrument. */
const PUERTOS: Record<Exclude<VozId, "fig">, Record<Destino, string[]>> = {
  pum: {
    brillo: ["filt.cutoff"],
    largo: ["k.decay"],
    suciedad: ["empuje.amount"],
    altura: ["k.pitch"],
    volumen: ["todo.amount"],
  },
  bajo: {
    brillo: ["filt.cutoff"],
    largo: ["amp.decay", "amp.release", "pellizco.decay"],
    suciedad: ["empuje.amount"],
    altura: ["a.pitch", "b.pitch", "metal.pitch", "abajo.pitch"],
    volumen: ["todo.amount"],
  },
  aire: {
    brillo: ["filt.cutoff"],
    largo: ["amp.decay", "amp.release"],
    suciedad: ["empuje.amount"],
    altura: ["a.pitch", "b.pitch", "metal.pitch", "abajo.pitch"],
    volumen: ["todo.amount"],
  },
  vidrio: {
    brillo: ["filt.cutoff"],
    largo: ["amp.decay", "chispa.decay"],
    suciedad: ["empuje.amount"],
    altura: ["a.pitch", "metal.pitch", "abajo.pitch"],
    volumen: ["todo.amount"],
  },
};

/** The controls of a KeyLab Essential mk3 that no knob of the voice uses. */
export const CONTROLES: { cc: number; nombre: string }[] = [
  { cc: 17, nombre: "Perilla 9" },
  ...[73, 75, 79, 72, 80, 81, 82, 83, 85].map((cc, i) => ({ cc, nombre: `Fader ${i + 1}` })),
];

export interface Conexion {
  /** Its place, 0 to 5: the names of its nodes and its own controller. */
  id: number;
  fuente: Fuente;
  destino: Destino;
  /** 0 to 127, as a control sends it. */
  cuanto: number;
  control: number | null;
}
export const MAX_CONEXIONES = 6;
/** The page's own controller for a connection's amount. */
export const CC_CONEXION = 20;

const nodo = (c: Conexion) => `con${c.id}`;

/** The lines a connection adds to its instrument. */
export function nodos(voz: Exclude<VozId, "fig">, c: Conexion, cantidad: string): string {
  const n = nodo(c);
  return [
    `  ${FUENTES[c.fuente].nodo} as ${n}s`,
    `  gain(${cantidad}) as ${n}`,
    `  ${n}s > ${n}`,
    ...PUERTOS[voz][c.destino].map((p) => `  ${n} > ${p}`),
  ].join("\n");
}

export const linea = (voz: VozId, c: Conexion, cc: number) =>
  `  cc ${cc} > ${voz} ${nodo(c)} amount 0..${DESTINOS[c.destino].tope}`;
export const cantidad = (c: Conexion) => ((c.cuanto / 127) * DESTINOS[c.destino].tope).toFixed(4);

/** Two lists that need the same text: only amounts and controls differ. */
export const mismaForma = (a: Conexion[], b: Conexion[]) =>
  a.length === b.length &&
  a.every((c, i) => c.id === b[i].id && c.fuente === b[i].fuente && c.destino === b[i].destino);

/** What it does, in words. */
export function enCriollo(c: Conexion): string {
  const p = Math.round((c.cuanto / 127) * 100);
  if (p === 0) return "En 0% suena igual que sin la conexión.";
  const v = (c.cuanto / 127) * DESTINOS[c.destino].tope;
  const n = v.toFixed(1).replace(".", ",");
  const quien = { golpe: "Más fuerte pegás", lento: "Va y viene cada 4 compases", azar: "Distinto en cada nota", nota: "Más aguda la nota" }[
    c.fuente
  ];
  const que = {
    brillo: `abre el filtro hasta ${n} octavas`,
    largo: `alarga hasta ${(2 ** v).toFixed(1).replace(".", ",")} veces`,
    suciedad: `ensucia hasta ${(1 + v).toFixed(1).replace(".", ",")} veces más`,
    altura: `sube la nota hasta ${Math.round(v * 12)} semitonos`,
    volumen: `sube el volumen hasta un ${p}%`,
  }[c.destino];
  return `${quien}: ${que}.`;
}
