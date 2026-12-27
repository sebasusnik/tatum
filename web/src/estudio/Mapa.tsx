// The whole song, and the same picture closer: parts along the top, a lane
// for each voice, and under the voice in hand what moves in it, one line
// from beginning to end. Coming closer shows the notes. Everything drawn
// here is taken with the hand where it is.

import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount } from "solid-js";
import { ajustar, duplicarParte, largoParte, meterVoz, moverParte, partirParte, ponerCurva, quitarCurva, quitarParte, sacarVoz } from "./ediciones";
import { SALIDA, aLugar, deLugar, enCurva, enParte, lineasDe, minutos, pasosDe, patronDe, pistaDe, type Linea, type Parte } from "./cancion";
import {
  calladas, callar, cambiar, cancion, compas, darVueltas, dejarSola, foco, irA, midiendo, mirar, oir, parteElegida, relieve, solas, soltarOidos,
  tocando, tocar, vuelta, escalera,
} from "./motor";
import { eventos } from "./notas";
import { decirDestino } from "./palabras";

const IZQ = 176;
const CURVA = 62;
const ARRIBA = 92;

/** What is on the screen, in bars. */
const [ventana, setVentana] = createSignal<[number, number]>([0, 1e9]);
let anima = 0;
export function acercar(a: number, b: number): void {
  const n = cancion().compases;
  const [da, db] = [Math.min(ventana()[0], n), Math.min(ventana()[1], n)];
  const t0 = performance.now();
  cancelAnimationFrame(anima);
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return void setVentana([a, b]);
  const paso = () => {
    const x = Math.min(1, (performance.now() - t0) / 260);
    const e = 1 - (1 - x) ** 3;
    setVentana([da + (a - da) * e, db + (b - db) * e]);
    if (x < 1) anima = requestAnimationFrame(paso);
  };
  paso();
}
export const verTodo = () => acercar(0, cancion().compases);
export function acercarA(p: Parte): void {
  const aire = p.compases * 0.06;
  acercar(Math.max(0, p.desde - aire), Math.min(cancion().compases, p.desde + p.compases + aire));
}
export const deCerca = () => {
  const [a, b] = ventana();
  return Math.min(b, cancion().compases) - a < cancion().compases * 0.98;
};

const [quietas, setQuietas] = createSignal(false);
/** The line opened tall, to be drawn with more care. */
const [grande, setGrande] = createSignal<string | null>(null);

