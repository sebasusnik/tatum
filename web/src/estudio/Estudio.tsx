// One surface: the song, and closer, a part, a voice, a node. What never
// leaves is above: play, undo, and where one is.

import { For, Show, createResource, createSignal, onCleanup, onMount } from "solid-js";
import { AccionesParte, Mapa, acercarA, deCerca, verTodo } from "./Mapa";
import { Tira } from "./Tira";
import { Voz } from "./Voz";
import { conectarSiPuede, grabando, grabar } from "./teclado";
import { CampoPedir, Pedir, pedidoAbierto, setPedidoAbierto } from "./Pedir";
import { Nueva, creando, setCreando } from "./Nueva";
import { fundir } from "./pedidos";
import { Salida } from "./Salida";
import { SALIDA, minutos } from "./cancion";
import {
  abrir, aviso, calladas, cancion, compas, darVueltas, deshacer, despertar, ejemplo, empezar, estado, falla, foco, futuros, guardado, guardar,
  listas, mirar, nombre, nueva, parar, parteDe, parteElegida, pasados, probando, probar, rehacer, tocando, tocar, vuelta,
} from "./motor";

const [textoAbierto, setTextoAbierto] = createSignal(false);
export { setTextoAbierto };

export function Estudio() {
  onMount(() => (void conectarSiPuede(), void empezar().then(verTodo)));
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
      void (tocando() ? parar() : tocar());
    } else if (e.key === "Escape") subir();
  };
  onMount(() => window.addEventListener("keydown", tecla));
  onCleanup(() => window.removeEventListener("keydown", tecla));

  return (
    <div class="estudio">
      <Arriba />
      <Camino />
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
    </div>
  );
}

/** One step back out: the node, the voice, the part, the song. */
function subir() {
  const f = foco();
  if (creando()) setCreando(false);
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
        onClick={() => void (tocando() ? parar() : tocar())}
      >
        {estado() === "cargando" ? "Cargando" : tocando() ? "Pausa" : "Escuchar"}
      </button>
      <button
        class="grabar"
        aria-pressed={grabando()}
        title="Mientras suena, lo que toques queda en la figura y lo que gires queda como curva"
        onClick={() => void grabar(!grabando())}
      >
        {grabando() ? "Grabando" : "Grabar"}
      </button>
      <output class="donde">
        <strong>{minutos(cancion(), compas())}</strong> compás {Math.floor(compas()) + 1} · {seccion()?.escena.nombre}
      </output>
      <Show when={probando()}>
        {(x) => <button aria-pressed="true" onClick={() => probar(null)}>Probando {x().que}: volver</button>}
      </Show>
      <Show when={vuelta()}>
        <button aria-pressed="true" onClick={() => darVueltas(null)}>
          Dando vueltas: soltar
        </button>
      </Show>
      <Show when={calladas().size}>
        <span class="tenue">Calladas: {[...calladas()].join(", ")}</span>
      </Show>
      <span class="aire" />
      <Show when={estado() === "error"}>
        <span class="malo">El motor no arrancó: {falla()}</span>
      </Show>
      <Show when={aviso()}>{(a) => <span role="status" classList={{ malo: a().malo }} class="aviso" title={a().t}>{a().t}</span>}</Show>
      <button disabled={!pasados().length} title={pasados().at(-1)?.que} onClick={deshacer}>Deshacer</button>
      <button disabled={!futuros().length} title={futuros().at(-1)?.que} onClick={rehacer}>Rehacer</button>
      <button aria-pressed={textoAbierto()} onClick={() => setTextoAbierto(!textoAbierto())}>Texto</button>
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
  const ir = (x: string, e: boolean) => (p.cerrar(), mirar({ parte: null, voz: null, adentro: false, nodo: null }), void abrir(x, e).then(verTodo));
  return (
    <div class="menu">
      <h2>Tus canciones</h2>
      <For each={listas().mias}>{(x) => <button aria-pressed={x === nombre()} onClick={() => ir(x, false)}>{x}</button>}</For>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const x = n().trim().toLowerCase().replace(/[^a-z0-9]+/g, "_");
          if (x && !listas().mias.includes(x)) (p.cerrar(), void nueva(x).then(verTodo));
        }}
      >
        <input value={n()} onInput={(e) => setN(e.currentTarget.value)} placeholder="Nombre de una nueva" aria-label="Nombre de la canción nueva" />
        <button disabled={!n().trim()}>Crear</button>
      </form>
      <h2>{nombre()}</h2>
      <div class="ejemplos">
        <button onClick={() => void guardar(true).then(() => refetch())}>Guardar una versión</button>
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
      <button onClick={() => (mirar({ adentro: false, nodo: null }), verTodo())}>Canción</button>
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
      <Show when={!foco().adentro && deCerca()}>
        <button onClick={verTodo}>Ver toda la canción</button>
      </Show>
    </nav>
  );
}

import { api, cambiar, exportando, exportar, texto } from "./motor";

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
