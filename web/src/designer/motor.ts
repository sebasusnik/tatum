// The designer's state over the real engine: a loop, the voice under design
// put after it, eight knobs, and the keyboard. The sound is always the
// engine's; what is kept here is where the knobs are and how to get back.

import { createSignal } from "solid-js";
import type { Pattern, Position, Tatum } from "@tatum/engine";
import { Tatum as Engine } from "@tatum/engine";
import {
  IDS,
  MAX,
  ORIGINAL,
  PERILLAS,
  enEscala,
  iguales,
  limitar,
  perilla,
  seguir,
  variantes,
  type Id,
  type Sonido,
} from "./perillas";
import VOZ from "./bajo.synth?raw";
import MUESTRA from "./loop.synth?raw";

/** A loop of one's own, kept out of the repository: `web/local/<name>.synth`. */
const PROPIOS = import.meta.glob("../../local/*.synth", { query: "?raw", import: "default", eager: true }) as Record<
  string,
  string
>;
const [propio] = Object.entries(PROPIOS);
const LOOP = propio ? propio[1] : MUESTRA;
export const NOMBRE = propio
  ? propio[0].replace(/^.*\/(.*)\.synth$/, "$1").replace(/^./, (c) => c.toUpperCase())
  : "Muestra";

const VOZ_TRACK = "bajo";
/** `latch bajo play nada` in the voice: the line rests, the keys still play. */
const PAD_CALLAR = 127;
/** Without a key for this long, the line comes back. */
const VUELVE_MS = 2000;
/** Movements closer than this are one gesture, one undo, with two hands too. */
const GESTO_MS = 800;
const GUARDADO = "tatum.designer.bajo";
const MAPA = "tatum.designer.mapa";

// ── What the page shows ─────────────────────────────────────────────

export type Estado = "dormido" | "cargando" | "listo" | "error";
const [estado, setEstado] = createSignal<Estado>("dormido");
const [falla, setFalla] = createSignal("");
const [tocando, setTocando] = createSignal(false);
const [sola, setSola] = createSignal(false);
const [manual, setManual] = createSignal(false);
const [posicion, setPosicion] = createSignal<Position | null>(null);
const [patrones, setPatrones] = createSignal<Pattern[]>([]);
const [notas, setNotas] = createSignal<number[]>([]);
const [sonido, setSonido] = createSignal<Sonido>(leerGuardado());
const [base, setBase] = createSignal<Sonido>(sonido());
const [vuelta, setVuelta] = createSignal(0);
const [elegida, setElegida] = createSignal(-1);
const [ultima, setUltima] = createSignal<Id | null>(null);
const [tocadas, setTocadas] = createSignal<Id[]>([]);
/** A knob is being turned, or was a moment ago. */
const [girando, setGirando] = createSignal(false);
const [puedeDeshacer, setPuedeDeshacer] = createSignal(false);
const [teclado, setTeclado] = createSignal<string | null>(null);
const [aviso, setAviso] = createSignal("");
const [ccNuevo, setCcNuevo] = createSignal<number | null>(null);

export {
  aviso,
  base,
  ccNuevo,
  elegida,
  estado,
  falla,
  girando,
  manual,
  notas,
  patrones,
  posicion,
  puedeDeshacer,
  sola,
  sonido,
  teclado,
  tocadas,
  tocando,
  ultima,
  vuelta,
};

export const opciones = () => variantes(base(), vuelta());

function leer<T>(clave: string): T | null {
  try {
    return JSON.parse(localStorage.getItem(clave) ?? "null") as T | null;
  } catch {
    return null;
  }
}

function guardar(clave: string, valor: unknown): void {
  try {
    localStorage.setItem(clave, JSON.stringify(valor));
  } catch {
    // A private window has nowhere to keep it; the sound plays the same.
  }
}

function leerGuardado(): Sonido {
  const s = { ...ORIGINAL };
  const antes = leer<Partial<Sonido>>(GUARDADO) ?? {};
  for (const id of IDS) if (typeof antes[id] === "number") s[id] = Math.max(0, Math.min(MAX, antes[id]));
  return s;
}

// ── The engine ──────────────────────────────────────────────────────