export function Mapa() {
  let caja!: HTMLDivElement;
  const [ancho, setAncho] = createSignal(1200);
  const [altura, setAltura] = createSignal(700);
  onMount(() => {
    const r = new ResizeObserver(() => (setAncho(caja.clientWidth), setAltura(caja.clientHeight)));
    r.observe(caja);
    onCleanup(() => r.disconnect());
  });
  const c = cancion;
  const vista = createMemo<[number, number]>(() => {
    const [a, b] = ventana();
    return [Math.max(0, Math.min(a, c().compases - 1)), Math.min(b, c().compases)];
  });
  const px = () => (ancho() - IZQ - 14) / (vista()[1] - vista()[0]);
  const X = (bar: number) => IZQ + (bar - vista()[0]) * px();
  const barDe = (x: number) => vista()[0] + (x - caja.getBoundingClientRect().left - IZQ) / px();
  const seVe = (p: { desde: number; compases: number }) => p.desde < vista()[1] && p.desde + p.compases > vista()[0];
  const partes = createMemo(() => c().partes.filter(seVe));

  // A voice's lane grows when it is the one in hand.
  const abiertas = createMemo(() => {
    const v = foco().voz;
    if (!v) return [];
    const todas = lineasDe(c(), v);
    return quietas() ? [...todas].sort((a, b) => Number(b.se_mueve) - Number(a.se_mueve)) : todas.filter((l) => l.se_mueve);
  });
  const conNotas = () => px() > 26;
  const voces = createMemo(() => c().a.pistas.filter((p, i, t) => t.findLastIndex((q) => q.nombre === p.nombre) === i));
  // With a voice in hand the others step back: seen, but thin.
  const alto = (voz: string) => {
    const n = Math.max(1, voces().length);
    const libre = (altura() - ARRIBA - 12) / n - 3;
    if (!foco().voz) return Math.max(16, Math.min(46, libre));
    return voz === foco().voz ? (conNotas() ? 110 : 40) : Math.max(13, Math.min(24, (altura() * 0.42 - 60) / n));
  };
  const filas = createMemo(() => {
    let y = ARRIBA;
    return voces().map((p) => {
      const h = alto(p.nombre);
      const fila = { voz: p.nombre, y, h };
      y += h + 3;
      return fila;
    });
  });
  /** Where the lanes end, and the lines of the voice in hand begin. */
  const base = () => {
    const u = filas().at(-1);
    return u ? u.y + u.h + 10 : ARRIBA;
  };
  const total = () => base() + (foco().voz ? sube(abiertas().length) + 44 : 0) + 8;
  const altoDe = (l: Linea) => (l.destino === grande() ? 210 : CURVA);
  const sube = (n: number) => abiertas().slice(0, n).reduce((y, l) => y + altoDe(l) + 4, 0);

  createEffect(
    on(compas, (b) => {
      // Playing on, the picture follows once the line leaves it.
      if (tocando() && deCerca() && !vuelta() && b > vista()[1] - 0.05) {
        const l = vista()[1] - vista()[0];
        setVentana([vista()[1], Math.min(c().compases, vista()[1] + l)]);
      }
    }),
  );

  const rueda = (e: WheelEvent) => {
    const [a, b] = vista();
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const en = Math.max(a, Math.min(b, barDe(e.clientX)));
      const f = Math.exp(e.deltaY * 0.01);
      const l = Math.max(1, Math.min(c().compases, (b - a) * f));
      const na = Math.max(0, Math.min(c().compases - l, en - ((en - a) / (b - a)) * l));
      setVentana([na, na + l]);
    } else if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      e.preventDefault();
      const d = Math.max(-a, Math.min(c().compases - b, e.deltaX / px()));
      setVentana([a + d, b + d]);
    }
  };
  onMount(() => caja.addEventListener("wheel", rueda, { passive: false }));

  return (
    <div class="mapa" ref={caja}>
      <svg width={ancho()} height={total()} role="group" aria-label="La canción">
        <Regla X={X} barDe={barDe} px={px()} vista={vista()} />
        <Partes X={X} px={px()} partes={partes()} barDe={barDe} />
        <Energia X={X} vista={vista()} ancho={ancho()} />
        <For each={filas()}>
          {(f) => (
            <Carril {...f} X={X} px={px()} partes={partes()} ancho={ancho()} conNotas={conNotas()} />
          )}
        </For>
        <Show when={foco().voz}>
          {(v) => (
            <g transform={`translate(0 ${base()})`}>
              <title>Lo que se mueve en {v()}</title>
              <For each={abiertas()}>
                {(l, i) => (
                  <g transform={`translate(0 ${sube(i())})`}>
                    <CurvaEntera l={l} X={X} barDe={barDe} partes={partes()} ancho={ancho()} alto={altoDe(l)} />
                  </g>
                )}
              </For>
              <foreignObject x={IZQ} y={sube(abiertas().length)} width={ancho() - IZQ - 14} height="30">
                <div class="pie-curvas">
                  <Show when={abiertas().length === 0}>
                    <span>Nada se mueve en esta voz.</span>
                  </Show>
                  <button class="chico" aria-pressed={quietas()} onClick={() => setQuietas(!quietas())}>
                    {quietas() ? "Ver solo lo que se mueve" : `Ver también lo que está quieto (${lineasDe(c(), foco().voz!).filter((l) => !l.se_mueve).length})`}
                  </button>
                </div>
              </foreignObject>
            </g>
          )}
        </Show>
        <Cabezal X={X} alto={total()} vista={vista()} />
      </svg>
    </div>
  );
}

function Cabezal(p: { X: (b: number) => number; alto: number; vista: [number, number] }) {
  // Twenty positions a second; the frames between them are walked.
  let g!: SVGGElement;
  let ultimo = 0;
  let en = 0;
  createEffect(() => {
    ultimo = compas();
    en = performance.now();
  });
  let cuadro = 0;
  const paso = () => {
    const dt = tocando() ? Math.min(0.1, (performance.now() - en) / 1000) : 0;
    const b = ultimo + (dt * cancion().tempo) / 240;
    const x = p.X(b);
    g.setAttribute("transform", `translate(${x} 0)`);
    g.style.display = x < IZQ - 1 || b > p.vista[1] + 0.1 ? "none" : "";
    cuadro = requestAnimationFrame(paso);
  };
  cuadro = requestAnimationFrame(paso);
  onCleanup(() => cancelAnimationFrame(cuadro));
  return (
    <g ref={g} class="cabezal" classList={{ quieto: !tocando() }}>
      <path d={`M0 18V${p.alto}`} />
    </g>
  );
}

