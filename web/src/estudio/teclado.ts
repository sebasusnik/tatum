// The keyboard on the desk, over whatever one is looking at: its knobs are
// the values in focus, its faders the levels of the voices of this part, its
// keys the voice in hand, its pads the voices and the sections. And what the
// hands do, kept when recording: notes into the figure, turns into curves.

import { createEffect, createMemo, createRoot, createSignal, on } from "solid-js";
import { seguir } from "../designer/perillas.ts";
import { aMano, ajustesDeModulo, ajustesDeNodo, ajustesDePista, ajustesGenerales, type Ajuste } from "./ajustables";
import { SALIDA, aLugar, deLugar, enCurva, enParte, pasosDe, patronDe, pistaDe, type Parte } from "./cancion";
import { ajustar, ponerCurva, ponerPasos } from "./ediciones";
import { enLaParte, fijas, volumenDe } from "./ayudas";
import { callar, calladas, elegirParte, cambiar, cancion, cara, compas, escalera, escuchar, estado, foco, irA, nota, parteDe, setAviso, soltarOidos, texto, tocando } from "./motor";
import { comoGrado, enEscala, eventos, nombreNota, aPasos, type Nota } from "./notas";

const PERILLAS = [74, 71, 76, 77, 93, 18, 19, 16, 17];
const FADERS = [73, 75, 79, 72, 80, 81, 82, 83, 85];
const MAPA = "tatum.estudio.controles";
export type Lugar = { fader: boolean; i: number };
function leerMapa(): Record<number, Lugar> {
  try {
    return JSON.parse(localStorage.getItem(MAPA) ?? "{}") as Record<number, Lugar>;
  } catch {
    return {};
  }
}
const aprendidos = leerMapa();
const [teclado, setTeclado] = createSignal<string | null>(null);
/** A control that moved and is nobody's yet. */
const [nuevoCc, setNuevoCc] = createSignal<number | null>(null);
/** What the hand did last, said in words. */
const [ultimo, setUltimo] = createSignal<{ nombre: string; dice: string; que: string } | null>(null);
export { setUltimo, ultimo };
const [apretadas, setApretadas] = createSignal<ReadonlySet<number>>(new Set());
const [grabando, setGrabando] = createSignal(false);
const [manos, setManos] = createSignal<Readonly<Record<string, number>>>({});
export { apretadas, grabando, nuevoCc, teclado };

const clave = (a: Ajuste) => a.destino ?? a.id;
/** Where a hand on the keyboard has this value, while it does. */
export const manoDe = (a: Ajuste): number | undefined => manos()[clave(a)];

/** What the nine knobs are now, and from what they come. */
export const perillas = createRoot(() =>
  createMemo((): { de: string; hay: (Ajuste | null)[] } => {
    const f = foco();
    const [t, a, b] = (f.nodo ?? "").split("/");
    const num = (x: Ajuste[]) => x.filter((y) => !y.opciones).slice(0, 9);
    if (t === "s") return { de: b, hay: num(ajustesDeNodo({ tipo: "sonido", dueno: a, alias: b })) };
    if (t === "e") return { de: b, hay: num(ajustesDeNodo({ tipo: "cadena", dueno: a, alias: b })) };
    if (t === "m") return { de: b, hay: num(ajustesDeModulo(a, b)) };
    if (!f.voz) return { de: "", hay: [] };
    // The whole song's settings are taken only when they are asked for.
    if (t === "g") return { de: a, hay: num(ajustesGenerales(a)) };
    if (f.voz === SALIDA) return { de: "", hay: [] };
    if (f.nodo === "mezcla") return { de: `mezcla de ${f.voz}`, hay: num(ajustesDePista(f.voz)) };
    if (f.adentro && cara() !== "dentro") return { de: f.voz, hay: fijas(f.voz, sonidoDeVoz(f.voz)).map((x) => x.a) };
    return { de: f.voz, hay: num(aMano(f.voz)) };
  }),
);
export function sonidoDeVoz(voz: string): string {
  const q = parteDe();
  return (q && enParte(q, voz)?.usa?.t) ?? pistaDe(cancion(), voz)?.usa?.t ?? "";
}
/** The voices of this part, one a fader. */
export const vocesDeFaders = createRoot(() => createMemo(() => [...new Set(parteDe()?.escena.pistas.map((t) => t.nombre) ?? [])].slice(0, 9)));

