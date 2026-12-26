// The engine off the sound: a second one, in a worker, that says whether a
// text is valid and what there is to use, and that plays a whole song in
// silence to say how loud each voice is in each bar. The one that sounds is
// never asked for either: it would stop to answer.

import { initSync, Tatum } from "@tatum/engine/core";
import wasm from "@tatum/engine/wasm?url";

const listo = fetch(wasm)
  .then((r) => r.arrayBuffer())
  .then((b) => {
    initSync({ module: b });
    const t = new Tatum();
    t.command('{"op":"output_gain","gain":1}');
    return t;
  });

self.onmessage = async (e: MessageEvent<{ id: number; mensaje: string }>) => {
  const t = await listo;
  self.postMessage({ id: e.data.id, respuesta: t.command(e.data.mensaje) });
};
