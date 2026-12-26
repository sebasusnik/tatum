// A change in words, and three ways of taking it. Nothing sounds until one
// is chosen, and each is of the sound there was when it was asked.

import { For, Show, createSignal } from "solid-js";
import { DESTINOS, FUENTES } from "./conexiones";
import { elegidaVoz, hayServidor, pedir, pidiendo, respuesta, usarPropuesta } from "./motor";
import { resumirCambios, type Propuesta } from "./pedidos";

const detalle = (p: Propuesta) =>
  [
    resumirCambios(p.cambios),
    ...p.conexiones.map((c) => `${FUENTES[c.fuente].nombre} → ${DESTINOS[c.destino].nombre}, ${c.cuanto}%`),
  ]
    .filter(Boolean)
    .join("; ");

export function Pedir() {
  const [texto, setTexto] = createSignal("");
  const [usada, setUsada] = createSignal<Propuesta | null>(null);
  return (
    <div class="pedir">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          setUsada(null);
          void pedir(texto());
        }}
      >
        <input
          aria-label="Qué querés cambiar"
          placeholder="más oscuro, pero que no pierda golpe"
          maxLength={500}
          value={texto()}
          onInput={(e) => setTexto(e.currentTarget.value)}
        />
        <button disabled={pidiendo() || !texto().trim()}>{pidiendo() ? "Pensando" : "Pedir"}</button>
      </form>
      <Show when={respuesta()?.voz === elegidaVoz() ? respuesta() : null}>
        {(r) => (
          <>
            <p>{r().resumen}</p>
            <div class="propuestas">
              <For each={r().propuestas}>
                {(p) => (
                  <button
                    aria-pressed={usada() === p}
                    onClick={() => {
                      setUsada(p);
                      usarPropuesta(p);
                    }}
                  >
                    {p.nombre}
                    <small>{detalle(p)}</small>
                  </button>
                )}
              </For>
            </div>
          </>
        )}
      </Show>
      <p class="nota">
        {hayServidor()
          ? "Lo simple se resuelve acá. Lo demás lo interpreta Claude, con tu cuenta."
          : "Acá solo entiende palabras sueltas, como “más sucio”."}
      </p>
    </div>
  );
}
