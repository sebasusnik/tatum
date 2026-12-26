// The eight knobs as a person reads them, and everything about them that is
// not sound: which controller each is, what its ends are called, the order
// to try them in, the variants, and how a knob of the keyboard takes over
// from the screen. No engine and no page here, so Node can test it.

export const PERILLAS = [
  { id: "brillo", cc: 74, menos: "oscuro", mas: "brillante", que: "Oscuro queda atrás del bombo. Brillante se adelanta." },
  { id: "cuerpo", cc: 71, menos: "flaco", mas: "pesado", que: "Es el sub: lo grave que se siente más de lo que se oye." },
  { id: "golpe", cc: 76, menos: "blando", mas: "mordido", que: "Cuánto muerde el comienzo de cada nota." },
  { id: "largo", cc: 77, menos: "corto", mas: "largo", que: "Corto deja aire entre las notas. Largo llena el hueco." },
  { id: "movimiento", cc: 93, menos: "quieto", mas: "inquieto", que: "Cuánto cambia solo, sin que lo toques." },
  { id: "suciedad", cc: 18, menos: "limpio", mas: "sucio", que: "Lo aprieta y lo raspa. El sub queda limpio." },
  { id: "espacio", cc: 19, menos: "cerca", mas: "lejos", que: "Eco y sala. Cerca pega más, lejos flota." },
  { id: "rareza", cc: 16, menos: "normal", mas: "raro", que: "Lo tuerce hacia lo metálico." },
] as const;

export type Id = (typeof PERILLAS)[number]["id"];
/** Every knob, 0 to 127: what a controller sends. */
export type Sonido = Record<Id, number>;

export const IDS = PERILLAS.map((p) => p.id) as Id[];
export const MAX = 127;

export const ORIGINAL: Sonido = {
  brillo: 42,
  cuerpo: 64,
  golpe: 45,
  largo: 35,
  movimiento: 20,
  suciedad: 28,
  espacio: 8,
  rareza: 0,
};

/** What to try first on a bass: the weight, the length, then the tone. */
export const ORDEN: Id[] = ["cuerpo", "largo", "brillo", "golpe"];

export const perilla = (id: Id) => PERILLAS.find((p) => p.id === id)!;
export const numero = (id: Id) => IDS.indexOf(id) + 1;
export const limitar = (v: number) => Math.max(0, Math.min(MAX, Math.round(v)));
export const iguales = (a: Sonido, b: Sonido) => IDS.every((id) => a[id] === b[id]);

/** A position in words: `bastante oscuro`, `entre corto y largo`. */
export function enPalabras(id: Id, v: number): string {
  const p = perilla(id);
  const lado = v < MAX / 2 ? p.menos : p.mas;
  const lejos = Math.abs(v - MAX / 2) / (MAX / 2);
  if (lejos < 0.12) return `entre ${p.menos} y ${p.mas}`;
  if (lejos < 0.45) return `un poco ${lado}`;
  if (lejos < 0.85) return `bastante ${lado}`;
  return lejos < 0.99 ? `muy ${lado}` : `${lado} del todo`;
}

export interface Variante {
  nombre: string;
  sonido: Sonido;
}

const RUMBOS: [string, Partial<Sonido>][] = [
  ["Más oscuro", { brillo: -28, suciedad: -12, cuerpo: 12 }],
  ["Más filoso", { brillo: 24, golpe: 32, largo: -14 }],
  ["Más inquieto", { movimiento: 50, rareza: 18 }],
  ["Más pesado", { cuerpo: 34, brillo: -10, suciedad: 18 }],
  ["Más sucio", { suciedad: 52, brillo: 8 }],
  ["Más seco", { espacio: -50, largo: -26, golpe: 20 }],
  ["Más lejano", { espacio: 52, largo: 22, golpe: -24 }],
  ["Más extraño", { rareza: 60, movimiento: 18 }],
];

/**
 * Four directions from `base`, the `vuelta`-th four. A direction that would
 * barely change this sound (darker, on one already shut) is left out: two
 * tiles that sound the same teach nothing.
 */
export function variantes(base: Sonido, vuelta: number): Variante[] {
  const utiles = RUMBOS.map(([nombre, cambio]) => {
    const sonido = { ...base };
    let pedido = 0;
    let hecho = 0;
    for (const id of Object.keys(cambio) as Id[]) {
      sonido[id] = limitar(base[id] + cambio[id]!);
      pedido += Math.abs(cambio[id]!);
      hecho += Math.abs(sonido[id] - base[id]);
    }
    return { nombre, sonido, sirve: hecho >= pedido * 0.5 };
  }).filter((v) => v.sirve);
  const n = Math.min(4, utiles.length);
  return Array.from({ length: n }, (_, i) => {
    const { nombre, sonido } = utiles[(vuelta * 4 + i) % utiles.length];
    return { nombre, sonido };
  });
}

/**
 * Where the screen goes when the keyboard's knob moves from `antes` to
 * `ahora`. The two seldom agree: a variant, the undo or the mouse moved the
 * screen and not the metal. Taking the knob's number would jump the sound;
 * waiting until they meet would feel like a dead knob. So the screen moves
 * the way the hand does, at the pace that brings both to the end together.
 * The first message says where the knob is and moves nothing.
 */
export function seguir(pantalla: number, antes: number | undefined, ahora: number): number {
  if (antes === undefined) return pantalla;
  if (ahora === 0 || ahora === MAX) return ahora;
  if (antes === ahora) return pantalla;
  const v =
    ahora > antes
      ? pantalla + ((MAX - pantalla) * (ahora - antes)) / (MAX - antes)
      : pantalla - (pantalla * (antes - ahora)) / antes;
  return Math.max(0, Math.min(MAX, v));
}

/** The note of the scale a key sounds: the nearest one, the lower of two. */
export function enEscala(nota: number, raiz: number, intervalos: number[]): number {
  for (let d = 0; d < 7; d++) {
    for (const n of [nota - d, nota + d]) {
      if (intervalos.includes((((n - raiz) % 12) + 12) % 12)) return n;
    }
  }
  return nota;
}