// ── A knob or a fader ───────────────────────────────────────────────

const metal = new Map<number, number>();
/** The part each hand began in. */
const enQue = new Map<string, Parte | undefined>();
const quietos = new Map<string, ReturnType<typeof setTimeout>>();

function girar(a: Ajuste, titulo: string, antes: number | undefined, ahora: number): void {
  const k = clave(a);
  const v = manos()[k] ?? a.valor();
  llevar(a, titulo, seguir(aLugar(a.escala, v) * 127, antes, ahora) / 127);
}
/** A value taken by a hand, on the keyboard or on the screen: heard now, written when it rests. */
export function llevar(a: Ajuste, titulo: string, lugar: number): void {
  const k = clave(a);
  const nuevo = deLugar(a.escala, lugar);
  setUltimo({ nombre: a.nombre, dice: a.escala.decir(nuevo), que: a.que });
  setManos({ ...manos(), [k]: nuevo });
  a.oir(nuevo);
  clearTimeout(quietos.get(k));
  if (!enQue.has(k)) enQue.set(k, parteDe());
  if (grabando() && tocando()) {
    const van = a.destino && !a.sinCurva ? [[a, nuevo] as const] : (a.varios?.(nuevo) ?? []).filter(([x]) => x.destino && !x.sinCurva);
    if (van.length) {
      movidas.set(k, a.nombre);
      return van.forEach(([x, y]) => muestrear(x, y));
    }
    setAviso({ t: `${a.nombre} no puede quedar como movimiento en esta voz: queda fijo donde lo dejes` });
  }
  quietos.set(
    k,
    setTimeout(() => {
      const fin = manos()[k];
      if (fin === undefined) return;
      const q = enQue.get(k);
      enQue.delete(k);
      void cambiar(`${titulo}: ${a.nombre}`, () => enLaParte(q, () => a.poner(fin))).then(() => {
        soltarMano(k);
        soltarOidos();
      });
    }, 350),
  );
}
function soltarMano(k: string): void {
  const { [k]: _, ...resto } = manos();
  setManos(resto);
}

function control(cc: number, valor: number): void {
  const antes = metal.get(cc);
  metal.set(cc, valor);
  const donde = aprendidos[cc] ?? (PERILLAS.includes(cc) ? { fader: false, i: PERILLAS.indexOf(cc) } : FADERS.includes(cc) ? { fader: true, i: FADERS.indexOf(cc) } : null);
  if (!donde) {
    if (![0, 1, 11, 32, 64].includes(cc) && cc < 120) setNuevoCc(cc);
    return;
  }
  if (donde.fader) {
    const v = vocesDeFaders()[donde.i];
    const a = v && volumenDe(v, sonidoDeVoz(v));
    if (a) girar(a, v, antes, valor);
    return;
  }
  const { de, hay } = perillas();
  const a = hay[donde.i];
  if (a) girar(a, de, antes, valor);
  else setUltimo({ nombre: `Perilla ${donde.i + 1}`, dice: "", que: foco().voz === SALIDA ? "En la mesa las perillas están sueltas. Los faders mueven el nivel de cada voz." : foco().voz ? "Acá no mueve nada: esta voz no tiene eso." : "Elegí una voz y las perillas la toman." });
}
export function aprender(l: Lugar | null): void {
  const cc = nuevoCc();
  if (cc !== null && l) {
    aprendidos[cc] = l;
    try {
      localStorage.setItem(MAPA, JSON.stringify(aprendidos));
    } catch {
      // Asked again next time.
    }
  }
  setNuevoCc(null);
}

