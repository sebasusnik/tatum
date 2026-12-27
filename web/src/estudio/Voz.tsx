// A voice from inside, in the order it sounds: what it plays, what it is
// made of, what it goes through, and its place among the others.

import { For, Show, createMemo, createSignal } from "solid-js";
import { cuantos, deLaVoz, setViendoCambios, viendoCambios } from "./Cambios";
import { ajustesDePista } from "./ajustables";
import { enParte, pistaDe, sonidoDe } from "./cancion";
import { EnPalabras } from "./EnPalabras";
import { Grafo } from "./Grafo";
import { Control, EditorNodo, type Abierto } from "./Nodo";
import { Figura, Notas } from "./Rejilla";
import { cambiar, cancion, cara, dejarSola, elegirParte, foco, mirar, parteDe, relieve, setCara, solas, type Cara } from "./motor";
import { borrarVoz, nombreValido, renombrarVoz } from "./crear";
import { meterVoz } from "./ediciones";

export function Voz(p: { voz: string }) {
  const parte = parteDe;
  /** The nearest part this voice plays in: offered, never gone to by itself. */
  const cercana = () => {
    const q = parte();
    return cancion().partes.filter((x) => enParte(x, p.voz)).sort((a, b) => Math.abs(a.desde - (q?.desde ?? 0)) - Math.abs(b.desde - (q?.desde ?? 0)))[0];
  };
  const pista = () => (parte() ? enParte(parte()!, p.voz) : undefined);
  const sonido = () => pista()?.usa?.t ?? pistaDe(cancion(), p.voz)?.usa?.t ?? "";
  const abierto = createMemo((): Abierto | null => {
    const [t, a, b] = (foco().nodo ?? "").split("/");
    if (t === "s") return { sitio: { tipo: "sonido", dueno: a, alias: b } };
    if (t === "e") return { sitio: { tipo: "cadena", dueno: a, alias: b } };
    if (t === "m") return { modulo: a, pieza: b };
    return null;
  });
  return (
    <div class="voz" classList={{ con: foco().nodo !== null }}>
      <div class="cuerpo">
        <Voces voz={p.voz} />
        <div class="fila">
          <Nombre voz={p.voz} />
          <button aria-pressed={solas().has(p.voz)} title="Callar las demás para oír bien esta" onClick={() => void dejarSola(p.voz)}>{solas().has(p.voz) ? "Sola: volver con las demás" : "Escucharla sola"}</button>
          <button classList={{ hay: deLaVoz(p.voz).length > 0 }} aria-pressed={viendoCambios()} onClick={() => setViendoCambios(!viendoCambios())}>
            {deLaVoz(p.voz).length ? `Lo que cambiaste (${cuantos(p.voz)})` : "Sin cambios"}
          </button>
        </div>
        <Partecitas voz={p.voz} />
        <Show when={parte() && !pista()}>
          <p class="falta">
            <strong>{p.voz} no suena en {parte()!.escena.nombre}.</strong>
            <Show when={cercana()}>{(q) => <button onClick={() => elegirParte(q())}>Ir a {q().escena.nombre}, donde sí</button>}</Show>
            <button onClick={() => void cambiar(`${p.voz} entra en ${parte()!.escena.nombre}`, () => meterVoz(cancion(), parte()!, p.voz))}>Que suene también acá</button>
          </p>
        </Show>
        <div class="caras" role="tablist">
          <For each={CARAS}>
            {([id, nombre, que]) => (
              <button role="tab" aria-selected={cara() === id} onClick={() => (mirar({ nodo: null }), setCara(id))}>
                <strong>{nombre}</strong>
                <span>{que}</span>
              </button>
            )}
          </For>
        </div>
        <Show when={cara() === "tocar"}>
          <EnPalabras voz={p.voz} sonido={sonido()} />
        </Show>
        <Show when={cara() === "notas"}>
          <div class="arriba-voz">
            <Notas voz={p.voz} parte={parte()} />
            <Figura voz={p.voz} parte={parte()} />
          </div>
        </Show>
        <Show when={cara() === "dentro"}>
          <p class="tenue">Cada caja es un paso del sonido. Lo que ya se mueve se cambia en esta parte; lo que está quieto, en toda la canción.</p>
          <Grafo voz={p.voz} sonido={sonido()} />
        <div class="fila">
          <button class="chico" onClick={() => void cambiar(`borrar ${p.voz}`, () => borrarVoz(cancion(), p.voz)).then((si) => si && mirar({ voz: null, adentro: false, nodo: null }))}>
            Borrar {p.voz} de toda la canción
          </button>
        </div>
        </Show>
      </div>
      <Show when={foco().nodo === "mezcla"}>
        <Mezcla voz={p.voz} />
      </Show>
      <Show when={abierto()} keyed>
        {(a) => <EditorNodo abierto={a} />}
      </Show>
    </div>
  );
}

