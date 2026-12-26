// What a voice plays in a part: its notes on a grid, how hard each one is,
// what is done to them each time round, and the figure they make against
// the beat. All of it is the pattern in the file.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import { enParte, pasosDe, patronDe, type Parte } from "./cancion";
import { largoPatron, patronPropio, ponerCambios, ponerPasos, ponerPatron } from "./ediciones";
import { cambiar, cancion, compas, escalera, nota, posicion, tocando } from "./motor";
import { apretadas, grabando } from "./teclado";
import { aPasos, armar, comoGrado, decirNota, desarmar, enEscala, eventos, nombreNota, type Nota } from "./notas";
import { figuraDe } from "./figura";

const TAMBOR: Record<string, string> = { kick: "bombo", snare: "redoblante", clap: "palmas", hat: "platillo", openhat: "abierto", tom: "tom", tom2: "tom 2", tom3: "tom 3", crash: "crash" };

export function Notas(p: { voz: string; parte: Parte | undefined }) {
  const pista = () => (p.parte ? enParte(p.parte, p.voz) : undefined);
  const [cual, setCual] = createSignal(0);
  const nombre = () => pista()?.toca[Math.min(cual(), (pista()?.toca.length ?? 1) - 1)]?.t ?? "";
  const pat = createMemo(() => patronDe(cancion(), nombre()));
  const ns = createMemo(() => (pat() ? eventos(pat()!, escalera()) : []));
  const largo = () => pasosDe(pat());
  const tambor = () => !!pat()?.carriles[0]?.etiqueta;
  const usos = () => new Set(cancion().a.escenas.flatMap((e) => e.pistas.filter((t) => t.toca.some((x) => x.t === nombre())).map((t) => `${e.nombre} ${t.nombre}`))).size;
  const [sel, setSel] = createSignal<{ carril: number; paso: number } | null>(null);
  const elegida = () => ns().find((n) => n.carril === sel()?.carril && n.paso === sel()?.paso);

  const escribir = (que: string, carril: number, nuevas: Nota[]) => {
    const quiere = aPasos(nuevas, largo());
    const hay = pat()!.carriles[carril].pasos.map((s) => s.t);
    const cambios = quiere.flatMap((t, paso) => (t === hay[paso] ? [] : [{ carril, paso, t }]));
    return cambiar(que, () => ponerPasos(cancion(), nombre(), cambios));
  };
  const deCarril = (k: number) => ns().filter((n) => n.carril === k);
  const cambiarNota = (n: Nota, con: Partial<Nota>) =>
    escribir(`nota de ${nombre()}`, n.carril, deCarril(n.carril).map((x) => (x === n ? { ...x, ...con } : x)));

  // ── The rows ──
  const enGrados = () => pat()?.carriles.some((c) => c.pasos.some((s) => /^~?[\[<]?\d+\.\d/.test(s.t))) ?? false;
  const [todas, setTodas] = createSignal(false);
  const filas = createMemo(() => {
    if (tambor()) return pat()!.carriles.map((c, i) => ({ midi: -1 - i, dice: TAMBOR[c.etiqueta] ?? c.etiqueta, raiz: false }));
    const altas = ns().flatMap((n) => n.midis);
    const e = escalera();
    const [lo, hi] = altas.length ? [Math.min(...altas), Math.max(...altas)] : [e.root + 36, e.root + 48];
    const usa = new Set(altas);
    const out: { midi: number; dice: string; raiz: boolean }[] = [];
    for (let m = hi + 5; m >= lo - 5; m--) if (usa.has(m) || todas() || enEscala(m, e)) out.push({ midi: m, dice: decirNota(m), raiz: ((m - e.root) % 12 + 12) % 12 === 0 });
    return out;
  });
  const escrita = (m: number) => (enGrados() ? comoGrado(m, escalera()) : null) ?? nombreNota(m);

  const IZQ = 74;
  let caja!: HTMLDivElement;
  const [ancho, setAncho] = createSignal(900);
  createEffect(() => {
    void nombre();
    const r = new ResizeObserver(() => setAncho(caja.clientWidth));
    r.observe(caja);
    return () => r.disconnect();
  });
  const W = () => Math.max(9, (ancho() - IZQ - 6) / Math.min(largo(), 64));
  const H = () => (tambor() ? 26 : Math.max(13, Math.min(24, 210 / filas().length)));
  const fila = (m: number) => filas().findIndex((f) => f.midi === m);

  // ── The hand ──
  type Mano = { n: Nota; que: "mover" | "largo" | "nueva"; x0: number; y0: number; paso: number; dura: number; sube: number };
  const [mano, setMano] = createSignal<Mano | null>(null);
  let svg!: SVGSVGElement;
  const en = (e: PointerEvent) => {
    const r = svg.getBoundingClientRect();
    return { paso: (e.clientX - r.left - IZQ) / W(), f: Math.floor((e.clientY - r.top) / H()) };
  };
  const vacio = (e: PointerEvent) => {
    if (e.button !== 0 || !pat()) return;
    const { paso, f } = en(e);
    const s = Math.floor(paso);
    const r = filas()[f];
    if (!r || s < 0 || s >= largo()) return;
    if (tambor()) {
      const ya = deCarril(f).find((n) => n.paso === s);
      const base: Nota = { carril: f, paso: s, dura: 1, midis: [], corrida: false, fuerza: 0.8, desliza: false, chance: 1, repite: 1, t: "x" };
      setSel(ya ? null : { carril: f, paso: s });
      return void escribir(`golpe de ${nombre()}`, f, ya ? deCarril(f).filter((n) => n !== ya) : [...deCarril(f), base]);
    }
    svg.setPointerCapture(e.pointerId);
    const n: Nota = { carril: 0, paso: s, dura: 1, midis: [r.midi], corrida: false, fuerza: 0.8, desliza: false, chance: 1, repite: 1, t: `${escrita(r.midi)}:0.8` };
    setMano({ n, que: "nueva", x0: e.clientX, y0: e.clientY, paso: s, dura: 1, sube: 0 });
  };
  const tomar = (e: PointerEvent, n: Nota) => {
    e.stopPropagation();
    if (e.button !== 0) return;
    if (tambor()) return vacio(e);
    svg.setPointerCapture(e.pointerId);
    const fin = (n.paso + n.dura) * W() - (e.clientX - svg.getBoundingClientRect().left - IZQ) < Math.min(8, W() * 0.4);
    setSel({ carril: n.carril, paso: n.paso });
    setMano({ n, que: fin ? "largo" : "mover", x0: e.clientX, y0: e.clientY, paso: n.paso, dura: n.dura, sube: 0 });
  };
  const mover = (e: PointerEvent) => {
    const m = mano();
    if (!m) return;
    const d = Math.round((e.clientX - m.x0) / W());
    if (m.que === "mover") setMano({ ...m, paso: Math.max(0, Math.min(largo() - 1, m.n.paso + d)), sube: Math.round((e.clientY - m.y0) / H()) });
    else setMano({ ...m, dura: Math.max(1, Math.min(largo() - m.paso, m.n.dura + d)) });
  };
  const soltar = async () => {
    const m = mano();
    if (!m) return;
    const otras = deCarril(0).filter((n) => n !== m.n);
    if (m.que === "nueva") {
      setSel({ carril: 0, paso: m.paso });
      await escribir(`nota nueva en ${nombre()}`, 0, [...otras.filter((n) => n.paso !== m.paso), { ...m.n, dura: m.dura }]);
    } else if (m.paso !== m.n.paso || m.dura !== m.n.dura || m.sube) {
      const midis = mudar(m);
      const k = desarmar(m.n.t);
      const t = m.sube && midis ? armar({ ...k, que: enCorchetes(k.que, midis) }) : m.n.t;
      setSel({ carril: 0, paso: m.paso });
      await escribir(`nota de ${nombre()}`, 0, [...otras.filter((n) => n.paso !== m.paso), { ...m.n, paso: m.paso, dura: m.dura, t }]);
    }
    setMano(null);
  };
  /** The notes of the one in hand, as many rows up or down as it went. */
  const mudar = (m: Mano): number[] | null => {
    const out = m.n.midis.map((x) => filas()[fila(x) + m.sube]?.midi);
    return out.every((x) => x !== undefined) ? out : null;
  };
  const enCorchetes = (que: string, midis: number[]) => {
    if (que[0] === "<") {
      const partes = que.slice(1, -1).trim().split(/\s+/);
      let i = 0;
      return `<${partes.map((x) => (/^(-|\.\.)$/.test(x) ? x : armar({ ...desarmar(x), que: escrita(midis[i++]) }))).join(" ")}>`;
    }
    return midis.length === 1 && que[0] !== "[" ? escrita(midis[0]) : `[${midis.map(escrita).join(" ")}]`;
  };
  const vista = (n: Nota) => {
    const m = mano();
    if (m?.n !== n) return { ...n };
    return { ...n, paso: m.paso, dura: m.dura, midis: (m.sube && mudar(m)) || n.midis };
  };
  const dibujadas = () => {
    const m = mano();
    return m?.que === "nueva" ? [...ns(), m.n] : ns();
  };
  /** The step that sounds, when this is the part that plays. */
  const paso = () => {
    const q = p.parte;
    if (!tocando() || !q || compas() < q.desde || compas() >= q.desde + q.compases) return -1;
    return cual() === 0 && pista()!.toca.length === 1 ? Math.floor((compas() - q.desde) * 16 + 0.01) % largo() : (posicion()?.tracks[p.voz] ?? -1);
  };
  const [fuerzas, setFuerzas] = createSignal<Record<string, number>>({});
  const FZ = 46;
  const pintaFuerza = (e: PointerEvent) => {
    if (!(e.buttons & 1)) return;
    const r = (e.currentTarget as Element).getBoundingClientRect();
    const s = Math.floor((e.clientX - r.left - IZQ) / W());
    const v = Math.max(0.05, Math.min(1, 1 - (e.clientY - r.top - 3) / (FZ - 6)));
    const k = tambor() ? (sel()?.carril ?? 0) : 0;
    if (ns().some((n) => n.carril === k && n.paso === s)) setFuerzas({ ...fuerzas(), [`${k} ${s}`]: v });
  };
  const sueltaFuerza = async () => {
    const f = fuerzas();
    if (!Object.keys(f).length) return;
    const k = Number(Object.keys(f)[0].split(" ")[0]);
    await escribir(`fuerza en ${nombre()}`, k, deCarril(k).map((n) => {
      const v = f[`${k} ${n.paso}`];
      return v === undefined ? n : { ...n, t: conFuerza(n.t, v) };
    }));
    setFuerzas({});
  };
  const conFuerza = (t: string, v: number) => {
    const d = desarmar(t);
    return armar({ ...d, que: /^[Xog]$/.test(d.que) ? "x" : d.que, fuerza: v });
  };
  const deFuerza = () => ns().filter((n) => n.carril === (tambor() ? (sel()?.carril ?? 0) : 0));

  return (
    <section class="notas">
      <div class="fila">
        <Show when={pista()} fallback={<span class="tenue">{p.voz} no suena en {p.parte?.escena.nombre}.</span>}>
          <For each={pista()!.toca}>{(t, i) => <Show when={pista()!.toca.length > 1}><button class="chico" aria-pressed={cual() === i()} onClick={() => setCual(i())}>{t.t}</button></Show>}</For>
          <select aria-label="Qué toca" value={nombre()} onChange={({ currentTarget: { value } }) => p.parte && void cambiar(`${p.voz} toca ${value}`, () => ponerPatron(cancion(), p.parte!, p.voz, value))}>
            <For each={[...cancion().a.patrones].sort((a, b) => Number(suyo(b.nombre, p.voz)) - Number(suyo(a.nombre, p.voz)))}>{(x) => <option value={x.nombre}>{x.nombre}{suyo(x.nombre, p.voz) ? "" : " (de otra voz)"}</option>}</For>
          </select>
          <Show when={usos() > 1}>
            <span class="tenue">Suena en {usos()} partes: cambiarlo las cambia todas.</span>
            <button class="chico" onClick={() => p.parte && void cambiar(`patrón propio para ${p.parte.escena.nombre}`, () => patronPropio(cancion(), p.parte!, p.voz).cambios)}>Solo en esta parte</button>
          </Show>
          <span class="aire" />
          <label class="fila">
            <span class="tenue">Vuelve cada</span>
            <input class="corto" type="number" min="1" max="512" value={largo()} onChange={({ currentTarget: { value } }) => void cambiar(`largo de ${nombre()}`, () => largoPatron(cancion(), nombre(), Math.max(1, Math.min(512, Math.round(Number(value) || largo())))))} />
            <span class="tenue">pasos</span>
          </label>
        </Show>
      </div>
      <div class="rollo" classList={{ graba: grabando() }} ref={caja}>
        <Show when={pat()}>
          <svg ref={svg} width={IZQ + largo() * W() + 4} height={filas().length * H()} onPointerDown={vacio} onPointerMove={mover} onPointerUp={() => void soltar()}>
            <For each={filas()}>
              {(f, i) => (
                <g>
                  <rect class="renglon" classList={{ raiz: f.raiz }} x={IZQ} y={i() * H()} width={largo() * W()} height={H() - 1} />
                  <text
                    x="6"
                    y={i() * H() + H() / 2 + 4}
                    classList={{ tecla: f.midi >= 0, suena: apretadas().has(f.midi) }}
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      if (f.midi < 0) return;
                      nota(p.voz, f.midi, 100);
                      window.addEventListener("pointerup", () => nota(p.voz, f.midi, 0), { once: true });
                    }}
                  >
                    {f.dice}
                  </text>
                </g>
              )}
            </For>
            <For each={Array.from({ length: Math.ceil(largo() / 4) }, (_, i) => i * 4)}>{(s) => <path class="tiempo" classList={{ compas: s % 16 === 0 }} d={`M${IZQ + s * W()} 0V${filas().length * H()}`} />}</For>
            <Show when={paso() >= 0}><rect class="ahora" x={IZQ + paso() * W()} y="0" width={W()} height={filas().length * H()} /></Show>
            <For each={dibujadas()}>
              {(n) => {
                const v = () => vista(n);
                const ys = () => (tambor() ? [n.carril] : v().midis.map(fila));
                return (
                  <g
                    class="nota"
                    classList={{ elegida: sel()?.carril === n.carril && sel()?.paso === n.paso, quizas: n.chance < 1, desliza: n.desliza }}
                    onPointerDown={(e) => tomar(e, n)}
                    onContextMenu={(e) => (e.preventDefault(), void escribir(`quitar nota de ${nombre()}`, n.carril, deCarril(n.carril).filter((x) => x !== n)))}
                  >
                    <For each={ys()}>
                      {(y, i) => {
                        const w = () => (n.corrida ? W() / n.midis.length : v().dura * W());
                        return <rect x={IZQ + v().paso * W() + (n.corrida ? i() * w() : 0) + 0.5} y={y * H() + 1} width={Math.max(2, w() - 1.5)} height={H() - 3} style={{ "fill-opacity": 0.25 + 0.75 * n.fuerza }} />;
                      }}
                    </For>
                    <Show when={n.repite > 1}><text x={IZQ + v().paso * W() + 3} y={ys()[0] * H() + H() - 6}>×{n.repite}</text></Show>
                  </g>
                );
              }}
            </For>
          </svg>
          <svg class="fuerzas" width={IZQ + largo() * W() + 4} height={FZ} onPointerDown={(e) => (e.currentTarget.setPointerCapture(e.pointerId), pintaFuerza(e))} onPointerMove={pintaFuerza} onPointerUp={() => void sueltaFuerza()}>
            <text x="6" y="16">fuerza</text>
            <For each={deFuerza()}>
              {(n) => {
                const v = () => fuerzas()[`${n.carril} ${n.paso}`] ?? n.fuerza;
                return <rect x={IZQ + n.paso * W() + W() * 0.2} y={3 + (1 - v()) * (FZ - 6)} width={Math.max(2, W() * 0.6)} height={v() * (FZ - 6)} />;
              }}
            </For>
          </svg>
        </Show>
      </div>
      <Show when={pista()}>
        <div class="fila">
          <Show when={elegida()} fallback={<Transformar voz={p.voz} parte={p.parte!} />}>
            {(n) => <DeUna n={n()} poner={(t) => void cambiarNota(n(), { t })} quitar={() => void escribir(`quitar nota de ${nombre()}`, n().carril, deCarril(n().carril).filter((x) => x !== n()))} soltar={() => setSel(null)} />}
          </Show>
          <span class="aire" />
          <Show when={ns().length}>
            <button class="chico" onClick={() => void cambiar(`vaciar ${nombre()}`, () => ponerPasos(cancion(), nombre(), pat()!.carriles.flatMap((c, carril) => c.pasos.flatMap((s, paso) => (s.t === "-" ? [] : [{ carril, paso, t: "-" }])))))}>Vaciar</button>
          </Show>
          <Show when={!tambor()}><button class="chico" aria-pressed={todas()} onClick={() => setTodas(!todas())}>Notas fuera de la escala</button></Show>
        </div>
      </Show>
    </section>
  );
}
const suyo = (patron: string, voz: string) => [...cancion().a.pistas, ...cancion().a.escenas.flatMap((e) => e.pistas)].some((t) => t.nombre === voz && t.toca.some((x) => x.t === patron));

