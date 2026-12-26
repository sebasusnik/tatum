// What is not there yet: a voice with its sound and its pattern, another
// sound for one there is, a name, a voice gone from everywhere. Changes to
// the text, like the rest, with nothing of the page so Node can test them.

import { aplicar, leer, type Archivo, type Cambio } from "./archivo.ts";
import type { Cancion, Parte } from "./cancion.ts";
import { alDia, meterVoz, nombreLibre } from "./ediciones.ts";

interface Clase {
  id: string;
  nombre: string;
  que: string;
  sonido: (n: string, raiz: string) => string;
  patron: (raiz: string) => string;
  nivel: number;
}
const VACIO = "- - - -  - - - -  - - - -  - - - -";
export const CLASES: Clase[] = [
  { id: "bombo", nombre: "Bombo", que: "Una onda que cae, en los cuatro tiempos", nivel: 0.9,
    sonido: (n, r) => `instrument ${n} {\n  kick(${r}1) as cuerpo\n  cuerpo > out\n}`, patron: () => "x - - -  x - - -  x - - -  x - - -" },
  { id: "bajo", nombre: "Bajo", que: "Una onda con filtro, corta, entre los bombos", nivel: 0.6,
    sonido: (n) => `module bass ${n} {\n  osc1_wave saw\n  cutoff 300hz\n  resonance 0.3\n  cutoff_env 0.3\n  attack 2ms\n  decay 180ms\n  sustain 0.2\n  release 60ms\n}`, patron: (r) => `- - ${r}1 -  - - ${r}1 -  - - ${r}1 -  - - ${r}1 -` },
  { id: "figura", nombre: "Figura", que: "Un pulso metálico que da vueltas de cinco pasos contra el bombo", nivel: 0.4,
    sonido: (n) => `module fm ${n} {\n  algorithm two_op\n  waveform sine\n  mod_index 0.3\n  op1_ratio 2x\n  attack 1ms\n  decay 120ms\n  sustain 0\n  release 60ms\n}`, patron: (r) => `${r}3:0.8 - - ${r}3:0.6 -` },
  { id: "golpe", nombre: "Golpe seco", que: "Ruido filtrado, muy corto", nivel: 0.35,
    sonido: (n) => `instrument ${n} {\n  noise() as aire\n  svf(bandpass, 1800hz, 0.5) as filtro\n  perc(0.001, 0.05) as forma\n  aire > filtro > forma > out\n}`, patron: () => "- - - x  - - x -  - - - x  - - x -" },
  { id: "platillo", nombre: "Platillo", que: "Agudo y corto, a contratiempo", nivel: 0.35,
    sonido: (n) => `instrument ${n} {\n  hat() as metal\n  metal > out\n}`, patron: () => "- - x -  - - x -  - - x -  - - x -" },
  { id: "palmas", nombre: "Palmas", que: "En el segundo y el cuarto tiempo", nivel: 0.35,
    sonido: (n) => `instrument ${n} {\n  clap() as manos\n  manos > out\n}`, patron: () => "- - - -  x - - -  - - - -  x - - -" },
  { id: "textura", nombre: "Textura", que: "Aire sostenido que se abre y se cierra en ocho compases", nivel: 0.2,
    sonido: (n) => `instrument ${n} {\n  noise() as aire\n  svf(bandpass, 900hz, 0.6) as filtro\n  lfo(0.1, 0.4, bars=8) as vuelta\n  adsr(0.8, 0.4, 0.8, 1.2) as forma\n  aire > filtro > forma > out\n  vuelta > filtro.cutoff\n}`, patron: (r) => `${r}3 ${".. ".repeat(15).trim()}` },
  { id: "nodos", nombre: "De cero", que: "Una sola onda, para armarla con nodos; sin notas todavía", nivel: 0.4,
    sonido: (n) => `instrument ${n} {\n  osc(sine) as onda\n  adsr(0.005, 0.2, 0.5, 0.1) as forma\n  onda > forma > out\n}`, patron: () => VACIO },
];