let contexto: AudioContext | null = null;
let motor: Tatum | null = null;
let arrancando: Promise<void> | null = null;
let otros: string[] = [];
/** What the engine was last told, so a change is sent once. */
let callada = false;
let mudos = false;
/** A play or a pause on its way: a second click waits for nothing. */
let cambiando = false;

/** The engine up and paused: nothing sounds but the keys. Needs a gesture. */
export function despertar(): Promise<void> {
  if (contexto?.state === "suspended") void contexto.resume();
  arrancando ??= (async () => {
    setEstado("cargando");
    setAviso("");
    contexto ??= new AudioContext({ sampleRate: 44100 });
    const t = await Engine.create({
      context: contexto,
      wasmUrl: new URL("/engine/pkg/tatum_wasm_bg.wasm", location.href),
      processorUrl: new URL("/engine/src/tatum-processor.js", location.href),
    });
    const r = await t.text(`${LOOP}\n${VOZ}`);
    if (!r.ok) throw new Error((r.errors ?? []).map((e) => `línea ${e.line}: ${e.msg}`).join(" · ") || r.error);
    const song = await t.song();
    otros = song.tracks.map((x) => x.name).filter((n) => n !== VOZ_TRACK);
    const p = await Promise.all([VOZ_TRACK, ...otros].map((n) => t.patternGet(n)));
    setPatrones(p.filter((a) => a.ok).map((a) => a.pattern));
    // What is heard is late by the output's latency; the hand waits for it.
    t.on("position", (q) => {
      const tarde = ((t.context.outputLatency || 0) + (t.context.baseLatency || 0)) * 1000;
      if (tarde < 5) setPosicion(q);
      else setTimeout(() => setPosicion(q), tarde);
    });
    motor = t;
    mandarTodo();
    acomodar();
    await t.start();
    setEstado("listo");
  })().catch((e: unknown) => {
    arrancando = null;
    motor = null;
    setFalla(e instanceof Error ? e.message : String(e));
    setEstado("error");
  });
  return arrancando;
}

/**
 * The engine's mutes and line made what the state asks for. Alone is the
 * others muted, not the engine's `solo`: that one keeps the mutes for itself
 * and puts them back, and a pause in between would be lost.
 */
function acomodar(): void {
  if (!motor) return;
  const callar = !tocando() || manual();
  if (callar !== callada) {
    callada = callar;
    void motor.midi([0x99, PAD_CALLAR, 100]);
  }
  const mudar = !tocando() || sola();
  if (mudar !== mudos) {
    mudos = mudar;
    for (const n of otros) void motor.mute(n);
  }
}

/** Play from the first beat, or pause: the engine goes on, for the keys. */
export async function tocar(): Promise<void> {
  if (cambiando) return;
  cambiando = true;
  try {
    await despertar();
    if (!motor) return;
    const empieza = !tocando();
    if (empieza) await motor.stop();
    setTocando(empieza);
    setManual(false);
    acomodar();
    if (empieza) await motor.start();
  } finally {
    cambiando = false;
  }
}

export function alternarSola(): void {
  setSola(!sola());
  acomodar();
}

function mandar(id: Id): void {
  void motor?.knob(perilla(id).cc, limitar(sonido()[id]));
}

function mandarTodo(): void {
  for (const p of PERILLAS) mandar(p.id);
}

// ── The sound, and the way back ─────────────────────────────────────

interface Foto {
  sonido: Sonido;
  base: Sonido;
  elegida: number;
  vuelta: number;
}
const historia: Foto[] = [];
/** Until when a movement is still the same gesture; 0 with none. */
let gesto = 0;
let cierre: ReturnType<typeof setTimeout> | undefined;

function foto(): void {
  historia.push({ sonido: sonido(), base: base(), elegida: elegida(), vuelta: vuelta() });
  if (historia.length > 200) historia.shift();
  setPuedeDeshacer(true);
}

function poner(s: Sonido): void {
  const antes = sonido();
  setSonido(s);
  for (const id of IDS) if (limitar(antes[id]) !== limitar(s[id])) mandar(id);
  guardar(GUARDADO, s);
}

