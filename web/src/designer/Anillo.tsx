// The loop as rings, one a voice, the first beat at the top: where the bass
// falls against the kick is seen without reading a grid. The outer ring, in
// cyan, is the voice under design.

import { For, createEffect, createMemo, onCleanup } from "solid-js";
import type { Pattern } from "@tatum/engine";
import { NOMBRE, manual, notas, patrones, posicion, sola, sonido, tocando } from "./motor";
import { MAX } from "./perillas";

const NOMBRES: Record<string, string> = { bajo: "Bajo y sub", pum: "Bombo", fig: "Figura" };
const C = 260;
const R = (k: number) => 236 - k * 56;
const punto = (r: number, a: number) => `${C + r * Math.sin(a)} ${C - r * Math.cos(a)}`;
const mcd = (a: number, b: number): number => (b ? mcd(b, a % b) : a);

/** Where each note starts, how long it is held, and how hard it is. */
function golpes(p: Pattern): { en: number; pasos: number; fuerza: number }[] {
  const out: { en: number; pasos: number; fuerza: number }[] = [];
  for (const lane of p.lanes) {
    lane.steps.forEach((s, i) => {
      if (s.kind === "tie") {
        const ultimo = out[out.length - 1];
        if (ultimo) ultimo.pasos++;
      } else if (s.kind !== "rest") out.push({ en: i, pasos: 1, fuerza: s.velocity ?? 1 });
    });
  }
  return out;
}

export function Anillo() {
  /** The ring is as many steps as every pattern needs to come round. */
  const larga = createMemo(() => [...patrones()].sort((a, b) => b.length - a.length)[0]);
  const pasos = createMemo(() => {
    const vuelta = patrones().reduce((n, p) => (n * p.length) / mcd(n, p.length), 16);
    // Too long to read: the longest pattern once, the others cut to it.
    return vuelta <= 96 ? vuelta : (larga()?.length ?? 16);
  });
  const largoNota = () => 0.35 + (sonido().largo / MAX) * 0.6;

  let aguja!: SVGGElement;
  let desde = 0;
  let paso = 0;
  createEffect(() => {
    const q = posicion();
    if (!q) return;
    const l = larga();
    // `step` is the song's next one, not the one sounding.
    const nuevo = l?.length === pasos() ? (q.tracks[l.track] ?? 0) : Math.max(0, q.step - 1) % pasos();
    if (nuevo !== paso) {
      paso = nuevo;
      desde = performance.now();
    }
  });
  let cuadro = 0;
  const quieto = matchMedia("(prefers-reduced-motion: reduce)");
  const girar = () => {
    const q = posicion();
    if (q && tocando()) {
      const dura = 60000 / q.tempo / 4;
      const resto = quieto.matches ? 0 : Math.min(1, (performance.now() - desde) / dura);
      aguja.setAttribute("transform", `rotate(${((paso + resto) / pasos()) * 360} ${C} ${C})`);
    }
    cuadro = requestAnimationFrame(girar);
  };
  cuadro = requestAnimationFrame(girar);
  onCleanup(() => cancelAnimationFrame(cuadro));

  return (
    <svg class="anillo" viewBox="0 0 520 520" role="img" aria-label="El loop: un anillo por voz, el primer tiempo arriba">
      <For each={patrones()}>
        {(p, k) => {
          const mia = k() === 0;
          const r = R(k());
          const vuelta = (2 * Math.PI) / pasos();
          const apagada = () => (mia ? manual() || !tocando() : sola() || !tocando());
          return (
            <g class={mia ? "voz mia" : "voz"} classList={{ apagada: apagada() }}>
              <circle cx={C} cy={C} r={r} />
              <For each={Array.from({ length: Math.ceil(pasos() / p.length) }, (_, v) => v * p.length)}>
                {(corrido) => (
                  <For each={golpes(p).filter((g) => corrido + g.en < pasos())}>
                    {(g) => {
                      const a = (corrido + g.en) * vuelta;
                      const l = () => vuelta * (mia ? g.pasos - 1 + largoNota() : g.pasos * 0.6);
                      return (
                        <path
                          d={`M${punto(r, a)}A${r} ${r} 0 0 1 ${punto(r, a + l())}`}
                          stroke-width={6 + g.fuerza * 16}
                        />
                      );
                    }}
                  </For>
                )}
              </For>
              <path id={`arco-${p.track}`} class="guia" d={`M${punto(r - 32, 0.02)}A${r - 32} ${r - 32} 0 0 1 ${punto(r - 32, 3)}`} />
              <text>
                <textPath href={`#arco-${p.track}`}>{NOMBRES[p.track] ?? p.track}</textPath>
              </text>
            </g>
          );
        }}
      </For>
      <g ref={aguja} class="aguja" classList={{ quieta: !tocando() }}>
        <path d={`M${C} ${C - 78}V4`} />
      </g>
      <text class="centro" x={C} y={C - 2}>
        {NOMBRE}
      </text>
      <text class="bajo-centro" x={C} y={C + 24}>
        {notas().length || manual() ? "tocás vos" : tocando() ? `${Math.round((pasos() / 16) * 10) / 10} compases` : "en pausa"}
      </text>
    </svg>
  );
}
