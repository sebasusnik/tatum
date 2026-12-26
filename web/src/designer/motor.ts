// The designer's state over the real engine: a loop, its voices, the eight
// knobs of the one in hand, what moves what, and the keyboard. The sound is
// always the engine's; what is kept here is where the controls are and how
// to get back.

import { createSignal } from "solid-js";
import type { Pattern, Position, Tatum } from "@tatum/engine";
import { Tatum as Engine } from "@tatum/engine";
import {
  CC_CONEXION,
  CONTROLES,
  DESTINOS,
  FUENTES,
  MAX_CONEXIONES,
  mismaForma,
  type Conexion,
} from "./conexiones";
import { aplicar, leerSolo, revisar, type Propuesta, type Respuesta } from "./pedidos";
import { IDS, MAX, PERILLAS, enEscala, iguales, limitar, perilla, seguir, variantes, type Id, type Sonido } from "./perillas";
import { CC_NIVEL, PAD_CALLA, PAD_ENTRA, PAD_VOZ, estadoDe, textoGuardado, textoVivo, type Partes } from "./texto";
import { EDITABLES, VOCES, esEditable, voz, type Editable, type VozId } from "./voces";
import MUESTRA from "./loop.synth?raw";
import AIRE from "./voces/aire.synth?raw";
import BAJO from "./voces/bajo.synth?raw";
import PUM from "./voces/pum.synth?raw";
import VIDRIO from "./voces/vidrio.synth?raw";

/** A loop of one's own, kept out of the repository: `web/local/<name>.synth`. */
const PROPIOS = import.meta.glob("../../local/*.synth", { query: "?raw", import: "default", eager: true }) as Record<
  string,
  string
>;
const [propio] = Object.entries(PROPIOS);
const PARTES: Partes = {
  loop: propio ? propio[1] : MUESTRA,
  voces: { pum: PUM, bajo: BAJO, aire: AIRE, vidrio: VIDRIO },
};
export const NOMBRE = propio
  ? propio[0].replace(/^.*\/(.*)\.synth$/, "$1").replace(/^./, (c) => c.toUpperCase())
  : "Muestra";

/** Without a key for this long, the line comes back. */
const VUELVE_MS = 2000;
/** Movements closer than this are one gesture, one undo, with two hands too. */
const GESTO_MS = 800;
const COMPASES_DE_A_POCO = 4;
const GUARDADO = "tatum.designer.mesa";
const MAPA = "tatum.designer.mapa";
const CURVA = "tatum.designer.curva";

/** All there is to know of a voice's sound. */
export interface EstadoVoz {
  sonido: Sonido;
  conexiones: Conexion[];
  /** Where the variants start from. */
  base: Sonido;
  vuelta: number;
  elegida: number;
}
type Mesa = Record<Editable, EstadoVoz>;
type Suena = Record<VozId, boolean>;

const porVoz = <T>(f: (id: VozId) => T) => Object.fromEntries(VOCES.map((v) => [v.id, f(v.id)])) as Record<VozId, T>;
const nueva = (id: Editable): EstadoVoz => ({
  sonido: voz(id).original,
  conexiones: voz(id).conexiones,
  base: voz(id).original,
  vuelta: 0,
  elegida: -1,
});

/** What was kept, by this browser or in a file, as far as it still makes sense. */
function desdeGuardado(x: unknown): { mesa: Mesa; suena: Suena } {
  const g = (x ?? {}) as { mesa?: Record<string, Partial<EstadoVoz>>; suena?: Record<string, boolean> };
  const mesa = Object.fromEntries(
    EDITABLES.map((id) => {
      const v = nueva(id);
      const antes = g.mesa?.[id];
      const sonido = { ...v.sonido };
      for (const p of IDS) {
        const n = antes?.sonido?.[p];
        if (typeof n === "number" && Number.isFinite(n)) sonido[p] = Math.max(0, Math.min(MAX, n));
      }
      const conexiones = Array.isArray(antes?.conexiones)
        ? antes.conexiones
            .filter(
              (c, i, todas) =>
                Object.hasOwn(FUENTES, c?.fuente) &&
                Object.hasOwn(DESTINOS, c.destino) &&
                Number.isInteger(c.id) &&
                c.id >= 0 &&
                c.id < MAX_CONEXIONES &&
                Number.isFinite(c.cuanto) &&
                todas.findIndex((o) => o.id === c.id) === i,
            )
            .map((c, i, todas) => ({
              ...c,
              cuanto: Math.max(0, Math.min(MAX, c.cuanto)),
              control:
                CONTROLES.some((x) => x.cc === c.control) && todas.findIndex((o) => o.control === c.control) === i
                  ? c.control
                  : null,
            }))
        : v.conexiones;
      return [id, { ...v, sonido, base: sonido, conexiones }];
    }),
  ) as Mesa;
  return { mesa, suena: porVoz((id) => (typeof g.suena?.[id] === "boolean" ? g.suena[id] : voz(id).suena)) };
}

