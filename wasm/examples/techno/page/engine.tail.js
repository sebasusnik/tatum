// The engine, and what it takes to go on if it falls: a panic leaves its memory
// as it was half way, so another instance starts and plays what was playing.
class Engine {
  constructor(bytes) {
    this.module = new WebAssembly.Module(bytes);
    this.falls = 0;
    this.boot();
  }
  boot() {
    this.t?.__destroy_into_raw(); // not freed: what fell may not know how
    const bound = glue();
    bound.initSync({ module: this.module });
    this.alloc = bound.alloc;
    this.memory = bound.wasm_memory();
    this.t = new bound.Tatum();
    this.from = 0;
  }
  json(ptr) {
    // A copy: a decoder may refuse memory that can grow.
    return JSON.parse(new TextDecoder().decode(new Uint8Array(this.memory.buffer, ptr >>> 0, this.t.result_len()).slice()));
  }
  // `bytes` is the text in UTF-8: the worklet has no encoder either.
  load(bytes, gain) {
    if (gain) this.t.set_output_gain(gain);
    const ptr = this.alloc(bytes.length) >>> 0;
    new Uint8Array(this.memory.buffer, ptr, bytes.length).set(bytes);
    const got = this.json(this.t.load_source(ptr, bytes.length));
    if (got.ok) this.last = [bytes, gain];
    return got;
  }
  play(on) { this.on = on; if (!on) this.from = 0; on ? this.t.start() : this.t.stop(); }
  step() { return this.from + this.t.current_step(); }
  where() { return { step: this.step(), tracks: this.json(this.t.track_positions()) }; }
  // Another instance with the text that was playing, from the start of the bar.
  recover(error) {
    const { last, on } = this;
    let step = 0;
    try { step = this.step(); } catch {}
    this.last = null; this.on = false;
    this.boot();
    // What falls over and over is not started again.
    if (last && ++this.falls < 4) try {
      this.load(...last);
      if (on) { this.play(true); this.from = step - step % 16; }
    } catch { this.last = null; this.on = false; this.boot(); }
    return String(error);
  }
  fill(left, right) {
    try { this.render(left, right); } catch (e) { left.fill(0); right.fill(0); this.fell = this.recover(e); }
  }
  render(left, right) {
    for (let done = 0; done < left.length; done += 128) {
      const n = Math.min(128, left.length - done);
      const mem = new Float32Array(this.memory.buffer, this.t.process(n) >>> 0, n * 2);
      for (let i = 0; i < n; i++) { left[done + i] = mem[2 * i]; right[done + i] = mem[2 * i + 1]; }
    }
  }
  // What the page asks for, the same from a worklet or from the page.
  answer(m) {
    try {
      let result = { ok: true };
      if (m.load) result = this.load(m.load, m.gain);
      else if (m.skip) { const a = new Float32Array(128); for (let i = 0; i < m.skip; i++) this.render(a, a); }
      else this.play(m.play);
      return { id: m.id, result };
    } catch (e) { return { id: m.id, result: { ok: false, crash: this.recover(e) } }; }
  }
  // What the page is told as it plays.
  news() {
    const { fell } = this;
    this.fell = null;
    return { where: this.where(), fell };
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
      if (++this.n % 8 === 0) this.port.postMessage(this.engine.news());
      return true;
    }
  });
}
