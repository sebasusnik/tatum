// A node opened: the picture that explains it, taken with the hand, and
// under it every one of its values, so that no picture hides a control.

import { For, Match, Show, Switch, createMemo, createSignal, onCleanup } from "solid-js";
import type { Cambio } from "./archivo";
import { ajustesDeModulo, ajustesDeNodo, empezarCurva, nodoEn, puedeMoverse, PIEZAS, type Ajuste, type Sitio } from "./ajustables";
import { aLugar, deLugar, nodoDe } from "./cancion";
import { cadenasDe, moverEfecto, sacarEfecto } from "./ediciones";
import * as G from "./graficos";
import { aplicar } from "./archivo";
import { cambiar, cancion, catalogo, elMotor, mirar, parteDe, probando, probar, soltarOidos, texto, tocando } from "./motor";
import { manoDe, setUltimo } from "./teclado";
import { decirDestino, palabra, tipoEnPalabras } from "./palabras";

export type Abierto = { sitio: Sitio } | { modulo: string; pieza: string };

/** One value by the hand: dragged, turned with the wheel or the arrows, or typed. */
export function Control(p: { a: Ajuste; sitio: Sitio | null; titulo: string }) {
  const [mano, setMano] = createSignal<number | null>(null);
  const [escribe, setEscribe] = createSignal(false);
  // The picture in hand moves the bar too.
  const v = () => {
    const b = borrador()?.[p.a.id];
    return mano() ?? manoDe(p.a) ?? (b === undefined ? p.a.valor() : dentro(p.a, p.a.deReal(b)));
  };
  /** `800`, `1.2k`, `30%`, `-6 db`: a value as one would say it. */
  const escrito = (t: string) => {
    setEscribe(false);
    const m = /^\s*(-?\d*[.,]?\d+)\s*(k?hz|k|ms|s|db|%|st|semitonos)?\s*$/i.exec(t);
    if (!m) return;
    const w = (m[2] ?? "").toLowerCase();
    const n = p.a.escala.leer(Number(m[1].replace(",", ".")), w === "k" ? "khz" : w === "semitonos" ? "st" : w);
    if (Number.isFinite(n)) void cambiar(`${p.titulo}: ${p.a.nombre}`, () => p.a.poner(dentro(p.a, n)));
  };
  let desde: { x: number; y: number; q: number } | null = null;
  const soltar = async () => {
    const m = mano();
    desde = null;
    if (m === null) return;
    await cambiar(`${p.titulo}: ${p.a.nombre}`, () => p.a.poner(m));
    setMano(null);
    soltarOidos();
  };
  const ir = (q: number) => {
    const n = deLugar(p.a.escala, q);
    setUltimo({ nombre: p.a.nombre, dice: p.a.escala.decir(n), que: p.a.que });
    setMano(n);
    p.a.oir(n);
  };
  let quieto: ReturnType<typeof setTimeout> | undefined;
  const deAPoco = (d: number) => {
    ir(aLugar(p.a.escala, v()) + d);
    clearTimeout(quieto);
    quieto = setTimeout(() => void soltar(), 350);
  };
  onCleanup(() => clearTimeout(quieto));
  return (
    <div class="control" classList={{ mueve: !!p.a.curva(), puesto: p.a.puesto() }}>
      <span class="que" title={p.a.que}>{p.a.nombre}</span>
      <Show
        when={!p.a.opciones}
        fallback={
          <select aria-label={p.a.nombre} value={p.a.elegida()} onChange={(e) => p.a.elegir(e.currentTarget.value)}>
            <For each={p.a.opciones!.includes(p.a.elegida()) ? p.a.opciones! : ["", ...p.a.opciones!]}>{(o) => <option value={o}>{o || "elegir"}</option>}</For>
          </select>
        }
      >
        <div
          class="barra"
          role="slider"
          tabindex="0"
          aria-label={p.a.nombre}
          aria-valuemin={p.a.escala.min}
          aria-valuemax={p.a.escala.max}
          aria-valuenow={v()}
          aria-valuetext={p.a.escala.decir(v())}
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
            desde = { x: e.clientX, y: e.clientY, q: aLugar(p.a.escala, v()) };
          }}
          onPointerMove={(e) => desde && ir(desde.q + (e.clientX - desde.x + (desde.y - e.clientY)) / (e.shiftKey ? 1400 : 220))}
          onPointerUp={() => void soltar()}
          onPointerCancel={() => ((desde = null), setMano(null))}
          onKeyDown={(e) => {
            const d = { ArrowUp: 0.01, ArrowRight: 0.01, ArrowDown: -0.01, ArrowLeft: -0.01 }[e.key];
            if (d) {
              e.preventDefault();
              deAPoco(e.shiftKey ? d * 5 : d);
            }
          }}
          title="Arrastrá. Doble clic para escribir el valor."
          onDblClick={() => setEscribe(true)}
        >
          <i style={{ width: `${aLugar(p.a.escala, v()) * 100}%` }} />
          <Show when={escribe()} fallback={<output>{p.a.escala.decir(v())}</output>}>
            <input
              ref={(e) => setTimeout(() => (e.focus(), e.select()))}
              aria-label={`${p.a.nombre}, escribir`}
              value={p.a.escala.decir(v())}
              onPointerDown={(e) => e.stopPropagation()}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === "Enter") escrito(e.currentTarget.value);
                if (e.key === "Escape") setEscribe(false);
              }}
              onBlur={() => setEscribe(false)}
            />
          </Show>
        </div>
      </Show>
      <Show when={!p.a.opciones && !p.a.sinCurva && (p.a.destino || (p.sitio && puedeMoverse(p.sitio, p.a.id)))}>
        <button
          class="onda"
          aria-pressed={!!p.a.curva()}
          title={p.a.curva() ? "Se mueve en esta parte. Verlo en la canción." : "Que se mueva en esta parte"}
          onClick={() => (p.a.curva() ? mirar({ adentro: false, nodo: null, parte: parteDe()?.k ?? null }) : empezarCurva(p.a, p.sitio))}
        >
          <svg viewBox="0 0 20 12" aria-hidden="true"><path d="M1 9C6 9 6 3 10 3s4 6 9 6" /></svg>
        </button>
      </Show>
    </div>
  );
}
const dentro = (a: Ajuste, v: number) => Math.max(a.escala.min, Math.min(a.escala.max, v));