/** One note: how hard, how likely, sliding, repeated. */
function DeUna(p: { n: Nota; poner: (t: string) => void; quitar: () => void; soltar: () => void }) {
  const k = () => desarmar(p.n.t);
  return (
    <>
      <strong>{p.n.midis.map(decirNota).join(", ") || "golpe"}, paso {p.n.paso + 1}</strong>
      <label class="fila"><span class="tenue">Suena</span>
        <select value={String(Math.round(p.n.chance * 100))} onChange={(e) => p.poner(armar({ ...k(), chance: Number(e.currentTarget.value) / 100 }))}>
          <For each={[...new Set([100, 90, 75, 60, 50, 35, 20, 10, Math.round(p.n.chance * 100)])].sort((a, b) => b - a)}>{(x) => <option value={String(x)}>{x === 100 ? "siempre" : `${x} de cada 100`}</option>}</For>
        </select>
      </label>
      <Show when={p.n.midis.length}><button class="chico" aria-pressed={p.n.desliza} onClick={() => p.poner(armar({ ...k(), desliza: !p.n.desliza }))}>Desliza desde la anterior</button></Show>
      <Show when={!p.n.corrida}>
        <label class="fila"><span class="tenue">Veces en el paso</span>
          <select value={String(p.n.repite)} onChange={(e) => p.poner(armar({ ...k(), repite: Number(e.currentTarget.value) }))}><For each={[1, 2, 3, 4, 5, 6, 8]}>{(x) => <option value={String(x)}>{x}</option>}</For></select>
        </label>
      </Show>
      <button class="chico" onClick={p.quitar}>Quitar</button>
      <button class="chico" onClick={p.soltar}>Listo</button>
    </>
  );
}

