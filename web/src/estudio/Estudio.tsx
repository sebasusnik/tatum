// One surface: the song, and closer, a part, a voice, a node. What never
// leaves is above: play, undo, and where one is.

import { For, Show, createResource, createSignal, onCleanup, onMount } from "solid-js";
import { AccionesParte, Mapa, acercarA, deCerca, verTodo } from "./Mapa";
import { Tira } from "./Tira";
import { Voz } from "./Voz";
import { conectarSiPuede, descartarGrabado, grabado, grabando, grabar, olvidarGrabado } from "./teclado";
import { CampoPedir, Pedir, pedidoAbierto, setPedidoAbierto } from "./Pedir";
import { Cambios, cambiosHechos, cuantos, setViendoCambios, viendoCambios } from "./Cambios";
import { Nueva, creando, setCreando } from "./Nueva";
import { fundir } from "./pedidos";
import { Salida } from "./Salida";
import { SALIDA, minutos } from "./cancion";
import {
  abrir, aviso, callar, calladas, elegirParte, repetir, repite, cancion, compas, darVueltas, deshacer, despertar, ejemplo, empezar, estado, falla, foco, futuros, guardado, guardar,
  listas, mirar, nombre, nueva, parar, parteDe, parteElegida, pasados, probando, probar, rehacer, tocando, vuelta,
} from "./motor";

const [textoAbierto, setTextoAbierto] = createSignal(false);
export { setTextoAbierto };

export function Estudio() {
  onMount(() => (void conectarSiPuede(), void empezar().then(alComienzo)));
  const tecla = (e: KeyboardEvent) => {
    const t = e.target as HTMLElement;
    const escribe = /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName);
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z" && !escribe) {
      e.preventDefault();
      if (e.shiftKey) rehacer();
      else deshacer();
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void guardar(true);
    } else if (escribe) return;
    else if (e.key === " ") {
      e.preventDefault();
      t.blur();
      void (tocando() ? parar() : escuchar());
    } else if (e.key === "Escape") subir();
  };
  onMount(() => window.addEventListener("keydown", tecla));
  onCleanup(() => window.removeEventListener("keydown", tecla));

  return (
    <div class="estudio">
      <Arriba />
      <div>
        <Camino />
        <Grabacion />
      </div>
      <main>
        <Show when={foco().adentro && foco().voz} fallback={<Mapa />} keyed>
          {(v) => (v === SALIDA ? <Salida /> : <Voz voz={v as string} />)}
        </Show>
      </main>
      <footer>
        <Show when={!foco().adentro}>
          <Show when={parteElegida()} fallback={<Guia />}>
            <AccionesParte />
          </Show>
        </Show>
        <Tira />
      </footer>
      <Show when={textoAbierto()}>
        <Texto />
      </Show>
      <Show when={pedidoAbierto()}>
        <Pedir />
      </Show>
      <Show when={creando()}>
        <Nueva />
      </Show>
      <Show when={viendoCambios()}>
        <Cambios />
      </Show>
    </div>
  );
}

/** One begins inside a voice, the one most heard, with the sound at hand: the whole song is a step out. */
function alComienzo() {
  verTodo();
  const c = cancion();
  const largo = new Map<string, number>();
  for (const q of c.partes) for (const t of new Set(q.escena.pistas.map((x) => x.nombre))) largo.set(t, (largo.get(t) ?? 0) + q.compases);
  const voz = [...largo].sort((a, b) => b[1] - a[1])[0]?.[0];
  if (!voz) return;
  const parte = c.partes.filter((q) => q.escena.pistas.some((t) => t.nombre === voz)).sort((a, b) => b.escena.pistas.length - a.escena.pistas.length)[0];
  setCara("tocar");
  if (parte) elegirParte(parte);
  mirar({ voz, parte: parte?.k ?? null, adentro: true, nodo: null });
}

/** What recording does, said while it does it; and what it left, to keep or not. */
function Grabacion() {
  const queda = () => (grabado()?.despues === texto() ? grabado() : null);
  return (
    <>
      <Show when={grabando()}>
        <p class="grabacion viva" role="status">
          <strong>Grabando.</strong> Tocá teclas o girá perillas mientras suena: queda escrito en la canción, en el momento en que lo hacés.
        </p>
      </Show>
      <Show when={!grabando() && queda()}>
        {(g) => (
          <p class="grabacion" role="status">
            <span>{g().que ? `Quedó grabado: ${g().que}. Va a sonar así cada vez.` : "No tocaste ni giraste nada: la canción quedó igual."}</span>
            <Show when={g().que}>
              <button onClick={() => void escuchar()}>Escucharlo</button>
              <button onClick={() => void descartarGrabado()}>Descartarlo</button>
            </Show>
            <button onClick={olvidarGrabado}>{g().que ? "Dejarlo" : "Cerrar"}</button>
          </p>
        )}
      </Show>
    </>
  );
}

