// One knob: dragged up or right, turned with the arrows, or by the knob of
// the keyboard with the same number. Its two ends say what they are.

import { For } from "solid-js";
import { aprender, ccNuevo, girar, sonido, ultima } from "./motor";
import { MAX, PERILLAS, enPalabras, limitar, numero, type Id } from "./perillas";

const A = 2.36;
const en = (a: number, r: number) => `${50 + r * Math.sin(a)} ${50 - r * Math.cos(a)}`;

function Perilla(props: { id: Id; menos: string; mas: string; sugerida: boolean }) {
  let desde: { x: number; y: number; v: number } | null = null;
  const v = () => sonido()[props.id];
  const angulo = () => -A + (2 * A * v()) / MAX;
  const n = numero(props.id);
  return (
    <div
      class="perilla"
      classList={{ sugerida: props.sugerida, viva: ultima() === props.id, elegible: ccNuevo() !== null }}
      data-id={props.id}
      role="slider"
      tabindex="0"
      aria-label={`Perilla ${n}, ${props.id}`}
      aria-valuemin="0"
      aria-valuemax={MAX}
      aria-valuenow={limitar(v())}
      aria-valuetext={enPalabras(props.id, v())}
      onPointerDown={(e) => {
        if (ccNuevo() !== null) return aprender(props.id);
        e.currentTarget.setPointerCapture(e.pointerId);
        desde = { x: e.clientX, y: e.clientY, v: v() };
      }}
      onPointerMove={(e) => {
        if (!desde) return;
        const d = desde.y - e.clientY + (e.clientX - desde.x);
        if (d !== 0) girar(props.id, desde.v + (d * MAX) / 190);
      }}
      onPointerUp={() => (desde = null)}
      onPointerCancel={() => (desde = null)}
      onKeyDown={(e) => {
        const d = { ArrowUp: 4, ArrowRight: 4, ArrowDown: -4, ArrowLeft: -4 }[e.key];
        if (d) {
          e.preventDefault();
          girar(props.id, limitar(v() + d));
        } else if (e.key === "Enter" && ccNuevo() !== null) aprender(props.id);
      }}
    >
      <span class="nombre">
        <i>{n}</i> {props.id}
      </span>
      <svg viewBox="0 0 100 88" aria-hidden="true">
        <path class="pista" d={`M${en(-A, 40)}A40 40 0 1 1 ${en(A, 40)}`} />
        <path class="valor" d={`M${en(-A, 40)}A40 40 0 ${angulo() + A > Math.PI ? 1 : 0} 1 ${en(angulo() + 0.001, 40)}`} />
        <path class="marca" d={`M${en(angulo(), 12)}L${en(angulo(), 30)}`} />
      </svg>
      <span class="puntas">
        <span>{props.menos}</span>
        <span>{props.mas}</span>
      </span>
    </div>
  );
}

export function Perillas(props: { sugerida: Id | null }) {
  return (
    <div class="perillas">
      <For each={PERILLAS}>{(p) => <Perilla {...p} sugerida={props.sugerida === p.id} />}</For>
    </div>
  );
}
