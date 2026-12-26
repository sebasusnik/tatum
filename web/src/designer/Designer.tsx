// The designer: one voice, inside its loop. Laid out as the keyboard under
// the hands is -- the eight knobs in a row, the keys below -- so looking at
// one is looking at the other.

import { For, Show, createMemo, onCleanup, onMount } from "solid-js";
import { Anillo } from "./Anillo";
import { Perillas } from "./Perilla";
import { Teclas } from "./Teclas";
import {
  alternarSola,
  aprender,
  aviso,
  ccNuevo,
  conectar,
  conectarSiPuede,
  deshacer,
  despertar,
  elegida,
  elegir,
  estado,
  falla,
  girando,
  opciones,
  otrasCuatro,
  puedeDeshacer,
  sola,
  sonido,
  teclado,
  tocadas,
  tocando,
  tocar,
  ultima,
  volverAlOriginal,
} from "./motor";
import { ORDEN, ORIGINAL, enPalabras, iguales, numero, perilla } from "./perillas";

const mayuscula = (s: string) => s[0].toUpperCase() + s.slice(1);

/** A button clicked keeps no focus: the space bar stays play and pause. */
function sinFoco(e: MouseEvent): void {
  if (!(e.target instanceof Element && e.target.closest("button"))) return;
  e.preventDefault();
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
}

export function Designer() {
  const sugerida = createMemo(() => (tocando() ? (ORDEN.find((id) => !tocadas().includes(id)) ?? null) : null));
  onMount(() => {
    void conectarSiPuede();
    // A browser gives sound after a gesture: any one will do, so that the
    // keyboard is not mute because the hand never went to the mouse.
    const gesto = () => void despertar();
    const atajos = (e: KeyboardEvent) => {
      if (e.code === "KeyZ" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        deshacer();
      } else if (!e.metaKey && !e.ctrlKey && e.key.length === 1) void despertar();
      if (e.code === "Space" && !e.repeat && !(e.target instanceof HTMLButtonElement)) {
        e.preventDefault();
        void tocar();
      }
    };
    addEventListener("pointerdown", gesto);
    addEventListener("keydown", atajos);
    onCleanup(() => {
      removeEventListener("pointerdown", gesto);
      removeEventListener("keydown", atajos);
    });
  });

  return (
    <div class="designer" onMouseDown={sinFoco}>
      <header>
        <button class="tocar" classList={{ llama: !tocando() }} onClick={() => void tocar()}>
          {estado() === "cargando" ? "Cargando" : tocando() ? "Pausa" : "Tocar"}
        </button>
        <button aria-pressed={sola()} onClick={alternarSola}>
          Solo el bajo
        </button>
        <button disabled={!puedeDeshacer()} onClick={deshacer}>
          Deshacer
        </button>
        <span class="aire" />
        <span class="aviso" role="status">
          {aviso()}
        </span>
        <Show when={teclado()} fallback={<button onClick={() => void conectar()}>Conectar KeyLab</button>}>
          <span class="conectado">{teclado()}</span>
        </Show>
      </header>

      <main>
        <div class="loop">
          <Show when={estado() === "listo"} fallback={<Espera />}>
            <Anillo />
          </Show>
        </div>
        <div class="lado">
          <h1>Bajo y sub</h1>
          <Guia />
          <section>
            <h2>Elegir de oído</h2>
            <div class="variantes">
              <For each={opciones()}>
                {(v, i) => (
                  <button aria-pressed={elegida() === i()} onClick={() => elegir(i())}>
                    {v.nombre}
                  </button>
                )}
              </For>
            </div>
            <div class="fila">
              <button onClick={otrasCuatro}>Otras cuatro</button>
              <button disabled={iguales(sonido(), ORIGINAL)} onClick={volverAlOriginal}>
                Volver al original
              </button>
            </div>
          </section>
        </div>
      </main>

      <Perillas sugerida={sugerida()} />
      <Teclas />
    </div>
  );

  function Espera() {
    return (
      <p class="espera">
        <Show when={estado() === "error"} fallback={estado() === "cargando" ? "Cargando el motor" : "Apretá Tocar"}>
          No pude cargar el sonido. {falla()}
        </Show>
      </p>
    );
  }

  /** One line of help at a time: the control nobody owns, the knob in the hand, or the next to try. */
  function Guia() {
    return (
      <div class="guia-texto" aria-live="polite">
        <Show
          when={ccNuevo() === null}
          fallback={
            <>
              <p class="grande">¿Qué perilla es esa?</p>
              <p>
                Moviste un control que no conozco. Tocá en la pantalla la perilla que querés que mueva, o{" "}
                <button class="enlace" onClick={() => aprender(null)}>
                  dejalo sin uso
                </button>
                .
              </p>
            </>
          }
        >
          <Show
            when={ultima()}
            fallback={
              <Show
                when={elegida() >= 0}
                fallback={
                  <Show
                    when={sugerida()}
                    fallback={
                      <p class="grande">{tocando() ? "Girá cualquiera, o elegí una de estas." : "Tocá las teclas, o arrancá el loop."}</p>
                    }
                  >
                    {(id) => (
                      <>
                        <p class="grande">
                          Probá la perilla {numero(id())}, {id()}.
                        </p>
                        <p>{perilla(id()).que}</p>
                      </>
                    )}
                  </Show>
                }
              >
                <p class="grande">{opciones()[elegida()]?.nombre}.</p>
                <p>Apretá de nuevo para volver a como estaba, y compará.</p>
              </Show>
            }
          >
            {(id) => (
              <>
                <p class="grande">
                  {mayuscula(id())}: {enPalabras(id(), sonido()[id()])}
                </p>
                <p>
                  {perilla(id()).que}
                  <Show when={!girando() && sugerida()}>
                    {(sigue) => (
                      <strong>
                        {" "}
                        Ahora probá la {numero(sigue())}, {sigue()}.
                      </strong>
                    )}
                  </Show>
                </p>
              </>
            )}
          </Show>
        </Show>
      </div>
    );
  }
}