// ── Turns kept as curves ────────────────────────────────────────────

interface Toma {
  a: Ajuste;
  /** By bar, in order. */
  p: [number, number][];
  ultimo?: [number, number];
}
const tomas = new Map<string, Toma>();
/** The knobs turned while recording, by the name one saw. */
const movidas = new Map<string, string>();
let notasGrabadas = 0;
let antesDeGrabar: string | null = null;
/** What the last recording left, while nothing has changed since. */
const [grabado, setGrabado] = createSignal<{ que: string; antes: string; despues: string } | null>(null);
export { grabado };
function muestrear(a: Ajuste, v: number): void {
  const b = compas();
  const t = tomas.get(clave(a)) ?? { a, p: [] };
  tomas.set(clave(a), t);
  const [previo] = t.ultimo ?? [];
  // Round again, what is played now takes the place of what was there.
  t.p = t.p.filter(([x]) => (previo !== undefined && previo < b ? x <= previo || x > b : x !== b));
  t.p.push([b, v]);
  t.p.sort((x, y) => x[0] - y[0]);
  t.ultimo = [b, v];
}
/** What the hand did, on every part it went through; the rest of each line as it was. */
async function escribirTomas(): Promise<void> {
  const estas = [...tomas.values()];
  tomas.clear();
  for (const { a, p } of estas) {
    if (!p.length || !a.destino) continue;
    const [desde, hasta] = [p[0][0], p.at(-1)![0]];
    const mano = (b: number) => {
      const i = p.findIndex(([x]) => x >= b);
      if (i <= 0) return p[i < 0 ? p.length - 1 : 0][1];
      const [[x0, y0], [x1, y1]] = [p[i - 1], p[i]];
      return x1 === x0 ? y1 : y0 + ((y1 - y0) * (b - x0)) / (x1 - x0);
    };
    await cambiar(`grabar ${a.nombre}`, () => {
      const c = cancion();
      return c.partes
        .filter((q) => q.desde < hasta + 0.01 && q.desde + q.compases > desde)
        // A part that comes back is written once.
        .filter((q, i, l) => l.findIndex((r) => r.escena.nombre === q.escena.nombre) === i)
        .flatMap((q) => {
          const ya = c.lineas.find((l) => l.destino === a.destino)?.tramos.find((t) => t?.parte.k === q.k)?.puntos;
          const quieto = ya ?? [a.valor()];
          const f = (x: number) => {
            const b = q.desde + x * q.compases;
            return aLugar(a.escala, b >= desde && b <= hasta + 0.01 ? mano(b) : ya ? enCurva(ya, x) : quieto[0]);
          };
          return ponerCurva(c, { destino: a.destino! }, q, ajustar(f, 1, 33).map((y) => deLugar(a.escala, y)));
        });
    });
    soltarMano(clave(a));
  }
  for (const k of movidas.keys()) soltarMano(k);
  soltarOidos();
}

// ── Keys ────────────────────────────────────────────────────────────

/** Which note each key went down as: the scale may change under a held one. */
const sonando = new Map<number, { voz: string; midi: number; desde: number }>();
const TAMBORES: Record<number, string> = { 36: "kick", 38: "snare", 39: "clap", 42: "hat", 46: "openhat", 41: "tom", 45: "tom2", 48: "tom3", 49: "crash" };

