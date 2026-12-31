// The tatum engine, for an AudioWorklet or, where a page may not have one,
// for the page itself. Built from the crate in wasm/ (wasm-bindgen's glue is
// put between this and engine.tail.js by build.sh); the worklet scope has no TextDecoder.
if (typeof TextDecoder === "undefined") {
  globalThis.TextDecoder = class {
    decode(b) {
      let s = "";
      for (const c of b ?? []) s += String.fromCharCode(c);
      return decodeURIComponent(escape(s));
    }
  };
}
if (typeof escape === "undefined") globalThis.escape = (s) => s.replace(/[^\x21-\x24\x26-\x7e]/g, (c) => "%" + c.charCodeAt(0).toString(16).padStart(2, "0"));
