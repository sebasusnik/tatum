// The designer: the voices of a loop, one in hand. Laid out as the keyboard
// under the hands is -- the eight knobs in a row, the keys below -- so
// looking at one is looking at the other.

import { For, Match, Show, Switch, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { Anillo } from "./Anillo";
import { Conexiones } from "./PanelConexiones";
import { Pedir } from "./PanelPedir";
import { Perillas } from "./Perilla";
import { Teclas } from "./Teclas";
import { Voces } from "./ListaVoces";
import {
  abrir,
  alternarSola,
  aprender,
  aviso,
  buscarServidor,
  ccNuevo,
  conectar,
  conectarSiPuede,
  deshacer,
  despertar,
  elegida,
  elegidaVoz,
  elegir,
  esOriginal,
  estado,
  falla,
  girando,
  guardados,
  guardar,
  hayServidor,
  opciones,
  otrasCuatro,
  puedeDeshacer,
  sola,
  sonido,
  suena,
  teclado,
  tocando,
  tocar,
  ultima,
  volverAlOriginal,
  yaTocada,
} from "./motor";
import { enPalabras, numero, perilla } from "./perillas";
import { voz } from "./voces";

const mayuscula = (s: string) => s[0].toUpperCase() + s.slice(1);

/** A button clicked keeps no focus: the space bar stays play and pause. */
function sinFoco(e: MouseEvent): void {
  if (!(e.target instanceof Element && e.target.closest("button"))) return;
  e.preventDefault();
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
}

export function Designer() {
  const sugerida = createMemo(() =>
    tocando() ? (voz(elegidaVoz()).orden.find((id) => !yaTocada(id)) ?? null) : null,
  );
  const [panel, setPanel] = createSignal<"oido" | "pedir" | "conexiones">("oido");
  onMount(() => {
    void conectarSiPuede();
    void buscarServidor();
    // A browser gives sound after a gesture: any one will do, so that the
    // keyboard is not mute because the hand never went to the mouse.
    const gesto = () => void despertar();
    const atajos = (e: KeyboardEvent) => {
      if (e.target instanceof Element && e.target.closest("input, select")) return;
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
          Solo esta voz
        </button>
        <button disabled={!puedeDeshacer()} onClick={deshacer}>
          Deshacer
        </button>
        <span class="aire" />
        <span class="aviso" role="status">
          {aviso()}
        </span>
        <Show when={hayServidor()}>
          <button onClick={() => void guardar()}>Guardar</button>
          <Show when={guardados().length > 0}>
            <select
              aria-label="Abrir un guardado"
              onChange={(e) => {
                const n = e.currentTarget.value;
                e.currentTarget.value = "";
                if (n) void abrir(n);
              }}
            >
              <option value="">Abrir</option>
              <For each={guardados()}>{(n) => <option value={n}>{n}</option>}</For>
            </select>
          </Show>
        </Show>
        <Show when={teclado()} fallback={<button onClick={() => void conectar()}>Conectar KeyLab</button>}>
          <span class="conectado">{teclado()}</span>
        </Show>
      </header>

      <main>
        <div class="loop">
          <Show when={estado() === "listo"} fallback={<Espera />}>
            <Anillo />
          </Show>
          <Voces />
        </div>
        <div class="lado">
          <h1>{voz(elegidaVoz()).nombre}</h1>
          <Guia />
          <section>
            <div class="solapas" role="tablist">
              <Solapa id="oido">Elegir de oído</Solapa>
              <Solapa id="pedir">Pedir un cambio</Solapa>
              <Solapa id="conexiones">Conexiones</Solapa>
            </div>
            <Switch>
              <Match when={panel() === "oido"}>
                <div class="variantes">
                  <For each={opciones()}>
                    {(v, i) => (
                      <button aria-pressed={elegida() === i()} onClick={() => elegir(i())}>
                        {v.nombre}
                        <Show when={teclado()}>
                          <small>pad {i() + 1}</small>
                        </Show>
                      </button>
                    )}
                  </For>
                </div>
                <div class="fila">
                  <button onClick={otrasCuatro}>Otras cuatro</button>
                  <button disabled={esOriginal()} onClick={volverAlOriginal}>
                    Volver al original
                  </button>
                </div>
              </Match>
              <Match when={panel() === "pedir"}>
                <Pedir />
              </Match>
              <Match when={panel() === "conexiones"}>
                <Conexiones />
              </Match>
            </Switch>
          </section>
        </div>
      </main>

      <Perillas sugerida={sugerida()} />
      <Teclas />
    </div>
  );

  function Solapa(props: { id: "oido" | "pedir" | "conexiones"; children: string }) {
    return (
      <button role="tab" aria-selected={panel() === props.id} onClick={() => setPanel(props.id)}>
        {props.children}
      </button>
    );
  }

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
          <Show when={tocando() && !suena()[elegidaVoz()]}>
            <p class="fuera">Esta voz está afuera del loop: se oye con las teclas, o si apretás Afuera.</p>
          </Show>
          <Show
            when={ultima()}
            fallback={
              <Show
                when={elegida() >= 0}
                fallback={
                  <Show
                    when={sugerida()}
                    fallback={
                      <p class="grande">
                        {tocando() ? "Girá cualquiera, o elegí una de estas." : "Tocá las teclas, o arrancá el loop."}
                      </p>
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
