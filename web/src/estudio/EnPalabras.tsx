// The first face of a voice: eight knobs in the words one has for a sound,
// in the same place for every voice, on the screen as on the keyboard. Each
// says what to listen for, and the middle is always the sound as it was.

import { For, Show, createEffect, createMemo, createSignal, on } from "solid-js";
import { aplicar } from "./archivo";
import { comoEra, fijas, girada, llevarATodo, setSoloParte, soloParte, variante, type Fija } from "./ayudas";
import { aLugar } from "./cancion";
import { meterEfecto } from "./ediciones";
import { cambiar, cancion, catalogo, estado, escuchar, objeciones, parteDe, probando, probar, setAviso, setCara, soltarOidos, texto, tocando } from "./motor";
import { llevar, manoDe, setUltimo, ultimo } from "./teclado";

export function EnPalabras(p: { voz: string; sonido: string }) {
  const ocho = createMemo(() => fijas(p.voz, p.sonido));
  const giro = createMemo(() => girada(p.voz, p.sonido));
  /** The sound before the knobs, to hear beside the one there is. */
  const antes = () => {
    const t = comoEra(p.voz, p.sonido);
    return t ? { que: "antes", texto: t } : null;
  };
  // What was said of another voice or another part is not true of this one.
  const lugar = createMemo(() => `${p.voz}/${parteDe()?.k}`);
  createEffect(on(lugar, () => setUltimo(null)));
  const [tanda, setTanda] = createSignal(1);
  const [versiones, setVersiones] = createSignal<{ que: string; texto: string }[]>([]);
  // Each is the whole song with this sound changed: after any other change they are of a song that is no more.
  createEffect(on([texto, () => p.sonido], () => setVersiones([]), { defer: true }));
  const otras = async () => {
    const out: { que: string; texto: string }[] = [];
    const base = texto();
    const nombres = ["Apenas distinta", "Distinta", "Muy distinta"];
    for (let i = 0; i < 3; i++) {
      // One the engine refuses gives its place to the next.
      for (let vez = 0; vez < 4; vez++) {
        const t = aplicar(texto(), variante(p.sonido, [0.08, 0.18, 0.34][i], tanda() * 31 + i * 7 + vez * 101));
        if (t === texto() || (await objeciones(t))) continue;
        out.push({ que: nombres[i], texto: t });
        break;
      }
    }
    if (texto() !== base) return;
    setTanda(tanda() + 1);
    setVersiones(out);
    if (!out.length) setAviso({ t: "Este sonido no tiene qué variar sin tocar sus notas" });
  };
  const oir = (x: { que: string; texto: string } | null) => {
    probar(x);
    if (!tocando()) void escuchar();
  };
  return (
    <section class="palabras">
      <p class="dicho" role="status">
        <Show
          when={ultimo()}
          fallback={<span class="tenue">{tocando() ? "Girá una perilla, en el teclado o acá, y escuchá qué cambia." : estado() === "cargando" ? "Preparando el sonido." : "Girá una perilla, en el teclado o acá. Para oírla, apretá Escuchar."}</span>}
        >
          {(u) => <><strong>{u().nombre}</strong> <output>{u().dice}</output> <span>{u().que}</span>{tocando() ? "" : <span class="tenue"> En pausa: apretá Escuchar para oírlo.</span>}</>}
        </Show>
      </p>
      <div class="fila alcance" role="group" aria-label="Dónde cambian las perillas">
        <span>Las perillas cambian {p.voz}</span>
        <button class="chico" aria-pressed={!soloParte()} onClick={() => setSoloParte(false)}>en toda la canción</button>
        <button class="chico" aria-pressed={soloParte()} onClick={() => setSoloParte(true)}>solo en {parteDe()?.escena.nombre}</button>
        <Show when={soloParte() && giro()}>
          <button class="chico" onClick={() => void llevarATodo(p.voz, p.sonido).then(soltarOidos)}>Llevar lo girado a toda la canción</button>
        </Show>
      </div>
      <div class="perillas">
        <For each={ocho()}>{(f, i) => <Perilla n={i() + 1} f={f} voz={p.voz} />}</For>
      </div>
      <div class="fila">
        <Show when={giro() || probando()?.que === "antes"} >
          <button aria-pressed={probando()?.que === "antes"} onClick={() => oir(probando()?.que === "antes" ? null : antes())}>
            {probando()?.que === "antes" ? "Escuchar como está ahora" : "Escuchar como era antes"}
          </button>
          <button
            onClick={() => {
              const { voz, sonido } = p;
              void cambiar(`${voz}: volver a como era`, (t) => comoEra(voz, sonido) ?? t).then(soltarOidos);
            }}
          >
            Volver a como era
          </button>
        </Show>
      </div>
      <div class="fila ideas">
        <span>¿No sabés qué girar?</span>
        <button onClick={() => void otras()}>{versiones().length ? "Dame otras tres" : "Dame tres versiones de este sonido"}</button>
        <Show when={versiones().length}>
          <button aria-pressed={!probando()} onClick={() => oir(null)}>Como está</button>
          <For each={versiones()}>{(v) => <button aria-pressed={probando()?.texto === v.texto} onClick={() => oir(v)}>{v.que}</button>}</For>
          <Show when={versiones().find((v) => v.texto === probando()?.texto)}>
            {(v) => (
              <button
                onClick={() => {
                  const x = v();
                  void cambiar(`${p.voz}: ${x.que.toLowerCase()}`, () => x.texto);
                }}
              >
                Quedarme con esta
              </button>
            )}
          </Show>
        </Show>
      </div>
    </section>
  );
}

