// Everything the screen can change, as changes to the text: each one says
// which characters it replaces, and the engine is the one that takes them.

import type { Catalog } from "@tatum/engine";
import { aplicar, leer, numero, type Archivo, type Cable, type Cambio, type Nodo, type Opcion, type Tramo, type Pista } from "./archivo.ts";
import { argDe, enCurva, escalaDeArg, escrito, nodoDe, plano, type Cancion, type Linea, type Parte } from "./cancion.ts";

const en = (t: Tramo, por: string): Cambio => ({ i: t.i, f: t.f, por });
const sangria = (texto: string, i: number) => /^[ \t]*/.exec(texto.slice(texto.lastIndexOf("\n", i - 1) + 1))![0];

/** A name not yet taken: `golpe1` gives `golpe1b`, then `golpe1c`. */
export function nombreLibre(tomados: Iterable<string>, base: string): string {
  const usados = new Set(tomados);
  if (!usados.has(base)) return base;
  const raiz = base.replace(/_\d+$/, "");
  for (let i = 2; ; i++) if (!usados.has(`${raiz}_${i}`)) return `${raiz}_${i}`;
}
const nombres = (a: Archivo) => [
  ...a.escenas, ...a.pistas, ...a.patrones, ...a.sonidos, ...a.cadenas,
].map((x) => x.nombre);

/** A part as the text has it now: the one in hand may be from before another change. */
export function alDia(c: Cancion, p: Parte): Parte {
  if (!c.partes.length || c.partes.includes(p)) return p;
  const hay = c.partes.find((q) => q.k === p.k && q.escena.nombre === p.escena.nombre) ?? c.partes.find((q) => q.escena.nombre === p.escena.nombre);
  if (!hay) throw new Error(`La parte ${p.escena.nombre} ya no está`);
  return hay;
}
function cableAlDia(c: Cancion, sonido: string, k: Cable): Cable {
  const s = c.a.sonidos.findLast((x) => x.nombre === sonido);
  const hay = s?.clase === "grafo" ? s.cables.find((x) => x.de === k.de && x.a === k.a && x.puerto === k.puerto) : undefined;
  if (!hay) throw new Error(`El cable de ${k.de} a ${k.a} ya no está`);
  return hay;
}

// ── Curves ──────────────────────────────────────────────────────────

/** The fewest evenly spaced points that draw this line as well. */
export function ajustar(f: (x: number) => number, rango: number, max = 33): number[] {
  for (let n = 2; n <= max; n++) {
    const puntos = Array.from({ length: n }, (_, i) => f(i / (n - 1)));
    let peor = 0;
    for (let k = 0; k <= 96; k++) peor = Math.max(peor, Math.abs(enCurva(puntos, k / 96) - f(k / 96)));
    if (peor <= rango * 0.012 || n === max) return puntos;
  }
  return [];
}

/** A line's stretch in one part, written with these points. */
export function ponerCurva(c: Cancion, l: Pick<Linea, "destino">, parte: Parte, puntos: number[]): Cambio[] {
  parte = alDia(c, parte);
  const lista = (puntos.length < 2 ? [puntos[0], puntos[0]] : puntos).map(plano).join(" > ");
  const ya = parte.escena.curvas.findLast((x) => x.destino === l.destino);
  if (ya) return [{ i: ya.puntos[0].i, f: ya.puntos.at(-1)!.f, por: lista }];
  const [de, ...resto] = l.destino.split(".");
  const linea = `auto ${[de, ...resto].join(" ")} ${lista}`;
  return [meterEnBloque(c.a.texto, parte.escena.dentro, linea, parte.escena.curvas.at(-1))];
}
export function quitarCurva(c: Cancion, destino: string, parte: Parte): Cambio[] {
  parte = alDia(c, parte);
  return parte.escena.curvas.filter((x) => x.destino === destino).map((x) => lineaEntera(c.a.texto, x));
}

