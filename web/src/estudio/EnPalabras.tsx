// A voice in the words one has for it. Each word turns the controls that
// make it, and shows them: from there one goes on by hand.

import { For, Show, createEffect, createMemo, on, createSignal } from "solid-js";
import { aplicar } from "./archivo";
import { adonde, palabrasDe, ponerPalabraEntera, variante, type Palabra } from "./ayudas";
import { cambiar, objeciones, probando, probar, setAviso, soltarOidos, texto } from "./motor";

export function EnPalabras(p: { voz: string; sonido: string }) {
  const palabras = createMemo(() => palabrasDe(p.voz, p.sonido));
  const [abierta, setAbierta] = createSignal<string | null>(null);
  const [tanda, setTanda] = createSignal(1);
  const [versiones, setVersiones] = createSignal<{ que: string; texto: string }[]>([]);
  // Each is the whole song with this sound changed: after any other change they are of a song that is no more.
  createEffect(on([texto, () => p.sonido], () => setVersiones([]), { defer: true }));
  const otras = async () => {
    const out: { que: string; texto: string }[] = [];
    const base = texto();
    const nombres = ["apenas", "clara", "con riesgo"];
    for (let i = 0; i < 3; i++) {
      // One the engine refuses gives its place to the next.
      for (let vez = 0; vez < 4; vez++) {
        const t = aplicar(texto(), variante(p.sonido, [0.08, 0.18, 0.34][i], tanda() * 31 + i * 7 + vez * 101));
        if (t === texto() || (await objeciones(t))) continue;
        out.push({ que: `${p.sonido} ${nombres[i]}`, texto: t });
        break;
      }
    }
    if (texto() !== base) return;
    setTanda(tanda() + 1);
    setVersiones(out);
    if (!out.length) setAviso({ t: "Este sonido no tiene qué variar sin tocar sus notas" });
  };
  return (
    <section class="palabras">
      <h2>En palabras</h2>
      <div class="lista-palabras">
        <For each={palabras()}>{(q) => <Giro p={q} voz={p.voz} abierta={abierta() === q.palabra} abrir={() => setAbierta(abierta() === q.palabra ? null : q.palabra)} />}</For>
      </div>
      <Show when={palabras().find((q) => q.palabra === abierta())}>
        {(q) => <p class="tenue chica">{q().palabra} mueve {q().mueve.map((m) => `${m.donde}: ${m.a.nombre} (${m.a.escala.decir(m.a.valor())})`).join(", ")}.</p>}
      </Show>
      <div class="fila">
        <button class="chico" onClick={() => void otras()}>{versiones().length ? "Otras tres versiones" : "Tres versiones de este sonido"}</button>
        <Show when={versiones().length}>
          <button class="chico" aria-pressed={!probando()} onClick={() => probar(null)}>como está</button>
          <For each={versiones()}>
            {(v) => <button class="chico" aria-pressed={probando()?.texto === v.texto} onClick={() => probar(v)}>{v.que.replace(`${p.sonido} `, "")}</button>}
          </For>
          <Show when={versiones().find((v) => v.texto === probando()?.texto)}>
            {(v) => <button class="chico" onClick={() => {
              const x = v();
              void cambiar(x.que, () => x.texto);
            }}>Quedarme con esta</button>}
          </Show>
        </Show>
      </div>
    </section>
  );
}

function Giro(p: { p: Palabra; voz: string; abierta: boolean; abrir: () => void }) {
  const [q, setQ] = createSignal<number | null>(null);
  let x0 = 0;
  const soltar = async () => {
    const v = q();
    if (v === null) return;
    if (Math.abs(v) > 0.01) await cambiar(`${p.voz}: ${v > 0 ? "más" : "menos"} ${p.p.palabra}`, () => ponerPalabraEntera(p.p, v));
    setQ(null);
    soltarOidos();
  };
  const ir = (v: number) => {
    setQ(Math.max(-1, Math.min(1, v)));
    for (const [a, n] of adonde(p.p, q()!)) a.oir(n);
  };
  return (
    <div class="giro">
      <button class="que" aria-expanded={p.abierta} title="Qué controles mueve" onClick={p.abrir}>{p.p.palabra}</button>
      <div
        class="barra doble" role="slider" tabindex="0" aria-label={p.p.palabra} aria-valuemin="-1" aria-valuemax="1" aria-valuenow={q() ?? 0}
        onPointerDown={(e) => (e.currentTarget.setPointerCapture(e.pointerId), (x0 = e.clientX), setQ(0))}
        onPointerMove={(e) => q() !== null && ir((e.clientX - x0) / (e.shiftKey ? 400 : 90))}
        onPointerUp={() => void soltar()}
        onPointerCancel={() => setQ(null)}
        onKeyDown={(e) => {
          const d = { ArrowRight: 0.15, ArrowUp: 0.15, ArrowLeft: -0.15, ArrowDown: -0.15 }[e.key];
          if (!d) return;
          e.preventDefault();
          ir(d);
          void soltar();
        }}
      >
        <i style={{ left: `${50 + Math.min(0, q() ?? 0) * 50}%`, width: `${Math.abs(q() ?? 0) * 50}%` }} />
        <span>{p.p.menos}</span>
        <span>{p.p.mas}</span>
      </div>
    </div>
  );
}
