// Two octaves with only the notes of the song's scale: none is wrong. The
// letters of the computer play the first ones; lower on a key is harder.

import { For, createMemo, onCleanup, onMount } from "solid-js";
import { apretar, escala, notas, soltar, teclado } from "./motor";

const LETRAS = ["KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL"];
/** Computer keys and the mouse, numbered apart from a controller's notes. */
const FUERZA_LETRA = 95;

export function Teclas() {
  const teclas = createMemo(() => {
    const e = escala();
    const raiz = 36 + e.root;
    return Array.from({ length: 15 }, (_, i) => raiz + 12 * Math.floor(i / 7) + e.intervals[i % 7]);
  });
  const abajo = new Map<string, number>();
  const baja = (e: KeyboardEvent) => {
    if (e.repeat || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.target instanceof Element && e.target.closest("input, select")) return;
    const i = LETRAS.indexOf(e.code);
    if (i < 0) return;
    abajo.set(e.code, teclas()[i]);
    apretar(teclas()[i], FUERZA_LETRA);
  };
  const sube = (e: KeyboardEvent) => {
    // Under Cmd a Mac never says a letter was let go.
    if (e.key === "Meta") return todas();
    const n = abajo.get(e.code);
    if (n === undefined) return;
    abajo.delete(e.code);
    soltar(n);
  };
  // A key let go in another window is never told here.
  const todas = () => {
    for (const n of abajo.values()) soltar(n);
    abajo.clear();
  };
  onMount(() => {
    addEventListener("keydown", baja);
    addEventListener("keyup", sube);
    addEventListener("blur", todas);
  });
  onCleanup(() => {
    removeEventListener("keydown", baja);
    removeEventListener("keyup", sube);
    removeEventListener("blur", todas);
  });
  return (
    <div class="teclas">
      <For each={teclas()}>
        {(n, i) => (
          <button
            tabindex="-1"
            aria-label={`Nota ${i() + 1}`}
            classList={{ suena: notas().includes(n), raiz: i() % 7 === 0 }}
            onPointerDown={(e) => {
              const b = e.currentTarget.getBoundingClientRect();
              e.currentTarget.setPointerCapture(e.pointerId);
              apretar(n, 40 + (87 * (e.clientY - b.top)) / b.height);
            }}
            onPointerUp={() => soltar(n)}
            onPointerCancel={() => soltar(n)}
          >
            {teclado() ? "" : (LETRAS[i()]?.slice(3) ?? "")}
          </button>
        )}
      </For>
    </div>
  );
}
