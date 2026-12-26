// The loop as rings, one a voice, the first beat at the top: where the bass
// falls against the kick is seen without reading a grid. The one in cyan
// is the voice in hand; another is taken by touching its ring.

import { For, createEffect, createMemo, onCleanup } from "solid-js";
import type { Pattern } from "@tatum/engine";
import { NOMBRE, elegidaVoz, elegirVoz, manual, mesa, notas, patrones, posicion, sola, suena, tocando } from "./motor";
import { MAX } from "./perillas";
import { esEditable, voz, type VozId } from "./voces";

const C = 260;
const R = (k: number) => 246 - k * 39;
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
  const largoNota = (id: VozId) => 0.35 + (esEditable(id) ? mesa()[id].sonido.largo / MAX : 0.4) * 0.6;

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
          const id = p.track as VozId;
          const mia = () => id === elegidaVoz();
          const r = R(k());
          const vuelta = () => (2 * Math.PI) / pasos();
          const apagada = () => !suena()[id] || !tocando() || (mia() ? manual() : sola());
          return (
            <g
              class="voz"
              classList={{ mia: mia(), apagada: apagada(), tomable: esEditable(id) }}
              onClick={() => esEditable(id) && elegirVoz(id)}
            >
              <circle class="banda" cx={C} cy={C} r={r} />
              <circle cx={C} cy={C} r={r} />
              <For each={Array.from({ length: Math.ceil(pasos() / p.length) }, (_, v) => v * p.length)}>
                {(corrido) => (
                  <For each={golpes(p).filter((g) => corrido + g.en < pasos())}>
                    {(g) => {
                      const a = () => (corrido + g.en) * vuelta();
                      const l = () => vuelta() * (g.pasos - 1 + largoNota(id));
                      return (
                        <path
                          d={`M${punto(r, a())}A${r} ${r} 0 ${l() > Math.PI ? 1 : 0} 1 ${punto(r, a() + l())}`}
                          stroke-width={4 + g.fuerza * 12}
                        />
                      );
                    }}
                  </For>
                )}
              </For>
              <path id={`arco-${p.track}`} class="guia" d={`M${punto(r - 23, 0.03)}A${r - 23} ${r - 23} 0 0 1 ${punto(r - 23, 3)}`} />
              <text>
                <textPath href={`#arco-${p.track}`}>{voz(id).nombre}</textPath>
              </text>
            </g>
          );
        }}
      </For>
      <g ref={aguja} class="aguja" classList={{ quieta: !tocando() }}>
        <path d={`M${C} ${C - 62}V4`} />
      </g>
      <text class="centro" x={C} y={C - 4}>
        {NOMBRE}
      </text>
      <text class="bajo-centro" x={C} y={C + 18}>
        {notas().length || manual() ? "tocás vos" : tocando() ? `${Math.round((pasos() / 16) * 10) / 10} compases` : "en pausa"}
      </text>
    </svg>
  );
}