function acomodar(midi: number): number {
  if (!cancion().a.ajustes.some((o) => o.clave === "scale")) return midi;
  for (const d of [0, -1, 1]) if (enEscala(midi + d, escalera())) return midi + d;
  return midi;
}
export function apretar(tecla: number, fuerza: number): void {
  const voz = foco().voz;
  if (!voz || voz === SALIDA) return void setAviso({ t: "Tocá una voz: las teclas la tocan" });
  const q = parteDe();
  const pat = q && patronDe(cancion(), enParte(q, voz)?.toca[0]?.t ?? "");
  const tambor = !!pat?.carriles[0]?.etiqueta;
  const midi = tambor ? tecla : acomodar(tecla);
  sonando.set(tecla, { voz, midi, desde: compas() });
  setApretadas(new Set([...sonando.values()].map((x) => x.midi)));
  nota(voz, midi, fuerza);
  setUltimo({ nombre: `Tecla ${nombreNota(midi)}`, dice: "", que: `Suena ${voz}.` });
  if (grabando() && tocando()) notasGrabadas++;
  if (grabando() && tocando()) void anotar(voz, midi, fuerza / 127, compas(), tambor);
}
export function soltar(tecla: number): void {
  const s = sonando.get(tecla);
  if (!s) return;
  sonando.delete(tecla);
  setApretadas(new Set([...sonando.values()].map((x) => x.midi)));
  nota(s.voz, s.midi, 0);
  if (grabando() && tocando()) void alargar(s.voz, s.midi, s.desde, compas());
}
/** The step a moment falls on, in the pattern this voice plays there. */
function pasoDe(voz: string, bar: number): { nombre: string; paso: number; largo: number } | null {
  const q = cancion().partes.findLast((p) => p.desde <= bar + 1 / 32);
  const n = q && enParte(q, voz)?.toca[0]?.t;
  if (!q || !n) return null;
  const largo = pasosDe(patronDe(cancion(), n));
  return { nombre: n, largo, paso: Math.max(0, Math.round((bar - q.desde) * 16)) % largo };
}
function anotar(voz: string, midi: number, fuerza: number, bar: number, tambor: boolean): Promise<boolean> {
  return cambiar(`tocar ${voz}`, () => {
    const s = pasoDe(voz, bar);
    const pat = s && patronDe(cancion(), s.nombre);
    if (!s || !pat) throw new Error(`${voz} no suena en esta parte: ahí no hay dónde anotar`);
    const carril = tambor ? pat.carriles.findIndex((c) => c.etiqueta === TAMBORES[midi]) : 0;
    if (carril < 0) throw new Error("Este patrón no tiene ese tambor");
    const enGrados = pat.carriles[0].pasos.some((x) => /^~?[[<]?\d+\.\d/.test(x.t));
    const f = Math.max(0.05, Math.round(fuerza * 20) / 20);
    const que = tambor ? "x" : ((enGrados && comoGrado(midi, escalera())) || nombreNota(midi));
    const n: Nota = { carril, paso: s.paso, dura: 1, midis: tambor ? [] : [midi], corrida: false, fuerza: f, desliza: false, chance: 1, repite: 1, t: `${que}:${f}` };
    return conNotas(s.nombre, carril, (ns) => [...ns.filter((x) => x.paso !== n.paso), n]);
  });
}
/** Let go: the note lasts until here, up to the next one. */
function alargar(voz: string, midi: number, desde: number, hasta: number): Promise<boolean> {
  return cambiar(`tocar ${voz}`, () => {
    const s = pasoDe(voz, desde);
    const dura = Math.max(1, Math.round((hasta - desde) * 16));
    if (!s || dura === 1 || hasta < desde || patronDe(cancion(), s.nombre)?.carriles[0]?.etiqueta) return [];
    return conNotas(s.nombre, 0, (ns) => ns.map((n) => (n.paso === s.paso && n.midis[0] === midi ? { ...n, dura: Math.min(dura, s.largo - n.paso) } : n)));
  });
}
function conNotas(nombre: string, carril: number, f: (ns: Nota[]) => Nota[]) {
  const pat = patronDe(cancion(), nombre)!;
  const hay = pat.carriles[carril].pasos.map((x) => x.t);
  const quiere = aPasos(f(eventos(pat, escalera()).filter((n) => n.carril === carril)), pasosDe(pat));
  return ponerPasos(cancion(), nombre, quiere.flatMap((t, paso) => (t === hay[paso] ? [] : [{ carril, paso, t }])));
}

export async function grabar(si: boolean): Promise<void> {
  if (si) {
    antesDeGrabar = texto();
    notasGrabadas = 0;
    movidas.clear();
    setGrabado(null);
    setGrabando(true);
    if (!tocando()) await escuchar();
    return;
  }
  setGrabando(false);
  await escribirTomas();
  // The notes are written one behind another: this comes after the last.
  await cambiar("grabar", (t) => t);
  const que = [notasGrabadas ? `${notasGrabadas} ${notasGrabadas === 1 ? "nota" : "notas"}` : "", movidas.size ? `el movimiento de ${[...new Set(movidas.values())].join(", ")}` : ""].filter(Boolean).join(" y ");
  if (antesDeGrabar !== null) setGrabado({ que: antesDeGrabar === texto() ? "" : que || "lo que cambiaste", antes: antesDeGrabar, despues: texto() });
  antesDeGrabar = null;
}
export const olvidarGrabado = () => setGrabado(null);
export async function descartarGrabado(): Promise<void> {
  const g = grabado();
  if (!g) return;
  await cambiar("descartar lo grabado", () => g.antes);
  setGrabado(null);
  soltarOidos();
}
createRoot(() => createEffect(on(tocando, (t) => !t && tomas.size > 0 && void escribirTomas(), { defer: true })));

// ── Pads ────────────────────────────────────────────────────────────

function pad(n: number): void {
  const i = n - 36;
  if (i >= 0 && i < 8) {
    const v = vocesDeFaders()[i];
    if (!v) return;
    setUltimo({ nombre: `Pad ${i + 1}`, dice: v, que: calladas().has(v) ? "Vuelve a sonar." : "Callada: tocá el mismo pad y vuelve." });
    void callar(v);
  } else if (i >= 8 && i < 16) {
    const s = cancion().secciones[i - 8];
    if (!s) return;
    setUltimo({ nombre: `Pad ${i + 1}`, dice: s.nombre, que: "La canción va a esa parte." });
    elegirParte(s.partes[0]);
  }
}

// ── The cable ───────────────────────────────────────────────────────

function mensaje(d: ArrayLike<number>): void {
  const tipo = d[0] & 0xf0;
  if (tipo === 0xb0) return control(d[1], d[2]);
  if (tipo !== 0x90 && tipo !== 0x80) return;
  const baja = tipo === 0x90 && d[2] > 0;
  if ((d[0] & 0x0f) === 9) return void (baja && pad(d[1]));
  if (baja) apretar(d[1], d[2]);
  else soltar(d[1]);
}
/** Ports that speak a mixer's protocol, where a note is a button. */
const ES_MEZCLADOR = (n: string) => /\b(MCU|HUI|DAW)\b/i.test(n);
export async function conectar(): Promise<void> {
  if (!("requestMIDIAccess" in navigator)) return void setAviso({ t: "Este navegador no lee teclados. Abrilo en Chrome.", malo: true });
  try {
    const acceso = await navigator.requestMIDIAccess();
    const ver = () => {
      const hay = [...acceso.inputs.values()].filter((e) => e.state !== "disconnected" && !ES_MEZCLADOR(e.name ?? ""));
      for (const e of hay) e.onmidimessage = (m) => m.data && mensaje(m.data);
      setTeclado((hay.find((e) => /keylab/i.test(e.name ?? "")) ?? hay[0])?.name ?? null);
      if (!hay.length) setAviso({ t: "No veo ningún teclado. Enchufalo: se conecta solo." });
    };
    acceso.onstatechange = (e) => {
      // A key held as the cable went would sound for ever.
      if (e.port?.state === "disconnected") for (const k of [...sonando.keys()]) soltar(k);
      ver();
    };
    ver();
  } catch {
    setAviso({ t: "El navegador bloqueó el teclado. Se habilita en el candado, al lado de la dirección.", malo: true });
  }
}
/** Without asking, when the browser was told yes before. */
export async function conectarSiPuede(): Promise<void> {
  try {
    if ((await navigator.permissions.query({ name: "midi" as PermissionName })).state === "granted") await conectar();
  } catch {
    // A browser that does not know the question: the button is there.
  }
}
