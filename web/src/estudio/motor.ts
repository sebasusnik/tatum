// The studio's state: a song's text, where one is looking, and the engine
// that plays it. The text is the only truth; the screen reads it and every
// change is a change to it, taken by the engine or not at all.

import { batch, createEffect, createMemo, createRoot, createSignal, untrack } from "solid-js";
import { Tatum, type Answer, type Catalog, type Position } from "@tatum/engine";
import { aplicar, type Cambio } from "./archivo";
import { entender, type Parte } from "./cancion";
import { CROMATICA, type Escalera } from "./notas";

const VACIA = `tempo 124
scale F# phrygian
instrument golpe {
  kick(F#1) as cuerpo
  cuerpo > out
}
pattern cuatro { x - - -  x - - -  x - - -  x - - - }
track kick { play cuatro using golpe level 0.9 }
scene inicio {
  track kick { play cuatro using golpe }
}
arrange { inicio x8 }
`;

const ESCALAS: Record<string, number[]> = {
  major: [0, 2, 4, 5, 7, 9, 11], ionian: [0, 2, 4, 5, 7, 9, 11], minor: [0, 2, 3, 5, 7, 8, 10], aeolian: [0, 2, 3, 5, 7, 8, 10],
  dorian: [0, 2, 3, 5, 7, 9, 10], phrygian: [0, 1, 3, 5, 7, 8, 10], lydian: [0, 2, 4, 6, 7, 9, 11], mixolydian: [0, 2, 4, 5, 7, 9, 10],
  locrian: [0, 1, 3, 5, 6, 8, 10], harmonic_minor: [0, 2, 3, 5, 7, 8, 11], phrygian_dominant: [0, 1, 4, 5, 7, 8, 10],
  hungarian_minor: [0, 2, 3, 6, 7, 8, 11], double_harmonic: [0, 1, 4, 5, 7, 8, 11],
};

// ── What the screen reads ───────────────────────────────────────────

export type Estado = "dormido" | "cargando" | "listo" | "error";
const [catalogo, setCatalogo] = createSignal<Catalog | null>(null);
const [nombre, setNombre] = createSignal("");
const [ejemplo, setEjemplo] = createSignal(false);
const [texto, setTexto] = createSignal(VACIA);
const [estado, setEstado] = createSignal<Estado>("dormido");
const [falla, setFalla] = createSignal("");
const [tocando, setTocando] = createSignal(false);
const [vuelta, setVuelta] = createSignal<[number, number] | null>(null);
const [posicion, setPosicion] = createSignal<Position | null>(null);
/** Where play starts when nothing plays. */
const [cabezal, setCabezal] = createSignal(0);
const [aviso, setAviso] = createSignal<{ t: string; malo?: boolean } | null>(null);
const [guardado, setGuardado] = createSignal<"si" | "guardando" | "no">("si");
const [listas, setListas] = createSignal<{ mias: string[]; ejemplos: string[] }>({ mias: [], ejemplos: [] });
const [relieve, setRelieve] = createSignal<Relieve | null>(null);
const [midiendo, setMidiendo] = createSignal(false);
const [calladas, setCalladas] = createSignal<ReadonlySet<string>>(new Set());
const [solas, setSolas] = createSignal<ReadonlySet<string>>(new Set());
const [pasados, setPasados] = createSignal<Paso[]>([]);
const [futuros, setFuturos] = createSignal<Paso[]>([]);

export {
  aviso, cabezal, calladas, catalogo, ejemplo, estado, falla, guardado, listas, midiendo, nombre, pasados, posicion,
  relieve, setAviso, solas, texto, tocando, vuelta, futuros,
};
export const cancion = createRoot(() => createMemo(() => entender(texto(), catalogo())));
/** The song's scale, for the patterns written in its degrees. */
export const escalera = createRoot(() => createMemo<Escalera>(() => escalaDicha(cancion().a.ajustes.findLast((o) => o.clave === "scale")?.valores.map((v) => v.t))));
function escalaDicha(p?: string[]): Escalera {
  const r = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 }[p?.[0]?.[0] ?? ""];
  const i = ESCALAS[p?.[1] ?? "major"];
  if (r === undefined || !i) return CROMATICA;
  return { root: (r + (p![0][1] === "#" ? 1 : p![0][1] === "b" ? 11 : 0)) % 12, intervals: i };
}

