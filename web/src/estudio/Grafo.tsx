// A voice as what it is made of, from the note to the mix: the sound's own
// nodes with their cables, then the effects it goes through, then its place
// in the mix. Any of them opens; a cable is drawn from one to another.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { Cable, Nodo } from "./archivo";
import { PIEZAS, ajustesDeModulo, ajustesDeSonido } from "./ajustables";
import { Control } from "./Nodo";
import { nodoDe, sonidoDe } from "./cancion";
import { Paleta, CadenaDe, resumen } from "./Cadena";
import { conectar, desconectar, desplegar, meterEnCable, meterNodo, sacarNodo } from "./ediciones";
import { ponerSonido, sonidoPropio } from "./crear";
import { cambiar, cancion, catalogo, foco, mirar, parteDe } from "./motor";
import { palabra, tipoEnPalabras } from "./palabras";

const AN = 132;
const AL = 46;
const DX = 172;
const DY = 60;

interface Caja {
  id: string;
  x: number;
  y: number;
  nombre: string;
  tipo: string;
  dice: string;
  mueve: boolean;
}

export const claveSonido = (sonido: string, alias: string) => `s/${sonido}/${alias}`;
export const claveModulo = (sonido: string, pieza: string) => `m/${sonido}/${pieza}`;


/** Where wires meet has no line of its own in the text, and is a place all the same. */
const conSuma = (g: { cables: Cable[] }) => g.cables.some((k) => k.a === "mix" || k.de === "mix");
/** Columns by how far each node is from the way out. */
function ordenar(nodos: { alias: string }[], cables: Cable[]): Map<string, { x: number; y: number }> {
  const lejos = new Map<string, number>([["out", 0]]);
  const ver = (a: string, camino: Set<string>): number => {
    const ya = lejos.get(a);
    if (ya !== undefined) return ya;
    if (camino.has(a)) return 0;
    camino.add(a);
    const d = Math.max(0, ...cables.filter((k) => k.de === a).map((k) => ver(k.a, camino) + 1)) || 1;
    camino.delete(a);
    lejos.set(a, d);
    return d;
  };
  nodos.forEach((n) => ver(n.alias, new Set()));
  const max = Math.max(1, ...lejos.values());
  const mueve = new Set(cables.filter((k) => k.puerto).map((k) => k.de));
  const filas = new Map<number, number>();
  const out = new Map<string, { x: number; y: number }>();
  // The sound first, along the top; what moves it, under it.
  for (const vuelta of [false, true])
    for (const n of nodos.filter((q) => mueve.has(q.alias) === vuelta)) {
      const col = max - lejos.get(n.alias)!;
      const fila = filas.get(col) ?? 0;
      filas.set(col, fila + 1);
      out.set(n.alias, { x: col * DX, y: fila * DY });
    }
  out.set("out", { x: max * DX, y: 0 });
  return out;
}

const camino = (x0: number, y0: number, x1: number, y1: number) => {
  const c = Math.max(24, Math.abs(x1 - x0) / 2);
  return `M${x0} ${y0}C${x0 + c} ${y0} ${x1 - c} ${y1} ${x1} ${y1}`;
};