const punto = (grados: number, r: number) => {
  const a = ((grados - 90) * Math.PI) / 180;
  return `${(32 + r * Math.cos(a)).toFixed(1)} ${(32 + r * Math.sin(a)).toFixed(1)}`;
};
const arco = (a: number, b: number) => `M${punto(Math.min(a, b), 26)}A26 26 0 ${Math.abs(b - a) > 180 ? 1 : 0} 1 ${punto(Math.max(a, b), 26)}`;

function Perilla(p: { n: number; f: Fija; voz: string }) {
  const v = () => (p.f.a ? (manoDe(p.f.a) ?? p.f.a.valor()) : 0);
  const lugar = () => (p.f.a ? aLugar(p.f.a.escala, v()) : 0.5);
  const giro = () => -135 + 270 * lugar();
  const desde = () => 0;
  let toma: { y: number; x: number; q: number } | null = null;
  const ir = (q: number) => p.f.a && llevar(p.f.a, p.voz, Math.max(0, Math.min(1, q)));
  return (
    <div class="perilla" title={p.f.oir} classList={{ viva: !!p.f.a && manoDe(p.f.a) !== undefined, nada: !p.f.a && !p.f.agrega }}>
      <span class="numero">{p.n}</span>
      <strong>{p.f.palabra}</strong>
      <Show when={p.f.a} fallback={
        <Show when={p.f.agrega} fallback={<p class="tenue">{p.f.soloEntera ? "Esto solo se puede cambiar en toda la canción." : "Esta voz no tiene qué mover."}</p>}>
          {(x) => (
            <>
              <p class="tenue">No tiene. Le puedo sumar {x().que}, en toda la canción.</p>
              <button onClick={() => {
                const y = x();
                void cambiar(`${p.voz}: agregar ${y.que}`, () => meterEfecto(cancion(), catalogo(), p.voz, 999, y.tipo, y.escrito));
              }}>Agregar</button>
            </>
          )}
        </Show>
      }>
        <div
          class="dial" role="slider" tabindex="0" aria-label={p.f.palabra} aria-valuemin={p.f.a!.escala.min} aria-valuemax={p.f.a!.escala.max} aria-valuenow={v()} aria-valuetext={p.f.a!.escala.decir(v())}
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
            toma = { x: e.clientX, y: e.clientY, q: lugar() };
          }}
          onPointerMove={(e) => toma && ir(toma.q + (e.clientX - toma.x + toma.y - e.clientY) / (e.shiftKey ? 900 : 200))}
          onPointerUp={() => (toma = null)}
          onPointerCancel={() => (toma = null)}
          onDblClick={() => ir(0.5)}
          onKeyDown={(e) => {
            const d = { ArrowUp: 0.03, ArrowRight: 0.03, ArrowDown: -0.03, ArrowLeft: -0.03 }[e.key];
            if (!d) return;
            e.preventDefault();
            ir(lugar() + d);
          }}
        >
          <svg viewBox="0 0 64 58" aria-hidden="true">
            <path class="riel" d={arco(-135, 135)} />
            <path class="lleno" d={arco(desde(), giro())} />
            <path class="aguja" d={`M${punto(giro(), 9)}L${punto(giro(), 20)}`} />
          </svg>
          <output>{p.f.a!.escala.decir(v())}</output>
        </div>
        <div class="puntas"><span>{p.f.menos}</span><span>{p.f.mas}</span></div>
        <Show when={p.f.mueve.length}>
          <details>
            <summary>Qué mueve</summary>
            <For each={p.f.mueve}>{(m) => <button class="chico" onClick={() => setCara("dentro")}>{m.donde}: {m.a.nombre}</button>}</For>
          </details>
        </Show>
      </Show>
    </div>
  );
}