function leer<T>(clave: string): T | null {
  try {
    return JSON.parse(localStorage.getItem(clave) ?? "null") as T | null;
  } catch {
    return null;
  }
}

function anotar(clave: string, valor: unknown): void {
  try {
    localStorage.setItem(clave, JSON.stringify(valor));
  } catch {
    // A private window has nowhere to keep it; the sound plays the same.
  }
}

// ── What the page shows ─────────────────────────────────────────────

const inicial = desdeGuardado(leer(GUARDADO));
export type Estado = "dormido" | "cargando" | "listo" | "error";
const [estado, setEstado] = createSignal<Estado>("dormido");
const [falla, setFalla] = createSignal("");
const [tocando, setTocando] = createSignal(false);
const [sola, setSola] = createSignal(false);
const [manual, setManual] = createSignal(false);
const [posicion, setPosicion] = createSignal<Position | null>(null);
const [patrones, setPatrones] = createSignal<Pattern[]>([]);
const [notas, setNotas] = createSignal<number[]>([]);
const [elegidaVoz, setElegidaVoz] = createSignal<Editable>("bajo");
const [mesa, setMesa] = createSignal<Mesa>(inicial.mesa);
const [suena, setSuena] = createSignal<Suena>(inicial.suena);
/** A voice asked in or out, waiting for its bar or on its way. */
const [cambia, setCambia] = createSignal<Partial<Record<VozId, "entra" | "sale">>>({});
const [deAPoco, setDeAPoco] = createSignal(false);
const [ultima, setUltima] = createSignal<Id | null>(null);
const [tocadas, setTocadas] = createSignal<string[]>([]);
/** A knob is being turned, or was a moment ago. */
const [girando, setGirando] = createSignal(false);
const [puedeDeshacer, setPuedeDeshacer] = createSignal(false);
const [teclado, setTeclado] = createSignal<string | null>(null);
const [aviso, setAviso] = createSignal("");
const [ccNuevo, setCcNuevo] = createSignal<number | null>(null);
/** How the keys answer the hand: under 1 a light touch is already loud. */
const [curva, setCurvaSenal] = createSignal<number>(leer<number>(CURVA) ?? 1);
const [respuesta, setRespuesta] = createSignal<(Respuesta & { voz: Editable }) | null>(null);
const [pidiendo, setPidiendo] = createSignal(false);
const [guardados, setGuardados] = createSignal<string[]>([]);
/** The dev server is there: a page only built can neither keep nor ask. */
const [hayServidor, setHayServidor] = createSignal(false);

export {
  aviso,
  cambia,
  ccNuevo,
  curva,
  deAPoco,
  elegidaVoz,
  estado,
  falla,
  girando,
  guardados,
  hayServidor,
  manual,
  mesa,
  notas,
  patrones,
  pidiendo,
  posicion,
  puedeDeshacer,
  respuesta,
  setDeAPoco,
  sola,
  suena,
  teclado,
  tocando,
  ultima,
};

const actual = () => mesa()[elegidaVoz()];
export const sonido = () => actual().sonido;
export const conexiones = () => actual().conexiones;
export const elegida = () => actual().elegida;
export const opciones = () => variantes(actual().base, actual().vuelta);
export const yaTocada = (id: Id) => tocadas().includes(`${elegidaVoz()} ${id}`);
export const esOriginal = () =>
  iguales(sonido(), voz(elegidaVoz()).original) &&
  JSON.stringify(conexiones()) === JSON.stringify(voz(elegidaVoz()).conexiones);

// ── The engine ──────────────────────────────────────────────────────

