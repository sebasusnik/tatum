// The effects something goes through, in order: a voice, a bus, a send's
// return, the master. And the list of everything the engine has to add.

import { For, Show, createMemo, createSignal } from "solid-js";
import { ajustesDeNodo, type Sitio } from "./ajustables";
import { nodoDe } from "./cancion";
import { FUENTES, cadenasDe, meterEfecto } from "./ediciones";
import { cambiar, cancion, catalogo, foco, mirar } from "./motor";
import { TIPOS, tipoEnPalabras } from "./palabras";

export const claveEfecto = (dueno: string, alias: string) => `e/${dueno}/${alias}`;

/** What a node says of itself in one line: the value one would look for. */
export function resumen(s: Sitio): { dice: string; mueve: boolean } {
  const as = ajustesDeNodo(s);
  const curva = as.find((a) => a.curva());
  const wet = as.find((a) => a.id === "wet");
  const a = (wet?.puesto() || wet?.curva() ? wet : null) ?? as.find((x) => !x.opciones && x.puesto() && x.id !== "pan") ?? as.find((x) => !x.opciones && x.id !== "pan");
  const lista = as.find((x) => x.opciones && x.elegida());
  const num = a && !a.opciones ? a.escala.decir(a.valor()) : "";
  return { dice: [lista?.elegida(), num].filter(Boolean).join(" · "), mueve: !!curva };
}

export function CadenaDe(p: { dueno: string; titulo?: string; mezcla?: boolean }) {
  const [agrega, setAgrega] = createSignal<number | null>(null);
  const efectos = createMemo(() => cadenasDe(cancion(), p.dueno)[0] ?? []);
  const abrir = (clave: string) => mirar({ nodo: foco().nodo === clave ? null : clave });
  const tipo = (t: string) => tipoEnPalabras(nodoDe(catalogo(), t)?.name ?? t);
  const Mas = (q: { k: number }) => (
    <button class="mas" title="Meter un efecto acá" aria-label="Meter un efecto acá" onClick={() => setAgrega(agrega() === q.k ? null : q.k)}>+</button>
  );
  return (
    <section class="bloque efectos">
      <h2>{p.titulo ?? "Efectos, en orden"}</h2>
      <div class="cadena">
        <For each={efectos().slice(0, -1)}>
          {(n, i) => {
            const r = createMemo(() => resumen({ tipo: "cadena", dueno: p.dueno, alias: n.alias }));
            const clave = () => claveEfecto(p.dueno, n.alias);
            return (
              <>
                <Mas k={i()} />
                <div class="nodo quieto" classList={{ abierto: foco().nodo === clave(), mueve: r().mueve }}>
                  <button onClick={() => abrir(clave())}>
                    <strong>{n.conAlias ? n.alias : tipo(n.tipo)}</strong>
                    <small>{n.conAlias ? `${tipo(n.tipo)} · ` : ""}{r().dice}</small>
                  </button>
                </div>
              </>
            );
          }}
        </For>
        <Mas k={999} />
        <Show when={p.mezcla}>
          <div class="nodo quieto" classList={{ abierto: foco().nodo === "mezcla" }}>
            <button onClick={() => abrir("mezcla")}>
              <strong>mezcla</strong>
              <small>{efectos().length ? `va a ${efectos().at(-1)!.tipo}` : "nivel, lado, sala"}</small>
            </button>
          </div>
        </Show>
      </div>
      <Show when={agrega() !== null}>
        <Paleta
          cadena
          cerrar={() => setAgrega(null)}
          elegir={(t) => {
            const k = agrega()!;
            setAgrega(null);
            void cambiar(`agregar ${tipoEnPalabras(t)}`, () => meterEfecto(cancion(), catalogo(), p.dueno, k, t));
          }}
        />
      </Show>
    </section>
  );
}

const GRUPOS: [string, RegExp][] = [
  ["Lo que suena", /^(osc|fixosc|pitch_osc|kick|tom|hat|snare|clap|noise|dust)$/],
  ["Forma en el tiempo", /^(adsr|perc)$/],
  ["Lo que mueve a otros", /^(lfo|wander|rand|vel|key)$/],
  ["Filtros", /^(lowpass|highpass|bandpass|ladder|svf|vowel|autowah)$/],
  ["Ecualizar", /^(eq|bell|lowshelf|highshelf|tilt|mono)$/],
  ["Espacio y eco", /^(delay|reverb|hall|chorus|phaser|autopan|panenv|pan|capture)$/],
  ["Ensuciar", /^(saturate|tape|bitcrush|clip)$/],
  ["Volumen", /^(gain|mix|compressor|glue|limiter|transient)$/],
];
/** Everything the engine has, by what it is for; nothing left out. */
export function Paleta(p: { cadena: boolean; enCable?: boolean; elegir: (t: string) => void; cerrar: () => void }) {
  const [busca, setBusca] = createSignal("");
  const todos = () => (catalogo()?.nodes ?? []).filter((n) => n.category !== "instrument setting" && (!p.cadena || n.in_chains) && !(p.enCable && FUENTES.test(n.name)));
  const va = (n: { name: string; doc: string }) => !busca() || `${n.name} ${TIPOS[n.name] ?? ""} ${n.doc}`.toLowerCase().includes(busca().toLowerCase());
  const grupos = () => {
    const g = GRUPOS.map(([t, re]) => [t, todos().filter((n) => re.test(n.name) && va(n))] as const);
    const resto = todos().filter((n) => !GRUPOS.some(([, re]) => re.test(n.name)) && va(n));
    return [...g, ["Otros", resto] as const].filter(([, l]) => l.length);
  };
  return (
    <aside class="editor paleta" aria-label="Qué agregar">
      <div class="fila">
        <input ref={(e) => setTimeout(() => e.focus())} placeholder="Buscar" aria-label="Buscar un nodo" value={busca()} onInput={(e) => setBusca(e.currentTarget.value)} />
        <button class="chico" onClick={p.cerrar}>Cerrar</button>
      </div>
      <For each={grupos()}>
        {([t, l]) => (
          <div>
            <h2>{t}</h2>
            <div class="fila">
              <For each={l}>{(n) => <button class="chico" title={n.doc} onClick={() => p.elegir(n.name)}>{TIPOS[n.name] ?? n.name}</button>}</For>
            </div>
          </div>
        )}
      </For>
    </aside>
  );
}