// ── What is done to the pattern each time round ─────────────────────

const PALABRAS: { w: string; dice: string; n?: [number, number, number]; lleva?: boolean; pct?: boolean }[] = [
  { w: "rev", dice: "al revés" },
  { w: "fast", dice: "más rápido", n: [2, 2, 4] },
  { w: "slow", dice: "más lento", n: [2, 2, 8] },
  { w: "shift", dice: "corrido, en pasos", n: [1, -15, 15] },
  { w: "up", dice: "más arriba, en grados", n: [2, -14, 14] },
  { w: "octave", dice: "octavas arriba", n: [1, -3, 3] },
  { w: "degrade", dice: "se cae, %", n: [30, 5, 95], pct: true },
  { w: "ply", dice: "cada nota, veces", n: [2, 2, 8] },
  { w: "iter", dice: "arranca corrido", n: [4, 2, 16] },
  { w: "palindrome", dice: "ida y vuelta" },
  { w: "every", dice: "cada tantas vueltas", n: [4, 2, 32], lleva: true },
  { w: "sometimes", dice: "a veces, %", n: [30, 5, 95], pct: true, lleva: true },
];
/** `every 4 rev up 2` as [`every 4 rev`, `up 2`]. */
export function partirCambios(t: string): string[] {
  const p = t.trim().split(/\s+/).filter(Boolean);
  const out: string[] = [];
  let i = 0;
  const uno = (): string => {
    const w = p[i++];
    const d = PALABRAS.find((x) => x.w === w || (w === "transpose" && x.w === "up"));
    let s = w;
    if (d?.n || w === "transpose") {
      if (p[i] === "-") s += ` -${p[(i += 2) - 1]}`;
      else s += ` ${p[i++] ?? ""}`;
    }
    return d?.lleva && i < p.length ? `${s} ${uno()}` : s;
  };
  while (i < p.length) out.push(uno());
  return out;
}
function Transformar(p: { voz: string; parte: Parte }) {
  const t = () => {
    const x = enParte(p.parte, p.voz)?.cambios;
    return x ? cancion().a.texto.slice(x.i, x.f) : "";
  };
  const lista = () => partirCambios(t());
  const poner = (l: string[]) => void cambiar(`${p.voz}: cómo cambia`, () => ponerCambios(cancion(), p.parte, p.voz, l.join(" ")));
  const decir = (s: string): string => {
    const [w, n, ...r] = s.split(" ");
    const d = PALABRAS.find((x) => x.w === w);
    if (w === "every") return `una de cada ${n} vueltas, ${decir(r.join(" "))}`;
    if (w === "sometimes") return `a veces (${n}), ${decir(r.join(" "))}`;
    return `${d?.dice ?? w}${n ? ` ${n}` : ""}`;
  };
  return (
    <>
      <span class="tenue">En esta parte</span>
      <For each={lista()} fallback={<span>suena como está escrito</span>}>
        {(s, i) => (
          <span class="ficha">
            {decir(s)}
            <Paso s={s} poner={(x) => poner(lista().with(i(), x))} />
            <button aria-label={`Quitar ${decir(s)}`} onClick={() => poner(lista().filter((_, j) => j !== i()))}>×</button>
          </span>
        )}
      </For>
      <select aria-label="Agregar un cambio" value="" onChange={(e) => {
        const d = PALABRAS.find((x) => x.w === e.currentTarget.value);
        e.currentTarget.value = "";
        if (d) poner([...lista(), `${d.w}${d.n ? ` ${d.n[0]}${d.pct ? "%" : ""}` : ""}${d.lleva ? " rev" : ""}`]);
      }}>
        <option value="">Que cambie…</option>
        <For each={PALABRAS}>{(x) => <option value={x.w}>{x.dice}</option>}</For>
      </select>
    </>
  );
}
/** The number of a change, one up or one down. */
function Paso(p: { s: string; poner: (s: string) => void }) {
  const d = () => PALABRAS.find((x) => x.w === p.s.split(" ")[0]);
  const mas = (k: number) => {
    const q = p.s.split(" ");
    const [, lo, hi] = d()!.n!;
    q[1] = `${Math.max(lo, Math.min(hi, (parseFloat(q[1]) || 0) + k * (d()!.pct ? 5 : 1)))}${/%|st/.exec(q[1])?.[0] ?? ""}`;
    p.poner(q.join(" "));
  };
  return (
    <Show when={d()?.n}>
      <button aria-label="Menos" onClick={() => mas(-1)}>−</button>
      <button aria-label="Más" onClick={() => mas(1)}>+</button>
    </Show>
  );
}

