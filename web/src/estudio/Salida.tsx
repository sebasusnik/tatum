// What comes out: every voice's place in the mix on one table, then the
// sends' returns, the buses and the master, and what is said once for the
// whole song.

import { For, Show, createMemo } from "solid-js";
import { GENERALES, ajustesDeEscala, ajustesDePista, ajustesGenerales } from "./ajustables";
import { CadenaDe } from "./Cadena";
import { Control, EditorNodo } from "./Nodo";
import { callar, calladas, cancion, dejarSola, foco, mirar, parteDe, relieve, solas } from "./motor";

const DE_MESA = ["level", "pan", "reverb_send", "delay_send", "sidechain"];
const EXPLICA: Record<string, string> = {
  "El bombo empuja": "Cada vez que pega el bombo, las demás bajan un instante y le dejan lugar.",
  "La sala de la canción": "Un espacio alrededor de los sonidos, como un galpón. Solo se oye en las voces que le mandan algo: columna \"a la sala\".",
  "El eco de la canción": "Repeticiones a tempo. Solo se oyen en las voces que le mandan algo: columna \"al eco\".",
};
const COLORES = ["fondo", "graves", "medios", "agudos", "aire"];

export function Salida() {
  const voces = createMemo(() => [...new Set(cancion().a.pistas.map((p) => p.nombre))]);
  const suena = (v: string) => parteDe()?.escena.pistas.some((t) => t.nombre === v) ?? false;
  /** How loud a voice is in this part, and in which ranges. */
  const deParte = (v: string) => {
    const [t, q] = [relieve()?.tracks[v], parteDe()];
    if (!t || !q || !suena(v)) return null;
    const suma = [0, 0, 0, 0, 0];
    let e = 0;
    for (let b = q.desde; b < q.desde + q.compases; b++) {
      const p = 10 ** ((t.level[b] ?? -90) / 10);
      e += p;
      t.bands[b]?.forEach((x, i) => (suma[i] += (p * x) / 100));
    }
    return { db: 10 * Math.log10(e / q.compases + 1e-9), zonas: suma.map((x) => x / (e || 1)) };
  };
  const cadenas = createMemo(() => {
    const hay = cancion().a.cadenas.map((k) => k.nombre);
    return [...new Set([...hay.filter((n) => n !== "master"), "delay_return", "reverb_return", "master"])];
  });
  const titulo = (n: string) =>
    ({ master: "Todo junto, antes de salir", reverb_return: "Lo que vuelve de la sala", delay_return: "Lo que vuelve del eco" })[n] ?? `Grupo ${n}`;
  const abierto = createMemo(() => {
    const [t, a, b] = (foco().nodo ?? "").split("/");
    return t === "e" ? { sitio: { tipo: "cadena" as const, dueno: a, alias: b } } : null;
  });
  const titulos = [...new Set(GENERALES.map((g) => g.titulo))];
  return (
    <div class="voz" classList={{ con: !!abierto() }}>
      <div class="cuerpo">
        <h1>Mesa</h1>
        <p class="tenue">Qué tan fuerte está cada voz y a qué lado. Los faders del teclado mueven el nivel; las perillas acá están sueltas.</p>
        <section class="mesa">
          <div class="fila-mesa cabeza">
            <span>{parteDe()?.escena.nombre}</span>
            <span />
            <span>nivel</span>
            <span>lado</span>
            <span>a la sala</span>
            <span>al eco</span>
            <span>se agacha con el bombo</span>
            <span>qué zonas ocupa</span>
          </div>
          <For each={voces()}>
            {(v) => {
              const as = ajustesDePista(v).filter((a) => DE_MESA.includes(a.id));
              const d = createMemo(() => deParte(v));
              return (
                <div class="fila-mesa" classList={{ calla: !suena(v) || calladas().has(v) || (solas().size > 0 && !solas().has(v)) }}>
                  <button class="nombre" title={suena(v) ? "Entrar en esta voz" : "No suena en esta parte"} onClick={() => mirar({ voz: v, nodo: null })}>{v}</button>
                  <span class="fila">
                    <button class="mini" aria-pressed={calladas().has(v)} title="Callar esta voz" onClick={() => void callar(v)}>M</button>
                    <button class="mini" aria-pressed={solas().has(v)} title="Escuchar solo esta voz" onClick={() => void dejarSola(v)}>S</button>
                  </span>
                  <For each={as}>{(a) => <Control a={a} sitio={null} titulo={v} />}</For>
                  <span class="reparto" title={d() ? `${d()!.db.toFixed(1)} dB en esta parte` : ""}>
                    <Show when={d()}>
                      <For each={COLORES}>{(z, i) => <i style={{ "flex-grow": d()!.zonas[i()] }} class={`z${i()}`} title={`${z}: ${Math.round(d()!.zonas[i()] * 100)} %`} />}</For>
                    </Show>
                  </span>
                </div>
              );
            }}
          </For>
          <div class="fila claves">
            <For each={COLORES}>{(z, i) => <span><i class={`z${i()}`} />{z}</span>}</For>
          </div>
        </section>
        <details class="global">
        <summary>Ajustes de toda la canción: tempo, escala, sala, eco y master. Cambian todas las voces a la vez.</summary>
        <For each={cadenas()}>{(n) => <CadenaDe dueno={n} titulo={titulo(n)} />}</For>
        <div class="generales">
          <section>
            <h2>Notas</h2>
            <div class="controles"><For each={ajustesDeEscala()}>{(a) => <Control a={a} sitio={null} titulo="canción" />}</For></div>
          </section>
          <For each={titulos}>
            {(t) => (
              <section>
                <h2>{t}</h2>
                <Show when={EXPLICA[t]}><p class="tenue chica">{EXPLICA[t]}</p></Show>
                <button class="chico" aria-pressed={foco().nodo === `g/${t}`} onClick={() => mirar({ nodo: foco().nodo === `g/${t}` ? null : `g/${t}` })}>{foco().nodo === `g/${t}` ? "Las perillas mueven esto: soltar" : "Moverlo con las perillas"}</button>
                <div class="controles"><For each={ajustesGenerales(t)}>{(a) => <><Control a={a} sitio={null} titulo={t} /><p class="explica">{a.que}</p></>}</For></div>
              </section>
            )}
          </For>
        </div>
        </details>
      </div>
      <Show when={abierto()} keyed>{(a) => <EditorNodo abierto={a} />}</Show>
    </div>
  );
}
