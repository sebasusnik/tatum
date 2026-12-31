// A song said in orders: `bass rolling` where the engine reads
// `track bass { play bass_rolling on C#2 }`. The figures have names and stay
// with the sounds; what is left on the screen is who plays what.
//
//   tempo 134
//   chords C#m9 F#m9         what every line with a `_` follows
//   kick four                a track and its figure
//   bass rolling + walk      one figure after the other
//   bass rolling on C#2      its own notes in place of the chords
//   hats offbeat every 4 rev whatever a `play` line takes, and any option
//   lead { C4 - E4 - }       notes in place of a name
//   filter stab 300hz > 5khz over 8
//   # clap backbeat          quiet
//
// One line in is one line out, so an error keeps its line. What is not an
// order goes to the engine as it is. The engine always gets the notes in place,
// so a song seen with its notes or without them is the same to it.

// The names of the banks of compose.js, in their order.
const NAMES = {
  hats: "offbeat ghost chatter steady skip shuffle", busy: "sixteen swing rush dense", clap: "backbeat late drag",
  perc: "drift clave knock stumble five chatter", toms: "tumble answer climb talk", walk: "walk stroll sink",
  bass: { niebla: "long deep step late double", hipnosis: "pair offbeat loose push dip", metal: "sparse jump late skip lift", subsuelo: "late hop offbeat push jump",
    detroit: "root offbeat pair climb run", maquina: "rolling bounce gallop drive", robo: "rolling jump climb double" },
  stab: { niebla: "dub late triple echo", hipnosis: "echo late far", metal: "hit twice far", subsuelo: "hit twice early", detroit: "chase push early talk", maquina: "twice early hook", robo: "bounce talk zap" },
};
const zip = (words, bodies, write = (b) => b) => Object.fromEntries(words.split(" ").map((w, i) => [w, write(bodies[i])]));
const LINE = /^track (\w+) \{ play \{ (.*?) \}(?: on ((?:[A-G][\w#/]*\s?)+?))?(?: ((?:level|delay_send|out)\b.*?))? \}$/;

// Every figure a song has within reach: { track: { name: notes } }, and what
// some of them bring besides notes: { "lead voice": "out > ..." }.
function figures(song) {
  const { rig, tonic } = song, tom = from(rig === "metal" ? 40 : 50, tonic), extra = {};
  const toms = (b) => b.replace(/T(\+\d+)?/g, (_, up) => note(tonic, tom + (up ? +up : 0)));
  const all = {
    kick: { four: "", plain: "kick: {X - - -}*4" },
    hats: { ...zip(NAMES.hats, HATS, (b) => "hat: " + b), ...zip(NAMES.busy, HATS_BUSY, (b) => "hat: " + b) },
    open: { offbeat: "hat: {- - x -}*4" },
    clap: zip(NAMES.clap, CLAPS, (b) => "clap: " + b),
    perc: rig === "metal" || rig === "detroit" ? zip(NAMES.toms, TOMS, toms) : zip(NAMES.perc, PERC, (b) => "snare: " + b),
    bass: { ...zip(NAMES.bass[rig], BASS[rig]), ...zip(NAMES.walk, WALK) },
    stab: zip(NAMES.stab[rig], STAB[rig]),
    lead: {}, air: { hold: "_:0.6 ..*15" },
  };
  // What only this song has: its melodies, the end of its kick, the riser.
  const tunes = ["melody", "answer"];
  for (const l of song.steps.flatMap((s) => s.texts).join("\n").split("\n")) {
    const m = LINE.exec(bare(l));
    if (!m) continue;
    const [, who, body, , rest] = m;
    if (who === "kick") all.kick.four = body;
    else if (who === "clap" && body.includes("0.45")) all.clap.rise = body;
    else if (who === "lead" && rest) { all.lead.voice = body; extra["lead voice"] = rest; }
    else if (who === "lead" && !Object.values(all.lead).includes(body)) all.lead[tunes.shift()] = body;
  }
  return { all, extra };
}

// The note a bass has under a chord: its root, from E1 up.
const under = (chord) => { const r = /^[A-G][#b]?/.exec(chord)?.[0]; return r ? r + ("C C# Db D D# Eb".split(" ").includes(r) ? 2 : 1) : chord; };
const follow = (who, chords) => (who === "bass" ? chords.map(under) : chords).join(" ");

const hertz = (s) => String(parseFloat(s) * (/khz$/i.test(s) ? 1000 : 1));
const spoken = (s) => (+s >= 1000 && +s % 1000 === 0 ? s / 1000 + "khz" : /[a-z]$/.test(s) ? s : s + "hz");
const holed = (body) => /(^|[\s~[{<])_/.test(body), laned = (body) => /^\s*[a-z]\w*:\s/.test(body);

// `on` and its notes at the front of `t`, or null: { notes, rest }.
function takeOn(t) {
  const m = /^on((?:\s+(?:[A-G][\w#/]*|\d\.\d))+)(?=[\s,]|$)\s*/.exec(t);
  return m && { notes: m[1].trim().split(/\s+/), rest: t.slice(m[0].length) };
}

// A line of the engine's in its parts, or null for one that no order says:
// { who, items: [body or name], on, rest }.
function opened(line) {
  const m = /^\s*track\s+(\w+)\s*\{\s*play\s+(.*?)\s*\}\s*$/.exec(line);
  if (!m) return null;
  const items = [], ons = new Set();
  let t = m[2];
  for (;;) {
    const w = t[0] === "{" ? t.slice(0, pastBrace(t, 0)) : /^\w*/.exec(t)[0], body = w[0] === "{";
    if (!w || (!body && !w.startsWith(m[1] + "_"))) return null;
    items.push(body ? { body: w.slice(1, -1).trim() } : { name: w.slice(m[1].length + 1) });
    t = t.slice(w.length).trimStart();
    const on = takeOn(t);
    if (on) { ons.add(on.notes.join(" ")); t = on.rest; }
    if (t[0] !== ",") break;
    t = t.slice(1).trimStart();
  }
  // Figures that take turns with words or notes of their own stay as they are.
  if (ons.size > 1 || t.replace(/\([^)]*\)/g, "").includes(",")) return null;
  return { who: m[1], items, on: [...ons][0] ?? "", rest: t };
}

// The engine's text in orders. `add(who, body)` names a figure that has none;
// without it the notes stay in the line.
function toOrders(text, { chords }, figs, add) {
  const all = text.split("\n"), out = all.map((l) => {
    const off = isOff(l) ? "# " : "", plain = bare(l), a = /^\s*auto\s+(\w+)\s+(lp|dj)\s+cutoff\s+(\S+)\s*>\s*(\S+)\s+over\s+(\d+)\s*$/.exec(plain);
    if (a && (a[1] === "master") === (a[2] === "dj")) return `${off}filter ${a[1] === "master" ? "all" : a[1]} ${spoken(a[3])} > ${spoken(a[4])} over ${a[5]}`;
    const o = opened(plain), set = figs.all[o?.who];
    if (!set) return l;
    const named = (b) => Object.keys(set).find((k) => set[k] === b);
    const say = (x) => {
      if (x.name || named(x.body)) return x.name ?? named(x.body);
      const parts = x.body.split("   ").map(named);
      return parts.length > 1 && parts.every(Boolean) ? parts.join(" + ") : add?.(o.who, x.body) ?? `{ ${x.body} }`;
    };
    const name = o.items.map(say).join(" + "), rest = o.rest === figs.extra[o.who + " " + name] ? "" : o.rest;
    return [off + o.who, name, o.on && o.on !== follow(o.who, chords.split(" ")) && "on " + o.on, rest].filter(Boolean).join(" ");
  });
  const at = all.findIndex((l) => /^\s*tempo\b/.test(l));
  if (at >= 0) out.splice(at + 1, 0, "chords " + chords);
  return out.join("\n");
}
// The chords a text of the engine's is on, if its lines agree.
function chordsOf(text) {
  const ons = new Set(text.split("\n").map((l) => opened(bare(l))).filter((o) => o?.on && (o.who === "stab" || o.who === "air")).map((o) => o.on));
  return ons.size === 1 ? [...ons][0] : null;
}

// An order in its parts, or null for a line that is not one:
// { who, items: [{ name, body }], on, rest }. `body` is undefined for a name
// that is no figure of that track.
function parse(line, figs) {
  const m = /^\s*(\w+)\s+(.*?)\s*$/.exec(line);
  if (!m || !Object.hasOwn(figs.all, m[1])) return null;
  const who = m[1], items = [];
  let t = m[2];
  for (;;) {
    const w = t[0] === "{" ? t.slice(0, pastBrace(t, 0)) : /^[^\s+]*/.exec(t)[0];
    items.push(w[0] === "{" ? { body: w.slice(1, -1).trim() } : { name: w, body: Object.hasOwn(figs.all[who], w) ? figs.all[who][w] : undefined });
    t = t.slice(w.length).trimStart();
    if (t[0] !== "+") break;
    t = t.slice(1).trimStart();
  }
  const on = takeOn(t);
  return { who, items, on: on?.notes, rest: on ? on.rest : t };
}
// What an order plays, a loop after the other: [{ body, parts, on }]. Figures
// joined with + are one long one, unless they are drums or move with the chords.
function loops(o, chords) {
  const on = o.on ?? follow(o.who, chords).split(" ").filter(Boolean), some = o.items.some((x) => holed(x.body));
  if (o.items.length > 1 && !o.items.some((x) => laned(x.body)) && (!some || on.length === 1))
    return [{ body: o.items.map((x) => x.body).join("   "), parts: o.items, on: some ? on : [] }];
  return o.items.map((x) => ({ body: x.body, parts: [x], on: holed(x.body) ? on : [] }));
}

// One order as the engine reads it, or { error }. `named` leaves the names of
// the figures in place of their notes, for a file that has them as patterns.
function order(l, chords, figs, named) {
  const f = /^\s*filter\s+(\w+)\s+(.+?)\s+over\s+(\d+)\s*$/.exec(l), o = parse(l, figs), one = l.trim();
  if (f) return f[1] === "all" ? `auto master dj cutoff ${f[2].split(">").map((x) => hertz(x.trim())).join(" > ")} over ${f[3]}` : `auto ${f[1]} lp cutoff ${f[2]} over ${f[3]}`;
  if (!o) {
    if (Object.hasOwn(figs.all, one)) return { error: `${one} necesita una figura: ${Object.keys(figs.all[one]).join(", ")}.` };
    if (/^[a-z]+(\s+[a-z]+)?$/.test(one)) return { error: `No conozco ${one.split(/\s+/)[0]}. Los instrumentos son ${Object.keys(figs.all).join(", ")}.` };
    return l;
  }
  const missing = o.items.find((x) => x.body === undefined);
  if (missing) return { error: `${o.who} no tiene la figura ${missing.name || "vacía"}. Tiene ${Object.keys(figs.all[o.who]).join(", ")}.` };
  const turns = loops(o, chords);
  if (turns.some((x) => holed(x.body) && !x.on.length)) return { error: `${o.who} no sabe qué notas tocar: agregá una línea chords, o on y una nota.` };
  const play = turns.map((x) => (named && x.parts.length === 1 && x.parts[0].name ? `${o.who}_${x.parts[0].name}` : `{ ${x.body} }`) + (x.on.length ? " on " + x.on.join(" ") : "")).join(", ");
  // What a figure brings gives way to what the line says.
  let brings = figs.extra[o.who + " " + o.items[0].name] ?? "";
  if (/\bout\b/.test(o.rest)) brings = "";
  else if (/\blevel\b/.test(o.rest)) brings = brings.replace(/ level [\d.]+/, "");
  return `track ${o.who} { play ${[play, o.rest, brings].filter(Boolean).join(" ")} }`;
}
const chordLine = (l) => /^\s*chords\s+(.+)/.exec(l)?.[1].trim().split(/\s+/);

// The orders as the engine reads them, a line for each: { text } or { error, line }.
function toSynth(text, figs, named = false) {
  let chords = [];
  const out = [];
  for (const [i, l] of text.split("\n").entries()) {
    const c = chordLine(l), s = !l.trim() || isOff(l) ? l : c ? "#" : order(l, chords, figs, named);
    if (c && !isOff(l)) chords = c;
    if (s.error) return { error: s.error, line: i + 1 };
    out.push(s);
  }
  return { text: out.join("\n") };
}
// The orders with their notes in sight: what toOrders undoes. What is quiet is
// opened too, and a line that is wrong stays as it is.
function toNotes(text, figs) {
  let chords = [];
  return text.split("\n").flatMap((l) => {
    const c = !isOff(l) && chordLine(l);
    if (c) { chords = c; return []; }
    const s = l.trim() ? order(bare(l), chords, figs) : l;
    return s.error ? l : (isOff(l) ? "# " : "") + s;
  }).join("\n");
}

// The figures as patterns, a line each, and back: { all, extra, broken }, with
// the line of a brace that nothing closes. Any `pattern bass_name` is a figure.
const library = (figs) => Object.entries(figs.all).flatMap(([who, set]) => Object.entries(set).map(([name, body]) => `pattern ${who}_${name} { ${body} }`)).join("\n");
function readFigures(text, { all: tracks, extra }) {
  const t = text.replace(/#(?![\d])(?<![A-G]#).*/g, (m) => " ".repeat(m.length)), all = Object.fromEntries(Object.keys(tracks).map((k) => [k, {}]));
  let broken = 0;
  for (const m of t.matchAll(/^[ \t]*pattern\s+(\w+)\s*\{/gm)) {
    const open = m.index + m[0].length - 1, end = pastBrace(t, open), body = t.slice(open + 1, end - 1), [, who, name] = /^([a-z]+)_(\w+)$/.exec(m[1]) ?? [];
    if (t[end - 1] !== "}" || /^[ \t]*pattern\s/m.test(body)) { broken ||= t.slice(0, open).split("\n").length; continue; }
    if (Object.hasOwn(all, who)) all[who][name] = body.trim().replace(/\s*\n\s*/g, "  ");
  }
  return { all, extra, broken };
}

// The steps of some notes, to draw: { v: how loud, 0 a rest, -1 held; p: pitch }.
function drawn(body) {
  const out = [];
  let i = 0;
  const lane = lanes(body, 0, body.length)[0] ?? [];
  while (i < lane.length) {
    const [a, b] = lane[i], w = body.slice(a, b), e = /\((\d+),(\d+)(?:,(-?\d+))?\)/.exec(w);
    const v = w[0] === "-" ? 0 : w[0] === "." ? -1 : +(/:([\d.]+)/.exec(w)?.[1] ?? (w[0] === "X" ? 1 : w[0] === "o" ? 0.35 : 0.8));
    const n = /^~?([A-G])([#b]?)(\d)/.exec(w), h = /^~?_([+-]\d+)?/.exec(w);
    const p = n ? "C D EF G A B".indexOf(n[1]) + (n[2] === "#" ? 1 : n[2] === "b" ? -1 : 0) + 12 * n[3] : h ? +(h[1] ?? 0) : null;
    if (!e) { out.push({ v, p }); i++; continue; }
    const [k, all, turn] = [+e[1], +e[2], +(e[3] ?? 0)];
    for (let j = 0; j < all; j++) out.push({ v: ((((j - turn) % all) + all) % all) * k % all < k ? v : 0, p });
    i += all;
  }
  return out;
}
