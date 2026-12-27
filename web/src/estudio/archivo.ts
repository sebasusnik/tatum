// A song's text, read without losing any of it. Everything the screen shows
// knows the exact characters it was written with, and an edit replaces those
// characters and no others: comments, columns and the order of a file of
// thousands of lines stay as their author left them. Whether a text is valid
// is the engine's to say; this only says where things are.

/** From, and up to but not including. */
export interface Tramo {
  i: number;
  f: number;
}
export interface Ficha extends Tramo {
  t: string;
  /** palabra, numero (with its unit), signo, or salto (a line's end). */
  k: "p" | "n" | "s" | "l";
}

const NUMERO = /(?:\d+(?:\.(?!\.)\d*)*|\.\d+)(?:%|(?:khz|hz|ms|sec|s|st|deg|x|db)(?![a-z]))?/iy;
const PALABRA = /[A-Za-z_][A-Za-z0-9_#]*/y;

/** The tokens the engine's lexer sees, with where each one is. */
export function fichas(texto: string, i = 0, f = texto.length): Ficha[] {
  const out: Ficha[] = [];
  while (i < f) {
    const c = texto[i];
    if (c === " " || c === "\t" || c === "\r") i++;
    else if (c === "\n") out.push({ t: "\n", k: "l", i, f: ++i });
    else if (c === "#") {
      while (i < f && texto[i] !== "\n") i++;
    } else if (c === "." && texto[i + 1] === ".") {
      out.push({ t: "..", k: "s", i, f: i + 2 });
      i += 2;
    } else {
      const re = /[0-9]/.test(c) || (c === "." && /[0-9]/.test(texto[i + 1] ?? "")) ? NUMERO : /[A-Za-z_]/.test(c) ? PALABRA : null;
      if (re) {
        re.lastIndex = i;
        const m = re.exec(texto);
        if (m) {
          out.push({ t: m[0], k: re === NUMERO ? "n" : "p", i, f: i + m[0].length });
          i += m[0].length;
          continue;
        }
      }
      out.push({ t: c, k: "s", i, f: ++i });
    }
  }
  return out;
}

/** A number as written, sign and unit included. */
export interface Valor extends Tramo {
  n: number;
  unidad: string;
}
export interface Argumento extends Tramo {
  /** Empty when it goes by its place. */
  nombre: string;
  /** What was written: a number, or a word (`saw`, `1/8`, a note). */
  valor: Valor | null;
  palabra: string;
  /** Where the value alone is. */
  v: Tramo;
}
export interface Nodo extends Tramo {
  tipo: string;
  /** What it is called by, `as` or made up from its place. */
  alias: string;
  /** `as` is written. */
  conAlias: boolean;
  args: Argumento[];
  /** Between its parentheses, when it has them. */
  dentro: Tramo | null;
}
export interface Cable extends Tramo {
  de: string;
  a: string;
  puerto: string;
  /** The whole line it was written in, and how many links that line has. */
  linea: Tramo;
  eslabones: number;
}
export interface Opcion extends Tramo {
  clave: string;
  valores: Ficha[];
}
interface Bloque extends Tramo {
  nombre: string;
  /** Between its braces. */
  dentro: Tramo;
}
export interface Instrumento extends Bloque {
  clase: "grafo";
  ajustes: Opcion[];
  nodos: Nodo[];
  cables: Cable[];
}
export interface Modulo extends Bloque {
  clase: "modulo";
  tipo: string;
  ajustes: Opcion[];
}
export type Sonido = Instrumento | Modulo;
export interface Patron extends Bloque {
  carriles: Carril[];
}
export interface Carril {
  etiqueta: string;
  pasos: Paso[];
}
export interface Paso {
  /** What was written for it, without the repeat. */
  t: string;
  /** The token in the text, and which of its repeats this is. */
  origen: Tramo;
  indice: number;
  veces: number;
}
export interface Pista extends Bloque {
  /** The patterns, in turn. */
  toca: Ficha[];
  /** What is done to them (`every 4 rev`), as written. */
  cambios: Tramo | null;
  usa: Ficha | null;
  opciones: Opcion[];
  cadena: Nodo[];
  /** Where the chain is written, `out` included. */
  salida: Tramo | null;
}
export interface Curva extends Tramo {
  /** `nudo.cutoff`, `fig.ph.wet`. */
  destino: string;
  puntos: Valor[];
  dura: Valor | null;
}
export interface Escena extends Bloque {
  hereda: string;
  curvas: Curva[];
  pistas: Pista[];
  opciones: Opcion[];
}
export interface Tramada {
  escena: string;
  veces: number;
  nombre: Tramo;
  /** The entry, its `x8` included. */
  todo: Tramo;
}
export interface Cadena extends Bloque {
  nodos: Nodo[];
}
export interface Archivo {
  texto: string;
  ajustes: Opcion[];
  sonidos: Sonido[];
  patrones: Patron[];
  pistas: Pista[];
  escenas: Escena[];
  arreglo: { dentro: Tramo; entradas: Tramada[] } | null;
  /** The master, the buses and the send returns. */
  cadenas: Cadena[];
  curvas: Curva[];
  /** Blocks this reader keeps as they are: `midi`, `perform`, a groove. */
  otros: (Bloque & { tipo: string })[];
}

class Lector {
  p = 0;
  readonly texto: string;
  readonly fs: Ficha[];
  constructor(texto: string, fs: Ficha[]) {
    this.texto = texto;
    this.fs = fs;
  }
  get hay() {
    return this.p < this.fs.length;
  }
  get f(): Ficha | undefined {
    return this.fs[this.p];
  }
  es(t: string, en = 0) {
    return this.fs[this.p + en]?.t === t;
  }
  saltos() {
    while (this.f?.k === "l") this.p++;
  }
  /** From the `{` here to its pair, which is passed. */
  bloque(): Tramo & { fs: Ficha[]; cierre: number } {
    const abre = this.fs[this.p];
    let hondo = 0;
    const desde = this.p + 1;
    for (; this.p < this.fs.length; this.p++) {
      if (this.es("{")) hondo++;
      else if (this.es("}") && --hondo === 0) break;
    }
    const cierra = this.fs[this.p];
    const fs = this.fs.slice(desde, this.p);
    this.p++;
    const fin = cierra?.i ?? this.texto.length;
    return { i: abre.f, f: fin, fs, cierre: cierra?.f ?? fin };
  }
  valor(): Valor | null {
    const menos = this.es("-") || this.es("+");
    const n = this.fs[this.p + (menos ? 1 : 0)];
    if (n?.k !== "n") return null;
    const signo = this.es("-") ? -1 : 1;
    const i = this.fs[this.p].i;
    this.p += menos ? 2 : 1;
    const m = /^([\d.]+)(.*)$/.exec(n.t)!;
    return { n: signo * Number(m[1]), unidad: m[2].toLowerCase(), i, f: n.f };
  }
  /** `lowpass(700hz, 0.1) as lp`, `osc saw(55, pitch=12)`, `noise`. */
  nodo(cuantos: number): Nodo {
    const tipo = this.fs[this.p++];
    const n: Nodo = { tipo: tipo.t, alias: "", conAlias: false, args: [], dentro: null, i: tipo.i, f: tipo.f };
    // A word against the kind: the waveform an oscillator is written with.
    if (this.f?.k === "p" && !this.es("as") && (this.es("(", 1) || /^(fix)?osc$|^lfo$|^svf$|^pitch_osc$/.test(tipo.t))) {
      const w = this.fs[this.p++];
      n.args.push({ nombre: "", valor: null, palabra: w.t, v: w, i: w.i, f: w.f });
      n.f = w.f;
    }
    if (this.es("(")) {
      const abre = this.fs[this.p++];
      let hondo = 1;
      const uno = () => {
        const ini = this.f!;
        let nombre = "";
        if (ini.k === "p" && this.es("=", 1)) {
          nombre = ini.t;
          this.p += 2;
        }
        const desde = this.p;
        const v = this.valor();
        const solo = v && (this.es(",") || this.es(")") || this.f?.k === "l");
        while (this.hay && !((this.es(",") || this.es(")")) && hondo === 1)) {
          if (this.es("(")) hondo++;
          if (this.es(")")) hondo--;
          this.p++;
        }
        const ult = this.fs[this.p - 1];
        const t = { i: this.fs[desde]?.i ?? ini.i, f: ult.k === "l" ? this.fs[this.p - 2].f : ult.f };
        n.args.push({ nombre, valor: solo ? v : null, palabra: solo ? "" : this.texto.slice(t.i, t.f), v: t, i: ini.i, f: t.f });
      };
      this.saltos();
      while (this.hay && !this.es(")")) {
        uno();
        if (this.es(",")) this.p++;
        this.saltos();
      }
      const cierra = this.fs[this.p++];
      n.dentro = { i: abre.f, f: cierra?.i ?? this.texto.length };
      n.f = cierra?.f ?? this.texto.length;
    }
    if (this.es("as") && this.fs[this.p + 1]?.k === "p") {
      n.alias = this.fs[this.p + 1].t;
      n.conAlias = true;
      n.f = this.fs[this.p + 1].f;
      this.p += 2;
    } else n.alias = `_${n.tipo}_${cuantos}`;
    return n;
  }
  /** `in > a(..) > b > out`, `out > a(..) > master`: the nodes, until it ends. */
  cadena(): { nodos: Nodo[]; i: number; f: number } {
    const i = this.f!.i;
    const nodos: Nodo[] = [];
    let f = this.f!.f;
    for (;;) {
      this.saltos();
      if (this.f?.k !== "p") break;
      const n = this.nodo(nodos.length);
      nodos.push(n);
      f = n.f;
      const vuelta = this.p;
      this.saltos();
      if (!this.es(">")) {
        this.p = vuelta;
        break;
      }
      this.p++;
    }
    return { nodos, i, f };
  }
  curva(): Curva {
    const ini = this.fs[this.p++];
    const partes: string[] = [];
    let f = ini.f;
    while (this.f?.k === "p" || (this.es(".") && this.hay)) {
      if (this.f!.k === "p") partes.push(this.f!.t);
      f = this.f!.f;
      this.p++;
    }
    const puntos: Valor[] = [];
    for (;;) {
      const v = this.valor();
      if (!v) break;
      puntos.push(v);
      f = v.f;
      const vuelta = this.p;
      this.saltos();
      if (!this.es(">")) {
        this.p = vuelta;
        break;
      }
      this.p++;
    }
    let dura: Valor | null = null;
    if (this.es("over")) {
      this.p++;
      dura = this.valor();
      if (dura) f = dura.f;
    }
    return { destino: partes.join("."), puntos, dura, i: ini.i, f };
  }
}

const OPCIONES_DE_PISTA = new Set(
  "play using level pan gate velocity delay_send reverb_send sidechain arp choke out".split(" "),
);

function pista(texto: string, l: Lector): Pista {
  const ini = l.fs[l.p++];
  const nombre = l.fs[l.p++];
  const b = l.bloque();
  const d = new Lector(texto, b.fs);
  const out: Pista = {
    nombre: nombre.t, dentro: { i: b.i, f: b.f }, i: ini.i, f: b.cierre,
    toca: [], cambios: null, usa: null, opciones: [], cadena: [], salida: null,
  };
  while (d.hay) {
    d.saltos();
    const w = d.f;
    if (!w) break;
    if (w.t === "out") {
      const c = d.cadena();
      out.cadena = c.nodos.slice(1);
      out.salida = { i: c.i, f: c.f };
      continue;
    }
    d.p++;
    if (w.t === "play") {
      if (d.f) out.toca.push(d.fs[d.p++]);
      while (d.es(",")) {
        d.p++;
        if (d.f) out.toca.push(d.fs[d.p++]);
      }
      const desde = d.p;
      while (d.f && d.f.k !== "l" && !OPCIONES_DE_PISTA.has(d.f.t)) d.p++;
      if (d.p > desde) out.cambios = { i: d.fs[desde].i, f: d.fs[d.p - 1].f };
    } else if (w.t === "using") {
      if (d.f) out.usa = d.fs[d.p++];
    } else {
      const desde = d.p;
      while (d.f && d.f.k !== "l" && !OPCIONES_DE_PISTA.has(d.f.t)) d.p++;
      const valores = d.fs.slice(desde, d.p);
      out.opciones.push({ clave: w.t, valores, i: w.i, f: valores.at(-1)?.f ?? w.f });
    }
  }
  return out;
}

const linea = (l: Lector): Ficha[] => {
  const desde = l.p;
  while (l.f && l.f.k !== "l") l.p++;
  return l.fs.slice(desde, l.p);
};
/** A module's `name value`: several may share a line. */
function parametro(d: Lector): Ficha[] {
  const out = [d.fs[d.p++]];
  // `op0_envelope a d s r`: the one that takes four.
  if (/^op\d_envelope$/.test(out[0].t)) while (d.hay && out.length < 5 && /^[\d.]/.test(d.fs[d.p].t)) out.push(d.fs[d.p++]);
  if (out.length > 1) return out;
  if (/^[-+]$/.test(d.fs[d.p]?.t ?? "")) out.push(d.fs[d.p++]);
  if (d.hay && d.fs[d.p].k !== "l") out.push(d.fs[d.p++]);
  // A unit, against its number or a space away.
  while (d.hay && d.fs[d.p].k !== "l" && out.length > 1 && (d.fs[d.p].i === out.at(-1)!.f || /^(ms|s|hz|khz|db|st|%)$/i.test(d.fs[d.p].t))) out.push(d.fs[d.p++]);
  return out;
}
const opcion = (fs: Ficha[]): Opcion => ({ clave: fs[0].t, valores: fs.slice(1), i: fs[0].i, f: fs.at(-1)!.f });

function instrumento(texto: string, base: Omit<Instrumento, "ajustes" | "nodos" | "cables" | "clase">, fs: Ficha[]): Instrumento {
  const out: Instrumento = { ...base, clase: "grafo", ajustes: [], nodos: [], cables: [] };
  const d = new Lector(texto, fs);
  const nombres = new Set<string>();
  // The names first: a wire may come before the node it goes to.
  for (let i = 0; i < fs.length - 1; i++) if (fs[i].t === "as") nombres.add(fs[i + 1].t);
  while (d.hay) {
    d.saltos();
    if (!d.hay) break;
    if (/^(gain|analog|spread)$/.test(d.f!.t) && d.fs[d.p + 1]?.k === "n") {
      out.ajustes.push(opcion([d.fs[d.p], d.fs[d.p + 1]]));
      d.p += 2;
      continue;
    }
    if (d.f?.k !== "p") {
      d.p++;
      continue;
    }
    const ini = d.f!.i;
    let previo = "";
    const nuevos: Cable[] = [];
    let f = ini;
    for (;;) {
      d.saltos();
      const w = d.f;
      if (w?.k !== "p") break;
      let nombre = w.t;
      let puerto = "";
      const fijo = nombres.has(w.t) || w.t === "out" || w.t === "mix" || w.t === "in";
      if (fijo && !d.es("(", 1) && !d.es("as", 1)) {
        d.p++;
        f = w.f;
        if (d.es(".") || (previo && d.f?.k === "p")) {
          if (d.es(".")) d.p++;
          puerto = d.f?.t ?? "";
          f = d.f?.f ?? f;
          d.p++;
        }
      } else {
        const n = d.nodo(out.nodos.length);
        out.nodos.push(n);
        nombre = n.alias;
        f = n.f;
      }
      if (previo) nuevos.push({ de: previo, a: nombre, puerto, linea: { i: ini, f }, eslabones: 0, i: w.i, f });
      previo = nombre;
      const vuelta = d.p;
      d.saltos();
      if (!d.es(">")) {
        d.p = vuelta;
        break;
      }
      d.p++;
    }
    for (const c of nuevos) out.cables.push({ ...c, linea: { i: ini, f }, eslabones: nuevos.length });
  }
  return out;
}

/** The steps of a line of a pattern, repeats counted out. */
export function pasos(texto: string, fs: Ficha[]): Paso[] {
  const out: Paso[] = [];
  let p = 0;
  while (p < fs.length) {
    if (fs[p].k === "l") {
      p++;
      continue;
    }
    // What is written together is one step: `~A2:0.8(cutoff=0.4)?0.5`.
    const ini = p;
    let hondo = 0;
    let veces = 1;
    let f = fs[p].f;
    let fin = -1;
    for (; p < fs.length; p++) {
      const x = fs[p];
      if (hondo === 0 && p > ini && (x.i !== fs[p - 1].f || x.k === "l")) break;
      if (hondo === 0 && p > ini && /^(-|\.\.)$/.test(fs[p - 1].t) && x.t !== "*") break;
      if (hondo === 0 && p > ini && /^(-|\.\.)$/.test(x.t)) break;
      if (x.t === "(" || x.t === "[" || x.t === "<") hondo++;
      if (x.t === ")" || x.t === "]" || x.t === ">") hondo--;
      f = x.f;
    }
    if (/^(-|\.\.)$/.test(fs[ini].t) && fs[ini + 1]?.t === "*" && fs[ini + 1].i === fs[ini].f) {
      veces = Number(fs[ini + 2]?.t ?? 1);
      fin = fs[ini].f;
    }
    const origen = { i: fs[ini].i, f };
    const t = texto.slice(origen.i, fin < 0 ? f : fin);
    const euclid = /^(.*)\((\d+)\s*,\s*(\d+)(?:\s*,\s*(\d+))?\)$/.exec(t);
    if (euclid && !euclid[1].includes("(")) {
      const [k, n, r] = [Number(euclid[2]), Number(euclid[3]), Number(euclid[4] ?? 0)];
      for (let i = 0; i < n; i++) {
        const j = (i + r) % n;
        out.push({ t: (j * k) % n < k ? euclid[1] : "-", origen, indice: i, veces: n });
      }
      continue;
    }
    for (let i = 0; i < veces; i++) out.push({ t, origen, indice: i, veces });
  }
  return out;
}

function patron(texto: string, base: Omit<Patron, "carriles">, fs: Ficha[]): Patron {
  const carriles: Carril[] = [];
  // A lane is `name:` at the start of a line. A chord's `Fm9:0.6` starts one
  // too, but there a number follows.
  const inicio = (i: number) =>
    fs[i].k === "p" && fs[i + 1]?.t === ":" && fs[i + 2]?.k !== "n" && (i === 0 || fs[i - 1].k === "l");
  const cortes = fs.map((_, i) => i).filter(inicio);
  if (cortes.length === 0) carriles.push({ etiqueta: "", pasos: pasos(texto, fs) });
  cortes.forEach((c, k) => carriles.push({ etiqueta: fs[c].t, pasos: pasos(texto, fs.slice(c + 2, cortes[k + 1] ?? fs.length)) }));
  return { ...base, carriles };
}

export function leer(texto: string): Archivo {
  const l = new Lector(texto, fichas(texto));
  const a: Archivo = {
    texto, ajustes: [], sonidos: [], patrones: [], pistas: [], escenas: [],
    arreglo: null, cadenas: [], curvas: [], otros: [],
  };
  while (l.hay) {
    l.saltos();
    const w = l.f;
    if (!w) break;
    if (w.t === "track") {
      a.pistas.push(pista(texto, l));
      continue;
    }
    if (w.t === "auto") {
      a.curvas.push(l.curva());
      continue;
    }
    const desde = l.p;
    let q = l.p;
    while (l.fs[q] && l.fs[q].k !== "l" && l.fs[q].t !== "{") q++;
    // `pattern p` and its brace on the next line.
    let llave = q;
    while (l.fs[llave]?.k === "l") llave++;
    const conBloque = l.fs[q]?.t === "{" || (l.fs[llave]?.t === "{" && /^(instrument|module|pattern|scene)$/.test(w.t));
    if (!conBloque) {
      a.ajustes.push(opcion(linea(l)));
      continue;
    }
    const cabeza = l.fs.slice(desde, q);
    l.p = l.fs[q]?.t === "{" ? q : llave;
    const b = l.bloque();
    const base = { nombre: cabeza[1]?.t ?? w.t, i: w.i, f: b.cierre, dentro: { i: b.i, f: b.f } };
    const d = new Lector(texto, b.fs);
    if (w.t === "instrument") a.sonidos.push(instrumento(texto, base, b.fs));
    else if (w.t === "module") {
      const m: Modulo = { ...base, clase: "modulo", tipo: cabeza[1]?.t ?? "", nombre: cabeza[2]?.t ?? "", ajustes: [] };
      while (d.hay) {
        d.saltos();
        if (d.hay) m.ajustes.push(opcion(parametro(d)));
      }
      a.sonidos.push(m);
    } else if (w.t === "pattern") a.patrones.push(patron(texto, base, b.fs));
    else if (w.t === "scene") {
      const e: Escena = { ...base, hereda: cabeza[2]?.t === "extends" ? (cabeza[3]?.t ?? "") : "", curvas: [], pistas: [], opciones: [] };
      while (d.hay) {
        d.saltos();
        if (!d.hay) break;
        if (d.es("auto")) e.curvas.push(d.curva());
        else if (d.es("track")) e.pistas.push(pista(texto, d));
        else e.opciones.push(opcion(linea(d)));
      }
      a.escenas.push(e);
    } else if (w.t === "arrange") {
      const entradas: Tramada[] = [];
      while (d.hay) {
        d.saltos();
        const n = d.f;
        if (!n) break;
        d.p++;
        if (n.k !== "p") continue;
        const x = d.f;
        const m = x && /^x(\d+)$/.exec(x.t);
        if (m) d.p++;
        entradas.push({ escena: n.t, veces: m ? Number(m[1]) : 1, nombre: { i: n.i, f: n.f }, todo: { i: n.i, f: m ? x!.f : n.f } });
      }
      a.arreglo = { dentro: { i: b.i, f: b.f }, entradas };
    } else if (b.fs.find((x) => x.k !== "l")?.t === "in") {
      d.saltos();
      a.cadenas.push({ ...base, nombre: w.t, nodos: d.cadena().nodos.slice(1) });
    } else a.otros.push({ ...base, tipo: w.t });
  }
  return a;
}

// ── Edits ───────────────────────────────────────────────────────────

export interface Cambio extends Tramo {
  por: string;
}

/** Every change in one go, each by where things are in the text as it was. */
export function aplicar(texto: string, cambios: Cambio[]): string {
  const orden = [...cambios].sort((a, b) => a.i - b.i || a.f - b.f);
  let out = "";
  let en = 0;
  for (const c of orden) {
    if (c.i < en) throw new Error("dos cambios en el mismo lugar");
    out += texto.slice(en, c.i) + c.por;
    en = c.f;
  }
  return out + texto.slice(en);
}

/** A number short enough to read and close enough to be the same. */
export function numero(n: number, cifras = 4): string {
  if (!Number.isFinite(n)) return "0";
  const s = Number(n.toPrecision(cifras));
  const t = Math.abs(s) < 1e-6 ? "0" : String(s);
  return t.includes("e") ? s.toFixed(6) : t;
}
