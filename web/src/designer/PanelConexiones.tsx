// What moves what, one line each: this, onto that, by so much, on this
// control. A new one starts at 0%, where nothing has changed yet.

import { For, Show } from "solid-js";
import {
  CONTROLES,
  DESTINOS,
  FUENTES,
  MAX_CONEXIONES,
  enCriollo,
  type Conexion,
  type Destino,
  type Fuente,
} from "./conexiones";
import { cambiarConexion, conectarCon, conexiones, curva, quitarConexion, setCurva } from "./motor";
import { MAX } from "./perillas";

const CURVAS = [
  { v: 0.55, nombre: "Suave" },
  { v: 1, nombre: "Normal" },
  { v: 1.9, nombre: "Dura" },
];

const fuentes = Object.keys(FUENTES) as Fuente[];
const destinos = Object.keys(DESTINOS) as Destino[];

export function Conexiones() {
  let lista: HTMLDivElement | undefined;
  const agregar = () => {
    const usada = (f: Fuente, d: Destino) => conexiones().some((c) => c.fuente === f && c.destino === d);
    for (const f of fuentes) for (const d of destinos) if (!usada(f, d)) {
      conectarCon(f, d);
      lista?.lastElementChild?.scrollIntoView({ block: "nearest" });
      return;
    }
  };
  // By id, so that a slider being dragged is not made again under the hand.
  const ids = () => conexiones().map((c) => c.id);
  return (
    <div class="conexiones">
      <div class="lista" ref={lista}>
      <For each={ids()} fallback={<p class="nota">Sin conexiones: cada nota suena igual.</p>}>
        {(id) => {
          const c = () => conexiones().find((x) => x.id === id) as Conexion;
          return (
            <Show when={conexiones().some((x) => x.id === id)}>
              <div class="conexion">
                <select
                  aria-label="Qué mueve"
                  value={c().fuente}
                  onChange={(e) => cambiarConexion(id, { fuente: e.currentTarget.value as Fuente })}
                >
                  <For each={fuentes}>{(f) => <option value={f}>{FUENTES[f].nombre}</option>}</For>
                </select>
                <span aria-hidden="true">→</span>
                <select
                  aria-label="Qué cambia"
                  value={c().destino}
                  onChange={(e) => cambiarConexion(id, { destino: e.currentTarget.value as Destino })}
                >
                  <For each={destinos}>{(d) => <option value={d}>{DESTINOS[d].nombre}</option>}</For>
                </select>
                <input
                  type="range"
                  min="0"
                  max={MAX}
                  aria-label="Cuánto"
                  value={c().cuanto}
                  onInput={(e) => cambiarConexion(id, { cuanto: e.currentTarget.valueAsNumber })}
                />
                <output>{Math.round((c().cuanto / MAX) * 100)}%</output>
                <select
                  aria-label="Con qué control"
                  value={String(c().control ?? "")}
                  onChange={(e) =>
                    cambiarConexion(id, { control: e.currentTarget.value ? Number(e.currentTarget.value) : null })
                  }
                >
                  <option value="">Sin control</option>
                  <For each={CONTROLES}>{(x) => <option value={String(x.cc)}>{x.nombre}</option>}</For>
                </select>
                <button class="quitar" aria-label="Quitar conexión" onClick={() => quitarConexion(id)}>
                  ×
                </button>
                <p>{enCriollo(c())}</p>
              </div>
            </Show>
          );
        }}
      </For>
      </div>
      <div class="fila">
        <button disabled={conexiones().length >= MAX_CONEXIONES} onClick={agregar}>
          Agregar conexión
        </button>
        <span class="aire" />
        <span class="nota">Teclas</span>
        <For each={CURVAS}>
          {(x) => (
            <button aria-pressed={curva() === x.v} onClick={() => setCurva(x.v)}>
              {x.nombre}
            </button>
          )}
        </For>
      </div>
    </div>
  );
}
