// The engine's names in the words one uses for what is heard. What has no
// word here goes by its own name: nothing is hidden for lack of one.

const PALABRAS: Record<string, string> = {
  scale: "escala", swing: "balanceo", cutoff: "filtro: por dónde corta", resonance: "filtro: silbido", cutoff_env: "filtro: mordida", edepth: "filtro: mordida",
  decay: "largo", attack: "entrada", release: "cola", sustain: "sostén", hold: "aguante", glide: "deslizar entre notas",
  osc1_wave: "onda 1", osc2_wave: "onda 2", osc3_wave: "onda 3", osc2_pitch: "afinación de la onda 2", osc3_pitch: "afinación de la onda 3",
  lfo_depth: "vaivén: cuánto", lfo_rate: "vaivén: velocidad", lfo_target: "vaivén: qué mueve", lfo_waveform: "vaivén: forma", lfo_sync: "vaivén: a tempo",
  vibrato_depth: "vibrato: cuánto", vibrato_rate: "vibrato: velocidad", vel_env: "la fuerza abre el filtro", keytrack: "las agudas abren el filtro", analog: "imperfección",
  level: "nivel", pan: "lado", gate: "largo de cada nota", velocity: "fuerza general", mod_index: "metal", feedback: "repeticiones",
  reverb_send: "a la sala", delay_send: "al eco", sidechain: "se agacha con el bombo", wet: "cuánto entra", mix: "mezcla", drive: "empuje",
  morph: "tipo de filtro", size: "tamaño", damp: "se apaga", low: "graves", wow: "vaivén lento de cinta", flutter: "temblor de cinta", hiss: "soplido",
  predelay: "aire antes", air: "aire", grain: "grano", mod: "movimiento", offset: "fuera de grilla", bits: "bits", rate: "velocidad",
  threshold: "desde dónde aprieta", ratio: "cuánto aprieta", makeup: "volumen de vuelta", freq: "frecuencia", gain: "ganancia", q: "ancho",
  amount: "cuánto", depth: "cuánto", stages: "etapas", spread: "abanico", density: "cuántos por segundo", jitter: "irregularidad",
  pitch: "afinación", width: "ancho del pulso", pitch_env: "caída de tono", pitch_decay: "caída: tiempo", start: "de dónde cae", note: "nota",
  snap: "golpe: tiempo", body: "cuerpo", click: "clic", chirp: "chasquido", chirp_time: "chasquido: tiempo", knee: "codo", sag: "se hunde",
  phase: "por dónde arranca", tone: "color", top: "agudos", bars: "vuelta, en compases", hz: "vuelta, por segundo", high: "agudos", mid: "medios",
  bbd: "analógico", delay: "retardo", ring: "campana", position: "lugar", bias: "tendencia", from: "desde", reverse: "al revés", speed: "velocidad",
  algorithm: "cómo se conectan", waveform: "onda", voice_mode: "modo de voces", detune: "desafinado", chorus_mix: "coro",
  reverb_mix: "la sala, toda", delay_mix: "el eco, todo", reverb_freeze: "congelar la sala",
};
export const palabra = (k: string): string => {
  const op = /^op(\d)_(\w+)$/.exec(k);
  if (op) return `operador ${Number(op[1]) + 1}: ${op[2] === "ratio" ? "altura" : palabra(op[2])}`;
  const dr = /^(kick|snare|hihat|clap|tom|crash)_(\w+)$/.exec(k);
  if (dr) return `${{ kick: "bombo", snare: "redoblante", hihat: "platillo", clap: "palmas", tom: "tom", crash: "crash" }[dr[1]]}: ${palabra(dr[2])}`;
  return PALABRAS[k] ?? k.replace(/_/g, " ");
};

/** `fig.ph.wet` as `ph: cuánto entra`; the owner is the lane it is under. */
export function decirDestino(d: string): string {
  const p = d.split(".");
  if (p.length === 1) return palabra(p[0]);
  return p.length === 3 ? `${p[1]}: ${palabra(p[2])}` : palabra(p[1]);
}

export const TIPOS: Record<string, string> = {
  osc: "onda", fixosc: "onda fija", pitch_osc: "onda que cae", kick: "bombo", tom: "tom", hat: "platillo", snare: "redoblante", clap: "palmas",
  noise: "ruido", lfo: "vaivén", vel: "fuerza de la nota", key: "altura de la nota", rand: "azar por nota", wander: "deriva", dust: "polvo",
  adsr: "forma del volumen", perc: "golpe del volumen", lowpass: "filtro: deja graves", highpass: "filtro: deja agudos", bandpass: "filtro: deja un medio",
  ladder: "filtro ácido", svf: "filtro que cambia", mix: "suma", pan: "lado", gain: "volumen", saturate: "saturación", tape: "cinta", chorus: "coro",
  bitcrush: "rompe-bits", compressor: "compresor", capture: "captura", limiter: "techo", tilt: "balanza de tono", eq: "ecualizador", bell: "campana de EQ",
  lowshelf: "graves de EQ", highshelf: "agudos de EQ", clip: "recorte", transient: "ataque y cola", glue: "pegamento", mono: "graves al centro",
  delay: "eco", autopan: "paneo solo", autowah: "wah", panenv: "se abre con el golpe", phaser: "phaser", vowel: "vocal", reverb: "sala simple", hall: "sala",
};
export const tipoEnPalabras = (t: string) => TIPOS[t] ?? t;