function Regla(p: { X: (b: number) => number; barDe: (x: number) => number; px: number; vista: [number, number] }) {
  const cada = () => [1, 2, 4, 8, 16, 32, 64].find((n) => n * p.px > 58) ?? 64;
  const marcas = () => {
    const out: number[] = [];
    for (let b = Math.ceil(p.vista[0] / cada()) * cada(); b < p.vista[1]; b += cada()) out.push(b);
    return out;
  };
  const v = () => vuelta();
  let desde: number | null = null;
  return (
    <g
      class="regla"
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        desde = p.barDe(e.clientX);
        irA(desde);
      }}
      onPointerMove={(e) => desde !== null && irA(p.barDe(e.clientX))}
      onPointerUp={() => (desde = null)}
    >
      <rect x={IZQ} y="0" width={(p.vista[1] - p.vista[0]) * p.px} height="20" />
      <Show when={v()}>{(q) => <rect class="vuelta" x={p.X(q()[0])} y="0" width={(q()[1] - q()[0]) * p.px} height="20" />}</Show>
      <For each={marcas()}>
        {(b) => (
          <text x={p.X(b) + 3} y="14">
            {p.px * cada() > 90 ? `${b + 1} · ${minutos(cancion(), b)}` : b + 1}
          </text>
        )}
      </For>
    </g>
  );
}

function Partes(p: { X: (b: number) => number; px: number; partes: Parte[]; barDe: (x: number) => number }) {
  const [arrastra, setArrastra] = createSignal<{ k: number; que: "borde" | "mover"; en: number } | null>(null);
  const c = cancion;
  return (
    <g class="partes" transform="translate(0 22)">
      <For each={c().secciones}>
        {(s) => {
          const x = () => Math.max(IZQ, p.X(s.desde));
          const w = () => p.X(s.desde + s.compases) - x() - 1;
          return (
            <Show when={w() > 2 && s.partes.length > 1}>
              <g class="seccion" onDblClick={() => acercar(s.desde, s.desde + s.compases)} onClick={() => irA(s.desde)}>
                <rect x={x()} y="0" width={w()} height="15" />
                <Show when={w() > s.nombre.length * 7}>
                  <text x={x() + 5} y="11.5">{s.nombre}</text>
                </Show>
              </g>
            </Show>
          );
        }}
      </For>
      <For each={p.partes}>
        {(q) => {
          const x = () => Math.max(IZQ, p.X(q.desde));
          const w = () => p.X(q.desde + q.compases) - x() - 1;
          const mia = () => foco().parte === q.k;
          const a = () => (arrastra()?.k === q.k ? arrastra() : null);
          return (
            <g
              class="parte"
              classList={{ mia: mia() }}
              role="button"
              tabindex="0"
              aria-pressed={mia()}
              aria-label={`Parte ${q.escena.nombre}, ${q.compases} compases`}
              onDblClick={() => (mirar({ parte: q.k }), acercarA(q))}
              onKeyDown={(e) => e.key === "Enter" && (mirar({ parte: q.k }), acercarA(q))}
              onPointerDown={(e) => {
                e.currentTarget.setPointerCapture(e.pointerId);
                const borde = p.X(q.desde + q.compases) - (e.clientX - e.currentTarget.ownerSVGElement!.getBoundingClientRect().left) < 7;
                setArrastra({ k: q.k, que: borde ? "borde" : "mover", en: p.barDe(e.clientX) });
              }}
              onPointerMove={(e) => a() && setArrastra({ ...a()!, en: p.barDe(e.clientX) })}
              onPointerUp={(e) => {
                const z = a();
                setArrastra(null);
                if (!z) return;
                const en = p.barDe(e.clientX);
                if (z.que === "borde") {
                  const n = Math.max(1, Math.round(en - q.desde));
                  if (n !== q.compases) void cambiar(`largo de ${q.escena.nombre}`, () => largoParte(cancion(), q, n));
                } else if (en < q.desde || en >= q.desde + q.compases) {
                  const donde = c().partes.find((r) => en < r.desde + r.compases / 2)?.k ?? c().partes.length;
                  void cambiar(`mover ${q.escena.nombre}`, () => moverParte(cancion(), q, donde));
                } else {
                  mirar({ parte: mia() ? null : q.k });
                  if (!tocando() && !mia()) irA(q.desde);
                }
              }}
            >
              <rect x={x()} y="17" width={Math.max(1, w())} height="24" />
              <Show when={w() > 13}>
                <foreignObject x={x()} y="17" width={w()} height="24">
                  <div class="nombre-parte">{w() > q.escena.nombre.length * 7 + 8 ? q.escena.nombre : q.escena.nombre.slice(q.seccion.length).replace(/^_/, "") || q.escena.nombre}</div>
                </foreignObject>
              </Show>
              <rect class="borde" x={p.X(q.desde + q.compases) - 7} y="17" width="7" height="24" />
              <Show when={a()?.que === "borde"}>
                <rect class="fantasma" x={p.X(q.desde)} y="17" width={Math.max(1, Math.round(a()!.en - q.desde)) * p.px} height="24" />
              </Show>
              <Show when={a()?.que === "mover" && (a()!.en < q.desde || a()!.en > q.desde + q.compases)}>
                <path class="fantasma" d={`M${p.X(c().partes.find((r) => a()!.en < r.desde + r.compases / 2)?.desde ?? c().compases)} 12v34`} />
              </Show>
            </g>
          );
        }}
      </For>
    </g>
  );
}