/** The song measured: the gain it plays at, and each voice bar by bar. */
export interface Relieve {
  huella: string;
  gain: number;
  mix: number[];
  tracks: Record<string, { level: number[]; bands: number[][] }>;
}
interface Paso {
  que: string;
  antes: string;
  despues: string;
}

/** The bar that sounds, with its fraction, or where it would start. */
export const compas = () => (tocando() || posicion() ? Math.max(0, ((posicion()?.step ?? 0) - 1) / 16) : cabezal());

// ── The worker ──────────────────────────────────────────────────────

function obrero() {
  const w = new Worker(new URL("./taller.ts", import.meta.url), { type: "module" });
  const esperan = new Map<number, (r: Answer) => void>();
  let n = 0;
  w.onmessage = (e: MessageEvent<{ id: number; respuesta: string }>) => {
    esperan.get(e.data.id)?.(JSON.parse(e.data.respuesta) as Answer);
    esperan.delete(e.data.id);
  };
  return {
    pedir<T extends Answer>(m: Record<string, unknown>): Promise<T> {
      return new Promise((bien) => {
        esperan.set(++n, (r) => bien(r as T));
        w.postMessage({ id: n, mensaje: JSON.stringify(m) });
      });
    },
    cortar: () => w.terminate(),
  };
}
const taller = obrero();
type Revisado = Answer & { errors?: { line: number; msg: string }[] };
const quejas = (r: Revisado) => (r.errors ?? []).map((e) => (e.line ? `línea ${e.line}: ${e.msg}` : e.msg)).slice(0, 2).join(" · ") || r.error || "el motor no lo toma";

// ── The engine that sounds ──────────────────────────────────────────

let motor: Tatum | null = null;
let arrancando: Promise<void> | null = null;
let ganancia = 0.7;
/** The song's texts go to it one at a time, and only the last one waiting. */
let pendiente: string | null = null;
let enviando = false;

async function mandar(t: string): Promise<void> {
  pendiente = t;
  if (enviando || !motor) return;
  enviando = true;
  while (pendiente !== null) {
    const x: string = pendiente;
    pendiente = null;
    const r = (await motor.text(x)) as Revisado;
    if (!r.ok) setAviso({ t: quejas(r), malo: true });
    parado = null;
  }
  enviando = false;
}

/** Needs a gesture: a browser opens the sound only to a click. */
export function despertar(): Promise<void> {
  if (motor?.context.state === "suspended") void motor.context.resume();
  arrancando ??= (async () => {
    setEstado("cargando");
    const t = await Tatum.create({
      context: new AudioContext({ sampleRate: 44100, latencyHint: "interactive" }),
      wasmUrl: new URL("/engine/pkg/tatum_wasm_bg.wasm", location.href),
      processorUrl: new URL("/engine/src/tatum-processor.js", location.href),
    });
    await t.outputGain(ganancia);
    t.on("position", (q) => {
      if (sujetos.size) soltarLlegados(Math.floor((q.step - 1) / 16));
      // What is heard is late by the output's latency; the screen waits for it.
      const tarde = ((t.context.outputLatency || 0) + (t.context.baseLatency || 0)) * 1000;
      setTimeout(() => tocando() && setPosicion(q), tarde);
    });
    motor = t;
    await mandar(texto());
    setEstado("listo");
  })().catch((e: unknown) => {
    arrancando = null;
    motor = null;
    setFalla(e instanceof Error ? e.message : String(e));
    setEstado("error");
  });
  return arrancando;
}
export const elMotor = () => motor;