const CARAS: [Cara, string, string][] = [
  ["tocar", "Sonido", "Ocho perillas"],
  ["notas", "Notas", "Qué toca y cuándo"],
  ["dentro", "Por dentro", "Nodos y efectos"],
];
const TONOS = ["muy grave", "grave", "medio", "agudo", "muy agudo"];
/** Every voice, with what it is in the song: its name alone says nothing. */
function Voces(p: { voz: string }) {
  const tono = (v: string) => {
    const t = relieve()?.tracks[v];
    if (!t) return "";
    const suma = [0, 0, 0, 0, 0];
    t.level.forEach((db, b) => t.bands[b]?.forEach((x, i) => (suma[i] += 10 ** (db / 10) * x)));
    const total = suma.reduce((a, b) => a + b, 0);
    return total > 0 ? TONOS[suma.indexOf(Math.max(...suma))] : "";
  };
  const es = (v: string) => {
    const s = sonidoDe(cancion(), pistaDe(cancion(), v)?.usa?.t ?? "");
    return s?.clase === "grafo" && s.nodos.some((n) => n.tipo === "kick") ? "bombo" : tono(v);
  };
  const hay = createMemo(() => {
    const q = parteDe();
    const todas = [...new Set(cancion().a.pistas.map((t) => t.nombre))];
    return todas.map((v) => ({ v, suena: !!q && !!enParte(q, v), es: es(v) }));
  });
  const [todas, setTodas] = createSignal(false);
  const Boton = (b: { x: { v: string; suena: boolean; es: string } }) => (
    <button aria-pressed={b.x.v === p.voz} classList={{ apagada: !b.x.suena }} onClick={() => mirar({ voz: b.x.v, nodo: null })}>
      <strong>{b.x.v}{deLaVoz(b.x.v).length ? <i class="marca" title="Cambiaste algo" /> : null}</strong>
      <span>{b.x.es}</span>
    </button>
  );
  const otras = () => hay().filter((x) => !x.suena && x.v !== p.voz);
  return (
    <div class="voces" role="group" aria-label="Qué voz tocar">
      <span class="tenue">Suenan en {parteDe()?.escena.nombre}</span>
      <For each={hay().filter((x) => x.suena || x.v === p.voz)}>{(x) => <Boton x={x} />}</For>
      <Show when={otras().length}>
        <button class="mas-voces" aria-expanded={todas()} onClick={() => setTodas(!todas())}>{todas() ? "Ocultar las otras" : `Otras ${otras().length}`}</button>
        <Show when={todas()}><For each={otras()}>{(x) => <Boton x={x} />}</For></Show>
      </Show>
    </div>
  );
}

/** Its name, that is changed by writing over it, everywhere it is said. */
function Nombre(p: { voz: string }) {
  const poner = (e: HTMLInputElement) => {
    const n = nombreValido(e.value);
    if (n === p.voz) return void (e.value = p.voz);
    void cambiar(`${p.voz} se llama ${n ?? "?"}`, () => renombrarVoz(cancion(), p.voz, e.value)).then((si) => (si && n ? mirar({ voz: n, nodo: null }) : (e.value = p.voz)));
  };
  return (
    <input
      class="nombre-voz" value={p.voz} size={Math.max(3, p.voz.length)} spellcheck={false} aria-label="Nombre de la voz" title="Tocá para cambiarle el nombre"
      onKeyDown={(e) => e.key === "Enter" ? e.currentTarget.blur() : e.key === "Escape" && ((e.currentTarget.value = p.voz), e.currentTarget.blur())}
      onBlur={(e) => poner(e.currentTarget)}
    />
  );
}