/** One step back out: the node, the voice, the part, the song. */
function subir() {
  const f = foco();
  if (viendoCambios()) setViendoCambios(false);
  else if (creando()) setCreando(false);
  else if (pedidoAbierto()) setPedidoAbierto(false);
  else if (textoAbierto()) setTextoAbierto(false);
  else if (f.nodo) mirar({ nodo: null });
  else if (f.adentro) mirar({ adentro: false });
  else if (deCerca()) verTodo();
  else mirar({ parte: null, voz: null });
}

function Guia() {
  return (
    <p class="tenue">
      Tocá una voz para ver lo que se mueve en ella. Doble clic en una parte para acercarte, y en una voz para entrar.
    </p>
  );
}

function Arriba() {
  const [eligiendo, setEligiendo] = createSignal(false);
  const seccion = () => cancion().partes.findLast((p) => p.desde <= compas());
  return (
    <header>
      <button class="cancion" aria-expanded={eligiendo()} onClick={() => setEligiendo(!eligiendo())}>
        {nombre() || "tatum"}
      </button>
      <Show when={eligiendo()}>
        <Canciones cerrar={() => setEligiendo(false)} />
      </Show>
      <button
        class="tocar"
        classList={{ llama: !tocando() }}
        disabled={estado() === "cargando"}
        onClick={() => void (tocando() ? parar() : escuchar())}
      >
        {estado() === "cargando" ? "Cargando" : tocando() ? "Pausa" : "Escuchar"}
      </button>
      <button
        class="grabar"
        aria-pressed={grabando()}
        title="Guarda en la canción lo que toques y gires mientras suena"
        onClick={() => void grabar(!grabando())}
      >
        {grabando() ? "Terminar de grabar" : "Grabar"}
      </button>
      <output class="donde">
        <strong>{minutos(cancion(), compas())}</strong> compás {Math.floor(compas()) + 1} · {seccion()?.escena.nombre}
      </output>
      <Show when={probando()}>
        {(x) => <button aria-pressed="true" onClick={() => probar(null)}>Escuchando {x().que}: volver</button>}
      </Show>
      <Show when={foco().adentro && foco().voz !== SALIDA} fallback={<Show when={vuelta()}><button aria-pressed="true" onClick={() => darVueltas(null)}>Repitiendo una parte: seguir</button></Show>}>
        <button aria-pressed={repite()} title="Prendido, la parte se repite. Apagado, la canción sigue." onClick={() => repetir(!repite())}>Repetir esta parte</button>
      </Show>
      <Show when={calladas().size}>
        <button class="callan" title="Volver a oírlas" onClick={() => [...calladas()].forEach((v) => void callar(v))}>Calladas: {[...calladas()].join(", ")}. Que vuelvan</button>
      </Show>
      <span class="aire" />
      <Show when={estado() === "error"}>
        <span class="malo">El motor no arrancó: {falla()}</span>
      </Show>
      <Show when={aviso()}>{(a) => <span role="status" classList={{ malo: a().malo }} class="aviso" title={a().t}>{a().t}</span>}</Show>
      {/* Undo knows this visit only: what is left from before is said, not hidden behind a grey button. */}
      <Show when={!pasados().length && cuantos() > 0}>
        <button title="Deshacer llega hasta que se abrió la página. Lo anterior está en esta lista." onClick={() => setViendoCambios(true)}>{cuantos() === 1 ? "Queda 1 cambio de antes" : `Quedan ${cuantos()} cambios de antes`}</button>
      </Show>
      <button disabled={!pasados().length} title={pasados().at(-1)?.que} onClick={deshacer}>Deshacer</button>
      <button disabled={!futuros().length} title={futuros().at(-1)?.que} onClick={rehacer}>Rehacer</button>
      <span class="tenue guardado">{guardado() === "no" ? "Sin guardar" : guardado() === "guardando" ? "Guardando" : ejemplo() ? "Ejemplo" : "Guardado"}</span>
    </header>
  );
}