let contexto: AudioContext | null = null;
let motor: Tatum | null = null;
let arrancando: Promise<void> | null = null;
/** What the engine was last told, so a change is sent once. */
let paginaEn: Editable = "pum";
let forma = porVoz<Conexion[]>(() => []);
let niveles = porVoz(() => 1);
/** How far in a fade has each voice, 0 to 1. */
let fundido = porVoz(() => 1);
let calladas = porVoz(() => false);
let adentro = porVoz(() => true);
/** A play or a pause on its way: a second click waits for nothing. */
let cambiando = false;

const todasLasConexiones = () =>
  porVoz((id) => (esEditable(id) ? mesa()[id].conexiones : [])) as Record<VozId, Conexion[]>;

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
    forma = todasLasConexiones();
    const r = await t.text(textoVivo(PARTES, forma));
    if (!r.ok) throw new Error((r.errors ?? []).map((e) => `línea ${e.line}: ${e.msg}`).join(" · ") || r.error);
    const p = await Promise.all(VOCES.map((v) => t.patternGet(v.id)));
    setPatrones(p.filter((a) => a.ok).map((a) => a.pattern));
    // What is heard is late by the output's latency; the screen waits for it.
    t.on("position", (q) => {
      enCompas(q);
      const tarde = ((t.context.outputLatency || 0) + (t.context.baseLatency || 0)) * 1000;
      if (tarde < 5) setPosicion(q);
      else setTimeout(() => setPosicion(q), tarde);
    });
    paginaEn = "pum";
    niveles = porVoz(() => 1);
    fundido = porVoz(() => 1);
    calladas = porVoz(() => false);
    adentro = porVoz(() => true);
    motor = t;
    for (const id of EDITABLES) mandarVoz(id);
    for (const v of VOCES) if (!suena()[v.id]) pasar(v.id);
    void t.scene(elegidaVoz());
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

const pad = (n: number) => void motor?.midi([0x99, n, 100]);

/**
 * The engine's levels and lines made what the state asks for. Paused, and out
 * of a solo, are a level at nothing and not a mute: the engine's mute is the
 * same switch as the pad that puts a voice in and out on the bar.
 */
function acomodar(): void {
  if (!motor) return;
  for (const { id } of VOCES) {
    const nivel = !tocando() || (sola() && id !== elegidaVoz()) ? 0 : fundido[id];
    if (nivel !== niveles[id]) {
      niveles[id] = nivel;
      void motor.knob(CC_NIVEL(id), limitar(nivel * MAX));
    }
    // The line would play over the hand: it steps aside while there is one.
    const callada = manual() && id === elegidaVoz();
    if (callada !== calladas[id]) {
      calladas[id] = callada;
      pad(PAD_CALLA(id));
    }
  }
}

/** Play from the first beat, or pause: the engine goes on, for the keys. */
export async function tocar(): Promise<void> {
  if (cambiando) return;
  cambiando = true;
  try {
    await despertar();
    if (!motor) return;
    // Stopped both ways, so that no tail nor held note outlives the pause.
    await motor.stop();
    // Stopping drops what waited for its bar, though the engine counts it as
    // done. Stopped, a pad acts at once: there and back leaves it as counted.
    for (const { id } of VOCES) {
      pad(PAD_ENTRA(id));
      pad(PAD_ENTRA(id));
    }
    terminarCambios();
    setTocando(!tocando());
    setManual(false);
    acomodar();
    await motor.start();
  } finally {
    cambiando = false;
  }
}

export function alternarSola(): void {
  setSola(!sola());
  acomodar();
}

/** The page of knobs the engine listens on. */
function pagina(id: Editable): void {
  if (paginaEn === id) return;
  paginaEn = id;
  void motor?.voice(id);
}

function mandarPerilla(id: Editable, p: Id): void {
  pagina(id);
  void motor?.knob(perilla(p).cc, limitar(mesa()[id].sonido[p]));
}

function mandarConexion(id: Editable, c: Conexion): void {
  pagina(id);
  void motor?.knob(CC_CONEXION + c.id, limitar(c.cuanto));
}

function mandarVoz(id: Editable): void {
  for (const p of PERILLAS) mandarPerilla(id, p.id);
  for (const c of mesa()[id].conexiones) mandarConexion(id, c);
}