/** Every part of the song under its section's name: where this voice is, and which one is seen. */
function Partecitas(p: { voz: string }) {
  const conCambios = createMemo(() => new Set(deLaVoz(p.voz).map((d) => d.parte)));
  const aca = () => parteDe()?.k;
  return (
    <div class="partecitas" role="group" aria-label="En qué parte de la canción">
      <For each={cancion().secciones}>
        {(s) => (
          <div class="tramo" classList={{ aca: s.partes.some((q) => q.k === aca()) }} style={{ "flex-grow": s.compases }}>
            <span>{s.nombre}</span>
            <div>
              <For each={s.partes}>
                {(q) => (
                  <button
                    classList={{ tiene: !!enParte(q, p.voz), va: foco().parte === q.k && aca() !== q.k, cambiada: conCambios().has(q.escena.nombre) }}
                    aria-pressed={aca() === q.k}
                    style={{ "flex-grow": q.compases }}
                    aria-label={q.escena.nombre}
                    title={`${q.escena.nombre}${enParte(q, p.voz) ? "" : `: ${p.voz} no suena acá`}${conCambios().has(q.escena.nombre) ? ". Cambiaste algo" : ""}`}
                    onClick={() => elegirParte(q)}
                  />
                )}
              </For>
            </div>
          </div>
        )}
      </For>
    </div>
  );
}

const ZONAS = ["fondo", "graves", "medios", "agudos", "aire"];
/** Its level, its side, its sends, and who else is in the same range here. */
function Mezcla(p: { voz: string }) {
  const as = createMemo(() => ajustesDePista(p.voz));
  const zonas = createMemo(() => {
    const r = relieve();
    const q = parteDe();
    if (!r || !q) return [];
    const otras = q.escena.pistas.map((t) => t.nombre).filter((v) => r.tracks[v]);
    // How much each voice puts in each range, over the bars of this part.
    return ZONAS.map((z, i) => {
      const pesos = otras.map((v) => {
        let e = 0;
        const t = r.tracks[v];
        for (let b = q.desde; b < q.desde + q.compases; b++) e += 10 ** ((t.level[b] ?? -90) / 10) * ((t.bands[b]?.[i] ?? 0) / 100);
        return { v, e };
      });
      const suma = pesos.reduce((s, x) => s + x.e, 0) || 1;
      return { z, pesos: pesos.map((x) => ({ ...x, e: x.e / suma })).filter((x) => x.e > 0.02).sort((a, b) => b.e - a.e) };
    });
  });
  return (
    <aside class="editor" aria-label="Mezcla">
      <div class="fila">
        <h2 class="titulo">mezcla de {p.voz}</h2>
        <span class="aire" />
        <button class="chico" onClick={() => mirar({ nodo: null })}>Cerrar</button>
      </div>
      <div class="controles"><For each={as()}>{(a) => <Control a={a} sitio={null} titulo={p.voz} />}</For></div>
      <h2>Quién ocupa cada zona en {parteDe()?.escena.nombre}</h2>
      <Show when={zonas().length} fallback={<p class="tenue">Midiendo la canción.</p>}>
        <div class="zonas">
          <For each={zonas()}>
            {(z) => (
              <>
                <span class="tenue">{z.z}</span>
                <div class="reparto">
                  <For each={z.pesos}>{(x) => <span classList={{ mia: x.v === p.voz }} style={{ "flex-grow": x.e }} title={`${x.v}: ${Math.round(x.e * 100)} % de los ${z.z}`}>{x.e > 0.14 ? x.v : ""}</span>}</For>
                </div>
              </>
            )}
          </For>
        </div>
        <p class="tenue chica">Si dos voces grandes comparten una zona, una puede tapar a la otra.</p>
      </Show>
    </aside>
  );
}
