// The text of a song, for the screen: where each step of each pattern is
// written, and what colour each word gets. It reads only as much of the
// language as it takes to light a step up; what it cannot read stays dark.

// Just past the brace that closes the one at `i`.
function pastBrace(t, i) {
  for (let depth = 0; i < t.length; i++) {
    if (t[i] === "{") depth++;
    else if (t[i] === "}" && --depth === 0) return i + 1;
  }
  return t.length;
}

// The lanes of a pattern's body, each a list of [from, to] in the text, one
// per step: a group with *4 lists its steps four times.
function lanes(t, from, to) {
  const out = [];
  let lane = [];
  const steps = (i, end, row) => {
    while (i < end) {
      const c = t[i];
      if (/\s|,/.test(c)) { i++; continue; }
      if (c === "{") {
        const close = pastBrace(t, i), group = [];
        steps(i + 1, close - 1, group);
        const n = /^\*(\d+)/.exec(t.slice(close, end));
        for (let k = n ? +n[1] : 1; k > 0; k--) row.push(...group);
        i = close + (n ? n[0].length : 0);
        continue;
      }
      const label = row === lane && /^[a-z]\w*:(?=\s)/.exec(t.slice(i, end));
      if (label) { if (lane.length) out.push(lane); row = lane = []; i += label[0].length; continue; }
      let j = i;
      for (let depth = 0; j < end; j++) {
        if ("([<".includes(t[j])) depth++;
        else if (")]>".includes(t[j])) depth--;
        else if (depth === 0 && /[\s{},]/.test(t[j])) break;
      }
      const word = t.slice(i, j);
      const many = /^(?:-|\.{1,3})\*(\d+)$/.exec(word), euclid = /\((\d+),(\d+)\)/.exec(word);
      for (let k = many ? +many[1] : euclid ? +euclid[2] : 1; k > 0; k--) row.push([i, j]);
      i = Math.max(j, i + 1);
    }
  };
  steps(from, to, lane);
  if (lane.length) out.push(lane);
  return out;
}

// { patterns: {name: lanes}, roots: {track: [[text, from, to]]}, blocks: {track:
// its text}, backwards }. Of two tracks with a name, the later one plays.
function read(text) {
  const t = text.replace(/#(?![\d])(?<![A-G]#).*/g, (m) => " ".repeat(m.length));
  const patterns = {}, roots = {}, blocks = {}, backwards = new Set();
  for (const m of t.matchAll(/^[ \t]*pattern\s+(\w+)\s*\{/gm)) {
    const open = m.index + m[0].length - 1;
    patterns[m[1]] = lanes(t, open + 1, pastBrace(t, open) - 1);
  }
  for (const m of t.matchAll(/^[ \t]*track\s+(\w+)\s*\{/gm)) {
    const open = m.index + m[0].length - 1, end = pastBrace(t, open) - 1;
    roots[m[1]] = [];
    blocks[m[1]] = text.slice(m.index, end + 1);
    for (const k in patterns) if (k === `{${m[1]}}` || k.startsWith(`{${m[1]} `)) delete patterns[k];
    if (/\brev\b/.test(t.slice(open, end))) backwards.add(m[1]);
    let i = open + 1, nth = 0;
    while (i < end) {
      if (t[i] === "{") {
        const close = pastBrace(t, i);
        patterns[++nth === 1 ? `{${m[1]}}` : `{${m[1]} ${nth}}`] = lanes(t, i + 1, close - 1);
        i = close;
        continue;
      }
      const on = /^\son((?:\s+[A-G\d][\w#./]*)+)/.exec(t.slice(i, end));
      if (on) {
        for (const r of on[1].matchAll(/\S+/g)) {
          const at = i + 3 + r.index;
          roots[m[1]].push([r[0], at, at + r[0].length]);
        }
        i += on[0].length;
        continue;
      }
      i++;
    }
  }
  return { patterns, roots, blocks, backwards };
}

// The places of the text that sound for one of the engine's positions.
function lit(song, { name, pattern, at: turn, step }) {
  // A line with several notes or transforms plays versions of its pattern,
  // named `riff [bass #2]`: the odd ones of an `every N rev` run backwards.
  const [, plain, nth] = /^(.*?)(?: \[\w+ #(\d+)\])?$/.exec(pattern);
  const on = /^\{(.+) on ([^ {}]+)\}$/.exec(plain);
  const out = [];
  for (const lane of song.patterns[on ? on[1] : plain] ?? []) {
    const at = step % lane.length;
    out.push(lane[+nth > 0 && song.backwards.has(name) ? lane.length - 1 - at : at]);
  }
  // The same chord may be written twice: it is the one whose turn it is.
  const root = on && [song.roots[name]?.[turn]].concat(song.roots[name]).find((r) => r?.[0] === on[2]);
  if (root) out.push([root[1], root[2]]);
  return out;
}

const WORDS = /(#(?!\d).*)|\b(tempo|scale|sidechain|delay|reverb|module|instrument|pattern|track|scene|arrange|master|bus|auto)\b|\b(play|on|using|every|rev|up|down|fast|slow|shift|extends)\b|(-?\b\d[\d.]*(?:hz|khz|ms|s|st|db|%|x)?(?![\w]))|([a-z_]\w*)/g;
const safe = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

// The text as HTML, a block per line, so a line that wraps keeps its number.
// Each step and root is a span with its place as the key: lighting one is a
// class on it and not a new page. A line that opens a track carries its name.
// `caret` is where the demo is typing and `pick` what it has selected, if so.
function paint(text, song, caret = -1, pick = []) {
  const places = new Map();
  for (const p of Object.values(song.patterns)) for (const lane of p) for (const [a, b] of lane) places.set(a, b);
  for (const rs of Object.values(song.roots)) for (const [, a, b] of rs) places.set(a, b);
  const words = (s) => {
    let out = "", at = 0;
    for (const m of s.matchAll(WORDS)) {
      const kind = m[1] ? "rem" : m[2] ? "top" : m[3] ? "verb" : m[4] ? "num" : "";
      out += safe(s.slice(at, m.index)) + (kind ? `<i class=${kind}>${safe(m[0])}</i>` : safe(m[0]));
      at = m.index + m[0].length;
    }
    return out + safe(s.slice(at));
  };
  const signs = [[pick[0], "<mark>"], [pick[1], "</mark>"], [caret, "<u></u>"]];
  const plain = (from, to) => {
    let out = "";
    for (const [p, tag] of signs) if (p >= from && p <= to) { out += words(text.slice(from, p)) + tag; from = p; }
    return out + words(text.slice(from, to));
  };
  let out = "", at = 0;
  for (const [a, b] of [...places].sort((x, y) => x[0] - y[0])) {
    const step = text.slice(a, b);
    if (a < at || step.includes("\n")) continue;
    out += plain(at, a) + `<b data-at=${a} class=${/^[-.]/.test(step) ? "rest" : "hit"}>${safe(step)}</b>`;
    at = b;
  }
  const names = text.split("\n").map((l) => /^\s*track\s+(\w+)/.exec(l)?.[1]);
  return (out + plain(at, text.length)).split("\n").map((l, i) => `<div${names[i] ? ` data-track=${names[i]}` : ""}>${l || "<br>"}</div>`).join("");
}