const nivel = (db: number) => Math.max(0, Math.min(1, (db + 46) / 36));

/** The bars of a stretch as an area, `alto` tall, mirrored on its middle. */
function silueta(v: number[], desde: number, hasta: number, X: (b: number) => number, h: number): string {
  let a = "";
  let b = "";
  const salto = Math.max(1, Math.floor(1.6 / Math.max(0.01, X(1) - X(0))));
  for (let i = desde; i < hasta; i += salto) {
    const y = (nivel(v[i] ?? -99) * h) / 2;
    a += `${a ? "L" : "M"}${X(i).toFixed(1)} ${(h / 2 - y).toFixed(1)}L${X(Math.min(hasta, i + salto)).toFixed(1)} ${(h / 2 - y).toFixed(1)}`;
    b = `L${X(Math.min(hasta, i + salto)).toFixed(1)} ${(h / 2 + y).toFixed(1)}L${X(i).toFixed(1)} ${(h / 2 + y).toFixed(1)}${b}`;
  }
  return a && `${a}${b}Z`;
}

function Energia(p: { X: (b: number) => number; vista: [number, number]; ancho: number }) {
  const d = createMemo(() => {
    const m = relieve()?.mix;
    if (!m) return "";
    const a = Math.floor(p.vista[0]);
    let t = "";
    for (let i = a; i < Math.min(m.length, Math.ceil(p.vista[1])); i++) {
      const y = 22 - Math.max(0, Math.min(1, (m[i] + 38) / 26)) * 21;
      const [x0, x1] = [Math.max(IZQ, p.X(i)), Math.min(p.ancho - 14, p.X(i + 1))];
      t += `${t ? "L" : `M${x0} 22L`}${x0.toFixed(1)} ${y.toFixed(1)}L${x1.toFixed(1)} ${y.toFixed(1)}`;
    }
    return t && `${t}V22Z`;
  });
  return (
    <g class="energia" transform="translate(0 66)">
      <foreignObject x="0" y="0" width={IZQ - 6} height="24">
        <div class="rotulo">
          <button
            class="nombre"
            aria-pressed={foco().voz === SALIDA}
            title="Lo que sale: la mesa, la sala, el eco y el master. Doble clic para entrar."
            onClick={() => mirar({ voz: foco().voz === SALIDA ? null : SALIDA, nodo: null })}
            onDblClick={() => mirar({ voz: SALIDA, adentro: true })}
          >
            {midiendo() ? "salida (midiendo)" : "salida"}
          </button>
        </div>
      </foreignObject>
      <path d={d()} />
    </g>
  );
}

