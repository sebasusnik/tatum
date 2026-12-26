// The strip under everything: what each knob and fader of the keyboard is
// now, so nobody has to remember it.

import { For, Show, createSignal } from "solid-js";
import { aLugar } from "./cancion";
import { ajustesDePista } from "./ajustables";
import { aprender, conectar, manoDe, nuevoCc, perillas, teclado, vocesDeFaders } from "./teclado";

export function Tira() {
  const [faders, setFaders] = createSignal(false);
  return (
    <Show when={teclado()} fallback={<button class="chico" title="Las perillas toman lo que mirás, las teclas tocan la voz" onClick={() => void conectar()}>Conectar KeyLab</button>}>
      <Show
        when={nuevoCc() === null}
        fallback={
          <div class="tira">
            <span>Moviste un control que no conozco. ¿Cuál es?</span>
            <select
              aria-label="Qué control es"
              onChange={(e) => {
                const [t, i] = e.currentTarget.value.split(" ");
                if (t) aprender({ fader: t === "f", i: Number(i) });
              }}
            >
              <option value="">elegir</option>
              <For each={[0, 1, 2, 3, 4, 5, 6, 7, 8]}>{(i) => <option value={`p ${i}`}>Perilla {i + 1}</option>}</For>
              <For each={[0, 1, 2, 3, 4, 5, 6, 7, 8]}>{(i) => <option value={`f ${i}`}>Fader {i + 1}</option>}</For>
            </select>
            <button class="chico" onClick={() => aprender(null)}>Dejarlo</button>
          </div>
        }
      >
        <div class="tira">
          <button class="chico" aria-pressed={faders()} title="Ver qué es cada fader" onClick={() => setFaders(!faders())}>{faders() ? "Faders" : "Perillas"}</button>
          <Show
            when={!faders()}
            fallback={<For each={vocesDeFaders()}>{(v, i) => <Celda n={i() + 1} nombre={v} a={ajustesDePista(v)[0]} />}</For>}
          >
            <For each={perillas().hay} fallback={<span class="tenue">Tocá una voz y las perillas la toman.</span>}>{(a, i) => <Celda n={i() + 1} nombre={a.nombre} a={a} />}</For>
          </Show>
        </div>
      </Show>
    </Show>
  );
}
function Celda(p: { n: number; nombre: string; a: ReturnType<typeof ajustesDePista>[number] }) {
  const v = () => manoDe(p.a) ?? p.a.valor();
  return (
    <span class="mando" classList={{ viva: manoDe(p.a) !== undefined }} title={p.nombre}>
      <b>{p.n}</b>
      <small>{p.nombre}</small>
      <i style={{ width: `${aLugar(p.a.escala, v()) * 100}%` }} />
    </span>
  );
}