/** The picture, with its handles over what is sounding. */
function Cuadro(p: { g: G.Grafico; ajustes: Ajuste[]; titulo: string }) {
  let svg!: SVGSVGElement;
  let lienzo!: HTMLCanvasElement;
  const [toma, setToma] = createSignal<number | null>(null);
  const W = 400;
  const H = 190;
  let pone: Record<string, number> = {};
  const punto = (e: PointerEvent) => {
    const r = svg.getBoundingClientRect();
    return [Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)), Math.max(0, Math.min(1, 1 - (e.clientY - r.top) / r.height))] as const;
  };
  const mover = (e: PointerEvent) => {
    const i = toma();
    if (i === null) return;
    const [x, y] = punto(e);
    pone = p.g.asas[i].mover(x, y);
    setBorrador(pone);
    for (const [id, r] of Object.entries(pone)) {
      const a = p.ajustes.find((q) => q.id === id);
      a?.oir(dentro(a, a.deReal(r)));
    }
  };
  const soltar = async () => {
    const i = toma();
    setToma(null);
    const lo = pone;
    pone = {};
    if (i !== null && Object.keys(lo).length)
      await cambiar(`${p.titulo}: ${p.g.asas[i]?.nombre.toLowerCase()}`, () => {
        const out: Cambio[] = [];
        for (const [id, r] of Object.entries(lo)) {
          const a = p.ajustes.find((q) => q.id === id);
          if (a) out.push(...a.poner(dentro(a, a.deReal(r))));
        }
        return juntar(out);
      });
    setBorrador(null);
    soltarOidos();
  };
  // What sounds, behind a picture that goes from low to high.
  let cuadro = 0;
  const f = new Float32Array(2048);
  const pintar = () => {
    cuadro = requestAnimationFrame(pintar);
    const c = lienzo?.getContext("2d");
    if (!c) return;
    c.clearRect(0, 0, W, H);
    const an = analizador();
    if (!p.g.espectro || !an || !tocando()) return;
    an.getFloatFrequencyData(f);
    c.fillStyle = "#16252c";
    c.beginPath();
    c.moveTo(0, H);
    for (let x = 0; x <= W; x += 2) {
      const k = Math.max(1, Math.round((G.hzDe(x / W) / an.context.sampleRate) * an.fftSize));
      const db = f[Math.min(f.length - 1, k)] + (x / W) * 18;
      c.lineTo(x, H - Math.max(0, Math.min(1, (db + 95) / 75)) * H);
    }
    c.lineTo(W, H);
    c.fill();
  };
  cuadro = requestAnimationFrame(pintar);
  onCleanup(() => cancelAnimationFrame(cuadro));
  const d = (q: G.Pts, cierra: boolean) => {
    const s = q.map(([x, y], i) => `${i ? "L" : "M"}${(x * W).toFixed(1)} ${((1 - y) * H).toFixed(1)}`).join("");
    return cierra ? `${s}V${H}H${((q[0]?.[0] ?? 0) * W).toFixed(1)}Z` : s;
  };
  return (
    <figure class="cuadro">
      <canvas ref={lienzo} width={W} height={H} />
      <svg ref={svg} viewBox={`0 0 ${W} ${H}`} role="group" aria-label={p.g.pie} onPointerMove={mover} onPointerUp={() => void soltar()}>
        <For each={p.g.ejes ?? []}>{(e) => <path class="eje" d={`M${e.x * W} 0V${H}`} />}</For>
        <For each={p.g.curvas}>{(c) => <path class={c.clase ?? "linea-g"} d={d(c.p, c.clase === "relleno" || c.clase === "sombra")} />}</For>
        <For each={p.g.asas}>
          {(a, i) => (
            <circle
              class="asa"
              classList={{ tomada: toma() === i() }}
              cx={Math.max(8, Math.min(W - 8, a.x * W))}
              cy={Math.max(8, Math.min(H - 8, (1 - a.y) * H))}
              r="8"
              onPointerDown={(e) => {
                svg.setPointerCapture(e.pointerId);
                setToma(i());
              }}
            >
              <title>{a.nombre}</title>
            </circle>
          )}
        </For>
      </svg>
      <div class="ejes-g">
        <For each={p.g.ejes ?? []}>{(e) => <span style={{ left: `${e.x * 100}%` }}>{e.t}</span>}</For>
      </div>
      <figcaption>{p.g.pie}</figcaption>
    </figure>
  );
}
/** Values being dragged, by id, in their units: the picture follows the hand. */
const [borrador, setBorrador] = createSignal<Record<string, number> | null>(null);