export function elegirVoz(id: Editable): void {
  if (id === elegidaVoz()) return;
  cerrarGesto();
  for (const clave of [...apretadas.keys()]) soltarClave(clave);
  clearTimeout(vuelve);
  setManual(false);
  setElegidaVoz(id);
  setUltima(null);
  setRespuesta(null);
  void motor?.scene(id);
  acomodar();
}

// ── The sound, and the way back ─────────────────────────────────────

interface Foto {
  voz: Editable;
  mesa: Mesa;
}
const historia: Foto[] = [];
/** Until when a movement is still the same gesture; 0 with none. */
let gesto = 0;
let cierre: ReturnType<typeof setTimeout> | undefined;

function foto(): void {
  historia.push({ voz: elegidaVoz(), mesa: mesa() });
  if (historia.length > 200) historia.shift();
  setPuedeDeshacer(true);
}

const recordar = () =>
  anotar(GUARDADO, estadoParaGuardar());
const estadoParaGuardar = () => ({
  mesa: Object.fromEntries(
    EDITABLES.map((id) => [id, { sonido: mesa()[id].sonido, conexiones: mesa()[id].conexiones }]),
  ),
  suena: suena(),
});

/** The table as asked: only what differs goes to the engine. */
function poner(m: Mesa): void {
  const antes = mesa();
  setMesa(m);
  recordar();
  if (!motor) return;
  const distinta = EDITABLES.some((id) => !mismaForma(forma[id], m[id].conexiones));
  if (distinta) {
    forma = todasLasConexiones();
    void motor.text(textoVivo(PARTES, forma)).then((r) => {
      if (!r.ok) setAviso("No pude armar esa conexión");
    });
  }
  // A new source starts from the last value of each controller, whichever
  // voice it was sent to: every voice says where its own are.
  if (distinta) {
    for (const id of EDITABLES) mandarVoz(id);
    return;
  }
  for (const id of EDITABLES) {
    for (const p of IDS)
      if (limitar(antes[id].sonido[p]) !== limitar(m[id].sonido[p])) mandarPerilla(id, p);
    for (const c of m[id].conexiones) {
      const era = antes[id].conexiones.find((x) => x.id === c.id);
      if (!era || limitar(era.cuanto) !== limitar(c.cuanto)) mandarConexion(id, c);
    }
  }
}

const ponerVoz = (cambios: Partial<EstadoVoz>, id = elegidaVoz()) =>
  poner({ ...mesa(), [id]: { ...mesa()[id], ...cambios } });

/** A movement of the hand: the first of a gesture is where the undo goes back. */
function mover(): void {
  const ahora = performance.now();
  if (ahora > gesto) {
    // The last gesture's end may still be waiting for its timer.
    cerrarGesto();
    foto();
  }
  gesto = ahora + GESTO_MS;
  setGirando(true);
  // The four variants start from where the hand left it, once it rests.
  clearTimeout(cierre);
  cierre = setTimeout(cerrarGesto, GESTO_MS);
}

function cerrarGesto(): void {
  clearTimeout(cierre);
  if (gesto && elegida() < 0) ponerVoz({ base: sonido() });
  gesto = 0;
  setGirando(false);
}

/** A knob, from the mouse, the arrows or the keyboard's own. */
export function girar(id: Id, valor: number): void {
  const v = Math.max(0, Math.min(MAX, valor));
  setUltima(id);
  if (v === sonido()[id]) return;
  mover();
  ponerVoz({ sonido: { ...sonido(), [id]: v }, elegida: -1 });
  if (!yaTocada(id)) setTocadas([...tocadas(), `${elegidaVoz()} ${id}`]);
}

/** A variant; the one that is on, again, goes back to before it. */
export function elegir(i: number): void {
  cerrarGesto();
  const v = opciones()[i];
  if (!v) return;
  foto();
  const volver = elegida() === i;
  ponerVoz({ sonido: volver ? actual().base : v.sonido, elegida: volver ? -1 : i });
  setUltima(null);
}

export function otrasCuatro(): void {
  cerrarGesto();
  ponerVoz({ base: sonido(), elegida: -1, vuelta: actual().vuelta + 1 });
}

export function volverAlOriginal(): void {
  cerrarGesto();
  if (esOriginal()) return;
  foto();
  ponerVoz(nueva(elegidaVoz()));
  setUltima(null);
}