/** A knob, from the mouse, the arrows or the keyboard's own. */
export function girar(id: Id, valor: number): void {
  const v = Math.max(0, Math.min(MAX, valor));
  setUltima(id);
  if (v === sonido()[id]) return;
  const ahora = performance.now();
  if (ahora > gesto) {
    // The last gesture's end may still be waiting for its timer.
    cerrarGesto();
    foto();
  }
  gesto = ahora + GESTO_MS;
  setGirando(true);
  setElegida(-1);
  poner({ ...sonido(), [id]: v });
  if (!tocadas().includes(id)) setTocadas([...tocadas(), id]);
  // The four variants start from where the hand left it, once it rests.
  clearTimeout(cierre);
  cierre = setTimeout(cerrarGesto, GESTO_MS);
}

function cerrarGesto(): void {
  clearTimeout(cierre);
  if (gesto && elegida() < 0) setBase(sonido());
  gesto = 0;
  setGirando(false);
}

/** A variant; the one that is on, again, goes back to before it. */
export function elegir(i: number): void {
  cerrarGesto();
  const v = opciones()[i];
  if (!v) return;
  foto();
  const volver = elegida() === i;
  poner(volver ? base() : v.sonido);
  setElegida(volver ? -1 : i);
  setUltima(null);
}

export function otrasCuatro(): void {
  cerrarGesto();
  if (elegida() >= 0) setBase(sonido());
  setElegida(-1);
  setVuelta(vuelta() + 1);
}

export function volverAlOriginal(): void {
  cerrarGesto();
  if (iguales(sonido(), ORIGINAL)) return;
  foto();
  poner(ORIGINAL);
  setBase(ORIGINAL);
  setElegida(-1);
  setUltima(null);
}

export function deshacer(): void {
  clearTimeout(cierre);
  gesto = 0;
  setGirando(false);
  const f = historia.pop();
  if (!f) return;
  poner(f.sonido);
  setBase(f.base);
  setVuelta(f.vuelta);
  setElegida(f.elegida);
  setUltima(null);
  setPuedeDeshacer(historia.length > 0);
}

// ── The keys ────────────────────────────────────────────────────────

const PRIMERA = 36;
const ULTIMA = 108;
let vuelve: ReturnType<typeof setTimeout> | undefined;
/** Held notes by who holds them (`<input id> <key>`), with what each sounds. */
const apretadas = new Map<string, number>();

export const escala = () => patrones()[0]?.scale ?? { root: 6, intervals: [0, 1, 3, 5, 7, 8, 10] };

/** The octave button may leave the keys under the bass's zone: brought in. */
function enZona(nota: number): number {
  let n = nota;
  while (n < PRIMERA) n += 12;
  while (n > ULTIMA) n -= 12;
  return n;
}

export function apretar(nota: number, fuerza: number, quien = "pantalla"): void {
  // Moving a controller is no gesture to a browser: only a click opens the
  // sound, so it is asked for instead of started here and left hanging.
  if (!motor || motor.context.state !== "running") {
    if (estado() !== "cargando") setAviso("Hacé un clic en la página para que se oiga");
    return;
  }
  const n = enZona(nota);
  clearTimeout(vuelve);
  // The line would play over the hand: it steps aside while there is one.
  if (tocando() && !manual()) {
    setManual(true);
    acomodar();
  }
  apretadas.set(`${quien} ${nota}`, n);
  mostrarNotas();
  void motor.midi([0x90, n, Math.max(1, Math.min(127, Math.round(fuerza)))]);
}

export function soltar(nota: number, quien = "pantalla"): void {
  soltarClave(`${quien} ${nota}`);
}

/** Everything one keyboard holds: unplugged, it never says it let go. */
function soltarTodo(quien: string): void {
  for (const clave of [...apretadas.keys()]) if (clave.startsWith(`${quien} `)) soltarClave(clave);
}

function soltarClave(clave: string): void {
  const n = apretadas.get(clave);
  if (n === undefined) return;
  apretadas.delete(clave);
  mostrarNotas();
  void motor?.midi([0x80, n, 0]);
  if (apretadas.size === 0) {
    clearTimeout(vuelve);
    vuelve = setTimeout(() => {
      setManual(false);
      acomodar();
    }, VUELVE_MS);
  }
}