export function Grafo(p: { voz: string; sonido: string }) {
  const snd = () => sonidoDe(cancion(), p.sonido);
  const grafo = () => {
    const s = snd();
    return s?.clase === "grafo" ? s : null;
  };
  const sitios = createMemo(() => {
    const g = grafo();
    return g ? ordenar([...g.nodos, ...(conSuma(g) ? [{ alias: "mix" }] : [])], g.cables) : new Map<string, { x: number; y: number }>();
  });
  const cajas = createMemo((): Caja[] => {
    const g = grafo();
    if (g)
      return [...(conSuma(g) ? [{ id: "mix", ...sitios().get("mix")!, nombre: "suma", tipo: "Suma todo lo que entra", dice: "todo lo que entra", mueve: false }] : []), ...g.nodos.map((n) => ({
        id: n.alias, ...sitios().get(n.alias)!, nombre: n.conAlias ? n.alias : tipoEnPalabras(nodoDe(catalogo(), n.tipo)?.name ?? n.tipo),
        tipo: tipoEnPalabras(nodoDe(catalogo(), n.tipo)?.name ?? n.tipo), ...resumen({ tipo: "sonido", dueno: p.sonido, alias: n.alias }),
      }))];
    const m = snd();
    if (m?.clase !== "modulo") return [];
    let x = 0;
    const abajo = PIEZAS[m.tipo]?.length === 5 ? 9 : 0;
    return (PIEZAS[m.tipo] ?? []).map((z, i) => {
      const as = ajustesDeModulo(p.sonido, z.id);
      const lateral = z.id === "vaiven" || z.tipo === "op";
      const pos = z.tipo === "op" ? { x: Math.floor(i / 2) * DX * 0.5 * 2, y: (i % 2) * DY } : lateral ? { x: 0, y: (m.tipo === "fm" ? 2 : 1) * DY } : { x: (z.id === "metal" ? (x = 2) : abajo ? i : x) * DX, y: 0 };
      if (!lateral) x++;
      return { id: z.id, ...pos, nombre: z.nombre, tipo: "", dice: as.filter((a) => a.curva()).map((a) => a.nombre.split(": ").at(-1)).join(", ") || `${as.length} controles`, mueve: as.some((a) => a.curva()) };
    });
  });
  const ancho = () => Math.max(AN, ...cajas().map((c) => c.x + AN), (sitios().get("out")?.x ?? 0) + 40);
  const alto = () => Math.max(AL, ...cajas().map((c) => c.y + AL));
  const caja = (a: string) => cajas().find((c) => c.id === a);

  // ── Cables by hand ──
  const [tira, setTira] = createSignal<{ de: string; x: number; y: number } | null>(null);
  const [llega, setLlega] = createSignal<{ de: string; a: string; x: number; y: number } | null>(null);
  const [cable, setCable] = createSignal<Cable | null>(null);
  const [agrega, setAgrega] = createSignal<"nodo" | "cable" | null>(null);
  let plano!: HTMLDivElement;
  const en = (e: PointerEvent) => {
    const r = plano.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const soltar = (e: PointerEvent) => {
    const t = tira();
    setTira(null);
    if (!t) return;
    const a = document.elementsFromPoint(e.clientX, e.clientY).map((x) => (x as HTMLElement).dataset?.nodo).find(Boolean);
    if (!a || a === t.de) return;
    const n = grafo()?.nodos.find((q) => q.alias === a);
    const puertos = nodoDe(catalogo(), n?.tipo ?? "")?.ports ?? [];
    if (puertos.length) setLlega({ de: t.de, a, ...en(e) });
    else unir(t.de, a, "");
  };
  const unir = (de: string, a: string, puerto: string) => {
    setLlega(null);
    const g = grafo()!;
    const nombre = (x: string) => x === "out" || x === "mix" || g.nodos.find((n) => n.alias === x)?.conAlias;
    void cambiar(`cable de ${de} a ${a}`, () =>
      nombre(de) && nombre(a)
        ? conectar(cancion(), p.sonido, de, a, puerto)
        : desplegarCon(p.sonido, (q) => [`${q(de)} > ${q(a)}${puerto ? `.${puerto}` : ""}`]),
    );
  };

  const abrir = (clave: string) => mirar({ nodo: foco().nodo === clave ? null : clave });

  return (
    <div class="grafo">
      <section class="bloque">
        <h2>
          Sonido
          <select aria-label="Qué sonido usa" value={p.sonido} onChange={(e) => {
            const s = e.currentTarget.value;
            void cambiar(`${p.voz}: otro sonido`, () => ponerSonido(cancion(), p.voz, s));
          }}>
            <For each={cancion().a.sonidos}>{(s) => <option value={s.nombre} selected={s.nombre === p.sonido}>{s.nombre}</option>}</For>
          </select>
          <button class="chico" title="Una copia de este sonido, para cambiarla sin tocar las otras partes" onClick={() => void cambiar(`${p.voz}: sonido propio`, () => sonidoPropio(cancion(), p.voz, p.sonido, parteDe() ?? null).cambios)}>
            Copia para {parteDe()?.escena.nombre}
          </button>
          <Show when={cancion().a.pistas.filter((t) => t.usa?.t === p.sonido).length > 1}>
            <small> lo usan {cancion().a.pistas.filter((t) => t.usa?.t === p.sonido).length} voces</small>
          </Show>
        </h2>
        <div class="plano" ref={plano} style={{ width: `${ancho()}px`, height: `${alto()}px` }} onPointerMove={(e) => tira() && setTira({ ...tira()!, ...en(e) })} onPointerUp={soltar}>
          <svg width={ancho()} height={alto()}>
            <For each={grafo()?.cables ?? []}>
              {(k) => {
                const d = () => {
                  const [a, b] = [caja(k.de), k.a === "out" ? { ...(sitios().get("out") ?? { x: 0, y: 0 }) } : caja(k.a)];
                  if (!a || !b) return "";
                  return k.puerto ? camino(a.x + AN, a.y + AL / 2, b.x + 18, b.y + AL + 1) : camino(a.x + AN, a.y + AL / 2, b.x, b.y + AL / 2);
                };
                return (
                  <g class="cable" classList={{ mod: !!k.puerto, elegido: cable()?.i === k.i }} onClick={() => setCable(cable()?.i === k.i ? null : k)}>
                    <path class="ancho" d={d()} />
                    <path d={d()} />
                    <title>{`${k.de} › ${k.a}${k.puerto ? `, mueve ${palabra(k.puerto)}` : ""}`}</title>
                  </g>
                );
              }}
            </For>
            <Show when={snd()?.clase === "modulo"}>
              <For each={cajas().filter((c) => c.id !== "vaiven").slice(0, -1)}>
                {(c, i) => {
                  const b = () => cajas().filter((x) => x.id !== "vaiven")[/^op/.test(c.id) ? cajas().findIndex((x) => x.id === "metal") : i() + 1];
                  return <g class="cable"><path d={b() ? camino(c.x + AN, c.y + AL / 2, b().x, b().y + AL / 2) : ""} /></g>;
                }}
              </For>
            </Show>
            <Show when={tira()}>{(t) => <g class="cable nuevo"><path d={camino(caja(t().de)!.x + AN, caja(t().de)!.y + AL / 2, t().x, t().y)} /></g>}</Show>
          </svg>
          <For each={cajas()}>
            {(c) => {
              const clave = () => (grafo() ? claveSonido(p.sonido, c.id) : claveModulo(p.sonido, c.id));
              return (
                <div class="nodo" classList={{ abierto: foco().nodo === clave(), mueve: c.mueve }} data-nodo={grafo() ? c.id : undefined} style={{ left: `${c.x}px`, top: `${c.y}px` }}>
                  <button onClick={() => (c.id !== "mix" || !grafo()) && abrir(clave())} title={c.tipo}>
                    <strong>{c.nombre}</strong>
                    <small>{c.dice}</small>
                  </button>
                  <Show when={grafo()}>
                    <i
                      class="boca"
                      title="Tirá de acá hasta otro nodo para conectarlo"
                      onPointerDown={(e) => {
                        plano.setPointerCapture(e.pointerId);
                        setTira({ de: c.id, ...en(e) });
                      }}
                    />
                  </Show>
                </div>
              );
            }}
          </For>
          <Show when={grafo()}>
            <div class="salida" data-nodo="out" style={{ left: `${sitios().get("out")?.x ?? 0}px`, top: `${(sitios().get("out")?.y ?? 0) + 8}px` }}>sale</div>
          </Show>
          <Show when={llega()}>
            {(l) => (
              <div class="menu puertos" style={{ left: `${l().x}px`, top: `${l().y}px` }}>
                <h2>{l().de} en {l().a}: ¿a dónde entra?</h2>
                <button onClick={() => unir(l().de, l().a, "")}>Como sonido</button>
                <For each={nodoDe(catalogo(), grafo()?.nodos.find((n) => n.alias === l().a)?.tipo ?? "")?.ports ?? []}>
                  {(q) => <button title={q.doc} onClick={() => unir(l().de, l().a, q.name)}>Mueve: {palabra(q.name)}</button>}
                </For>
                <button onClick={() => setLlega(null)}>Cancelar</button>
              </div>
            )}
          </Show>
        </div>
        <Show when={grafo()} fallback={<p class="tenue chica">Un módulo entero: sus piezas ya vienen conectadas.</p>}>
          <div class="controles del-sonido"><For each={ajustesDeSonido(p.sonido)}>{(a) => <Control a={a} sitio={null} titulo={p.sonido} />}</For></div>
          <div class="fila herramientas">
            <button class="chico" onClick={() => setAgrega(agrega() === "nodo" ? null : "nodo")}>Agregar nodo</button>
            <Show when={cable()}>
              <span class="tenue">{cable()!.de} › {cable()!.a}{cable()!.puerto ? `, ${palabra(cable()!.puerto)}` : ""}</span>
              <button class="chico" onClick={() => setAgrega("cable")}>Meter algo en el medio</button>
              <button class="chico" onClick={() => { const k = cable()!; setCable(null); void cambiar(`cortar ${k.de} › ${k.a}`, () => desconectar(cancion(), p.sonido, k)); }}>Desconectar</button>
            </Show>
            <Show when={foco().nodo?.startsWith(`s/${p.sonido}/`)}>
              <button class="chico" onClick={() => { const a = foco().nodo!.split("/")[2]; mirar({ nodo: null }); void cambiar(`sacar ${a}`, () => sacarNodo(cancion(), p.sonido, a)); }}>Sacar {foco().nodo!.split("/")[2].replace(/^_(.*)_\d+$/, (_, t: string) => tipoEnPalabras(t))}</button>
            </Show>
          </div>
        </Show>
        <Show when={agrega() === "nodo" || agrega() === "cable"}>
          <Paleta
            cadena={false}
            enCable={agrega() === "cable"}
            cerrar={() => setAgrega(null)}
            elegir={(t) => {
              const k = agrega() === "cable" ? cable() : null;
              setAgrega(null);
              setCable(null);
              let alias = "";
              void cambiar(`agregar ${tipoEnPalabras(t)}`, () => {
                const r = k ? meterEnCable(cancion(), catalogo(), p.sonido, k, t) : meterNodo(cancion(), catalogo(), p.sonido, t);
                alias = r.alias;
                return r.cambios;
              }).then((bien) => bien && mirar({ nodo: claveSonido(p.sonido, alias) }));
            }}
          />
        </Show>
      </section>
      <CadenaDe dueno={p.voz} mezcla />
    </div>
  );
}

const desplegarCon = (s: string, mas: (n: (a: string) => string) => string[]) => desplegar(cancion(), s, { mas }).cambios;