export function deshacer(): void {
  clearTimeout(cierre);
  gesto = 0;
  setGirando(false);
  const f = historia.pop();
  if (!f) return;
  elegirVoz(f.voz);
  poner(f.mesa);
  setUltima(null);
  setPuedeDeshacer(historia.length > 0);
}

// ── What moves what ─────────────────────────────────────────────────

export const controlesLibres = () =>
  CONTROLES.map((c) => c.cc).filter((cc) => !conexiones().some((c) => c.control === cc));

export function conectarCon(fuente: Conexion["fuente"], destino: Conexion["destino"]): void {
  cerrarGesto();
  const id = [...Array(MAX_CONEXIONES).keys()].find((i) => !conexiones().some((c) => c.id === i));
  if (id === undefined) return;
  foto();
  const control = controlesLibres()[0] ?? null;
  ponerVoz({ conexiones: [...conexiones(), { id, fuente, destino, cuanto: 0, control }] });
}

export function cambiarConexion(id: number, cambios: Partial<Omit<Conexion, "id">>): void {
  if (cambios.cuanto !== undefined) mover();
  else {
    cerrarGesto();
    foto();
  }
  ponerVoz({
    conexiones: conexiones().map((c) => {
      if (c.id === id) return { ...c, ...cambios };
      // One control, one connection: the last asked keeps it.
      return cambios.control != null && c.control === cambios.control ? { ...c, control: null } : c;
    }),
  });
}

export function quitarConexion(id: number): void {
  cerrarGesto();
  foto();
  ponerVoz({ conexiones: conexiones().filter((c) => c.id !== id) });
}

// ── In and out, on the bar ──────────────────────────────────────────

/** Fades on their way: the level goes from and to, over so many steps. */
const fundidos = new Map<VozId, { desde: number; pasos: number; entra: boolean }>();
let compasVisto = -1;

/** The pad that puts a voice in or out, on the next bar line. */
function pasar(id: VozId): void {
  adentro[id] = !adentro[id];
  pad(PAD_ENTRA(id));
}

function nivelDe(id: VozId, v: number): void {
  fundido[id] = v;
  acomodar();
}

export function alternar(id: VozId): void {
  const entra = !suena()[id];
  setSuena({ ...suena(), [id]: entra });
  recordar();
  if (!motor) return;
  const f = fundidos.get(id);
  if (f) {
    // Turned around half way: from where it is.
    const ya = Math.min(1, Math.max(0, (pasoTotal - f.desde) / f.pasos));
    fundidos.set(id, { desde: pasoTotal - (1 - ya) * f.pasos, pasos: f.pasos, entra });
    setCambia({ ...cambia(), [id]: entra ? "entra" : "sale" });
    return;
  }
  if (tocando() && deAPoco()) {
    // From the next bar, and out of the engine only once it is down.
    const desde = (Math.floor(pasoTotal / 16) + 1) * 16;
    if (entra) {
      nivelDe(id, 0);
      if (!adentro[id]) pasar(id);
    }
    fundidos.set(id, { desde, pasos: 16 * COMPASES_DE_A_POCO, entra });
    setCambia({ ...cambia(), [id]: entra ? "entra" : "sale" });
    return;
  }
  if (adentro[id] !== entra) pasar(id);
  // The first quarter of a bar still counts as its line: it is in already.
  if (tocando() && pasoTotal % 16 >= 4 && !cambia()[id]) setCambia({ ...cambia(), [id]: entra ? "entra" : "sale" });
  else setCambia({ ...cambia(), [id]: undefined });
}

let pasoTotal = 0;
function enCompas(q: Position): void {
  // `step` is the next one: the one sounding is before it.
  pasoTotal = Math.max(0, q.step - 1);
  const compas = Math.floor(pasoTotal / 16);
  if (compas !== compasVisto) {
    compasVisto = compas;
    const quedan = Object.fromEntries(Object.entries(cambia()).filter(([id]) => fundidos.has(id as VozId)));
    if (Object.values(cambia()).some(Boolean)) setCambia(quedan);
  }
  for (const [id, f] of fundidos) {
    const x = Math.min(1, Math.max(0, (pasoTotal - f.desde) / f.pasos));
    nivelDe(id, f.entra ? x : 1 - x);
    if (x < 1) continue;
    fundidos.delete(id);
    setCambia({ ...cambia(), [id]: undefined });
    if (!f.entra) sacarYReponer(id);
  }
}