function mostrarNotas(): void {
  const e = escala();
  setNotas([...apretadas.values()].map((n) => enEscala(n, e.root, e.intervals)));
}

// ── The controller ──────────────────────────────────────────────────

/** Controllers a hand learned, over the eight of the voice's `midi` block. */
const aprendidos: Record<number, Id> = leer<Record<number, Id>>(MAPA) ?? {};
const metal = new Map<number, number>();
/** The faders and the ninth knob of the KeyLab, and what is not a knob. */
const DESPUES = new Set([73, 75, 79, 72, 80, 81, 82, 83, 85, 17]);
const NO_ES = (cc: number) => cc === 1 || cc === 11 || cc === 64 || cc >= 120 || cc === 0 || cc === 32;

function mensaje(datos: ArrayLike<number>, quien: string): void {
  const [estadoMidi, a, b] = [datos[0], datos[1], datos[2]];
  const tipo = estadoMidi & 0xf0;
  const esPad = (estadoMidi & 0x0f) === 9;
  if (tipo === 0xb0) return control(a, b);
  if (tipo !== 0x90 && tipo !== 0x80) return;
  if (esPad) {
    if (tipo === 0x90 && b > 0) setAviso("Los pads todavía no hacen nada");
    return;
  }
  if (tipo === 0x90 && b > 0) apretar(a, b, quien);
  else soltar(a, quien);
}

function control(cc: number, valor: number): void {
  const id = aprendidos[cc] ?? PERILLAS.find((p) => p.cc === cc)?.id;
  if (id) {
    const antes = metal.get(cc);
    metal.set(cc, valor);
    setAviso("");
    girar(id, seguir(sonido()[id], antes, valor));
  } else if (DESPUES.has(cc)) {
    setAviso("Por ahora funcionan las perillas 1 a 8");
  } else if (!NO_ES(cc)) {
    setCcNuevo(cc);
  }
}

/** The control that moved and was nobody's, put on a knob of the screen. */
export function aprender(id: Id | null): void {
  const cc = ccNuevo();
  if (cc === null) return;
  if (id) {
    aprendidos[cc] = id;
    guardar(MAPA, aprendidos);
    setUltima(id);
  }
  setCcNuevo(null);
}

/** Ports that speak a mixer's protocol, where a note is a button. */
const ES_MEZCLADOR = (nombre: string) => /\b(MCU|HUI|DAW)\b/i.test(nombre);

/** Every keyboard plugged in, and the ones plugged in later. */
export async function conectar(): Promise<void> {
  if (!("requestMIDIAccess" in navigator)) {
    setAviso("Este navegador no lee teclados. Abrilo en Chrome.");
    return;
  }
  try {
    const acceso = await navigator.requestMIDIAccess();
    const revisar = () => {
      for (const e of acceso.inputs.values()) if (e.state === "disconnected") soltarTodo(e.id);
      const entradas = [...acceso.inputs.values()].filter(
        (e) => e.state !== "disconnected" && !ES_MEZCLADOR(e.name ?? ""),
      );
      for (const e of entradas) {
        e.onmidimessage = (m: MIDIMessageEvent) => {
          if (m.data) mensaje(m.data, e.id);
        };
      }
      const nombre = entradas.find((e) => /keylab/i.test(e.name ?? "")) ?? entradas[0];
      setTeclado(nombre?.name ?? null);
      setAviso(nombre ? "" : "No veo ningún teclado. Enchufalo: se conecta solo.");
    };
    // The port that left may be gone from the list: the event names it.
    acceso.onstatechange = (ev) => {
      if (ev.port?.state === "disconnected") soltarTodo(ev.port.id);
      revisar();
    };
    revisar();
  } catch {
    setAviso("El navegador bloqueó el teclado. Se habilita en el candado, al lado de la dirección.");
  }
}

/** The keyboard without asking, when the browser was told yes before. */
export async function conectarSiPuede(): Promise<void> {
  try {
    const p = await navigator.permissions.query({ name: "midi" as PermissionName });
    if (p.state === "granted") await conectar();
  } catch {
    // A browser that does not know the question: the button is there.
  }
}
