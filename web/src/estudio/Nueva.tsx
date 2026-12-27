// A voice that was not there: its kind is chosen, it comes in with a sound
// and a pattern in the part one is at, and one is inside it.

import { For, createSignal } from "solid-js";
import { CLASES, vozNueva } from "./crear";
import { cambiar, cancion, mirar, parteDe } from "./motor";
import { pedir } from "./Pedir";

const [creando, setCreando] = createSignal(false);
export { creando, setCreando };

export function Nueva() {
  const [n, setN] = createSignal("");
  const crear = async (clase: string) => {
    let nombre = "";
    const q = parteDe();
    const bien = await cambiar("voz nueva", () => {
      const r = vozNueva(cancion(), q, clase, n());
      nombre = r.nombre;
      return r.texto;
    });
    if (!bien) return;
    setCreando(false);
    mirar({ voz: nombre, parte: q?.k ?? null, adentro: true, nodo: null });
  };
  return (
    <aside class="editor paleta" aria-label="Voz nueva">
      <div class="fila">
        <h2 class="titulo">Voz nueva en {parteDe()?.escena.nombre}</h2>
        <span class="aire" />
        <button class="chico" onClick={() => setCreando(false)}>Cerrar</button>
      </div>
      <input value={n()} onInput={(e) => setN(e.currentTarget.value)} placeholder="Nombre, si querés" aria-label="Nombre de la voz" />
      <p class="tenue">Un punto de partida para tocar: el sonido y las notas se cambian adentro.</p>
      <div class="clases">
        <For each={CLASES}>
          {(k) => (
            <button onClick={() => void crear(k.id)}>
              <strong>{k.nombre}</strong>
              <span>{k.que}</span>
            </button>
          )}
        </For>
      </div>
      <form
        class="fila"
        onSubmit={(e) => {
          e.preventDefault();
          const t = new FormData(e.currentTarget).get("que")?.toString().trim();
          if (t) (setCreando(false), void pedir(`Una voz nueva${n() ? ` llamada ${n()}` : ""}: ${t}`));
        }}
      >
        <input name="que" placeholder="O contame cómo la querés" aria-label="Describir la voz" />
        <button>Pedir</button>
      </form>
    </aside>
  );
}