export async function tocar(desde = Math.floor(cabezal())): Promise<void> {
  await despertar();
  if (!motor) return;
  const v = vuelta();
  await (v ? motor.loop(v[0], v[1]) : motor.loop());
  parado = null;
  await motor.seek(desde);
  await motor.start();
  setTocando(true);
}
/** Whether a voice is heard with its part round and round, or as the song goes on. */
const [repite, setRepite] = createSignal(true);
export { repite };
/** The part that sounds now. */
export const suena = (): Parte | undefined => (tocando() ? cancion().partes.findLast((p) => p.desde <= compas()) : undefined);
export function repetir(si: boolean): void {
  setRepite(si);
  const q = parteDe();
  if (tocando()) darVueltas(si && q ? [q.desde, q.desde + q.compases] : null);
}
/** To another part, because one asked for it: at the next bar if it plays, and there it stays put if it does not. */
export function elegirParte(q: Parte): void {
  mirar({ parte: q.k, nodo: null });
  if (!tocando()) {
    setPosicion(null);
    return void setCabezal(q.desde);
  }
  if (vuelta()) {
    setVuelta([q.desde, q.desde + q.compases]);
    void motor?.loop(q.desde, q.desde + q.compases);
  }
  if (suena()?.k !== q.k) irA(q.desde, true);
}
/** Play what is looked at: inside a voice, its part; else from where one is. */
export function escuchar(): Promise<void> {
  const q = parteDe();
  if (foco().adentro && foco().voz && q) {
    const hasta = q.desde + q.compases;
    setVuelta(repite() ? [q.desde, hasta] : null);
    return tocar(cabezal() >= q.desde && cabezal() < hasta ? Math.floor(cabezal()) : q.desde);
  }
  return tocar();
}
export async function parar(): Promise<void> {
  if (!motor) return;
  setCabezal(Math.floor(compas()));
  setTocando(false);
  await motor.stop();
  setPosicion(null);
}
export function irA(bar: number, enLaLinea = false): void {
  const b = Math.max(0, Math.min(cancion().compases - 1, Math.floor(bar)));
  setCabezal(b);
  if (tocando()) void motor?.seek(b, enLaLinea);
}
export function darVueltas(v: [number, number] | null): void {
  setVuelta(v);
  if (motor) void (v ? motor.loop(v[0], v[1]) : motor.loop());
  if (v && (compas() < v[0] || compas() >= v[1])) irA(v[0]);
}

async function alternar(op: "mute" | "solo", voz: string): Promise<void> {
  await despertar();
  if (!motor) return;
  const [leer, poner] = op === "mute" ? [calladas, setCalladas] : [solas, setSolas];
  await motor.command({ op, track: voz });
  const s = new Set(leer());
  if (!s.delete(voz)) s.add(voz);
  poner(s);
}
export const callar = (voz: string) => alternar("mute", voz);
export const dejarSola = (voz: string) => alternar("solo", voz);

