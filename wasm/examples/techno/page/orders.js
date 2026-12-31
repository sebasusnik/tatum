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
// order goes to the engine as it is.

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

// One of compose.js's texts, in orders.
function toOrders(text, song, figs = figures(song)) {
  const chords = song.chords.split(" ");
  return text.split("\n").map((l) => {
    const off = isOff(l) ? "# " : "", m = LINE.exec(bare(l)), a = /^auto (\w+) (?:lp|dj) cutoff (\S+) > (\S+) over (\d+)/.exec(bare(l));
    if (l.startsWith("tempo")) return l + "\nchords " + song.chords;
    if (a) return `${off}filter ${a[1] === "master" ? "all 16khz > 260hz" : `${a[1]} ${a[2]} > ${a[3]}`} over ${a[4]}`;
    if (!m) return l;
    const [, who, body, on, rest] = m, named = (b) => Object.keys(figs.all[who]).find((k) => figs.all[who][k] === b);
    let name = named(body);
    if (!name) name = body.split("   ").map(named).join(" + ");
    return off + who + " " + name + (on && on !== follow(who, chords) ? " on " + on : "") + (rest && !figs.extra[who + " " + name] ? " " + rest : "");
  }).join("\n");
}

const hertz = (s) => String(parseFloat(s) * (/khz$/i.test(s) ? 1000 : 1));
// An order in its parts, or null for a line that is not one:
// { who, items: [{ name, body }], on, rest }. `body` is undefined for a name
// that is no figure of that track.
function parse(line, figs) {
  const m = /^\s*(\w+)\s+(.*?)\s*$/.exec(line);
  if (!m || !figs.all[m[1]]) return null;
  const who = m[1], items = [];
  let t = m[2];
  for (;;) {
    const w = t[0] === "{" ? t.slice(0, pastBrace(t, 0)) : /^[^\s+]*/.exec(t)[0];
    items.push(w[0] === "{" ? { body: w.slice(1, -1).trim() } : { name: w, body: Object.hasOwn(figs.all[who], w) ? figs.all[who][w] : undefined });
    t = t.slice(w.length).trimStart();
    if (t[0] !== "+") break;
    t = t.slice(1).trimStart();
  }
  const on = /^on((?:\s+(?:[A-G][\w#/]*|\d\.\d))+)\s*/.exec(t);
  return { who, items, on: on?.[1].trim().split(/\s+/), rest: on ? t.slice(on[0].length) : t };
}

// The orders as the engine reads them: { text } or { error, line }.
function toSynth(text, figs) {
  let chords = [];
  const out = [], lines = text.split("\n");
  for (const [i, l] of lines.entries()) {
    const wrong = (error) => ({ error, line: i + 1 });
    if (!l.trim() || isOff(l)) { out.push(l); continue; }
    const c = /^\s*chords\s+(.+)/.exec(l), f = /^\s*filter\s+(\w+)\s+(.+?)\s+over\s+(\d+)\s*$/.exec(l);
    if (c) { chords = c[1].trim().split(/\s+/); out.push("#"); continue; }
    if (f) { out.push(f[1] === "all" ? `auto master dj cutoff ${f[2].split(">").map((x) => hertz(x.trim())).join(" > ")} over ${f[3]}` : `auto ${f[1]} lp cutoff ${f[2]} over ${f[3]}`); continue; }
    const o = parse(l, figs);
    if (!o) {
      if (/^\s*(kick|hats|open|clap|perc|bass|stab|lead|air)\s*$/.test(l)) return wrong(`${l.trim()} necesita una figura: ${Object.keys(figs.all[l.trim()]).join(", ")}.`);
      if (/^\s*[a-z]+(\s+[a-z]+)?\s*$/.test(l)) return wrong(`No conozco ${l.trim().split(/\s+/)[0]}. Los instrumentos son ${Object.keys(figs.all).join(", ")}.`);
      out.push(l); continue;
    }
    const missing = o.items.find((x) => x.body === undefined);
    if (missing) return wrong(`${o.who} no tiene la figura ${missing.name || "vacía"}. Tiene ${Object.keys(figs.all[o.who]).join(", ")}.`);
    const on = o.on?.join(" ") ?? follow(o.who, chords);
    if (!on && o.items.some((x) => /(^|[\s~[{<])_/.test(x.body))) return wrong(`${o.who} no sabe qué notas tocar: agregá una línea chords, o on y una nota.`);
    const play = o.items.map((x) => (x.name ? `${o.who}_${x.name}` : `{ ${x.body} }`) + (/(^|[\s~[{<])_/.test(x.body) ? " on " + on : "")).join(", ");
    out.push(`track ${o.who} { play ${play} ${[o.rest, figs.extra[o.who + " " + o.items[0].name]].filter(Boolean).join(" ")} }`.replace(/ +\}$/, " }"));
  }
  return { text: out.join("\n") };
}
// The figures as patterns, to go with the sounds.
const library = (figs) => Object.entries(figs.all).flatMap(([who, set]) => Object.entries(set).map(([name, body]) => `pattern ${who}_${name} { ${body} }`)).join("\n");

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