// ── The figure against the beat ─────────────────────────────────────

/**
 * Each bar a ring, the four beats at the cross: a figure of six steps
 * turns against them, and one sees where it comes back to the one.
 */
export function Figura(p: { voz: string; parte: Parte | undefined }) {
  const nombre = () => (p.parte ? enParte(p.parte, p.voz)?.toca[0]?.t : undefined) ?? "";
  const pat = () => patronDe(cancion(), nombre());
  const ns = createMemo(() => (pat() ? eventos(pat()!, escalera()).filter((n) => n.carril === 0) : []));
  const largo = () => pasosDe(pat());
  const de = createMemo(() => figuraDe(ns(), largo()));
  const vueltas = () => Math.max(1, Math.min(6, Math.ceil(largo() / 16)));
  const C = 110;
  const R = (k: number) => 98 - k * (72 / vueltas());
  const repetir = (n: number) => {
    const c = pat()?.carriles[0].pasos.map((s) => s.t) ?? [];
    // The first turn of the figure, as long as asked, to the end of the pattern.
    const base = Array.from({ length: n }, (_, i) => (i < c.length ? c[i] : "-"));
    if (base[0] === "..") base[0] = "-";
    const quiere = Array.from({ length: largo() }, (_, i) => base[i % n]);
    void cambiar(`figura de ${n} en ${nombre()}`, () => ponerPasos(cancion(), nombre(), quiere.flatMap((t, paso) => (t === c[paso] ? [] : [{ carril: 0, paso, t }]))));
  };
  return (
    <Show when={pat() && ns().length}>
      <section class="figura" title="Cada aro es un compás y la cruz son los tiempos. Lo cyan es donde la figura vuelve a empezar.">
        <h2>{de() ? `Figura de ${de()} pasos` : "Sin figura que se repita"}</h2>
        <svg viewBox="0 0 220 220" role="img" aria-label={`La figura contra el pulso, ${vueltas()} compases`}>
          <path class="cruz" d={`M${C} 6V214M6 ${C}H214`} />
          <For each={Array.from({ length: vueltas() }, (_, i) => i)}>{(k) => <circle class="aro" cx={C} cy={C} r={R(k)} />}</For>
          <For each={ns().filter((n) => n.paso < vueltas() * 16)}>
            {(n) => {
              const a = () => ((n.paso % 16) / 16) * 2 * Math.PI;
              const r = () => R(Math.floor(n.paso / 16));
              return <circle classList={{ punta: !!de() && n.paso % de()! === 0, golpe: true }} cx={C + r() * Math.sin(a())} cy={C - r() * Math.cos(a())} r={1.6 + n.fuerza * (4.6 - vueltas() * 0.35)} />;
            }}
          </For>
        </svg>
        <div class="fila">
          <span class="tenue">Cada</span>
          <For each={[3, 4, 5, 6, 7, 8, 12, 16]}>{(n) => <button class="chico" aria-pressed={de() === n} disabled={n > largo()} onClick={() => repetir(n)}>{n}</button>}</For>
        </div>
      </section>
    </Show>
  );
}