const todos = (a: Archivo) => [...a.escenas, ...a.pistas, ...a.patrones, ...a.sonidos, ...a.cadenas].map((x) => x.nombre);
/** What a name may be: letters first, and none of the language's own words. */
const PROPIAS = /^(tempo|meter|scale|bus|instrument|module|pattern|track|master|arrange|scene|extends|play|using|velocity|level|pan|as|in|out|mix|sidechain|swing|humanize|auto|groove|midi|perform|every|sometimes|iter|kick|snare|hat|clap|tom|crash|reverb|delay|reverb_return|delay_return|use|x\d*|[a-g][#b]?\d*|[a-z])$/;
export function nombreValido(s: string): string | null {
  const n = s.trim().toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g, "").replace(/[^a-z0-9]+/g, "_").replace(/^[_\d]+|_+$/g, "").slice(0, 24);
  return n && !PROPIAS.test(n) ? n : null;
}
const detras = (a: Archivo, l: { f: number }[], si: number): number => l.at(-1)?.f ?? si;

/** A new voice of a kind, sounding in one part. The same text with it, and its name. */
export function vozNueva(c: Cancion, parte: Parte | undefined, clase: string, pedido = ""): { texto: string; nombre: string } {
  const k = CLASES.find((x) => x.id === clase) ?? CLASES.at(-1)!;
  const a = c.a;
  const tomados = todos(a);
  const nombre = nombreLibre(tomados, nombreValido(pedido) ?? (k.id === "nodos" ? "voz" : k.id));
  const sonido = nombreLibre([...tomados, nombre], `${nombre}_son`);
  const patron = nombreLibre([...tomados, nombre, sonido], `${nombre}_pat`);
  const raiz = a.ajustes.findLast((o) => o.clave === "scale")?.valores[0]?.t.replace(/\d+$/, "") ?? "C";
  const r = /^[A-G][#b]?$/.test(raiz) ? raiz : "C";
  const inicio = a.escenas[0]?.i ?? a.texto.length;
  const f1 = detras(a, a.sonidos, inicio);
  const f2 = detras(a, a.patrones, f1);
  const f3 = detras(a, a.pistas, f2);
  const pista = `track ${nombre} { play ${patron} using ${sonido}`;
  let t = a.texto;
  const poner = (por: string, donde: number) => (t = `${t.slice(0, donde)}\n${por}${/^\s*(\n|$)/.test(t.slice(donde)) ? "" : "\n"}${t.slice(donde)}`);
  poner(`${pista} level ${k.nivel} }`, f3);
  // From the end back, so the places before stay where they were.
  poner(`pattern ${patron} { ${k.patron(r)} }`, Math.min(f2, f3));
  poner(k.sonido(sonido, r), Math.min(f1, f2, f3));
  const b = leer(t);
  const e = parte && b.escenas.findLast((x) => x.nombre === parte.escena.nombre);
  if (e) t = aplicar(t, meterVoz({ ...c, a: b, partes: [] }, { ...parte, escena: e }, nombre));
  return { texto: t, nombre };
}

/** The curves of a voice, and not those of a sound that has the same name. */
function curvasDeVoz(c: Cancion, voz: string) {
  const alias = new Set([...c.a.pistas, ...c.a.escenas.flatMap((e) => e.pistas)].filter((x) => x.nombre === voz).flatMap((x) => x.cadena.map((n) => n.alias)));
  const hay = c.a.sonidos.some((x) => x.nombre === voz);
  return [...c.a.curvas, ...c.a.escenas.flatMap((e) => e.curvas)].filter((x) => {
    const [d, k] = x.destino.split(".");
    return d === voz && (!hay || alias.has(k) || /^(level|pan|gate|reverb_send|delay_send)$/.test(k));
  });
}

/** The voice under another name, everywhere it is said. */
export function renombrarVoz(c: Cancion, voz: string, nuevo: string): Cambio[] {
  const n = nombreValido(nuevo);
  if (!n) throw new Error("Ese nombre no sirve: letras, y que no sea una palabra del lenguaje");
  if (todos(c.a).includes(n)) throw new Error(`Ya hay algo que se llama ${n}`);
  const t = c.a.texto;
  // The name comes right after its keyword, or first in a curve's target.
  const en = (x: { i: number; f: number }, antes: RegExp): Cambio[] => {
    const m = antes.exec(t.slice(x.i, x.f));
    if (!m || !t.startsWith(voz, x.i + m[0].length)) return [];
    const i = x.i + m[0].length;
    return [{ i, f: i + voz.length, por: n }];
  };
  const pistas = [...c.a.pistas, ...c.a.escenas.flatMap((e) => e.pistas)].filter((x) => x.nombre === voz);
  // Who ducks under it says so by its name.
  const oyen = [...t.matchAll(/\bfrom\s*=\s*([a-z_][a-z0-9_]*)/gi)]
    .filter((m) => m[1] === voz && !t.slice(t.lastIndexOf("\n", m.index) + 1, m.index).includes("#"))
    .map((m): Cambio => ({ i: m.index + m[0].length - voz.length, f: m.index + m[0].length, por: n }));
  return [...pistas.flatMap((x) => en(x, /^track\s+/)), ...curvasDeVoz(c, voz).flatMap((x) => en(x, /^auto\s+/)), ...oyen];
}

const linea = (t: string, x: { i: number; f: number }): Cambio => {
  const i = t.lastIndexOf("\n", x.i - 1) + 1;
  const f = t.indexOf("\n", x.f);
  const sola = !t.slice(i, x.i).trim() && !(f < 0 ? "" : t.slice(x.f, f)).trim();
  return sola ? { i, f: f < 0 ? t.length : f + 1, por: "" } : { i: x.i, f: x.f, por: "" };
};
/** The voice out of the song: its track, its place in each part, its curves. Its sound and patterns stay. */
export function borrarVoz(c: Cancion, voz: string): Cambio[] {
  const t = c.a.texto;
  return [
    ...[...c.a.pistas, ...c.a.escenas.flatMap((e) => e.pistas)].filter((x) => x.nombre === voz),
    ...curvasDeVoz(c, voz),
  ].map((x) => linea(t, x));
}

/** Another sound for a voice, here or in the whole song. */
export function ponerSonido(c: Cancion, voz: string, sonido: string, parte: Parte | null = null): Cambio[] {
  if (parte) parte = alDia(c, parte);
  const pistas = parte ? parte.escena.pistas : [...c.a.pistas, ...c.a.escenas.flatMap((e) => e.pistas)];
  return pistas.filter((x) => x.nombre === voz && x.usa).map((x) => ({ i: x.usa!.i, f: x.usa!.f, por: sonido }));
}
/** A copy of its sound for this voice in one part, so changing it leaves the rest alone. */
export function sonidoPropio(c: Cancion, voz: string, sonido: string, parte: Parte | null): { cambios: Cambio[]; nombre: string } {
  if (parte) parte = alDia(c, parte);
  const de = c.a.sonidos.findLast((x) => x.nombre === sonido);
  if (!de) return { cambios: [], nombre: sonido };
  const nombre = nombreLibre(todos(c.a), sonido);
  const copia = c.a.texto.slice(de.i, de.f).replace(/^(instrument\s+|module\s+\S+\s+)\S+/, `$1${nombre}`);
  const deVoz = new Set(curvasDeVoz(c, sonido));
  // A curve goes by the sound's name: the ones of this voice's sound go with it.
  const curvas = (parte ? [parte.escena] : c.a.escenas).flatMap((e) => {
    const otras = e.pistas.some((p) => p.nombre !== voz && p.usa?.t === sonido);
    return e.pistas.some((p) => p.nombre === voz) ? e.curvas.filter((k) => k.destino.startsWith(`${sonido}.`) && !deVoz.has(k)).map((k): Cambio => {
      const m = /^auto\s+/.exec(c.a.texto.slice(k.i, k.f))!;
      const i = k.i + m[0].length;
      const texto = c.a.texto.slice(k.i, k.f);
      return otras
        ? { i: k.f, f: k.f, por: `\n  ${texto.replace(sonido, nombre)}` }
        : { i, f: i + sonido.length, por: nombre };
    }) : [];
  });
  return { nombre, cambios: [{ i: de.f, f: de.f, por: `\n${copia}` }, ...ponerSonido(c, voz, nombre, parte), ...curvas] };
}
