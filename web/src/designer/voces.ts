// The voices of the loop, and where the knobs of each one start.

import type { Id, Sonido } from "./perillas.ts";
import type { Conexion } from "./conexiones.ts";

export type VozId = "pum" | "bajo" | "fig" | "aire" | "vidrio";
/** The ones with knobs; the figure is the loop's, only in or out. */
export type Editable = Exclude<VozId, "fig">;

export interface Voz {
  id: VozId;
  nombre: string;
  /** Where its knobs start, in the order of the row. */
  original: Sonido;
  conexiones: Conexion[];
  /** What to try first. */
  orden: Id[];
  /** In the loop when the page opens. */
  suena: boolean;
}

const s = (...v: number[]): Sonido => ({
  brillo: v[0],
  cuerpo: v[1],
  golpe: v[2],
  largo: v[3],
  movimiento: v[4],
  suciedad: v[5],
  espacio: v[6],
  rareza: v[7],
});

export const VOCES: Voz[] = [
  {
    id: "pum",
    nombre: "Bombo",
    original: s(121, 64, 0, 73, 0, 6, 0, 0),
    conexiones: [],
    orden: ["largo", "cuerpo", "golpe", "suciedad"],
    suena: true,
  },
  {
    id: "bajo",
    nombre: "Bajo y sub",
    original: s(42, 64, 45, 35, 20, 28, 8, 0),
    conexiones: [{ id: 0, fuente: "golpe", destino: "brillo", cuanto: 25, control: 17 }],
    orden: ["cuerpo", "largo", "brillo", "golpe"],
    suena: true,
  },
  {
    id: "fig",
    nombre: "Figura",
    original: s(0, 0, 0, 0, 0, 0, 0, 0),
    conexiones: [],
    orden: [],
    suena: true,
  },
  {
    id: "aire",
    nombre: "Aire",
    original: s(58, 32, 40, 50, 30, 28, 42, 0),
    conexiones: [],
    orden: ["brillo", "movimiento", "espacio", "rareza"],
    suena: false,
  },
  {
    id: "vidrio",
    nombre: "Vidrio",
    original: s(86, 28, 32, 45, 20, 12, 36, 0),
    conexiones: [],
    orden: ["largo", "brillo", "espacio", "golpe"],
    suena: false,
  },
];

export const voz = (id: VozId) => VOCES.find((v) => v.id === id)!;
export const EDITABLES = VOCES.filter((v) => v.id !== "fig").map((v) => v.id) as Editable[];
export const esEditable = (id: VozId): id is Editable => id !== "fig";