function Carril(p: {
  voz: string; y: number; h: number; X: (b: number) => number; px: number; partes: Parte[]; ancho: number; conNotas: boolean;
}) {
  const mia = () => foco().voz === p.voz;
  const callada = () => calladas().has(p.voz) || (solas().size > 0 && !solas().has(p.voz));
  const nivel_ = createMemo(() => relieve()?.tracks[p.voz]?.level);
  return (
    <g class="carril" classList={{ mia: mia(), callada: callada() }} transform={`translate(0 ${p.y})`}>
      <foreignObject x="0" y="0" width={IZQ - 6} height={p.h}>
        <div class="rotulo" classList={{ fino: p.h < 20 }}>
          <button
            class="nombre"
            aria-pressed={mia()}
            onClick={() => mirar({ voz: mia() ? null : p.voz, nodo: null })}
            onDblClick={() => mirar({ voz: p.voz, adentro: true })}
          >
            {p.voz}
          </button>
          <button class="mini" aria-pressed={calladas().has(p.voz)} title="Callar esta voz" onClick={() => void callar(p.voz)}>
            M
          </button>
          <button class="mini" aria-pressed={solas().has(p.voz)} title="Escuchar solo esta voz" onClick={() => void dejarSola(p.voz)}>
            S
          </button>
        </div>
      </foreignObject>
      <For each={p.partes}>
        {(q) => {
          const pista = () => enParte(q, p.voz);
          const x = () => Math.max(IZQ, p.X(q.desde));
          const w = () => Math.max(1, Math.min(p.ancho - 14, p.X(q.desde + q.compases)) - x() - 1);
          return (
            <g
              class="celda"
              classList={{ suena: !!pista(), elegida: foco().parte === q.k }}
              onClick={() => mirar({ voz: p.voz, parte: q.k, nodo: null })}
              onDblClick={() =>
                pista()
                  ? mirar({ voz: p.voz, parte: q.k, adentro: true })
                  : void cambiar(`${p.voz} entra en ${q.escena.nombre}`, () => meterVoz(cancion(), q, p.voz))
              }
            >
              <rect x={x()} y="0" width={w()} height={p.h}>
                <title>{pista() ? `${p.voz} en ${q.escena.nombre}: ${pista()!.toca.map((t) => t.t).join(", ")}. Doble clic para entrar.` : `${p.voz} no suena en ${q.escena.nombre}. Doble clic para que entre.`}</title>
              </rect>
              <Show when={pista()}>
                {(t) => (
                  <Show
                    when={p.conNotas}
                    fallback={
                      <Show when={nivel_()} fallback={<path class="silueta" d={`M${x()} ${p.h / 2}h${w()}`} stroke-width="2" />}>
                        {(v) => <path class="silueta" d={silueta(v(), Math.max(q.desde, Math.floor(barra0(p.X, q))), q.desde + q.compases, (b) => Math.max(IZQ, Math.min(p.ancho - 14, p.X(b))), p.h)} />}
                      </Show>
                    }
                  >
                    <Notitas patron={t().toca[0]?.t ?? ""} q={q} X={p.X} h={p.h} ancho={p.ancho} />
                  </Show>
                )}
              </Show>
            </g>
          );
        }}
      </For>
    </g>
  );
}
const barra0 = (X: (b: number) => number, q: Parte) => {
  const px = X(1) - X(0);
  return q.desde + Math.max(0, (IZQ - X(q.desde)) / px);
};

/** The notes of a part, its pattern going round from the part's first bar. */
function Notitas(p: { patron: string; q: Parte; X: (b: number) => number; h: number; ancho: number }) {
  const d = createMemo(() => {
    const pat = patronDe(cancion(), p.patron);
    if (!pat) return [];
    const ns = eventos(pat, escalera());
    const largo = pasosDe(pat);
    const altas = ns.flatMap((n) => n.midis);
    const [lo, hi] = [Math.min(...altas), Math.max(...altas)];
    const filas = pat.carriles.length > 1 ? pat.carriles.length : 0;
    const g = Math.max(2, Math.min(7, p.h / 9));
    const out: { d: string; f: number }[] = [];
    const total = p.q.compases * 16;
    const px16 = (p.X(1) - p.X(0)) / 16;
    for (let v = 0; v < total; v += largo)
      for (const n of ns) {
        const s = v + n.paso;
        const x = p.X(p.q.desde + s / 16);
        if (s >= total || x < IZQ || x > p.ancho - 14) continue;
        const w = Math.max(1.5, Math.min(total - s, n.dura) * px16 - Math.min(2, px16 * 0.2));
        const ys = filas ? [(n.carril + 0.5) / filas] : (n.midis.length ? n.midis : [lo]).map((m) => (hi > lo ? 1 - (m - lo) / (hi - lo) : 0.5));
        for (const y of ys) out.push({ d: `M${x.toFixed(1)} ${(g / 2 + 2 + y * (p.h - g - 4)).toFixed(1)}h${w.toFixed(1)}`, f: n.fuerza * (n.chance < 1 ? 0.6 : 1) });
      }
    return [
      { d: out.filter((o) => o.f >= 0.65).map((o) => o.d).join(""), g, o: 1 },
      { d: out.filter((o) => o.f < 0.65).map((o) => o.d).join(""), g, o: 0.5 },
    ];
  });
  return <For each={d()}>{(z) => <path class="notitas" d={z.d} stroke-width={z.g} opacity={z.o} />}</For>;
}