/** A new line in a block, after `tras` or first. */
export function meterEnBloque(texto: string, dentro: Tramo, linea: string, tras?: Tramo): Cambio {
  if (tras) {
    let f = tras.f;
    while (f < texto.length && texto[f] !== "\n" && f < dentro.f) f++;
    return { i: f, f, por: `\n${sangria(texto, tras.i)}${linea}${f === dentro.f ? "\n" : ""}` };
  }
  const nl = texto.indexOf("\n", dentro.i);
  if (nl >= 0 && nl < dentro.f) return { i: nl, f: nl, por: `\n  ${linea}` };
  return { i: dentro.i, f: dentro.i, por: `\n  ${linea}\n ` };
}
/** A span with the rest of its line, when it is alone on it. */
export function lineaEntera(texto: string, t: Tramo): Cambio {
  const i = texto.lastIndexOf("\n", t.i - 1) + 1;
  let f = texto.indexOf("\n", t.f);
  if (f < 0) f = texto.length;
  const sola = !texto.slice(i, t.i).trim() && /^\s*(#.*)?$/.test(texto.slice(t.f, f));
  return sola ? { i, f: Math.min(f + 1, texto.length), por: "" } : { i: t.i, f: t.f, por: "" };
}

// ── Parts ───────────────────────────────────────────────────────────

export const largoParte = (c: Cancion, p: Parte, compases: number): Cambio[] => {
  p = alDia(c, p);
  const e = c.a.arreglo!.entradas[p.k];
  return [en(e.todo, `${e.escena} x${Math.max(1, Math.round(compases))}`)];
};

const escenaTexto = (c: Cancion, p: Parte) => c.a.texto.slice(p.escena.i, p.escena.f);
function conNombre(texto: string, nombre: string) {
  return texto.replace(/^(scene\s+)\S+/, `$1${nombre}`);
}
/** The scene's own copy under another name, its curves cut to a stretch of it. */
function copiaDe(c: Cancion, p: Parte, nombre: string, desde = 0, hasta = 1): string {
  const t = conNombre(escenaTexto(c, p), nombre);
  if (desde === 0 && hasta === 1) return t;
  const a = leer(t);
  const cambios = a.escenas[0].curvas.map((k) => {
    const v = k.puntos.map((x) => x.n);
    const lo = Math.min(...v);
    const nuevos = ajustar((x) => enCurva(v, desde + x * (hasta - desde)), Math.max(...v) - lo || 1);
    const u = k.puntos[0].unidad;
    return { i: k.puntos[0].i, f: k.puntos.at(-1)!.f, por: nuevos.map((n) => numero(n) + u).join(" > ") };
  });
  return aplicar(t, cambios);
}

export function duplicarParte(c: Cancion, p: Parte): { cambios: Cambio[]; nombre: string } {
  p = alDia(c, p);
  const e = c.a.arreglo!.entradas[p.k];
  const nombre = nombreLibre(nombres(c.a), e.escena);
  return {
    nombre,
    cambios: [
      { i: p.escena.f, f: p.escena.f, por: `\n\n${copiaDe(c, p, nombre)}` },
      { i: e.todo.f, f: e.todo.f, por: ` ${nombre} x${p.compases}` },
    ],
  };
}
export function partirParte(c: Cancion, p: Parte, en_: number): { cambios: Cambio[]; nombre: string } {
  p = alDia(c, p);
  const corte = Math.max(1, Math.min(p.compases - 1, Math.round(en_)));
  const e = c.a.arreglo!.entradas[p.k];
  const nombre = nombreLibre(nombres(c.a), e.escena);
  const s = corte / p.compases;
  // Another turn of the same scene keeps it whole: both halves are new then.
  const sola = c.partes.filter((q) => q.escena === p.escena).length === 1;
  const primera = sola ? e.escena : nombreLibre([...nombres(c.a), nombre], e.escena);
  const mitades = `${copiaDe(c, p, primera, 0, s)}\n\n${copiaDe(c, p, nombre, s, 1)}`;
  return {
    nombre,
    cambios: [
      sola ? en(p.escena, mitades) : { i: p.escena.f, f: p.escena.f, por: `\n\n${mitades}` },
      en(e.todo, `${primera} x${corte} ${nombre} x${p.compases - corte}`),
    ],
  };
}
/** A part of its own, when its scene is played in more than one place. */
export function separarParte(c: Cancion, p: Parte): Cambio[] {
  p = alDia(c, p);
  const e = c.a.arreglo!.entradas[p.k];
  const nombre = nombreLibre(nombres(c.a), e.escena);
  return [
    { i: p.escena.f, f: p.escena.f, por: `\n\n${copiaDe(c, p, nombre)}` },
    en(e.todo, `${nombre} x${p.compases}`),
  ];
}
export function quitarParte(c: Cancion, p: Parte): Cambio[] {
  p = alDia(c, p);
  const e = c.a.arreglo!.entradas[p.k];
  // The scene stays in the file: a part taken out is one that can come back.
  return [en(e.todo, "")];
}
/** A part taken from its place and put before another (or at the end). */
export function moverParte(c: Cancion, p: Parte, antesDe: number): Cambio[] {
  p = alDia(c, p);
  const es = c.a.arreglo!.entradas;
  if (antesDe === p.k || antesDe === p.k + 1) return [];
  const t = c.a.texto.slice(es[p.k].todo.i, es[p.k].todo.f);
  const donde = antesDe >= es.length ? es.at(-1)!.todo.f : es[antesDe].todo.i;
  return [en(es[p.k].todo, ""), { i: donde, f: donde, por: antesDe >= es.length ? ` ${t}` : `${t} ` }];
}

// ── Voices in a part ────────────────────────────────────────────────

export function sacarVoz(c: Cancion, p: Parte, voz: string): Cambio[] {
  p = alDia(c, p);
  return p.escena.pistas.filter((t) => t.nombre === voz).map((t) => lineaEntera(c.a.texto, t));
}
export function meterVoz(c: Cancion, p: Parte, voz: string, patron?: string): Cambio[] {
  p = alDia(c, p);
  const cerca = [...c.partes].sort((a, b) => Math.abs(a.k - p.k) - Math.abs(b.k - p.k))
    .map((q) => q.escena.pistas.find((t) => t.nombre === voz)).find(Boolean);
  const base = cerca ?? c.a.pistas.findLast((t) => t.nombre === voz);
  if (!base) return [];
  const linea = cerca && !patron
    ? c.a.texto.slice(cerca.i, cerca.f)
    : `track ${voz} { play ${patron ?? base.toca[0]?.t} using ${base.usa?.t} }`;
  return [meterEnBloque(c.a.texto, p.escena.dentro, linea, p.escena.pistas.at(-1) ?? p.escena.curvas.at(-1))];
}
/** What a voice plays in a part. */
export function ponerPatron(c: Cancion, p: Parte, voz: string, patron: string): Cambio[] {
  p = alDia(c, p);
  const t = p.escena.pistas.findLast((x) => x.nombre === voz);
  return t?.toca[0] ? [{ i: t.toca[0].i, f: t.toca.at(-1)!.f, por: patron }] : meterVoz(c, p, voz, patron);
}
/** The words after `play x`: `every 4 rev`; empty takes them off. */
export function ponerCambios(c: Cancion, p: Parte | null, voz: string, palabras: string): Cambio[] {
  if (p) p = alDia(c, p);
  const t = p ? p.escena.pistas.findLast((x) => x.nombre === voz) : c.a.pistas.findLast((x) => x.nombre === voz);
  if (!t?.toca.length) return [];
  if (t.cambios) return [{ i: palabras ? t.cambios.i : t.toca.at(-1)!.f, f: t.cambios.f, por: palabras }];
  const f = t.toca.at(-1)!.f;
  return palabras ? [{ i: f, f, por: ` ${palabras}` }] : [];
}

// ── Values ──────────────────────────────────────────────────────────

/** A block's `key value`, changed where it is or written in. */
export function ponerOpcion(texto: string, bloque: { dentro: Tramo }, opciones: Opcion[], clave: string, valor: string | null): Cambio[] {
  const o = opciones.findLast((x) => x.clave === clave);
  if (valor === null) return o ? [{ i: o.i, f: o.f, por: "" }] : [];
  if (o?.valores.length) return [{ i: o.valores[0].i, f: o.valores.at(-1)!.f, por: valor }];
  const cuerpo = texto.slice(bloque.dentro.i, bloque.dentro.f);
  if (cuerpo.includes("\n") && opciones.length) return [meterEnBloque(texto, bloque.dentro, `${clave} ${valor}`, opciones.at(-1))];
  return [{ i: bloque.dentro.i, f: bloque.dentro.i, por: ` ${clave} ${valor}` }];
}

/** A track's option goes before its chain, on the line it opens with. */
export function ponerEnPista(c: Cancion, voz: string, clave: string, valor: string): Cambio[] {
  const t = c.a.pistas.findLast((x) => x.nombre === voz);
  return t ? ponerEnLaPista(t, clave, valor) : [];
}
/** The same on any track: the song's, or a part's own line of it. Null takes the option out. */
export function ponerEnLaPista(t: Pista, clave: string, valor: string | null): Cambio[] {
  const o = t.opciones.findLast((x) => x.clave === clave);
  if (valor === null) return o ? [{ i: o.i - 1, f: o.f, por: "" }] : [];
  if (o?.valores.length) return [{ i: o.valores[0].i, f: o.valores.at(-1)!.f, por: valor }];
  const f = Math.max(t.usa?.f ?? 0, t.cambios?.f ?? 0, t.toca.at(-1)?.f ?? t.dentro.i);
  return [{ i: f, f, por: ` ${clave} ${valor}` }];
}

/** One argument of a node, by its name or by its place. */
export function ponerArg(n: Nodo, cat: Catalog | null, nombre: string, valor: string): Cambio[] {
  const def = nodoDe(cat, n.tipo);
  const ya = escrito(n, def, nombre);
  if (ya) return [en(ya.v, valor)];
  const lugar = def?.positional.findIndex((p) => p.name === nombre) ?? -1;
  const puestos = n.args.filter((a) => !a.nombre && !/^(sine|saw|square|triangle|pulse|noise|random)$/.test(a.palabra));
  let nuevo = `${nombre}=${valor}`;
  if (lugar >= 0 && lugar < (def?.positional.length ?? 0) && !def?.named.some((a) => a.name === nombre)) {
    // By its place: the ones before it, at what they already are.
    const antes = def!.positional.slice(puestos.length, lugar).map((a) => escalaDeArg(a).escribir(a.default));
    nuevo = [...antes, valor].join(", ");
    const ultimo = puestos.at(-1);
    if (ultimo && n.args.at(-1) !== ultimo) return [{ i: ultimo.f, f: ultimo.f, por: `, ${nuevo}` }];
    if (!ultimo && n.dentro && n.args.some((a) => a.nombre)) return [{ i: n.dentro.i, f: n.dentro.i, por: `${nuevo}, ` }];
  }
  if (n.dentro) {
    const u = n.args.filter((a) => a.i >= n.dentro!.i).at(-1);
    return [{ i: u?.f ?? n.dentro.i, f: u?.f ?? n.dentro.i, por: `${u ? ", " : ""}${nuevo}` }];
  }
  const f = n.args.at(-1)?.f ?? n.i + n.tipo.length;
  return [{ i: f, f, por: `(${nuevo})` }];
}
/** The word a node is written with: `saw`, `3/16`. */
export function ponerPalabra(n: Nodo, vieja: string, nueva: string): Cambio[] {
  const a = n.args.find((x) => !x.nombre && x.palabra === vieja);
  if (a) return [en(a.v, nueva)];
  if (n.dentro) return [{ i: n.dentro.i, f: n.dentro.i, por: n.args.length ? `${nueva}, ` : nueva }];
  const f = n.i + n.tipo.length;
  return [{ i: f, f, por: ` ${nueva}` }];
}

// ── Chains ──────────────────────────────────────────────────────────

/** How a node is first written: its words, then its defaults by place. */
export function nodoNuevo(cat: Catalog | null, tipo: string, enCadena: boolean): string {
  // `mix` takes no name of its own; a gain of 1 sums what goes in just the same.
  if (tipo === "mix") return "gain(1)";
  const def = nodoDe(cat, tipo);
  if (!def) return tipo;
  const inicial: Record<string, string> = { reverb: "wet=0.25", hall: "wet=0.25", delay: "wet=0.25", capture: "wet=1" };
  const args = def.positional.map((a) => escalaDeArg(a).escribir(a.default));
  if (tipo === "vowel") args.unshift("a", "o");
  if (def.rhythm) args.unshift("3/16");
  if (enCadena && inicial[def.name]) args.push(inicial[def.name]);
  if (/^(osc|fixosc|pitch_osc)$/.test(tipo)) return `${tipo} saw(${args.join(", ")})`;
  if (tipo === "lfo") return `lfo(${args.join(", ")})`;
  return `${tipo}(${args.join(", ")})`;
}

/** A chain, everywhere it is written: a scene that writes its track's again must say the same. */
export function cadenasDe(c: Cancion, dueno: string): Nodo[][] {
  const pistas = [...c.a.pistas, ...c.a.escenas.flatMap((e) => e.pistas)].filter((t) => t.nombre === dueno && t.cadena.length);
  if (pistas.length) return pistas.map((t) => t.cadena);
  const otra = c.a.cadenas.findLast((x) => x.nombre === dueno);
  return otra?.nodos.length ? [otra.nodos] : [];
}

/** An effect into a track's chain, before the one at `k` (or at the end). */
export function meterEfecto(c: Cancion, cat: Catalog | null, dueno: string, k: number, tipo: string, nuevo = nodoNuevo(cat, tipo, true)): Cambio[] {
  const pista = c.a.pistas.findLast((t) => t.nombre === dueno);
  const cadenas = cadenasDe(c, dueno);
  if (cadenas.length)
    return cadenas.map((cadena) => {
      const n = cadena[Math.min(k, cadena.length - 1)];
      return { i: n.i, f: n.i, por: `${nuevo} > ` };
    });
  if (pista) return [{ i: pista.dentro.f, f: pista.dentro.f, por: `\n              out > ${nuevo} > master ` }];
  return arriba(c, `${dueno} { in > ${nuevo} > out }`);
}
/** A line of the whole song, after the settings it opens with. */
const arriba = (c: Cancion, linea: string): Cambio[] => {
  const u = c.a.ajustes.at(-1);
  return u ? [{ i: u.f, f: u.f, por: `\n${linea}` }] : [{ i: 0, f: 0, por: `${linea}\n` }];
};
/** `reverb size=0.7 low=20%`: what one of its words says, or the first when `sub` is empty. */
export function dichoEn(c: Cancion, clave: string, sub: string): { t: string; i: number; f: number } | null {
  const v = c.a.ajustes.findLast((o) => o.clave === clave)?.valores ?? [];
  if (!sub) {
    if (!v[0] || v[1]?.t === "=") return null;
    return { t: v[0].t, i: v[0].i, f: v[0].f };
  }
  const k = v.findIndex((x, i) => x.t === sub && v[i + 1]?.t === "=");
  const x = v[k + 2];
  // `timing 0.02` goes without its sign.
  const s = k < 0 ? v[v.findIndex((y) => y.t === sub) + 1 || v.length] : x;
  return s ? { t: s.t, i: s.i, f: s.f } : null;
}
export function decirEn(c: Cancion, clave: string, sub: string, valor: string): Cambio[] {
  const ya = dichoEn(c, clave, sub);
  if (ya) return [{ i: ya.i, f: ya.f, por: valor }];
  const o = c.a.ajustes.findLast((x) => x.clave === clave);
  const suelto = sub === "timing" ? `timing ${valor}` : sub ? `${sub}=${valor}` : valor;
  if (!o) return arriba(c, `${clave} ${sub && /^(sidechain|humanize)$/.test(clave) ? "0 " : ""}${suelto}`);
  if (!sub) return [{ i: o.i + clave.length, f: o.i + clave.length, por: ` ${valor}` }];
  return [{ i: o.valores.at(-1)?.f ?? o.f, f: o.valores.at(-1)?.f ?? o.f, por: ` ${suelto}` }];
}
/** An effect out, wherever its chain is written, and the lines that moved it. */
export function sacarEfecto(c: Cancion, dueno: string, k: number): Cambio[] {
  const cadenas = cadenasDe(c, dueno);
  const alias = cadenas[0]?.[k]?.alias;
  return [
    ...cadenas.flatMap((cadena) => (cadena[k + 1] ? [{ i: cadena[k].i, f: cadena[k + 1].i, por: "" }] : [])),
    ...sinCurvas(c, `${dueno}.${alias}.`),
  ];
}
const sinCurvas = (c: Cancion, de: string): Cambio[] =>
  [...c.a.curvas, ...c.a.escenas.flatMap((e) => e.curvas)].filter((x) => x.destino.startsWith(de)).map((x) => lineaEntera(c.a.texto, x));
export function moverEfecto(c: Cancion, cadena: Nodo[], k: number, a: number): Cambio[] {
  // The last one is where it all goes (`master`): nothing passes it.
  const fin = cadena.length - 1;
  const orden = cadena.map((_, i) => i);
  if (k >= fin) return [];
  orden.splice(Math.max(0, Math.min(fin - 1, a)), 0, orden.splice(k, 1)[0]);
  if (orden.every((x, i) => x === i)) return [];
  return cadena.map((n, i) => en(n, c.a.texto.slice(cadena[orden[i]].i, cadena[orden[i]].f)));
}
/** A name for a node that has none, so a curve can call it. */
export function nombrarNodo(c: Cancion, n: Nodo): { cambios: Cambio[]; alias: string } {
  if (n.conAlias) return { cambios: [], alias: n.alias };
  const alias = nombreLibre([...nombres(c.a), ...c.a.pistas.flatMap((p) => p.cadena.map((x) => x.alias)), ...c.a.sonidos.flatMap((s) => (s.clase === "grafo" ? s.nodos.map((x) => x.alias) : [])), n.tipo], `${n.tipo}_1`);
  return { cambios: [{ i: n.f, f: n.f, por: ` as ${alias}` }], alias };
}

// ── Graphs ──────────────────────────────────────────────────────────

/** A sound with every node named and every wire on its own line, less what is taken out of it. */
export function desplegar(
  c: Cancion,
  sonido: string,
  queda: { nodo?: (alias: string) => boolean; cable?: (k: Cable) => boolean; mas?: (nombre: (alias: string) => string) => string[] } = {},
): { cambios: Cambio[] } {
  const s = c.a.sonidos.findLast((x) => x.nombre === sonido);
  if (s?.clase !== "grafo") return { cambios: [] };
  const usados = new Set(s.nodos.filter((n) => n.conAlias).map((n) => n.alias));
  const alias = new Map<string, string>();
  for (const n of s.nodos) {
    let a = n.alias;
    if (!n.conAlias) {
      a = nombreLibre([...usados, ...nombres(c.a), n.tipo], `${n.tipo}_1`);
      usados.add(a);
    }
    alias.set(n.alias, a);
  }
  const t = c.a.texto;
  const nodo = queda.nodo ?? (() => true);
  const cable = queda.cable ?? (() => true);
  const notas = t.slice(s.dentro.i, s.dentro.f).split("\n").flatMap((l) => /(?:^|\s)#(?![a-z0-9]).*$|^\s*#.*$/i.exec(l)?.[0].trim() ?? []);
  const lineas = [
    ...notas,
    ...s.ajustes.map((o) => t.slice(o.i, o.f)),
    ...s.nodos.filter((n) => nodo(n.alias)).map((n) => (n.conAlias ? t.slice(n.i, n.f) : `${t.slice(n.i, n.f)} as ${alias.get(n.alias)}`)),
    ...s.cables.filter((k) => cable(k) && nodo(k.de) && nodo(k.a)).map((k) => `${alias.get(k.de) ?? k.de} > ${alias.get(k.a) ?? k.a}${k.puerto ? `.${k.puerto}` : ""}`),
    ...(queda.mas?.((a) => alias.get(a) ?? a) ?? []),
  ];
  return { cambios: [{ i: s.dentro.i, f: s.dentro.f, por: `\n  ${lineas.join("\n  ")}\n` }] };
}
export function meterNodo(c: Cancion, cat: Catalog | null, sonido: string, tipo: string): { cambios: Cambio[]; alias: string } {
  const s = c.a.sonidos.findLast((x) => x.nombre === sonido);
  if (s?.clase !== "grafo") return { cambios: [], alias: "" };
  const alias = nombreLibre([...nombres(c.a), ...s.nodos.map((n) => n.alias), tipo], `${tipo}_1`);
  const linea = `${nodoNuevo(cat, tipo, false)} as ${alias}`;
  const tras = [...s.nodos, ...s.cables.map((k) => k.linea)].sort((a, b) => a.f - b.f).at(-1);
  return { cambios: [meterEnBloque(c.a.texto, s.dentro, linea, tras)], alias };
}
/** A wire out; its line goes when it says nothing else. */
export function desconectar(c: Cancion, sonido: string, k: Cable): Cambio[] {
  k = cableAlDia(c, sonido, k);
  const s = c.a.sonidos.findLast((x) => x.nombre === sonido);
  if (s?.clase !== "grafo") return [];
  const conNodos = s.nodos.some((n) => n.i >= k.linea.i && n.f <= k.linea.f);
  if (k.eslabones === 1 && !conNodos) return [lineaEntera(c.a.texto, k.linea)];
  return desplegar(c, sonido, { cable: (x) => x.i !== k.i }).cambios;
}
/** A node out, and what came in goes on to where it went. */
export function sacarNodo(c: Cancion, sonido: string, alias: string): Cambio[] {
  const s = c.a.sonidos.findLast((x) => x.nombre === sonido);
  if (s?.clase !== "grafo") return [];
  const entra = s.cables.filter((k) => k.a === alias && !k.puerto);
  const sale = s.cables.filter((k) => k.de === alias);
  return [
    ...sinCurvas(c, `${sonido}.${alias}.`),
    ...desplegar(c, sonido, {
      nodo: (a) => a !== alias,
      mas: (n) => entra.flatMap((e) => sale.map((x) => `${n(e.de)} > ${n(x.a)}${x.puerto ? `.${x.puerto}` : ""}`)),
    }).cambios,
  ];
}
/** What makes its own signal and takes none in: it cannot go in the middle of a wire. */
export const FUENTES = /^(osc|fixosc|pitch_osc|kick|tom|hat|snare|clap|noise|dust|lfo|vel|key|rand|wander)$/;
/** A new node in the middle of a wire. */
export function meterEnCable(c: Cancion, cat: Catalog | null, sonido: string, k: Cable, tipo: string): { cambios: Cambio[]; alias: string } {
  k = cableAlDia(c, sonido, k);
  const s = c.a.sonidos.findLast((x) => x.nombre === sonido);
  if (s?.clase !== "grafo") return { cambios: [], alias: "" };
  const alias = nombreLibre([...nombres(c.a), ...s.nodos.map((n) => n.alias), tipo], `${tipo}_1`);
  return {
    alias,
    cambios: desplegar(c, sonido, {
      cable: (x) => x.i !== k.i,
      mas: (n) => [`${nodoNuevo(cat, tipo, false)} as ${alias}`, `${n(k.de)} > ${alias}`, `${alias} > ${n(k.a)}${k.puerto ? `.${k.puerto}` : ""}`],
    }).cambios,
  };
}
export function conectar(c: Cancion, sonido: string, de: string, a: string, puerto: string): Cambio[] {
  const s = c.a.sonidos.findLast((x) => x.nombre === sonido);
  if (s?.clase !== "grafo") return [];
  const tras = [...s.nodos, ...s.cables.map((k) => k.linea)].sort((x, y) => x.f - y.f).at(-1);
  return [meterEnBloque(c.a.texto, s.dentro, `${de} > ${a}${puerto ? `.${puerto}` : ""}`, tras)];
}

// ── Patterns ────────────────────────────────────────────────────────

/** `.. .. .. ..` as `..*4`: long waits read as they are written by hand. */
function apretado(ts: string[]): string {
  const out: string[] = [];
  for (let i = 0; i < ts.length; ) {
    let n = 1;
    while (ts[i + n] === ts[i]) n++;
    if (/^(-|\.\.)$/.test(ts[i]) && n >= 5) out.push(`${ts[i]}*${n}`);
    else for (let k = 0; k < n; k++) out.push(ts[i]);
    i += n;
  }
  return out.join(" ");
}
/** Steps set to tokens, written where they are; repeats opened if they must. */
export function ponerPasos(c: Cancion, patron: string, cambios: { carril: number; paso: number; t: string }[]): Cambio[] {
  const p = c.a.patrones.findLast((x) => x.nombre === patron);
  if (!p) return [];
  const out: Cambio[] = [];
  p.carriles.forEach((carril, k) => {
    const nuevos = new Map(cambios.filter((x) => x.carril === k && x.paso < carril.pasos.length).map((x) => [x.paso, x.t]));
    for (let i = 0; i < carril.pasos.length; ) {
      const { origen, veces } = carril.pasos[i];
      const grupo = Array.from({ length: veces }, (_, j) => nuevos.get(i + j) ?? carril.pasos[i + j].t);
      if (grupo.some((_, j) => nuevos.has(i + j))) out.push(en(origen, apretado(grupo)));
      i += veces;
    }
  });
  return out;
}
/** A pattern of its own for one voice in one part. */
export function patronPropio(c: Cancion, p: Parte, voz: string): { cambios: Cambio[]; nombre: string } {
  p = alDia(c, p);
  const t = p.escena.pistas.findLast((x) => x.nombre === voz);
  const de = c.a.patrones.findLast((x) => x.nombre === t?.toca[0]?.t);
  if (!t || !de) return { cambios: [], nombre: "" };
  const nombre = nombreLibre(nombres(c.a), de.nombre);
  const copia = c.a.texto.slice(de.i, de.f).replace(/^(pattern\s+)\S+/, `$1${nombre}`);
  return { nombre, cambios: [{ i: de.f, f: de.f, por: `\n${copia}` }, en(t.toca[0], nombre)] };
}
/** More or fewer steps: silences added at the end, or the end cut. */
export function largoPatron(c: Cancion, patron: string, pasos: number): Cambio[] {
  const p = c.a.patrones.findLast((x) => x.nombre === patron);
  if (!p) return [];
  return p.carriles.flatMap((k): Cambio[] => {
    const u = k.pasos.at(-1);
    if (!u || k.pasos.length === pasos) return [];
    if (k.pasos.length < pasos) return [{ i: u.origen.f, f: u.origen.f, por: " -".repeat(pasos - k.pasos.length) }];
    const quedan = k.pasos.slice(0, pasos);
    const { origen, veces, indice } = quedan.at(-1)!;
    const cambios: Cambio[] = [{ i: origen.f, f: u.origen.f, por: "" }].filter((x) => x.f > x.i);
    if (indice < veces - 1) cambios.unshift(en(origen, quedan.slice(-indice - 1).map((x) => x.t).join(" ")));
    return cambios;
  });
}
export { argDe };
