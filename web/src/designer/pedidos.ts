// A change asked for in words, turned into three proposals of the same moves
// the hands make: knobs, and connections. Plain words are read here, at once.
// The rest goes to Claude through the dev server (`servidor.ts`), which can
// only answer in this shape; nothing sounds until one is chosen.

import { DESTINOS, FUENTES, MAX_CONEXIONES, type Conexion, type Destino, type Fuente } from "./conexiones.ts";
import { IDS, limitar, type Id, type Sonido } from "./perillas.ts";

export interface Pedida {
  fuente: Fuente;
  destino: Destino;
  /** 0 to 100. */
  cuanto: number;
  /** On a control of the keyboard, the first one free. */
  control: boolean;
}
export interface Propuesta {
  nombre: string;
  cambios: Partial<Sonido>;
  conexiones: Pedida[];
}
export interface Respuesta {
  resumen: string;
  propuestas: Propuesta[];
}

const PALABRAS: [RegExp, Partial<Sonido>][] = [
  [/^(oscur|apagad|opac)/, { brillo: -28 }],
  [/^(brill|clar|agud|abiert)/, { brillo: 28 }],
  [/^(golpe|punch|mord|ataque|filos)/, { golpe: 30 }],
  [/^(bland|suave)/, { golpe: -28 }],
  [/^(larg|sosten)/, { largo: 32 }],
  [/^(cort|sec)/, { largo: -26, espacio: -18 }],
  [/^(suci|distor|asper|rasp)/, { suciedad: 38 }],
  [/^(limpi)/, { suciedad: -38 }],
  [/^(espaci|lej|reverb|eco|profund)/, { espacio: 40 }],
  [/^(cerca)/, { espacio: -40 }],
  [/^(rar|extran|metal|liserg|psico)/, { rareza: 42 }],
  [/^(normal)/, { rareza: -60 }],
  [/^(muev|movi|inquiet|respir|organic)/, { movimiento: 42 }],
  [/^(quiet)/, { movimiento: -42 }],
  [/^(gord|pesad|cuerpo|sub|grav)/, { cuerpo: 32 }],
  [/^(flac|livian|finit)/, { cuerpo: -32 }],
];
const RELLENO = new Set(
  "mas un poco algo bien mucho que sea este esta el la lo los las sonido bajo bombo aire vidrio y con quiero hacelo hacela pone ponelo de se".split(
    " ",
  ),
);
const sinTildes = (t: string) => t.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");

const enPalabras = (c: Partial<Sonido>) =>
  Object.entries(c)
    .map(([id, d]) => {
      const cuanto = Math.abs(d!) < 20 ? "un poco " : Math.abs(d!) > 45 ? "mucho " : "";
      return `${cuanto}${d! > 0 ? "más" : "menos"} ${id}`;
    })
    .join(", ");
export { enPalabras as resumirCambios };

/** Every word known, or nothing: half a request understood is another one. */
export function leerSolo(pedido: string): Respuesta | null {
  const palabras = sinTildes(pedido).match(/[a-z]+/g) ?? [];
  const cambio: Partial<Sonido> = {};
  let signo = 1;
  for (const w of palabras) {
    if (w === "menos") {
      signo = -1;
      continue;
    }
    if (w === "mas" || w === "y") {
      signo = 1;
      continue;
    }
    const regla = PALABRAS.find(([re]) => re.test(w));
    if (!regla) {
      if (RELLENO.has(w)) continue;
      return null;
    }
    for (const id of Object.keys(regla[1]) as Id[]) cambio[id] = (cambio[id] ?? 0) + signo * regla[1][id]!;
  }
  if (Object.keys(cambio).length === 0) return null;
  const por = (k: number) =>
    Object.fromEntries(Object.entries(cambio).map(([id, d]) => [id, Math.round(d! * k)])) as Partial<Sonido>;
  return {
    resumen: enPalabras(cambio),
    propuestas: [
      { nombre: "Apenas", cambios: por(0.45), conexiones: [] },
      { nombre: "Claro", cambios: por(1), conexiones: [] },
      { nombre: "Con riesgo", cambios: por(1.8), conexiones: [] },
    ],
  };
}

/** What came back, kept to what the page can do. */
export function revisar(r: unknown): Respuesta {
  const x = r as { resumen?: unknown; propuestas?: unknown };
  if (!x || !Array.isArray(x.propuestas)) throw new Error("respuesta sin propuestas");
  const propuestas = x.propuestas.slice(0, 3).map((p: Record<string, unknown>, i): Propuesta => {
    const cambios: Partial<Sonido> = {};
    for (const c of Array.isArray(p.cambios) ? p.cambios : []) {
      const d = Number(c?.cuanto);
      if (IDS.includes(c?.perilla) && Number.isFinite(d) && d !== 0) cambios[c.perilla as Id] = Math.max(-127, Math.min(127, d));
    }
    const conexiones = (Array.isArray(p.conexiones) ? p.conexiones : [])
      .filter((c) => Object.hasOwn(FUENTES, c?.fuente) && Object.hasOwn(DESTINOS, c.destino) && Number.isFinite(Number(c.cuanto)))
      .slice(0, MAX_CONEXIONES)
      .map((c) => ({
        fuente: c.fuente as Fuente,
        destino: c.destino as Destino,
        cuanto: Math.max(0, Math.min(100, Number(c.cuanto))),
        control: c.control === true,
      }));
    return { nombre: String(p.nombre ?? `Opción ${i + 1}`).slice(0, 24), cambios, conexiones };
  });
  const sirven = propuestas.filter((p) => Object.keys(p.cambios).length + p.conexiones.length > 0);
  return { resumen: String(x.resumen ?? "").slice(0, 240), propuestas: sirven };
}

export function aplicar(
  base: Sonido,
  cs: Conexion[],
  p: Propuesta,
  controles: number[],
): { sonido: Sonido; conexiones: Conexion[] } {
  const sonido = { ...base };
  for (const id of Object.keys(p.cambios) as Id[]) sonido[id] = limitar(base[id] + p.cambios[id]!);
  let conexiones = cs;
  for (const c of p.conexiones) {
    const cuanto = limitar((c.cuanto / 100) * 127);
    const ya = conexiones.find((x) => x.fuente === c.fuente && x.destino === c.destino);
    const libre = controles.find((cc) => !conexiones.some((x) => x.control === cc)) ?? null;
    if (ya) {
      conexiones = conexiones.map((x) =>
        x === ya ? { ...x, cuanto, control: x.control ?? (c.control ? libre : null) } : x,
      );
      continue;
    }
    const id = [...Array(MAX_CONEXIONES).keys()].find((i) => !conexiones.some((x) => x.id === i));
    if (id === undefined) break;
    conexiones = [
      ...conexiones,
      { id, fuente: c.fuente, destino: c.destino, cuanto, control: c.control ? libre : null },
    ];
  }
  return { sonido, conexiones };
}
