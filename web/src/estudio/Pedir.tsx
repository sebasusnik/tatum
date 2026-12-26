// Asking for something in words, from anywhere: what is in hand goes with
// it. What comes back is options to hear in the song; one stays only if
// it is chosen, and it is the same text the hands write.

import { For, Show, createMemo, createSignal } from "solid-js";
import { pistaDe, enParte } from "./cancion";
import { api, cambiar, cancion, catalogo, darVueltas, foco, objeciones, parteDe, parteElegida, probando, probar, texto, tocando, tocar } from "./motor";
import { contexto, diferencia, meter, revisar, vocabulario, type Contestado, type Opcion } from "./pedidos";

const [pedidoAbierto, setPedidoAbierto] = createSignal(false);
export { pedidoAbierto, setPedidoAbierto };
const [pensando, setPensando] = createSignal<string | null>(null);
const [falla, setFalla] = createSignal("");
interface Lista {
  o: Opcion;
  texto: string;
}
const [hecho, setHecho] = createSignal<{ pedido: string; resumen: string; opciones: Lista[]; perdidas: string[] } | null>(null);
let corte: AbortController | null = null;

/** Each answer in the song and past the engine; and what was wrong with the ones that did not go in. */
async function revisarTodas(r: Contestado): Promise<{ bien: Lista[]; mal: string[] }> {
  const bien: Lista[] = [];
  const mal: string[] = [];
  for (const o of r.opciones) {
    try {
      const t = meter(texto(), o);
      const q = await objeciones(t);
      if (q) mal.push(`${o.nombre}: ${q}`);
      else bien.push({ o, texto: t });
    } catch (e) {
      mal.push(`${o.nombre}: ${e instanceof Error ? e.message : e}`);
    }
  }
  return { bien, mal };
}

export async function pedir(pedido: string): Promise<void> {
  const cat = catalogo();
  if (!pedido.trim() || !cat) return;
  corte?.abort();
  const este = (corte = new AbortController());
  setPedidoAbierto(true);
  setHecho(null);
  setFalla("");
  setPensando(pedido);
  const c = cancion();
  const f = foco();
  const voz = f.voz && pistaDe(c, f.voz) ? f.voz : null;
  const q = parteDe();
  const sonido = (voz && ((q && enParte(q, voz)?.usa?.t) ?? pistaDe(c, voz)?.usa?.t)) || null;
  const base = { pedido, vocabulario: vocabulario(cat), contexto: contexto(c.a, { voz, escena: q?.escena.nombre ?? null, sonido }) };
  try {
    let r = revisar(await api("pedir_cancion", base, este.signal));
    let v = await revisarTodas(r);
    if (v.mal.length && corte === este) {
      const r2 = revisar(await api("pedir_cancion", { ...base, errores: v.mal.join("\n"), anterior: JSON.stringify(r) }, este.signal));
      const v2 = await revisarTodas(r2);
      if (v2.bien.length >= v.bien.length) [r, v] = [r2, v2];
    }
    if (corte === este) setHecho({ pedido, resumen: r.resumen, opciones: v.bien, perdidas: v.mal });
  } catch (e) {
    if (corte === este && !este.signal.aborted) setFalla(e instanceof Error ? e.message : String(e));
  } finally {
    if (corte === este) setPensando(null);
  }
}

const deQue = () => {
  const f = foco();
  const v = f.voz && pistaDe(cancion(), f.voz) ? f.voz : null;
  const q = parteElegida() ?? (f.adentro ? parteDe() : null);
  return v ? `sobre ${v}${q ? ` en ${q.escena.nombre}` : ""}` : q ? `sobre la parte ${q.escena.nombre}` : "sobre la canción";
};

export function CampoPedir() {
  const [t, setT] = createSignal("");
  return (
    <form
      class="campo-pedir"
      onSubmit={(e) => {
        e.preventDefault();
        void pedir(t());
        setT("");
      }}
    >
      <input value={t()} onInput={(e) => setT(e.currentTarget.value)} aria-label="Pedir algo" placeholder={`Pedime algo ${deQue()}: un patrón, una voz nueva, un cambio de sonido`} />
      <button class="chico" disabled={!t().trim()}>Pedir</button>
      <Show when={hecho() && !pedidoAbierto()}>
        <button type="button" class="chico" onClick={() => setPedidoAbierto(true)}>Ver opciones</button>
      </Show>
    </form>
  );
}

export function Pedir() {
  const oir = (x: Lista) => {
    if (probando()?.texto === x.texto) return probar(null);
    probar({ que: x.o.nombre, texto: x.texto });
    const q = parteDe();
    if (!tocando() && q) {
      darVueltas([q.desde, q.desde + q.compases]);
      void tocar(q.desde);
    }
  };
  return (
    <aside class="editor paleta" aria-label="Lo que pediste">
      <div class="fila">
        <h2 class="titulo">{hecho()?.pedido ?? pensando() ?? "Pedido"}</h2>
        <span class="aire" />
        <button class="chico" onClick={() => setPedidoAbierto(false)}>Cerrar</button>
      </div>
      <Show when={pensando()}>
        <p class="tenue">Pensando. Podés seguir trabajando mientras tanto.</p>
        <button class="chico" onClick={() => (corte?.abort(), setPensando(null), setPedidoAbierto(false))}>Cancelar</button>
      </Show>
      <Show when={falla()}><p class="malo">No salió: {falla()}</p></Show>
      <Show when={hecho()}>
        {(h) => (
          <>
            <p>{h().resumen}</p>
            <For each={h().opciones} fallback={<p class="tenue">Ninguna de las opciones entra en la canción. Probá pedirlo de otra manera.</p>}>
              {(x) => {
                const que = h().pedido;
                // On the song as it is now, not as it was when it was asked.
                const suyo = createMemo(() => {
                  try {
                    return meter(texto(), x.o);
                  } catch {
                    return x.texto;
                  }
                });
                const d = createMemo(() => diferencia(texto(), suyo()));
                return (
                  <section class="opcion" classList={{ suena: probando()?.texto === suyo() }}>
                    <strong>{x.o.nombre}</strong>
                    <p>{x.o.que}</p>
                    <div class="fila">
                      <button aria-pressed={probando()?.texto === suyo()} onClick={() => oir({ o: x.o, texto: suyo() })}>{probando()?.texto === suyo() ? "Volver a como estaba" : "Escuchar"}</button>
                      <button onClick={() => void cambiar(que, (t) => meter(t, x.o)).then((si) => si && (setHecho(null), setPedidoAbierto(false)))}>Quedarme con esta</button>
                    </div>
                    <details>
                      <summary>Qué cambia en el archivo</summary>
                      <pre><For each={d().sale}>{(l) => <span class="sale">{l}{"\n"}</span>}</For><For each={d().entra}>{(l) => <span class="entra">{l}{"\n"}</span>}</For></pre>
                    </details>
                  </section>
                );
              }}
            </For>
            <Show when={h().perdidas.length}>
              <details>
                <summary>Dejé afuera {h().perdidas.length}: el motor no {h().perdidas.length > 1 ? "las" : "la"} tomaba</summary>
                <For each={h().perdidas}>{(x) => <p class="tenue">{x}</p>}</For>
              </details>
            </Show>
          </>
        )}
      </Show>
    </aside>
  );
}
