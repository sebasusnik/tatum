// How a text becomes the next one under someone's hands. Nothing is rubbed out
// letter by letter: a line is written, a figure is picked and written over, and
// what stops playing gets a `#` in front, so it comes back whole.
//
// `moves(from, to)` gives the frames: { text, caret, pick: [from, to], ms }.

const bare = (line) => line.replace(/^\s*#\s?/, "");
const isOff = (line) => /^\s*#/.test(line);
// The step (or word) at a time a hand takes, longer for a longer word.
const beat = (word) => 80 + 24 * Math.min(8, word.trim().length);

// The lines of both texts side by side: [now, then], null where there is none.
function sideBySide(a, b) {
  const same = (x, y) => bare(x) === bare(y);
  const best = Array.from({ length: a.length + 1 }, () => Array(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--)
    best[i][j] = same(a[i], b[j]) ? best[i + 1][j + 1] + 1 : Math.max(best[i + 1][j], best[i][j + 1]);
  const out = [];
  let i = 0, j = 0, gone = [], come = [];
  const about = (l) => /^(?:track \w+|\w+)/.exec(bare(l))?.[0];
  const settle = () => {
    for (const l of gone) {
      const at = come.findIndex((x) => about(x) === about(l));
      if (at < 0) { out.push([l, null]); continue; }
      out.push(...come.splice(0, at).map((x) => [null, x]), [l, come.shift()]);
    }
    out.push(...come.map((x) => [null, x]));
    gone = []; come = [];
  };
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && same(a[i], b[j])) { settle(); out.push([a[i++], b[j++]]); }
    else if (j >= b.length || (i < a.length && best[i + 1][j] >= best[i][j + 1])) gone.push(a[i++]);
    else come.push(b[j++]);
  }
  settle();
  return out;
}

function moves(from, to) {
  const rows = sideBySide(from.split("\n"), to.split("\n")), frames = [];
  const now = rows.map(([a]) => a);
  const frame = (row, line, col, ms, pick) => {
    now[row] = line;
    const above = now.slice(0, row).filter((l) => l !== null).reduce((n, l) => n + l.length + 1, 0);
    frames.push({ text: now.filter((l) => l !== null).join("\n"), caret: above + col, ms, pick: pick?.map((p) => above + p) });
  };
  const write = (row, head, words, tail) => {
    for (const w of words.match(/\s*\S+/g) ?? []) { head += w; frame(row, head + tail, head.length, beat(w)); }
    return head;
  };
  // What is written first, and what goes quiet or comes back last: those are
  // one key each, and the ear expects them together.
  rows.forEach(([a, b], row) => {
    if (a === b || b === null || (a !== null && bare(a) === bare(b))) return;
    if (a === null) {
      // The braces close themselves, as in any editor.
      const m = /^(track \w+ \{ play \{)( .*?)( \}(?: [^{}]*)?\})$/.exec(b), end = m ? " } }" : "";
      if (!b) return frame(row, "", 0, 0);
      frame(row, "", 0, 200);
      if (!m) return write(row, "", b, "");
      frame(row, m[1] + end, m[1].length, 350);
      const body = write(row, m[1], m[2], end);
      write(row, body + " }", m[3].slice(2, -2), " }");
      return frame(row, b, b.length, 150);
    }
    let p = 0, q = 0;
    const most = Math.min(a.length, b.length);
    while (p < most && a[p] === b[p]) p++;
    while (q < most - p && a.at(-1 - q) === b.at(-1 - q)) q++;
    while (p > 0 && a[p - 1] !== " ") p--;
    while (q > 0 && a.at(-q) !== " ") q--;
    frame(row, a, a.length - q, 250);
    if (a.length - q > p) frame(row, a, a.length - q, 550, [p, a.length - q]);
    write(row, b.slice(0, p), b.slice(p, b.length - q), b.slice(b.length - q));
    frame(row, b, b.length - q, 150);
  });
  rows.forEach(([a, b], row) => {
    if (a === b || a === null || (b !== null && bare(a) !== bare(b))) return;
    if (b !== null) return frame(row, b, isOff(b) ? 2 : 0, 260);
    frame(row, a, a.length, 450, [0, a.length]);
    now[row] = null;
  });
  frames.push({ text: to, caret: -1, ms: 0 });
  return frames;
}
const writing = (from, to) => moves(from, to).reduce((n, f) => n + f.ms, 0);