/** Two arguments written into the same place, as one. */
export function juntar(cs: Cambio[]): Cambio[] {
  const out: Cambio[] = [];
  for (const c of cs) {
    const ya = out.find((o) => o.i === c.i && o.f === c.f && c.i === c.f);
    if (!ya) out.push({ ...c });
    // `(a=1)` and `(b=2)` after a bare node: one pair of parentheses.
    else if (ya.por.startsWith("(") && c.por.startsWith("(")) ya.por = `${ya.por.slice(0, -1)}, ${c.por.slice(1)}`;
    else ya.por += c.por;
  }
  return out;
}

let an: AnalyserNode | null = null;
function analizador(): AnalyserNode | null {
  const m = elMotor();
  if (!m) return null;
  if (!an || an.context !== m.context) {
    an = m.context.createAnalyser();
    an.fftSize = 4096;
    an.smoothingTimeConstant = 0.8;
    m.node.connect(an);
  }
  return an;
}

function dibujo(tipo: string, v: G.Lee, texto: (id: string) => string, bandas: G.Banda[]): G.Grafico | null {
  const tempo = cancion().tempo;
  const mov = (forma: string, cuanto: string, hz: string | null, bars: string | null, max = 1) =>
    G.movimiento({ forma, bars: bars ? v(bars) : 0, hz: hz ? v(hz) : 1, cuanto: v(cuanto), fase: v("phase") || 0, tempo, idCuanto: cuanto, idHz: hz, idBars: bars, maxCuanto: max });
  if (G.ES_EQ.test(tipo)) return G.ecualizador({ tipo, v }, bandas.length ? bandas : [{ tipo, v }]);
  switch (tipo) {
    case "lowpass": case "highpass": case "bandpass": case "ladder": return G.filtro(tipo, v);
    case "svf": return G.filtro(texto("modo") === "deja un medio" ? "bandpass" : "svf", v);
    case "filtro-modulo": return G.filtro("ladder", v, { corte: "cutoff", res: "resonance", env: "cutoff_env" });
    case "adsr": return G.forma(v, undefined, v("$ms") || 1000);
    case "perc": return G.golpe(v);
    case "kick": return G.bombo(v);
    case "tom": return G.tambor(v, "release", null);
    case "hat": return G.tambor(v, "decay", "band");
    case "snare": return G.tambor(v, "wires", "band");
    case "clap": return G.tambor(v, "tail", "band");
    case "lfo": return mov(texto("onda") || "sine", "depth", "rate", "bars");
    case "wander": return G.deriva(v, "depth", 4, v("rate"), "Va solo de un lado a otro, sin repetirse. Más alto, más lejos.");
    case "rand": return G.porNota(v, "spread", 4, "Cada nota saca un valor distinto. Más alto, más dispares.", (i) => Math.sin(i * 91.7) * Math.cos(i * 37.3));
    case "vel": return G.porNota(v, "depth", 4, "Cuánto cambia según qué tan fuerte se toca.", (i) => (i / 31) * 2 - 1);
    case "key": return G.porNota(v, "depth", 4, "Cuánto cambia según qué tan aguda es la nota.", (i) => (i / 31) * 2 - 1);
    case "dust": return G.polvo(v);
    case "delay": return G.eco(v, texto("figura"));
    case "hall": case "reverb": return G.sala(v);
    case "saturate": return G.satura("drive", 1, 10)(v);
    case "tape": return G.satura("drive", 1, 10)(v);
    case "clip": return G.deforma((x) => Math.max(-1, Math.min(1, x * v("drive"))), [{ x: 0.5, y: Math.min(0.97, Math.sqrt(v("drive") / 20)), nombre: "Empuje", mover: (_x, y) => ({ drive: Math.max(0.1, y * y * 20) }) }], "La sombra es la onda como entra; la línea, dónde se corta.");
    case "bitcrush": return G.rompe(v);
    case "compressor": return G.aprieta(v("threshold"), v("ratio"), (x) => ({ threshold: x * 60 - 60 }), "Desde dónde aprieta");
    case "limiter": return G.aprieta(20 * Math.log10(v("threshold")), 50, (x) => ({ threshold: 10 ** ((x * 60 - 60) / 20) }), "Techo");
    case "glue": return G.aprieta(-6 - 24 * v("amount"), Math.max(1.05, v("ratio")), (x) => ({ amount: (-6 - (x * 60 - 60)) / 24 }), "Cuánto pega");
    case "autopan": return G.lados(v, tempo);
    case "phaser": return mov("sine", "depth", "hz", "bars");
    case "vowel": return G.movimiento({ forma: "triangle", bars: v("bars"), hz: v("hz"), cuanto: 1, tempo, idCuanto: "$", idHz: "hz", idBars: "bars", maxCuanto: 1 });
    case "chorus": return mov("sine", "depth", "rate", null, 20);
    case "osc": case "fixosc": case "pitch_osc": return G.formas([{ t: texto("onda") || "sine", st: 0, ancho: v("width") || 0.5 }]);
    case "lfo-modulo": return mov(texto("lfo_waveform") || "sine", "lfo_depth", "lfo_rate", null);
    case "tambor": return null;
    default: return null;
  }
}