/** A value heard while the hand is on it; the text gets it when it lets go. */
export function oir(destino: string, valor: number): void {
  if (!motor) return;
  sujetos.set(destino, -1);
  void motor.put(destino, valor);
}
let teclas: Promise<void> = Promise.resolve();
/** A key on a voice; at no strength, let go. */
export function nota(voz: string, midi: number, fuerza: number): void {
  // In the order they were played: a key let go while the engine wakes is let go after it sounds.
  teclas = teclas.then(async () => {
    if (fuerza <= 0) return void motor?.note(voz, midi, 0);
    await despertar();
    if (!motor) return;
    const b = parteDe()?.desde ?? 0;
    if (!tocando() && parado !== b) {
      parado = b;
      await motor.stand(b);
    }
    void motor.note(voz, midi, fuerza);
  }).catch(() => {});
}
/** Where one began: what the list of changes is told against. */
const [textoPartida, setTextoPartida] = createSignal<string | null>(null);
export const partida = createRoot(() => createMemo(() => (textoPartida() === null ? null : entender(textoPartida()!, catalogo()))));
const PARTIDA = "tatum.partida.";
/** The mark put by hand, else the first version kept, else the song as it was opened. */
async function buscarPartida(n: string, t: string): Promise<void> {
  setTextoPartida(null);
  let base = t;
  try {
    const viejas = await api<{ cual: string }[]>(`versiones?nombre=${encodeURIComponent(n)}`);
    const marca = localStorage.getItem(PARTIDA + n);
    const cual = viejas.find((v) => v.cual === marca)?.cual ?? viejas.at(-1)?.cual;
    if (cual) base = (await api<{ texto: string }>(`version?nombre=${encodeURIComponent(n)}&cual=${cual}`)).texto;
  } catch {
    // Told against the song as it was opened.
  }
  if (nombre() === n) setTextoPartida(base);
}
export async function empezarDesdeAca(): Promise<void> {
  await guardar(true);
  if (guardado() !== "si") return;
  const n = nombre();
  const [ultima] = await api<{ cual: string }[]>(`versiones?nombre=${encodeURIComponent(n)}`);
  if (ultima) localStorage.setItem(PARTIDA + n, ultima.cual);
  setTextoPartida(texto());
}
/** The bar the engine stands at with the keys heard; null when it must be told again. */
let parado: number | null = null;
/** What a hand holds, and from which bar the text has it: `-1` while held. */
const sujetos = new Map<string, number>();
/** The hand is off: once the text that says it plays, the text says it. */
export function soltarOidos(): void {
  for (const [d, b] of sujetos) if (b < 0) sujetos.set(d, tocando() ? Math.floor(compas()) + 1 : 0);
  if (!tocando()) soltarLlegados(Infinity);
}
function soltarLlegados(bar: number): void {
  for (const [d, b] of sujetos)
    if (b >= 0 && (bar >= b || bar < b - 1)) {
      sujetos.delete(d);
      void motor?.letGo(d);
    }
}

// ── Changes ─────────────────────────────────────────────────────────

const JUNTOS_MS = 700;
let ultimoGesto = { que: "", en: 0 };
let turno: Promise<unknown> = Promise.resolve();

/**
 * One change: `hacer` says what to replace in the text as it is when its
 * turn comes. Refused with its reason, and nothing changed, when the engine
 * does not take the result.
 */
export function cambiar(que: string, hacer: (t: string) => Cambio[] | string): Promise<boolean> {
  const de = nombre();
  const esto = turno.then(async () => {
    // Asked for on a song that is no longer the one open.
    if (nombre() !== de) return false;
    const antes = texto();
    let despues: string;
    try {
      const x = hacer(antes);
      despues = typeof x === "string" ? x : aplicar(antes, x);
    } catch (e) {
      setAviso({ t: e instanceof Error ? e.message : String(e), malo: true });
      return false;
    }
    if (despues === antes) return false;
    const r = await taller.pedir<Revisado>({ op: "text", source: despues });
    if (!r.ok) {
      setAviso({ t: `No se puede: ${quejas(r)}`, malo: true });
      return false;
    }
    const ahora = performance.now();
    const sigue = ultimoGesto.que === que && ahora - ultimoGesto.en < JUNTOS_MS && pasados().length > 0;
    ultimoGesto = { que, en: ahora };
    batch(() => {
      setPasados(sigue ? [...pasados().slice(0, -1), { ...pasados().at(-1)!, despues }] : [...pasados().slice(-199), { que, antes, despues }]);
      setFuturos([]);
      setAviso(null);
      poner(despues);
    });
    return true;
  });
  turno = esto.catch(() => {});
  return esto;
}
/** Another text heard in place of the song's, which stays as it is. */
const [probando, setProbando] = createSignal<{ que: string; texto: string } | null>(null);
export { probando };
export function probar(p: { que: string; texto: string } | null): void {
  if (!p && !probando()) return;
  setProbando(p);
  void despertar().then(() => mandar(p?.texto ?? texto()));
}
/** What the engine says of a text, without taking it. Null when it is fine. */
export async function objeciones(t: string): Promise<string | null> {
  const r = await taller.pedir<Revisado>({ op: "text", source: t });
  return r.ok ? null : quejas(r);
}
function poner(t: string): void {
  setProbando(null);
  setTexto(t);
  void mandar(t);
  anotarGuardado();
  volverAMedir();
}
export function deshacer(): void {
  turno = turno.then(() => {
    const p = pasados().at(-1);
    if (!p) return;
    batch(() => {
      setPasados(pasados().slice(0, -1));
      setFuturos([...futuros(), p]);
      setAviso({ t: `Deshecho: ${p.que}` });
      ultimoGesto.que = "";
      poner(p.antes);
    });
  });
}
export function rehacer(): void {
  turno = turno.then(() => {
    const p = futuros().at(-1);
    if (!p) return;
    batch(() => {
      setFuturos(futuros().slice(0, -1));
      setPasados([...pasados(), p]);
      setAviso({ t: `Rehecho: ${p.que}` });
      ultimoGesto.que = "";
      poner(p.despues);
    });
  });
}