// ── One line across the song ────────────────────────────────────────

/**
 * A target over the whole song. Points are dragged; between them the line
 * is drawn over with the hand; a double click puts a point or takes it.
 */
export function CurvaEntera(p: { l: Linea; X: (b: number) => number; barDe: (x: number) => number; partes: Parte[]; ancho: number; alto?: number }) {
  const H = () => p.alto ?? CURVA;
  const Y = (v: number) => 4 + (1 - aLugar(p.l.escala, v)) * (H() - 8);
  const lugar = (k: number) => p.l.tramos.find((t) => t?.parte.k === k) ?? null;
  /** The stretch under the hand, before it is written. */
  const [mano, setMano] = createSignal<{ k: number; puntos: number[] } | null>(null);
  const [cerca, setCerca] = createSignal<{ x: number; y: number; v: number } | null>(null);
  const puntosDe = (q: Parte) => (mano()?.k === q.k ? mano()!.puntos : lugar(q.k)?.puntos);
  let g!: SVGGElement;
  let trazo: { q: Parte; i: number | null; puntos: number[]; libre: { x: number; v: number }[]; movio: boolean } | null = null;
  const igual = (a: number | undefined, b: number | undefined) =>
    a !== undefined && b !== undefined && Math.abs(aLugar(p.l.escala, a) - aLugar(p.l.escala, b)) < 0.004;
  /** The part next to this one, when the line goes on into it unbroken. */
  const vecina = (q: Parte, lado: 1 | -1) => {
    const i = cancion().partes.indexOf(q) + lado;
    const r = cancion().partes[i];
    const [mia, suya] = [lugar(q.k)?.puntos, r && lugar(r.k)?.puntos];
    return r && mia && suya && r.escena !== q.escena && igual(mia.at(lado === 1 ? -1 : 0), suya.at(lado === 1 ? 0 : -1)) ? r : null;
  };

  const valorEn = (e: PointerEvent) => {
    const r = g.getBoundingClientRect();
    return deLugar(p.l.escala, 1 - (e.clientY - r.top - 4) / (H() - 8));
  };
  const abajo = (e: PointerEvent, q: Parte) => {
    if (e.button !== 0) return;
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    const puntos = [...(puntosDe(q) ?? [valorEn(e), valorEn(e)])];
    const x = e.clientX - g.ownerSVGElement!.getBoundingClientRect().left;
    let i: number | null = null;
    let mejor = 10;
    puntos.forEach((v, j) => {
      const dx = Math.abs(p.X(q.desde + (j / (puntos.length - 1)) * q.compases) - x);
      const dy = Math.abs(Y(v) - (e.clientY - g.getBoundingClientRect().top));
      if (Math.hypot(dx, dy) < mejor) {
        mejor = Math.hypot(dx, dy);
        i = j;
      }
    });
    trazo = { q, i, puntos, libre: [], movio: false };
  };
  const mover = (e: PointerEvent) => {
    const v = valorEn(e);
    const r = g.ownerSVGElement!.getBoundingClientRect();
    setCerca({ x: e.clientX - r.left, y: e.clientY - g.getBoundingClientRect().top, v });
    if (!trazo) return;
    trazo.movio = true;
    const { q } = trazo;
    if (trazo.i !== null) {
      const puntos = trazo.puntos.map((o, j) => (j === trazo!.i ? v : o));
      setMano({ k: q.k, puntos });
    } else {
      const x = Math.max(0, Math.min(1, (p.barDe(e.clientX) - q.desde) / q.compases));
      trazo.libre.push({ x, v });
      setMano({ k: q.k, puntos: dibujado(trazo.puntos, trazo.libre, 97) });
    }
    if (Math.abs(compas() - (q.desde + q.compases / 2)) <= q.compases / 2) oir(p.l.destino, v);
  };
  /** The old line, with what the hand drew where it passed. */
  const dibujado = (viejo: number[], libre: { x: number; v: number }[], n: number) => {
    const o = [...libre].sort((a, b) => a.x - b.x);
    const f = (x: number) => {
      if (!o.length || x < o[0].x || x > o.at(-1)!.x) return enCurva(viejo, x);
      const j = o.findIndex((z) => z.x >= x);
      const [a, b] = [o[Math.max(0, j - 1)], o[j]];
      return b.x === a.x ? b.v : a.v + ((b.v - a.v) * (x - a.x)) / (b.x - a.x);
    };
    return Array.from({ length: n }, (_, i) => f(i / (n - 1)));
  };
  const suelto = async () => {
    const z = trazo;
    trazo = null;
    const m = mano();
    if (!z?.movio || !m) return void setMano(null);
    const { min, max } = p.l.escala;
    const puntos = z.i !== null ? m.puntos : ajustar((x) => enCurva(m.puntos, x), max - min, Math.min(33, z.q.compases * 4 + 1));
    // A point where two parts meet is one point: both sides go with it.
    const lados = [
      { r: puntos[0] !== z.puntos[0] ? vecina(z.q, -1) : null, i: -1, v: puntos[0] },
      { r: puntos.at(-1) !== z.puntos.at(-1) ? vecina(z.q, 1) : null, i: 0, v: puntos.at(-1)! },
    ];
    await cambiar(`${decirDestino(p.l.destino)} en ${z.q.escena.nombre}`, () => [
      ...ponerCurva(cancion(), p.l, z.q, puntos),
      ...lados.flatMap(({ r, i, v }) => (r ? ponerCurva(cancion(), p.l, r, lugar(r.k)!.puntos.with(i, v)) : [])),
    ]);
    setMano(null);
    soltarOidos();
  };
  const doble = (e: MouseEvent, q: Parte) => {
    const puntos = puntosDe(q);
    if (!puntos) return;
    const x = (p.barDe(e.clientX) - q.desde) / q.compases;
    const j = Math.round(x * (puntos.length - 1));
    const encima = Math.abs(p.X(q.desde + (j / (puntos.length - 1)) * q.compases) - p.X(q.desde + x * q.compases)) < 9;
    let nuevos: number[];
    if (encima && puntos.length > 2) nuevos = puntos.filter((_, i) => i !== j);
    else {
      const v = valorEn(e as PointerEvent);
      const f = (y: number) => {
        const a = Math.floor(x * (puntos.length - 1)) / (puntos.length - 1);
        const b = a + 1 / (puntos.length - 1);
        if (y <= a || y >= b) return enCurva(puntos, y);
        return y < x ? enCurva(puntos, a) + ((v - enCurva(puntos, a)) * (y - a)) / (x - a) : v + ((enCurva(puntos, b) - v) * (y - x)) / (b - x);
      };
      nuevos = ajustar(f, p.l.escala.max - p.l.escala.min, Math.min(33, q.compases * 4 + 1));
    }
    void cambiar(`${decirDestino(p.l.destino)} en ${q.escena.nombre}`, () => ponerCurva(cancion(), p.l, q, nuevos));
  };
  const aqui = () => {
    const q = p.partes.find((r) => compas() >= r.desde && compas() < r.desde + r.compases);
    const v = q && puntosDe(q);
    return v ? enCurva(v, (compas() - q.desde) / q.compases) : null;
  };

  return (
    <g class="linea" ref={g} classList={{ quieta: !p.l.se_mueve }}>
      <foreignObject x="0" y="0" width={IZQ - 6} height={H()}>
        <button class="rotulo-linea" title={`${p.l.escala.que}. Tocá para agrandar.`} aria-expanded={grande() === p.l.destino} onClick={() => setGrande(grande() === p.l.destino ? null : p.l.destino)}>
          <span>{decirDestino(p.l.destino)}</span>
          <output>{aqui() === null ? "" : p.l.escala.decir(aqui()!)}</output>
        </button>
      </foreignObject>
      <For each={p.partes}>
        {(q) => {
          const x0 = () => Math.max(IZQ, p.X(q.desde));
          const w = () => Math.max(1, Math.min(p.ancho - 14, p.X(q.desde + q.compases)) - x0());
          const d = () => {
            const v = puntosDe(q);
            if (!v) return "";
            const [a, b] = [(x0() - p.X(q.desde)) / (p.X(q.desde + q.compases) - p.X(q.desde)), (x0() + w() - p.X(q.desde)) / (p.X(q.desde + q.compases) - p.X(q.desde))];
            const xs = [a, ...v.map((_, i) => i / (v.length - 1)).filter((t) => t > a && t < b), b];
            return xs.map((t, i) => `${i ? "L" : "M"}${p.X(q.desde + t * q.compases).toFixed(1)} ${Y(enCurva(v, t)).toFixed(1)}`).join("");
          };
          return (
            <g>
              <rect
                class="papel"
                classList={{ vacio: !puntosDe(q), elegida: foco().parte === q.k }}
                x={x0()}
                y="0"
                width={w()}
                height={H()}
                onPointerDown={(e) => abajo(e, q)}
                onPointerMove={mover}
                onPointerUp={() => void suelto()}
                onPointerCancel={() => ((trazo = null), setMano(null))}
                onPointerLeave={() => !trazo && setCerca(null)}
                onDblClick={(e) => doble(e, q)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  if (lugar(q.k)) void cambiar(`sin ${decirDestino(p.l.destino)} en ${q.escena.nombre}`, () => quitarCurva(cancion(), p.l.destino, q));
                }}
              />
              <path class="trazo" d={d()} />
            </g>
          );
        }}
      </For>
      <For each={p.partes.filter((q) => p.X(q.desde + q.compases) - p.X(q.desde) > (puntosDe(q)?.length ?? 0) * 9)}>
        {(q) => (
          <For each={mano()?.k === q.k ? [] : (puntosDe(q) ?? [])}>
            {(v, i) => {
              const x = () => p.X(q.desde + (i() / (puntosDe(q)!.length - 1)) * q.compases);
              return (
                <Show when={x() >= IZQ && x() <= p.ancho - 13 && !(i() === 0 && vecina(q, -1))}>
                  <circle class="punto" cx={x()} cy={Y(v)} r="3.5" />
                </Show>
              );
            }}
          </For>
        )}
      </For>
      <Show when={cerca()}>
        {(z) => (
          <text class="lectura" x={Math.min(p.ancho - 90, z().x + 10)} y={Math.max(12, Math.min(H() - 4, z().y - 8))}>
            {p.l.escala.decir(z().v)}
          </text>
        )}
      </Show>
    </g>
  );
}