export function EditorNodo(p: { abierto: Abierto }) {
  onCleanup(() => probando()?.que.startsWith("sin ") && probar(null));
  const deModulo = () => ("modulo" in p.abierto ? p.abierto : null);
  const sitio = () => ("sitio" in p.abierto ? p.abierto.sitio : null);
  const nodo = () => (sitio() ? nodoEn(sitio()!) : undefined);
  const def = () => nodoDe(catalogo(), nodo()?.tipo ?? "");
  const ajustes = createMemo(() => {
    const m = deModulo();
    return m ? ajustesDeModulo(m.modulo, m.pieza) : ajustesDeNodo(sitio()!);
  });
  const pieza = () => {
    const m = deModulo();
    const s = m && cancion().a.sonidos.findLast((x) => x.nombre === m.modulo);
    return s?.clase === "modulo" ? PIEZAS[s.tipo]?.find((x) => x.id === m!.pieza) : undefined;
  };
  const titulo = () => (deModulo() ? (pieza()?.nombre ?? "") : nodo()?.conAlias ? nodo()!.alias : tipoEnPalabras(def()?.name ?? ""));
  const lee = (de: Ajuste[]): G.Lee => (id) => borrador()?.[id] ?? de.find((a) => a.id === id)?.real() ?? 0;
  const grafico = createMemo((): G.Grafico | null => {
    const aj = ajustes();
    const v = lee(aj);
    const t = (id: string) => aj.find((a) => a.id === id)?.elegida() ?? "";
    const m = deModulo();
    if (m) {
      const todos = () => Object.fromEntries(PIEZAS.fm.flatMap((x) => ajustesDeModulo(m.modulo, x.id)).map((a) => [a.id, a]));
      if (pieza()?.tipo === "ondas") {
        const os = [1, 2, 3].filter((i) => aj.some((a) => a.id === `osc${i}_wave`));
        return os.length ? G.formas(os.map((i) => ({ t: t(`osc${i}_wave`), st: i === 1 ? 0 : v(`osc${i}_pitch`) }))) : null;
      }
      if (pieza()?.tipo === "adsr") return G.forma(v);
      if (pieza()?.tipo === "op") {
        const k = `op${Number(m.pieza.slice(2)) - 1}_`;
        return G.forma(v, { a: `${k}attack`, d: `${k}decay`, s: `${k}sustain`, r: `${k}release` });
      }
      if (pieza()?.tipo === "fm") {
        const x = todos();
        return G.fm(x.op0_ratio?.real() ?? 1, borrador()?.op1_ratio ?? x.op1_ratio?.real() ?? 1, v("mod_index"), { ratio: "op1_ratio", indice: "mod_index" });
      }
      return dibujo(pieza()?.tipo ?? "", v, t, []);
    }
    const s = sitio()!;
    const enCadena = s.tipo === "cadena" ? (cadenasDe(cancion(), s.dueno)[0] ?? []) : [];
    const bandas = enCadena
      .filter((n) => G.ES_EQ.test(nodoDe(catalogo(), n.tipo)?.name ?? ""))
      .map((n) => (n.alias === s.alias ? { tipo: def()!.name, v } : { tipo: nodoDe(catalogo(), n.tipo)!.name, v: lee0(ajustesDeNodo({ ...s, alias: n.alias })) }));
    return dibujo(def()?.name ?? "", v, t, bandas);
  });
  const lee0 = (de: Ajuste[]): G.Lee => (id) => de.find((a) => a.id === id)?.real() ?? 0;
  /** What a handle may move: a picture of two pieces reaches both. */
  const alcanza = () => {
    const m = deModulo();
    return m && pieza()?.tipo === "fm" ? [...ajustes(), ...ajustesDeModulo(m.modulo, "op2")] : ajustes();
  };
  const cadena = () => (sitio()?.tipo === "cadena" ? cadenasDe(cancion(), sitio()!.dueno) : []);
  const lugar = () => cadena()[0]?.findIndex((n) => n.alias === sitio()!.alias) ?? -1;
  return (
    <aside class="editor" aria-label={titulo()}>
      <div class="fila">
        <h2 class="titulo">{titulo()}</h2>
        <Show when={nodo()}>
          <span class="tenue">{tipoEnPalabras(def()?.name ?? "")}</span>
        </Show>
        <span class="aire" />
        <Show when={lugar() >= 0 && lugar() < cadena()[0].length - 1}>
          <button class="chico" disabled={lugar() === 0} title="Antes en la cadena" onClick={() => void cambiar(`mover ${titulo()}`, () => cadenasDe(cancion(), sitio()!.dueno).flatMap((k) => moverEfecto(cancion(), k, lugar(), lugar() - 1)))}>
            Antes
          </button>
          <button class="chico" disabled={lugar() >= cadena()[0].length - 2} title="Después en la cadena" onClick={() => void cambiar(`mover ${titulo()}`, () => cadenasDe(cancion(), sitio()!.dueno).flatMap((k) => moverEfecto(cancion(), k, lugar(), lugar() + 1)))}>
            Después
          </button>
          <button class="chico" onClick={() => { const i = lugar(); mirar({ nodo: null }); void cambiar(`sacar ${titulo()}`, () => sacarEfecto(cancion(), sitio()!.dueno, i)); }}>
            Sacar
          </button>
        </Show>
        <button class="chico" onClick={() => mirar({ nodo: null })}>Cerrar</button>
      </div>
      <Switch>
        <Match when={!ajustes().length && !nodo() && !deModulo()}>
          <p class="tenue">Ese nodo ya no está.</p>
        </Match>
        <Match when={true}>
          <Show when={grafico()}>{(g) => <Cuadro g={g()} ajustes={alcanza()} titulo={titulo()} />}</Show>
          <div class="controles">
            <For each={ajustes()}>{(a) => <Control a={a} sitio={sitio()} titulo={titulo()} />}</For>
          </div>
          <Show when={lugar() >= 0 && lugar() < cadena()[0].length - 1}>
            <button
              aria-pressed={probando()?.que === `sin ${titulo()}`}
              title="La canción sin este efecto, para oír qué hace. No cambia nada."
              onClick={() => (probando() ? probar(null) : probar({ que: `sin ${titulo()}`, texto: aplicar(texto(), sacarEfecto(cancion(), sitio()!.dueno, lugar())) }))}
            >
              {probando()?.que === `sin ${titulo()}` ? "Volver a ponerlo" : "Escuchar sin esto"}
            </button>
          </Show>
          <Show when={def()}>
            <details>
              <summary>Qué hace</summary>
              <p class="tenue">{def()!.doc}</p>
            </details>
          </Show>
        </Match>
      </Switch>
    </aside>
  );
}
export { decirDestino, palabra };