// ── How loud each voice is ──────────────────────────────────────────

const RELIEVE = "tatum.relieve.";
let medidor: ReturnType<typeof obrero> | null = null;
let espera: ReturnType<typeof setTimeout> | undefined;

function corta(t: string): string {
  let h = 5381;
  for (let i = 0; i < t.length; i++) h = ((h * 33) ^ t.charCodeAt(i)) >>> 0;
  return `${h.toString(36)}.${t.length}`;
}
function volverAMedir(): void {
  clearTimeout(espera);
  // A long song takes half a minute: only once the hands are still.
  espera = setTimeout(() => void medir(), 5000);
}
async function medir(): Promise<void> {
  const t = texto();
  const huella = corta(t);
  if (relieve()?.huella === huella) return;
  const clave = RELIEVE + (nombre() || "nueva");
  try {
    const g = JSON.parse(localStorage.getItem(clave) ?? "null") as Relieve | null;
    if (g?.huella === huella) return tomar(g);
    if (g && !relieve()) tomar(g);
  } catch {
    // Not kept, or not readable: measured again.
  }
  medidor?.cortar();
  const w = (medidor = obrero());
  setMidiendo(true);
  const r = await w.pedir<Relieve & Answer>({ op: "survey", source: t });
  if (medidor !== w) return;
  w.cortar();
  medidor = null;
  setMidiendo(false);
  if (!r.ok) return;
  const nuevo: Relieve = { huella, gain: r.gain, mix: r.mix, tracks: r.tracks };
  tomar(nuevo);
  try {
    localStorage.setItem(clave, JSON.stringify(nuevo));
  } catch {
    // No room: it is measured again next time.
  }
}
function tomar(r: Relieve): void {
  const primera = relieve() === null;
  setRelieve(r);
  // The level a song plays at stays put while one works on it: a change is
  // heard against what was before, not against a new balance of the whole.
  if (primera) {
    ganancia = r.gain;
    void motor?.outputGain(r.gain).then(() => mandar(texto()));
  }
}

// ── Files ───────────────────────────────────────────────────────────

let huellaEnDisco: string | null = null;
let porGuardar: ReturnType<typeof setTimeout> | undefined;

class Fallo extends Error {
  codigo: number;
  constructor(t: string, codigo: number) {
    super(t);
    this.codigo = codigo;
  }
}
async function api<T>(camino: string, x?: unknown, signal?: AbortSignal): Promise<T> {
  const r = await fetch(`/api/${camino}`, x === undefined ? undefined : { signal, method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(x) });
  const y = (await r.json()) as T & { error?: string };
  if (!r.ok) throw new Fallo(y.error ?? "no contestó", r.status);
  return y;
}
export { api };