/** Down to nothing: out of the engine, and its level back for next time. */
function sacarYReponer(id: VozId): void {
  if (adentro[id]) pasar(id);
  const compas = compasVisto;
  const quitar = setInterval(() => {
    if (compasVisto === compas && motor && tocando()) return;
    clearInterval(quitar);
    if (!fundidos.has(id)) nivelDe(id, 1);
  }, 100);
}

/** Play and pause start from what was asked, with nothing on its way. */
function terminarCambios(): void {
  for (const [id] of fundidos) {
    if (adentro[id] !== suena()[id]) pasar(id);
    nivelDe(id, 1);
  }
  fundidos.clear();
  setCambia({});
}

// ── The keys ────────────────────────────────────────────────────────

const PRIMERA = 36;
const ULTIMA = 108;
let vuelve: ReturnType<typeof setTimeout> | undefined;
/** Held notes by who holds them (`<input id> <key>`), with what each sounds. */
const apretadas = new Map<string, number>();

export const escala = () => patrones()[0]?.scale ?? { root: 6, intervals: [0, 1, 3, 5, 7, 8, 10] };

export function setCurva(v: number): void {
  setCurvaSenal(v);
  anotar(CURVA, v);
}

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
  if (tocando() && !manual()) {
    setManual(true);
    acomodar();
  }
  apretadas.set(`${quien} ${nota}`, n);
  mostrarNotas();
  const f = quien === "pantalla" ? fuerza : 127 * (fuerza / 127) ** curva();
  void motor.midi([0x90, n, Math.max(1, limitar(f))]);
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

/** Controllers a hand learned, over the eight of every voice. */
const aprendidos: Record<number, Id> = leer<Record<number, Id>>(MAPA) ?? {};
const metal = new Map<number, number>();
const NO_ES = (cc: number) => cc === 1 || cc === 11 || cc === 64 || cc >= 120 || cc === 0 || cc === 32;
/** Pads 1 to 4 pick a variant; 5 to 8 and the next bank put voices in and out. */
const PAD_VARIANTE = 36;

function mensaje(datos: ArrayLike<number>, quien: string): void {
  const [estadoMidi, a, b] = [datos[0], datos[1], datos[2]];
  const tipo = estadoMidi & 0xf0;
  const esPad = (estadoMidi & 0x0f) === 9;
  if (tipo === 0xb0) return control(a, b);
  if (tipo !== 0x90 && tipo !== 0x80) return;
  if (esPad) {
    if (tipo === 0x90 && b > 0) golpePad(a);
    return;
  }
  if (tipo === 0x90 && b > 0) apretar(a, b, quien);
  else soltar(a, quien);
}

function golpePad(n: number): void {
  if (n >= PAD_VARIANTE && n < PAD_VARIANTE + 4) elegir(n - PAD_VARIANTE);
  else if (n >= PAD_VOZ && n < PAD_VOZ + VOCES.length) alternar(VOCES[n - PAD_VOZ].id);
  else setAviso("Ese pad no tiene nada");
}

function control(cc: number, valor: number): void {
  const antes = metal.get(cc);
  metal.set(cc, valor);
  const id = aprendidos[cc] ?? PERILLAS.find((p) => p.cc === cc)?.id;
  if (id) {
    setAviso("");
    girar(id, seguir(sonido()[id], antes, valor));
    return;
  }
  const c = conexiones().find((x) => x.control === cc);
  const nombre = CONTROLES.find((x) => x.cc === cc)?.nombre;
  if (c) {
    setAviso("");
    const v = seguir(c.cuanto, antes, valor);
    if (v !== c.cuanto) cambiarConexion(c.id, { cuanto: v });
  } else if (nombre) setAviso(`${nombre}: libre. Se usa en Conexiones.`);
  else if (!NO_ES(cc)) setCcNuevo(cc);
}

