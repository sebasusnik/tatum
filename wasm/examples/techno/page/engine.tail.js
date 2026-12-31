class Engine {
  constructor(bytes) {
    wasm_bindgen.initSync({ module: bytes });
    this.memory = wasm_bindgen.wasm_memory();
    this.t = new wasm_bindgen.Tatum();
  }
  json(ptr) {
    // A copy: a decoder may refuse memory that can grow.
    return JSON.parse(new TextDecoder().decode(new Uint8Array(this.memory.buffer, ptr >>> 0, this.t.result_len()).slice()));
  }
  // `bytes` is the text in UTF-8: the worklet has no encoder either.
  load(bytes) {
    const ptr = wasm_bindgen.alloc(bytes.length) >>> 0;
    new Uint8Array(this.memory.buffer, ptr, bytes.length).set(bytes);
    return this.json(this.t.load_source(ptr, bytes.length));
  }
  play(on) { on ? this.t.start() : this.t.stop(); }
  where() { return { step: this.t.current_step(), tracks: this.json(this.t.track_positions()) }; }
  fill(left, right) {
    for (let done = 0; done < left.length; done += 128) {
      const n = Math.min(128, left.length - done);
      const mem = new Float32Array(this.memory.buffer, this.t.process(n) >>> 0, n * 2);
      for (let i = 0; i < n; i++) { left[done + i] = mem[2 * i]; right[done + i] = mem[2 * i + 1]; }
    }
  }
  // What the page asks for, the same from a worklet or from the page.
  answer(m) {
    // A new song starts on a new engine: its loudness is set by the first text heard.
    if (m.fresh) { this.t.free(); this.t = new wasm_bindgen.Tatum(); return { id: m.id, result: { ok: true } }; }
    if (m.load) return { id: m.id, result: this.load(m.load) };
    this.play(m.play);
    return { id: m.id, result: { ok: true } };
  }
}

if (typeof registerProcessor !== "undefined") {
  registerProcessor("tatum", class extends AudioWorkletProcessor {
    constructor() {
      super();
      this.port.onmessage = ({ data }) => {
        try {
          if (data.wasm) { this.engine = new Engine(data.wasm); this.port.postMessage({ id: data.id, result: { ok: true } }); }
          else this.port.postMessage(this.engine.answer(data));
        } catch (e) { this.port.postMessage({ id: data.id, result: { ok: false, crash: String(e) } }); }
      };
      this.n = 0;
    }
    process(_, [[left, right]]) {
      if (!this.engine || !right) return true;
      this.engine.fill(left, right);
      if (++this.n % 8 === 0) this.port.postMessage({ where: this.engine.where() });
      return true;
    }
  });
}