function anotarGuardado(): void {
  if (!nombre()) return;
  setGuardado("guardando");
  clearTimeout(porGuardar);
  porGuardar = setTimeout(() => void guardar(), 900);
}
const PENDIENTE = "tatum.pendiente";
/** What a page that closes had yet to write: too long to send while it goes, so it is left for the next to open. */
addEventListener("pagehide", () => {
  if (guardado() === "si" || !nombre() || ejemplo()) return;
  try {
    localStorage.setItem(PENDIENTE, JSON.stringify({ n: nombre(), texto: texto(), antes: huellaEnDisco }));
  } catch {
    // No room: the last second is lost.
  }
});
/** It, if the file is still the one it was a change of. */
function recogerPendiente(n: string, huella: string): string | null {
  try {
    const p = JSON.parse(localStorage.getItem(PENDIENTE) ?? "null") as { n: string; texto: string; antes: string } | null;
    if (p?.n !== n) return null;
    localStorage.removeItem(PENDIENTE);
    return p.antes === huella ? p.texto : null;
  } catch {
    return null;
  }
}
let guardando: Promise<unknown> = Promise.resolve();
/** One at a time: each is refused unless it knows what the one before left on disk. */
export function guardar(version = false): Promise<void> {
  clearTimeout(porGuardar);
  const esto = guardando.then(() => guardarAhora(version));
  guardando = esto.catch(() => {});
  return esto;
}
async function guardarAhora(version: boolean): Promise<void> {
  const n = nombre();
  if (!n) return;
  const t = texto();
  type Hecho = { huella: string; mias: string[]; ejemplos: string[] };
  // An example is not one's own: the first change makes a copy of it.
  const mandarA = (nombre: string, antes: string | null) => api<Hecho>("cancion", { nombre, texto: t, antes, version });
  try {
    let en = n;
    let r: Hecho;
    try {
      r = await mandarA(n, ejemplo() ? null : huellaEnDisco);
    } catch (e) {
      if (!(e instanceof Fallo) || e.codigo !== 409) throw e;
      // Another program wrote the file: neither is lost, this one goes beside it.
      const l = await api<{ mias: string[] }>("canciones");
      for (let i = 2; l.mias.includes(en); i++) en = `${n}_${i}`;
      r = await mandarA(en, null);
      setAviso({ t: `${n} cambió por afuera: lo tuyo quedó en ${en}`, malo: true });
    }
    huellaEnDisco = r.huella;
    batch(() => {
      setNombre(en);
      setListas(r);
      setEjemplo(false);
      if (texto() === t) setGuardado("si");
    });
    recordar(en, false);
    if (version && en === n) setAviso({ t: "Versión guardada" });
  } catch (e) {
    setGuardado("no");
    setAviso({ t: `No se guardó: ${e instanceof Error ? e.message : e}`, malo: true });
  }
}
function recordar(n: string, deEjemplo: boolean): void {
  try {
    localStorage.setItem("tatum.estudio.abierta", JSON.stringify({ n, deEjemplo }));
  } catch {
    // It opens the first one next time.
  }
}
/** The song kept, then rendered whole to a WAV beside the songs. */
const [exportando, setExportando] = createSignal(false);
export { exportando };
export async function exportar(): Promise<void> {
  if (exportando()) return;
  setExportando(true);
  try {
    await guardar(true);
    if (guardado() !== "si") return;
    const r = await api<{ archivo: string }>("exportar", { nombre: nombre() });
    setAviso({ t: `Exportada en ${r.archivo}` });
  } catch (e) {
    setAviso({ t: `No se exportó: ${e instanceof Error ? e.message : e}`, malo: true });
  } finally {
    setExportando(false);
  }
}
export function abrir(n: string, deEjemplo = false): Promise<void> {
  // In its turn: a change being checked is of the song before.
  const esto = turno.then(() => abrirAhora(n, deEjemplo));
  turno = esto.catch(() => {});
  return esto;
}
async function abrirAhora(n: string, deEjemplo: boolean): Promise<void> {
  if (guardado() !== "si") await guardar();
  // What could not be kept is not thrown away: the song stays open.
  if (guardado() !== "si") return;
  const r = await api<{ texto: string; huella: string }>(`cancion?nombre=${encodeURIComponent(n)}${deEjemplo ? "&ejemplo" : ""}`);
  if (tocando()) await parar();
  medidor?.cortar();
  medidor = null;
  // A copy of an example must not land on a song of one's own.
  let propio = n;
  if (deEjemplo) for (let i = 2; listas().mias.includes(propio); i++) propio = `${n}_${i}`;
  batch(() => {
    setNombre(propio);
    setEjemplo(deEjemplo);
    setRelieve(null);
    setMidiendo(false);
    setPasados([]);
    setFuturos([]);
    setCabezal(0);
    setVuelta(null);
    setCalladas(new Set<string>());
    setSolas(new Set<string>());
    setGuardado("si");
    setAviso(null);
    setProbando(null);
    setTexto(r.texto);
  });
  huellaEnDisco = r.huella;
  recordar(n, deEjemplo);
  void buscarPartida(propio, r.texto);
  if (motor) {
    void motor.loop();
    await mandar(r.texto);
  }
  const quedo = deEjemplo ? null : recogerPendiente(propio, r.huella);
  if (quedo !== null && quedo !== r.texto) {
    setPasados([{ que: "lo último antes de recargar", antes: r.texto, despues: quedo }]);
    return poner(quedo);
  }
  void medir();
}
export async function nueva(n: string): Promise<void> {
  await api("cancion", { nombre: n, texto: VACIA, antes: null });
  setListas(await api("canciones"));
  await abrir(n);
}
export async function empezar(): Promise<void> {
  void taller.pedir<Catalog>({ op: "catalog" }).then(setCatalogo);
  try {
    const l = await api<{ mias: string[]; ejemplos: string[] }>("canciones");
    setListas(l);
    const antes = JSON.parse(localStorage.getItem("tatum.estudio.abierta") ?? "null") as { n: string; deEjemplo: boolean } | null;
    if (antes && (antes.deEjemplo ? l.ejemplos : l.mias).includes(antes.n)) await abrir(antes.n, antes.deEjemplo);
    else if (l.mias[0]) await abrir(l.mias[0]);
    else await abrir("dark_techno", true);
  } catch (e) {
    setAviso({ t: `No encuentro las canciones: ${e instanceof Error ? e.message : e}`, malo: true });
  }
}
export const listo = empezar;