function Canciones(p: { cerrar: () => void }) {
  const [viejas, { refetch }] = createResource(nombre, (x) => api<{ cual: string; cuando: number }[]>(`versiones?nombre=${encodeURIComponent(x)}`));
  void refetch();
  const volverA = async (cual: string) => {
    const r = await api<{ texto: string }>(`version?nombre=${encodeURIComponent(nombre())}&cual=${cual}`);
    if (await cambiar("volver a una versión", () => r.texto)) p.cerrar();
  };
  const [n, setN] = createSignal("");
  const ir = (x: string, e: boolean) => (p.cerrar(), mirar({ parte: null, voz: null, adentro: false, nodo: null }), void abrir(x, e).then(alComienzo));
  return (
    <div class="menu">
      <h2>Tus canciones</h2>
      <For each={listas().mias}>{(x) => <button aria-pressed={x === nombre()} onClick={() => ir(x, false)}>{x}</button>}</For>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const x = n().trim().toLowerCase().replace(/[^a-z0-9]+/g, "_");
          if (x && !listas().mias.includes(x)) (p.cerrar(), void nueva(x).then(alComienzo));
        }}
      >
        <input value={n()} onInput={(e) => setN(e.currentTarget.value)} placeholder="Nombre de una nueva" aria-label="Nombre de la canción nueva" />
        <button disabled={!n().trim()}>Crear</button>
      </form>
      <h2>{nombre()}</h2>
      <div class="ejemplos">
        <button onClick={() => void guardar(true).then(() => refetch())}>Guardar una versión</button>
        <Show when={viejas()?.length}>
          <button title="La primera que se guardó. Se puede deshacer." onClick={() => void volverA(viejas()!.at(-1)!.cual)}>Volver a como empezó</button>
        </Show>
        <button onClick={() => (p.cerrar(), setTextoAbierto(true))}>Ver el texto</button>
        <button disabled={exportando()} onClick={() => void exportar()}>{exportando() ? "Exportando" : "Exportar a WAV"}</button>
      </div>
      <Show when={viejas()?.length}>
        <details>
          <summary>Versiones anteriores ({viejas()!.length})</summary>
          <div class="ejemplos">
            <For each={viejas()!.slice(0, 40)}>
              {(v) => <button title="Vuelve a esa versión; se puede deshacer" onClick={() => void volverA(v.cual)}>{new Date(v.cuando).toLocaleString("es-AR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })}</button>}
            </For>
          </div>
        </details>
      </Show>
      <h2>Ejemplos (se abren como copia)</h2>
      <div class="ejemplos">
        <For each={listas().ejemplos}>{(x) => <button onClick={() => ir(x, true)}>{x}</button>}</For>
      </div>
    </div>
  );
}

/** Where one is, each step a way back. */
function Camino() {
  return (
    <nav aria-label="Dónde estás">
      <button onClick={() => (mirar({ adentro: false, nodo: null }), verTodo())}>Ver la canción entera</button>
      <Show when={foco().adentro || foco().parte !== null}>
        <span>›</span>
        <button
          onClick={() => {
            const q = parteDe();
            mirar({ adentro: false, nodo: null, parte: q?.k ?? null });
            if (q) acercarA(q);
          }}
        >
          {parteDe()?.escena.nombre}
        </button>
      </Show>
      <Show when={foco().adentro && foco().voz}>
        <span>›</span>
        <button onClick={() => mirar({ nodo: null })}>{foco().voz === SALIDA ? "salida" : foco().voz}</button>
      </Show>
      <Show when={foco().nodo}>
        <span>›</span>
        <span class="aca">{foco().nodo!.split("/").at(-1)}</span>
      </Show>
      <Show when={!foco().adentro && foco().voz && foco().voz !== SALIDA}>
        <button class="chico" onClick={() => mirar({ adentro: true, nodo: null })}>Entrar en {foco().voz}</button>
      </Show>
      <CampoPedir />
      <button onClick={() => (setPedidoAbierto(false), setCreando(!creando()))}>Voz nueva</button>
      <Show when={!(foco().adentro && foco().voz === SALIDA)}>
        <button onClick={() => mirar({ voz: SALIDA, adentro: true, nodo: null })}>Mesa y salida</button>
      </Show>
      <Show when={!foco().adentro && cambiosHechos().length}>
        <button aria-pressed={viendoCambios()} onClick={() => setViendoCambios(!viendoCambios())}>Lo que cambiaste ({cuantos()})</button>
      </Show>
      <Show when={!foco().adentro && deCerca()}>
        <button onClick={verTodo}>Ver toda la canción</button>
      </Show>
    </nav>
  );
}

import { api, cambiar, escuchar, exportando, exportar, setCara, texto } from "./motor";

/** The file itself: everything above is a way to write this. */
function Texto() {
  let area!: HTMLTextAreaElement;
  /** The text as it was when one began to write on it. */
  let base = "";
  const [borrador, setBorrador] = createSignal<string | null>(null);
  onMount(() => {
    const f = foco();
    const c = cancion();
    const b =
      (f.voz && (c.a.pistas.findLast((p) => p.nombre === f.voz) ?? null)) || (f.parte !== null ? c.partes.find((p) => p.k === f.parte)?.escena : null);
    if (b) {
      area.setSelectionRange(b.i, b.f);
      area.scrollTop = Math.max(0, (c.a.texto.slice(0, b.i).split("\n").length - 4) * 18);
    }
    area.focus({ preventScroll: true });
    void despertar;
  });
  return (
    <aside class="texto" aria-label="El texto de la canción">
      <div class="fila">
        <strong>El archivo</strong>
        <span class="tenue">Todo lo que ves arriba es esto escrito.</span>
        <span class="aire" />
        <button
          disabled={borrador() === null || borrador() === texto()}
          onClick={() => void cambiar("el texto a mano", (t) => fundir(base, borrador()!, t)).then((b) => b && setBorrador(null))}
        >
          Aplicar
        </button>
        <button onClick={() => setTextoAbierto(false)}>Cerrar</button>
      </div>
      <textarea ref={area} spellcheck={false} value={borrador() ?? texto()} onInput={(e) => {
        if (borrador() === null) base = texto();
        setBorrador(e.currentTarget.value);
      }} />
    </aside>
  );
}