/** What can be done with the part in hand. */
export function AccionesParte() {
  const q = parteElegida;
  const c = cancion;
  return (
    <Show when={q()}>
      {(p) => (
        <div class="acciones">
          <strong>{p().escena.nombre}</strong>
          <span class="tenue">
            {p().compases} compases · {minutos(c(), p().desde)}
          </span>
          <button onClick={() => (darVueltas([p().desde, p().desde + p().compases]), void (tocando() || tocar(p().desde)))} aria-pressed={vuelta()?.[0] === p().desde}>
            Dar vueltas acá
          </button>
          <button onClick={() => acercarA(p())}>Ver de cerca</button>
          <button
            onClick={() => {
              let nombre = "";
              const q = p();
              void cambiar(`duplicar ${q.escena.nombre}`, () => {
                const r = duplicarParte(cancion(), q);
                nombre = r.nombre;
                return r.cambios;
              }).then((bien) => bien && mirar({ parte: c().partes.find((x) => x.escena.nombre === nombre)?.k ?? null }));
            }}
          >
            Duplicar
          </button>
          <button
            disabled={p().compases < 2}
            onClick={() => {
              const en = compas() > p().desde && compas() < p().desde + p().compases ? Math.round(compas() - p().desde) : p().compases / 2;
              const q = p();
              void cambiar(`partir ${q.escena.nombre}`, () => partirParte(cancion(), q, en).cambios);
            }}
          >
            Partir en dos
          </button>
          <Show when={foco().voz && pistaDe(c(), foco().voz!)}>
            <button
              onClick={() => {
                const v = foco().voz!;
                const q = p();
                const esta = enParte(q, v);
                void cambiar(`${v} ${esta ? "sale de" : "entra en"} ${p().escena.nombre}`, () => (esta ? sacarVoz : meterVoz)(cancion(), q, v));
              }}
            >
              {enParte(p(), foco().voz!) ? `Sacar ${foco().voz}` : `Meter ${foco().voz}`}
            </button>
          </Show>
          <button
            disabled={c().partes.length < 2}
            onClick={() => {
              const esta = p();
              void cambiar(`quitar ${esta.escena.nombre}`, () => quitarParte(cancion(), esta));
              mirar({ parte: null });
            }}
          >
            Quitar
          </button>
        </div>
      )}
    </Show>
  );
}
