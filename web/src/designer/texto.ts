// The text the engine plays: the loop, the voices with their connections,
// and the controls. The same pieces make the page's text, where every number
// is a control's to move, and a saved rig, where the numbers are the sound
// and the controls are a KeyLab's.

import { CC_CONEXION, cantidad, linea, nodos, type Conexion } from "./conexiones.ts";
import { EDITABLES, VOCES, type Editable, type VozId } from "./voces.ts";

export type Textos = Record<Editable, string>;
export interface Partes {
  loop: string;
  voces: Textos;
}

/** The page's own pads and controllers, over what a KeyLab sends. */
const n = (id: VozId) => VOCES.findIndex((v) => v.id === id);
export const PAD_ENTRA = (id: VozId) => 100 + n(id);
export const PAD_CALLA = (id: VozId) => 110 + n(id);
export const MANO = (id: Editable) => `${id}_mano`;
/** The keyboard's first pad for the voices, on the page and in a saved rig: pad 5. */
export const PAD_VOZ = 40;
export const CC_NIVEL = (id: VozId) => 102 + n(id);

const corte = (texto: string) => {
  const i = texto.indexOf("\npage ");
  return [texto.slice(0, i + 1), texto.slice(i + 1)];
};

/** A loop may bring its own kick: `# @bombo kick(...)`. */
const conBombo = (loop: string, pum: string) => {
  const propio = loop.match(/^# @bombo (kick\(.*\))\s*$/m)?.[1];
  return propio ? pum.replace(/kick\(F#1.*\) as k$/m, `${propio} as k`) : pum;
};

/** The connections, at the end of the voice's instrument. */
function conectada(id: Editable, cuerpo: string, cs: Conexion[], valor: (c: Conexion) => string): string {
  if (cs.length === 0) return cuerpo;
  const fin = cuerpo.indexOf("\n}\n", cuerpo.indexOf("instrument "));
  return `${cuerpo.slice(0, fin)}\n\n${cs.map((c) => nodos(id, c, valor(c))).join("\n")}${cuerpo.slice(fin)}`;
}

/**
 * The voice's own track again, with no line: the keys play this one, so a
 * hand is heard when the line is out, muted or paused.
 */
const mano = (id: Editable, cuerpo: string) => {
  const i = cuerpo.indexOf(`\ntrack ${id} {`);
  return cuerpo.slice(i + 1).replace(/^track \w+ \{ play \w+/, `track ${MANO(id)} { play nada`);
};
/** What a knob moves on the track it moves on the hand's too. */
const conMano = (id: Editable, pagina: string) =>
  pagina.replace(new RegExp(`^( *cc \\d+ > )${id}( (?:delay|reverb)_send .*)$`, "gm"), `$&\n$1${MANO(id)}$2`);

/** The register the keys play each voice in: the zone's first F#. */
const OCTAVA: Record<Editable, number> = { pum: 1, bajo: 1, aire: 3, vidrio: 4 };
const escena = (id: Editable) => `perform ${id} { bass > ${MANO(id)} notes octave ${OCTAVA[id]} }`;

const nivel = (texto: string, id: VozId) =>
  Number(texto.match(new RegExp(`^track ${id} \\{[^}]*?\\blevel ([\\d.]+)`, "m"))?.[1] ?? 1);

/** The text the page plays. */
export function textoVivo(p: Partes, con: Record<VozId, Conexion[]>): string {
  const cuerpos: string[] = [];
  const paginas: string[] = [];
  for (const id of EDITABLES) {
    const [cuerpo, pagina] = corte(p.voces[id]);
    const entero = conectada(id, id === "pum" ? conBombo(p.loop, cuerpo) : cuerpo, con[id], () => "0");
    cuerpos.push(entero, mano(id, entero));
    paginas.push(
      conMano(id, pagina).trimEnd().replace(/\}$/, `${con[id].map((c) => `${linea(id, c, CC_CONEXION + c.id)}\n`).join("")}}`),
    );
  }
  const junto = [p.loop, "pattern nada { - }", ...cuerpos].join("\n");
  return [
    junto,
    "midi {",
    `  zone bass 36..108 > ${MANO("bajo")} notes octave ${OCTAVA.bajo}`,
    "  lock snap",
    ...VOCES.flatMap(({ id }) => [
      `  pad ${PAD_ENTRA(id)} > toggle ${id} q=bar`,
      `  pad ${PAD_CALLA(id)} > latch ${id} play nada`,
      `  cc ${CC_NIVEL(id)} > ${id} level 0..${nivel(junto, id)}`,
    ]),
    ...paginas,
    "}",
    ...EDITABLES.map(escena),
    "",
  ].join("\n");
}

// ── A rig to keep ───────────────────────────────────────────────────

/** The arguments a knob names, by their place in a node's parentheses. */
const LUGAR: Record<string, string[]> = {
  svf: ["cutoff", "resonance"],
  gain: ["amount"],
  saturate: ["drive"],
  adsr: ["attack", "decay", "sustain", "release"],
  perc: ["attack", "decay"],
  lowshelf: ["freq", "gain"],
};

/** A reading (`1.2khz`, `28%`, `0.29 s`, `+0.1 dB`) as the language writes it. */
function escrito(lectura: string): string {
  if (/hz$/i.test(lectura)) return lectura;
  const v = parseFloat(lectura);
  return String(lectura.trim().endsWith("%") ? Number((v / 100).toFixed(4)) : v);
}

/** `cuerpo` with what the engine read off the knobs written in its place. */
export function hornear(cuerpo: string, lecturas: string[]): string {
  let t = cuerpo;
  for (const l of lecturas) {
    // The hand's track is copied from the voice's once it is written, and a
    // connection's amount is written with it.
    if (/^\w+_mano |^\w+ con\d+ amount /.test(l)) continue;
    const nodo = l.match(/^(\w+) (\w+) (\w+) (\S.*)$/);
    const envio = l.match(/^(\w+) (delay_send|reverb_send) (\S.*)$/);
    if (envio) {
      const [, track, que, v] = envio;
      const re = new RegExp(`^(track ${track} \\{.*?)\\s${que} [\\d.]+`, "m");
      t = re.test(t)
        ? t.replace(re, `$1 ${que} ${escrito(v)}`)
        : t.replace(new RegExp(`^(track ${track} \\{.*?\\blevel [\\d.]+)`, "m"), `$1 ${que} ${escrito(v)}`);
    } else if (nodo) {
      const [, , alias, arg, v] = nodo;
      t = t.replace(new RegExp(`^(\\s*)(\\w+)\\(([^()]*)\\) as ${alias}$`, "m"), (todo, sangria, kind, args) => {
        const i = LUGAR[kind]?.indexOf(arg) ?? -1;
        if (i < 0) throw new Error(`no sé escribir ${l}`);
        const xs = String(args).split(",").map((x) => x.trim());
        xs[i] = escrito(v);
        return todo && `${sangria}${kind}(${xs.join(", ")}) as ${alias}`;
      });
    } else throw new Error(`no sé escribir ${l}`);
  }
  return t;
}

const MARCA = "# designer ";

/** What opens it again in the page. */
export function estadoDe(texto: string): unknown {
  const l = texto.split("\n").find((x) => x.startsWith(MARCA));
  return l ? JSON.parse(l.slice(MARCA.length)) : null;
}

/** A rig that plays alone: the sound written in, a KeyLab's knobs, faders and pads on it. */
export function textoGuardado(
  p: Partes,
  con: Record<VozId, Conexion[]>,
  lecturas: Record<Editable, string[]>,
  suena: Record<VozId, boolean>,
  estado: unknown,
): string {
  const cuerpos: string[] = [];
  const paginas: string[] = [];
  for (const id of EDITABLES) {
    const [cuerpo, pagina] = corte(p.voces[id]);
    const entero = conectada(id, id === "pum" ? conBombo(p.loop, cuerpo) : cuerpo, con[id], cantidad);
    const listo = hornear(entero, lecturas[id]);
    cuerpos.push(listo, mano(id, listo));
    const propias = con[id].filter((c) => c.control !== null).map((c) => `${linea(id, c, c.control!)}\n`);
    paginas.push(conMano(id, pagina).trimEnd().replace(/\}$/, `${propias.join("")}}`));
  }
  return [
    "# Hecho con el designer de tatum. Se toca con el KeyLab:",
    "#   perillas 1 a 8: el sonido de la voz elegida; Tab pasa a la siguiente",
    `#   pads 5 a 8, y el 1 del banco B: entran y salen a compás ${VOCES.map((v) => v.nombre.toLowerCase()).join(", ")}`,
    `#   F1 a F4: las teclas tocan ${EDITABLES.map((id) => VOCES[n(id)].nombre.toLowerCase()).join(", ")}`,
    `${MARCA}${JSON.stringify(estado)}`,
    p.loop,
    "pattern nada { - }",
    ...cuerpos,
    "midi {",
    "  takeover pickup",
    `  zone bass 36..108 > ${MANO("bajo")} notes octave ${OCTAVA.bajo}`,
    "  lock snap",
    // `latch` starts a voice out and `toggle` starts it in; the pad is the same.
    ...VOCES.map(({ id }, i) => `  pad ${PAD_VOZ + i} > ${suena[id] ? "toggle" : "latch"} ${id} q=bar`),
    // The voice under the hand first: the page a session starts on.
    ...paginas,
    "}",
    ...EDITABLES.map(escena),
    "keyboard {",
    "  tab > voice next",
    ...EDITABLES.map((id, i) => `  f${i + 1} > perform ${id}`),
    "}",
    "",
  ].join("\n");
}
