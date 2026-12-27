// What is different from where one began, by voice and by part: seen, gone
// to, and put back one by one or a whole place at a time.

import { For, Show, createMemo, createRoot, createSignal } from "solid-js";
import { comparar, juntar, volverTodo, type Diferencia, type Renglon } from "./comparar";
import { SALIDA } from "./cancion";
import { cambiar, cancion, catalogo, elegirParte, empezarDesdeAca, foco, mirar, partida, setAviso, soltarOidos } from "./motor";

const [viendoCambios, setViendoCambios] = createSignal(false);
export { setViendoCambios, viendoCambios };
export const cambiosHechos = createMemoRaiz(() => {
  const b = partida();
  return b && catalogo() ? comparar(b, cancion(), catalogo()) : [];
});
function createMemoRaiz<T>(f: () => T) {
  return createRoot(() => createMemo(f));
}
export const deLaVoz = (voz: string | null) => cambiosHechos().filter((d) => d.voz === voz);

const renglones = createMemoRaiz(() => juntar(cambiosHechos()));
/** How many lines the list has: a voice's, or all. */
export const cuantos = (voz?: string | null) => (voz === undefined ? renglones() : renglones().filter((r) => r.voz === voz)).length;

/** Back to the start, these alone. */
export function volver(que: string, cuales: (d: Diferencia) => boolean): void {
  const b = partida();
  if (!b) return;
  void cambiar(que, (t) => volverTodo(b, t, catalogo(), cuales)).then((si) => {
    soltarOidos();
    if (si) setAviso({ t: `Listo: ${que}. Con Deshacer vuelve lo tuyo` });
  });
}

export function Cambios() {
  const [todas, setTodas] = createSignal(false);
  const voz = () => (foco().voz && foco().voz !== SALIDA ? foco().voz : null);
  const lista = createMemo(() => (todas() || !voz() ? renglones() : renglones().filter((r) => r.voz === voz())));
  /** By voice, and in it by part, in the order of the song. */
  const grupos = createMemo(() => {
    const orden = new Map(cancion().partes.map((p, i) => [p.escena.nombre, i]).reverse() as [string, number][]);
    const out: { voz: string | null; parte: string | null; ds: Renglon[] }[] = [];
    for (const d of lista()) {
      const g = out.find((x) => x.voz === d.voz && x.parte === d.parte);
      if (g) g.ds.push(d);
      else out.push({ voz: d.voz, parte: d.parte, ds: [d] });
    }
    const voces = [...new Set(out.map((g) => g.voz))];
    return out.sort((a, b) => voces.indexOf(a.voz) - voces.indexOf(b.voz) || (a.parte ? (orden.get(a.parte) ?? 999) : -1) - (b.parte ? (orden.get(b.parte) ?? 999) : -1));
  });
  const ir = (g: { voz: string | null; parte: string | null }) => {
    if (g.voz) mirar({ voz: g.voz, adentro: true, nodo: null });
    const q = cancion().partes.find((p) => p.escena.nombre === g.parte);
    if (q) elegirParte(q);
  };
  return (
    <aside class="editor paleta cambios" aria-label="Lo que cambiaste">
      <div class="fila">
        <h2 class="titulo">Lo que cambiaste</h2>
        <span class="aire" />
        <button class="chico" onClick={() => setViendoCambios(false)}>Cerrar</button>
      </div>
      <Show when={voz()}>
        <div class="fila">
          <button class="chico" aria-pressed={!todas()} onClick={() => setTodas(false)}>En {voz()} ({cuantos(voz())})</button>
          <button class="chico" aria-pressed={todas()} onClick={() => setTodas(true)}>En todo ({cuantos()})</button>
        </div>
      </Show>
      <Show when={lista().length} fallback={<p class="tenue">Nada: está como al principio.</p>}>
        <For each={grupos()}>
          {(g) => (
            <section class="grupo">
              <div class="fila">
                <button class="lugar" title="Ir ahí" onClick={() => ir(g)}>
                  <Show when={todas() || !voz()}>{g.voz ?? "La canción"} · </Show>
                  {g.parte ? `en ${g.parte}` : "en toda la canción"}
                </button>
                <span class="aire" />
                <Show when={g.ds.length > 1}>
                  <button class="chico" onClick={() => volver(`${g.voz ?? "la canción"} como al principio ${g.parte ? `en ${g.parte}` : "en lo general"}`, (d) => g.ds.some((r) => r.ds.some((x) => x.id === d.id)))}>Volver estos {g.ds.length}</button>
                </Show>
              </div>
              <For each={g.ds}>
                {(d) => (
                  <div class="cambio">
                    <span><strong>{d.que}</strong> <small>{d.dice}</small></span>
                    <Show when={d.ds.some((x) => x.volver.length)}>
                      <button class="chico" onClick={() => volver(`${d.que} como al principio`, (x) => d.ds.some((y) => y.id === x.id))}>Volver</button>
                    </Show>
                  </div>
                )}
              </For>
            </section>
          )}
        </For>
        <div class="fila pie-cambios">
          <Show when={voz() && !todas()} fallback={<button onClick={() => volver("todo como al principio", () => true)}>Volver todo al principio</button>}>
            <button onClick={() => { const v = voz(); volver(`${v} como al principio`, (d) => d.voz === v); }}>Volver toda {voz()} al principio</button>
          </Show>
          <button title="Lo de ahora pasa a ser el principio: la lista queda vacía. La canción no cambia." onClick={() => void empezarDesdeAca()}>Contar desde ahora</button>
        </div>
      </Show>
    </aside>
  );
}
