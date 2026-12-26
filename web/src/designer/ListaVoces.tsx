// The voices of the loop: which one the knobs hold, and which are in.

import { For, Show } from "solid-js";
import { NOMBRE, alternar, cambia, deAPoco, elegidaVoz, elegirVoz, setDeAPoco, suena, teclado, tocando } from "./motor";
import { VOCES, esEditable } from "./voces";

export function Voces() {
  return (
    <div class="voces">
      <For each={VOCES}>
        {({ id, nombre }, i) => {
          const espera = () => (tocando() ? cambia()[id] : undefined);
          return (
            <div class="fila-voz" classList={{ mia: id === elegidaVoz() }}>
              {esEditable(id) ? (
                <button class="nombre-voz" aria-pressed={id === elegidaVoz()} onClick={() => elegirVoz(id)}>
                  {nombre}
                </button>
              ) : (
                <span class="nombre-voz">
                  {nombre} <small>de {NOMBRE}</small>
                </span>
              )}
              <button
                class="entra"
                classList={{ espera: !!espera() }}
                aria-pressed={suena()[id]}
                aria-label={`${nombre}: ${suena()[id] ? "sacar" : "entrar"}`}
                onClick={() => alternar(id)}
              >
                {espera() === "entra" ? "Entra…" : espera() === "sale" ? "Sale…" : suena()[id] ? "Suena" : "Afuera"}
                <Show when={teclado()}>
                  <small>pad {i() < 4 ? i() + 5 : `B${i() - 3}`}</small>
                </Show>
              </button>
            </div>
          );
        }}
      </For>
      <button class="de-a-poco" aria-pressed={deAPoco()} onClick={() => setDeAPoco(!deAPoco())}>
        De a poco, en 4 compases
      </button>
    </div>
  );
}
