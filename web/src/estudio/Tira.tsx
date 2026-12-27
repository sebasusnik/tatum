// The strip under everything: what each knob and fader of the keyboard is
// now, so nobody has to remember it.

import { For, Show, createSignal } from "solid-js";
import { SALIDA, aLugar } from "./cancion";
import { cara, foco } from "./motor";
import { ajustesDePista } from "./ajustables";
import { volumenDe } from "./ayudas";
import { aprender, conectar, manoDe, nuevoCc, perillas, sonidoDeVoz, teclado, ultimo, vocesDeFaders } from "./teclado";

export function Tira() {
  const [faders, setFaders] = createSignal(false);
  return (
    <Show when={teclado()} fallback={<div class="tira"><button class="invita" onClick={() => void conectar()}>Conectar el teclado</button><span class="tenue">Si Chrome pide permiso, aceptá. Las teclas tocan la voz elegida y las perillas la cambian.</span></div>}>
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
          <span class="conectado" title={teclado() ?? ""}>Teclado conectado</span>
          <Show when={!(foco().adentro && foco().voz !== SALIDA && cara() !== "dentro") || faders()} fallback={<span class="tenue">Las teclas tocan {foco().voz}. Las perillas 1 a 8 son las que ves arriba.</span>}>
          <Show when={ultimo()}>{(u) => <span class="dijo"><strong>{u().nombre}</strong> {u().dice} <span class="tenue">{u().que}</span></span>}</Show>
          </Show>
          <button class="chico" aria-pressed={faders()} title="Ver qué es cada fader" onClick={() => setFaders(!faders())}>{faders() ? "Ver perillas" : "Ver faders"}</button>
          <Show
            when={!faders()}
            fallback={<For each={vocesDeFaders()}>{(v, i) => <Celda n={i() + 1} nombre={v} a={volumenDe(v, sonidoDeVoz(v))!} />}</For>}
          >
            <Show when={!(foco().adentro && foco().voz !== SALIDA && cara() !== "dentro")}><For each={perillas().hay}>{(a, i) => <Show when={a}>{(x) => <Celda n={i() + 1} nombre={x().nombre} a={x()} />}</Show>}</For></Show>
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