// ── Where one is looking ────────────────────────────────────────────

export interface Foco {
  /** The part's place in the arrangement, when one is chosen. */
  parte: number | null;
  voz: string | null;
  /** Inside a voice: its notes, its sound, its effects. */
  adentro: boolean;
  /** `sonido.alias` or `voz.alias`: the node that is open. */
  nodo: string | null;
}
/** Which face of a voice is seen. */
export type Cara = "tocar" | "notas" | "dentro";
const [caraPuesta, setCara] = createSignal<Cara>("tocar");
export { setCara };
/** An open node is always seen where the nodes are. */
export const cara = (): Cara => (foco().nodo && foco().voz !== null ? "dentro" : caraPuesta());
const [foco, setFocoSenal] = createSignal<Foco>({ parte: null, voz: null, adentro: false, nodo: null });
export { foco };
// Inside a voice one sees the part one hears.
createRoot(() => {
  const k = createMemo(() => suena()?.k ?? null);
  createEffect(() => k() !== null && untrack(() => foco().adentro && foco().parte !== k() && mirar({ parte: k() })));
});
export const mirar = (f: Partial<Foco>) => setFocoSenal({ ...foco(), ...f });
export const parteElegida = (): Parte | null => cancion().partes.find((p) => p.k === foco().parte) ?? null;
/** The part being worked on: the chosen one, else the one that sounds. */
export const parteDe = (): Parte | undefined =>
  (foco().adentro ? suena() : undefined) ?? parteElegida() ?? cancion().partes.findLast((p) => p.desde <= compas()) ?? cancion().partes[0];

if (import.meta.env.DEV) Object.assign(window, { estudio: { catalogo, cambiar, texto, cancion, foco, mirar, relieve, compas, tocando, elMotor, guardado } });
