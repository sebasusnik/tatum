// A voice from inside, in the order it sounds: what it plays, what it is
// made of, what it goes through, and its place among the others.

import { For, Show, createMemo } from "solid-js";
import { ajustesDePista } from "./ajustables";
import { enParte, pistaDe } from "./cancion";
import { EnPalabras } from "./EnPalabras";
import { Grafo } from "./Grafo";
import { Control, EditorNodo, type Abierto } from "./Nodo";
import { Figura, Notas } from "./Rejilla";
import { cambiar, cancion, compas, darVueltas, foco, mirar, parteDe, relieve, tocando, tocar, vuelta } from "./motor";
import { borrarVoz, nombreValido, renombrarVoz } from "./crear";
import { meterVoz } from "./ediciones";

export function Voz(p: { voz: string }) {
  const parte = parteDe;
  const pista = () => (parte() ? enParte(parte()!, p.voz) : undefined);
  const sonido = () => pista()?.usa?.t ?? pistaDe(cancion(), p.voz)?.usa?.t ?? "";
  const abierto = createMemo((): Abierto | null => {
    const [t, a, b] = (foco().nodo ?? "").split("/");
    if (t === "s") return { sitio: { tipo: "sonido", dueno: a, alias: b } };
    if (t === "e") return { sitio: { tipo: "cadena", dueno: a, alias: b } };
    if (t === "m") return { modulo: a, pieza: b };
    return null;
  });
  const da = () => !!parte() && vuelta()?.[0] === parte()!.desde && vuelta()?.[1] === parte()!.desde + parte()!.compases;
  return (
    <div class="voz" classList={{ con: foco().nodo !== null }}>
      <div class="cuerpo">
        <div class="fila">
          <Nombre voz={p.voz} />
          <span class="tenue">en</span>
          <Partecitas voz={p.voz} />
          <button
            aria-pressed={da()}
            onClick={() => {
              const q = parte();
              if (!q) return;
              if (da()) return darVueltas(null);
              mirar({ parte: q.k });
              darVueltas([q.desde, q.desde + q.compases]);
              if (!tocando()) void tocar(Math.floor(compas()));
            }}
          >
            Dar vueltas acá
          </button>
          <Show when={parte() && !pista()}>
            <button onClick={() => void cambiar(`${p.voz} entra en ${parte()!.escena.nombre}`, () => meterVoz(cancion(), parte()!, p.voz))}>Que suene en esta parte</button>
          </Show>
        </div>
        <div class="arriba-voz">
          <Notas voz={p.voz} parte={parte()} />
          <Figura voz={p.voz} parte={parte()} />
        </div>
        <EnPalabras voz={p.voz} sonido={sonido()} />
        <Grafo voz={p.voz} sonido={sonido()} />
        <div class="fila">
          <button class="chico" onClick={() => void cambiar(`borrar ${p.voz}`, () => borrarVoz(cancion(), p.voz)).then((si) => si && mirar({ voz: null, adentro: false, nodo: null }))}>
            Borrar {p.voz} de toda la canción
          </button>
        </div>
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

/** Every part of the song, small: where this voice is, and which one is seen. */
function Partecitas(p: { voz: string }) {
  return (
    <div class="partecitas" role="group" aria-label="En qué parte">
      <For each={cancion().partes}>
        {(q) => (
          <button
            classList={{ tiene: !!enParte(q, p.voz) }}
            aria-pressed={parteDe()?.k === q.k}
            style={{ "flex-grow": q.compases }}
            title={`${q.escena.nombre}${enParte(q, p.voz) ? "" : ": acá no suena"}`}
            onClick={() => mirar({ parte: q.k })}
          />
        )}
      </For>
      <strong>{parteDe()?.escena.nombre}</strong>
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