/** The control that moved and was nobody's, put on a knob of the screen. */
export function aprender(id: Id | null): void {
  const cc = ccNuevo();
  if (cc === null) return;
  if (id) {
    aprendidos[cc] = id;
    anotar(MAPA, aprendidos);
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
    const revisarPuertos = () => {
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
      revisarPuertos();
    };
    revisarPuertos();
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

// ── Kept, and asked for ─────────────────────────────────────────────

async function api<T>(camino: string, x?: unknown): Promise<T> {
  const r = await fetch(
    `/api/${camino}`,
    x === undefined
      ? undefined
      : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(x) },
  );
  const y = (await r.json()) as T & { error?: string };
  if (!r.ok) throw new Error(y.error ?? "no contestó");
  return y;
}

export async function buscarServidor(): Promise<void> {
  try {
    setGuardados((await api<{ guardados: string[] }>("guardados")).guardados);
    setHayServidor(true);
  } catch {
    setHayServidor(false);
  }
}

/** The whole loop as a rig that plays by itself, in a new file. */
export async function guardar(): Promise<void> {
  await despertar();
  if (!motor) return;
  try {
    const t = motor;
    const lecturas = {} as Record<Editable, string[]>;
    for (const id of EDITABLES) {
      pagina(id);
      const rs = await Promise.all(PERILLAS.map((p) => t.knob(p.cc, limitar(mesa()[id].sonido[p.id]))));
      lecturas[id] = rs.flatMap((r) => r.readings);
    }
    const texto = textoGuardado(PARTES, todasLasConexiones(), lecturas, suena(), estadoParaGuardar());
    const r = await api<{ nombre: string; guardados: string[] }>("guardar", { nombre: NOMBRE, texto });
    setGuardados(r.guardados);
    setAviso(`Guardado: ${r.nombre}`);
  } catch (e) {
    setAviso(`No pude guardar. ${e instanceof Error ? e.message : ""}`);
  }
}

export async function abrir(nombre: string): Promise<void> {
  try {
    const { texto } = await api<{ texto: string }>(`abrir?nombre=${encodeURIComponent(nombre)}`);
    const estado = estadoDe(texto);
    if (!estado) throw new Error("No es un guardado del designer.");
    const g = desdeGuardado(estado);
    cerrarGesto();
    foto();
    poner(g.mesa);
    for (const { id } of VOCES) if (suena()[id] !== g.suena[id]) alternar(id);
    setUltima(null);
    setAviso(`Abierto: ${nombre}`);
  } catch (e) {
    setAviso(`No pude abrirlo. ${e instanceof Error ? e.message : ""}`);
  }
}

let turno = 0;
export async function pedir(pedido: string): Promise<void> {
  if (!pedido.trim()) return;
  cerrarGesto();
  const este = ++turno;
  const id = elegidaVoz();
  const solo = leerSolo(pedido);
  if (solo) {
    setRespuesta({ ...solo, voz: id });
    setPidiendo(false);
    return;
  }
  setPidiendo(true);
  setRespuesta(null);
  try {
    const ahora = {
      perillas: Object.fromEntries(IDS.map((p) => [p, limitar(sonido()[p])])),
      conexiones: conexiones().map((c) => ({
        fuente: c.fuente,
        destino: c.destino,
        cuanto: Math.round((c.cuanto / MAX) * 100),
      })),
    };
    const r = revisar(await api<unknown>("pedir", { voz: voz(id).nombre, ahora, pedido }));
    if (este === turno && id === elegidaVoz()) setRespuesta({ ...r, voz: id });
  } catch (e) {
    if (este === turno)
      setRespuesta({ resumen: `No pude pedirlo. ${e instanceof Error ? e.message : ""}`, propuestas: [], voz: id });
  } finally {
    if (este === turno) setPidiendo(false);
  }
}

/** Where the asked change started, so that each proposal is of the same sound. */
let antesDelPedido: { de: Respuesta; estado: EstadoVoz } | null = null;
export function usarPropuesta(p: Propuesta): void {
  const r = respuesta();
  if (!r || r.voz !== elegidaVoz()) return;
  cerrarGesto();
  if (antesDelPedido?.de !== r) antesDelPedido = { de: r, estado: actual() };
  foto();
  const e = antesDelPedido.estado;
  const { sonido: s, conexiones: cs } = aplicar(
    e.sonido,
    e.conexiones,
    p,
    CONTROLES.map((c) => c.cc),
  );
  ponerVoz({ sonido: s, conexiones: cs, base: s, elegida: -1 });
  setUltima(null);
}
