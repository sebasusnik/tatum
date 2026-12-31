// A song said in orders: `bass rolling` where the engine reads
// `track bass { play bass_rolling on C#2 }`. The figures have names and stay
// with the sounds; what is left on the screen is who plays what.
//
//   tempo 134
//   key C# minor             the root and the mode: what a number is counted in
//   chords'9 1 1 4 1         what every line with a `_` follows: here a ninth on
//                            each of those degrees; `4'7` says its own size, and
//                            C#m9 its name
//   kick four                a track and its figure
//   bass rolling + walk      one figure after the other
//   bass rolling on 1        its own notes in place of the chords
//   hats offbeat every 4 rev whatever a `play` line takes, and any option
//   lead 1 - 3 -             notes in place of a name: degrees of the key, 8 the
//                            octave of 1, or C#4 - E4 -
//   filter stab 300hz > 5khz over 8
//   # clap backbeat          quiet
//
// One line in is one line out, so an error keeps its line. What is not an
// order goes to the engine as it is. The engine always gets the notes in place,
// so a song seen with its notes or without them is the same to it.

// ---- the key. A number is a degree of it: 1 is the root, 8 its octave.
const MODES = {
  minor: [0, 2, 3, 5, 7, 8, 10], major: [0, 2, 4, 5, 7, 9, 11], dorian: [0, 2, 3, 5, 7, 9, 10], phrygian: [0, 1, 3, 5, 7, 8, 10], lydian: [0, 2, 4, 6, 7, 9, 11],
  mixolydian: [0, 2, 4, 5, 7, 9, 10], locrian: [0, 1, 3, 5, 6, 8, 10], harmonic_minor: [0, 2, 3, 5, 7, 8, 11], phrygian_dominant: [0, 1, 4, 5, 7, 8, 10],
  hungarian_minor: [0, 2, 3, 6, 7, 8, 11], double_harmonic: [0, 1, 4, 5, 7, 8, 11],
};
const LETTER = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const pitch = (n) => (LETTER[n[0]] + (n[1] === "#" ? 1 : n[1] === "b" ? 11 : 0)) % 12;
// `C# minor` as { root, steps, name }, or null.
function keyOf(text) {
  const [, root, mode] = /^\s*([A-G][#b]?)\s+(\w+)\s*$/.exec(text ?? "") ?? [];
  return root && Object.hasOwn(MODES, mode) ? { root: pitch(root), steps: MODES[mode], name: `${root} ${mode}` } : null;
}
// Each instrument counts from the first root over a note of its own, so a song
// that changes key stays where it was heard. `low` has those notes.
const LOW = { eco: 60, vuelta: 50, acida: 33, gancho: 50, robot: 46 };
const at = (key, low, n) => from(low, key.root) + key.steps[(((n - 1) % 7) + 7) % 7] + 12 * Math.floor((n - 1) / 7);
const noteAt = (key, low, n) => note(key.root, at(key, low, n));
function degreeOf(key, low, name) {
  const m = /^([A-G][#b]?)(\d)$/.exec(name), over = m && pitch(m[1]) + 12 * (+m[2] + 1) - from(low, key.root), k = m ? key.steps.indexOf(((over % 12) + 12) % 12) : -1;
  return k < 0 || over < 0 ? null : k + 1 + 7 * Math.floor(over / 12);
}
// The numbers of some notes that are degrees, and not a velocity or a count.
const NUMBER = /(?<![\w.:*?+(,=#-])(\d{1,2})(?![\w.])/g;
const spelt = (body, key, low) => (laned(body) || low === undefined ? body : body.replace(/(?<![\w'])b?\d{1,2}'\w+/g, (c) => chordAt(key, low, c)).replace(NUMBER, (_, n) => noteAt(key, low, +n)));
const counted = (body, key, low) => (laned(body) || low === undefined ? body : body.replace(/(?<![\w(=])[A-G][#b]?\d(?![\w#/])/g, (n) => degreeOf(key, low, n) ?? n));

// A chord on a degree: `1'9` is as many notes of the key over the first as a
// ninth has. `'5` is a triad, and what a bare `1` is; `'1` is the note alone. One
// the key does not give says what it is, `1'm9`, and `b2'7` is a chord on the flat
// second, a semitone over the root in any mode. Roman numerals are read too: `i9`.
const ROMAN = ["i", "ii", "iii", "iv", "v", "vi", "vii"], CHORDS = 57; // the low of what plays chords
const QUALITY = { m: [0, 3, 7], maj: [0, 4, 7], dim: [0, 3, 6], aug: [0, 4, 8], 6: [0, 4, 7, 9], m6: [0, 3, 7, 9], 7: [0, 4, 7, 10], m7: [0, 3, 7, 10], maj7: [0, 4, 7, 11], mmaj7: [0, 3, 7, 11],
  m7b5: [0, 3, 6, 10], dim7: [0, 3, 6, 9], 9: [0, 4, 7, 10, 14], m9: [0, 3, 7, 10, 14], maj9: [0, 4, 7, 11, 14], sus2: [0, 2, 7], sus4: [0, 5, 7], "7sus4": [0, 5, 7, 10] };
const SIZES = { 5: [], 6: [5], 7: [6], 9: [6, 8] }, LOWERED = { 5: "maj", 6: "6", 7: "maj7", 9: "maj9" };
const SAID = { 6: "maj6", 7: "dom7", 9: "dom9" }; // the types that would read as a size
// The chord the key has on a degree, or undefined if the engine has no name for it.
const given = (key, d, size) => {
  const over = (k) => key.steps[(d + k) % 7] + 12 * Math.floor((d + k) / 7) - key.steps[d], notes = [0, 2, 4, ...SIZES[size]].map(over).join();
  return Object.keys(QUALITY).find((q) => QUALITY[q].join() === notes);
};
// The parts of a chord on a degree, or null: { flat, n, size }, with the size its
// line has if it says none.
function chordOf(c, size = "5") {
  const m = /^(b?)(\d{1,2})(?:'(\w+))?$/.exec(c), old = m ? null : /^(b?)(vii|iii|vi|iv|ii|v|i)(\w*)$/i.exec(c);
  return m ? { flat: m[1], n: +m[2], size: m[3] ?? size } : old ? { flat: old[1], n: ROMAN.indexOf(old[2].toLowerCase()) + 1, size: old[3] || size } : null;
}
const typeOf = (size) => Object.keys(SAID).find((k) => SAID[k] === size) ?? (Object.hasOwn(QUALITY, size) ? size : undefined);
const isChord = ({ flat, n, size }) => n > 0 && (size === "1" ? !flat && n < 15 : n < 8 && (Object.hasOwn(SIZES, size) || typeOf(size) !== undefined));
// How far over the root a chord is, and which degree of the key that is, or -1. A
// flat one is counted from the major scale, as chords are.
const placed = (key, c) => { const over = c.flat ? (MODES.major[c.n - 1] + 11) % 12 : key.steps[c.n - 1]; return [over, key.steps.indexOf(over)]; };
// The size asked of a degree is one the key has no name for.
const lacks = (key, c) => { const d = c && isChord(c) && Object.hasOwn(SIZES, c.size) ? placed(key, c)[1] : -1; return d >= 0 && !given(key, d, c.size); };
// A chord of a line as the engine takes it; a name is itself. Where the key lacks
// the size, the one under it.
function chordAt(key, low, c, size) {
  if (/^\d{1,2}$/.test(c) && low !== CHORDS) return noteAt(key, low, +c);
  const at = chordOf(c, size);
  if (!at || !isChord(at)) return c;
  if (at.size === "1") return noteAt(key, low, at.n);
  const [up, d] = placed(key, at), p = (key.root + up) % 12;
  const quality = !Object.hasOwn(SIZES, at.size) ? typeOf(at.size) : d < 0 ? LOWERED[at.size] : given(key, d, at.size) ?? (at.size === "9" ? given(key, d, "7") : undefined) ?? given(key, d, "5") ?? "maj";
  return pc(key.root, up) + quality + (p >= 9 ? "/2" : /^\d/.test(quality) ? "/3" : "");
}
// And back: a chord by its name on its degree, if the key has it.
function degreeChord(key, low, c) {
  const note = /^[A-G][#b]?\d$/.test(c) && degreeOf(key, low, c);
  if (note) return note + (low === CHORDS ? "'1" : "");
  const m = /^([A-G][#b]?)([a-z0-9]*?)(?:\/\d)?$/.exec(c), over = m && (pitch(m[1]) - key.root + 12) % 12;
  if (!m || !Object.hasOwn(QUALITY, m[2])) return c;
  const own = key.steps.indexOf(over), d = own < 0 ? MODES.major.indexOf(over + 1) : own;
  if (d < 0) return c;
  const size = Object.keys(SIZES).find((n) => (own < 0 ? LOWERED[n] : given(key, d, n)) === m[2]), said = `${own < 0 ? "b" : ""}${d + 1}'${size ?? SAID[m[2]] ?? m[2]}`;
  return chordAt(key, low, said) === c ? said : c;
}
// What goes after `chords` in a line: `'9 1 1 4 1` is a ninth on each. Read, as
// { size, list }; written, with the size most of them have said once.
function readChords(tail) {
  const [, size, list] = /^(?:'(\w*))?\s*(.*?)\s*$/.exec(tail);
  return { size, list: list.split(/\s+/).filter(Boolean) };
}
function writeChords(list) {
  const sizes = list.map((c) => /^b?\d+'(\w+)$/.exec(c)?.[1]), most = sizes.filter((x, i) => x && sizes.indexOf(x) !== i).sort((a, b) => sizes.filter((x) => x === b).length - sizes.filter((x) => x === a).length)[0];
  return (most && most !== "5" ? `'${most} ` : "") + list.map((c, i) => (sizes[i] === (most ?? "5") ? c.split("'")[0] : c)).join(" ");
}
const chordLine = (tail) => "chords" + (tail[0] === "'" ? "" : " ") + tail;
// Their names, for the engine.
const chordNames = (key, tail) => { const { size, list } = readChords(tail); return list.map((c) => chordAt(key, CHORDS, c, size)); };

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
  const { rig, tonic } = song, low = { lead: LOW[STYLE[rig].lead], bass: 28, perc: rig === "metal" ? 40 : 50, stab: CHORDS, air: CHORDS }, extra = {};
  const toms = (b) => b.replace(/T(\+\d+)?/g, (_, up) => note(tonic, from(low.perc, tonic) + (up ? +up : 0)));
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
  // The first mode that has all its notes, and as many of its chords as can be.
  const tunesOf = Object.values(all.lead).join(" ").match(/[A-G][#b]?\d/g), named = song.chords.split(" ");
  const fits = (mode) => { const key = keyOf(`${pc(tonic, 0)} ${mode}`); return tunesOf.filter((n) => degreeOf(key, low.lead, n)).length * 9 + named.filter((c) => degreeChord(key, CHORDS, c) !== c).length; };
  const scale = `${pc(tonic, 0)} ${fits("phrygian") > fits("minor") ? "phrygian" : "minor"}`, key = keyOf(scale);
  for (const who in all) for (const name in all[who]) all[who][name] = counted(all[who][name], key, low[who]);
  return { all, extra, low, scale, chords: writeChords(named.map((c) => degreeChord(key, CHORDS, c))) };
}

// What the lines over an order say of it: { key, chords }, chords by name.
const noHeads = (figs) => ({ key: keyOf(figs.scale), chords: [] });
function heads(ctx, l) {
  if (isOff(l)) return null;
  const k = /^\s*(?:key|scale)\s+(.*)$/.exec(l), c = /^\s*chords(?=[\s'])\s*(.+)/.exec(l);
  if (k) return { ...ctx, key: keyOf(k[1]) ?? ctx.key, kind: "key", wrong: !keyOf(k[1]) };
  if (!c) return null;
  const { size, list } = readChords(c[1]), bad = list.find((x) => { const at = chordOf(x, size); return at ? !isChord(at) : !/^[A-G]/.test(x); });
  return { ...ctx, said: c[1].trim(), size, chords: chordNames(ctx.key, c[1]), kind: "chords", wrong: bad ?? (list.length ? undefined : "") };
}

// The note a bass has under a chord: its root, from E1 up.
const under = (chord) => { const r = /^[A-G][#b]?/.exec(chord)?.[0]; return r ? r + ("C C# Db D D# Eb".split(" ").includes(r) ? 2 : 1) : chord; };
const follow = (who, chords) => (who === "bass" ? chords.map(under) : chords).join(" ");

const hertz = (s) => String(parseFloat(s) * (/khz$/i.test(s) ? 1000 : 1));
const spoken = (s) => (+s >= 1000 && +s % 1000 === 0 ? s / 1000 + "khz" : /[a-z]$/.test(s) ? s : s + "hz");
const LANE = { kick: "kick", hats: "hat", open: "hat", clap: "clap", perc: "snare" };
const holed = (body) => /(^|[\s~[{<])_/.test(body), laned = (body) => /^\s*[a-z]\w*:\s/.test(body);

// `on` and its notes at the front of `t`, or null: { notes, rest }.
const ON = /^on((?:\s+(?:[A-G][\w#/]*|\d\.\d|b?\d{1,2}(?:'\w+)?|b?(?:vii|iii|vi|iv|ii|v|i|VII|III|VI|IV|II|V|I)(?:\w*\d)?)(?=[\s,]|$))+)\s*/;
function takeOn(t) {
  const m = ON.exec(t);
  return m && { notes: m[1].trim().split(/\s+/), rest: t.slice(m[0].length) };
}
// How far the notes at the front of `t` go, when they stand with no braces: a
// step, a group with its count, and so on.
function bareSteps(t) {
  let i = 0, end = 0;
  for (;;) {
    while (/\s/.test(t[i] ?? "")) i++;
    if (t[i] === "{") { const close = pastBrace(t, i), n = /^\*\d+/.exec(t.slice(close)); if (!n) return end; i = close + n[0].length; }
    else {
      if (!/^~?(?:\d|_|[A-G]|-|\.\.|\[|<|[xXo](?![a-z]))/.test(t.slice(i))) return end;
      for (let deep = 0; i < t.length && (deep || /\S/.test(t[i])); i++) deep += "([<".includes(t[i]) ? 1 : ")]>".includes(t[i]) ? -1 : 0;
    }
    end = i;
  }
}
// Notes as an order writes them: with no braces or lane where they need none.
function bareBody(who, body) {
  const b = LANE[who] && body.startsWith(LANE[who] + ": ") ? body.slice(LANE[who].length + 2).trim() : body;
  return bareSteps(b) === b.length && !(b === body && LANE[who] && /(^|[\s{<])[xXo]/.test(b)) ? b : `{ ${body} }`;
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
// without it the notes stay in the line. `said` has the chords as they were
// written and the key, for a text that does not say them.
function toOrders(text, said, figs, add) {
  const all = text.split("\n"), scaleLine = all.map((l) => heads(noHeads(figs), l)).find((h) => h?.kind === "key" && !h.wrong), key = scaleLine?.key ?? keyOf(said.scale) ?? keyOf(figs.scale);
  const chords = chordNames(key, said.chords), out = all.flatMap((l) => {
    if (!isOff(l) && /^\s*scale\s/.test(l)) return keyOf(l.replace(/^\s*scale/, "")) ? [] : l;
    const off = isOff(l) ? "# " : "", plain = bare(l), a = /^\s*auto\s+(\w+)\s+(lp|dj)\s+cutoff\s+(\S+)\s*>\s*(\S+)\s+over\s+(\d+)\s*$/.exec(plain);
    if (a && (a[1] === "master") === (a[2] === "dj")) return `${off}filter ${a[1] === "master" ? "all" : a[1]} ${spoken(a[3])} > ${spoken(a[4])} over ${a[5]}`;
    const o = opened(plain), set = figs.all[o?.who];
    if (!set) return l;
    const low = figs.low[o.who], number = (b) => counted(b, key, low), named = (b) => Object.keys(set).find((k) => set[k] === number(b));
    const say = (x) => {
      if (x.name || named(x.body)) return x.name ?? named(x.body);
      const parts = x.body.split("   ").map(named);
      return parts.length > 1 && parts.every(Boolean) ? parts.join(" + ") : add?.(o.who, number(x.body)) ?? bareBody(o.who, number(x.body));
    };
    const name = o.items.map(say).join(" + "), rest = o.rest === figs.extra[o.who + " " + name] ? "" : o.rest;
    const on = o.on && o.on !== follow(o.who, chords) && "on " + o.on.split(/\s+/).map((c) => degreeChord(key, low, c)).join(" ");
    return [off + o.who, name, on, rest].filter(Boolean).join(" ");
  });
  const tempo = out.findIndex((l) => /^\s*tempo\b/.test(l));
  if (tempo >= 0) out.splice(tempo + 1, 0, "key " + key.name, chordLine(/(^|\s)[A-G]/.test(said.chords) ? writeChords(chords.map((c) => degreeChord(key, CHORDS, c))) : said.chords));
  return out.join("\n");
}
// The chords a text of the engine's is on, if its lines agree.
function chordsOf(text) {
  const ons = new Set(text.split("\n").map((l) => opened(bare(l))).filter((o) => o?.on && (o.who === "stab" || o.who === "air")).map((o) => o.on));
  return ons.size === 1 ? [...ons][0] : null;
}

// An order in its parts, or null for a line that is not one:
// { who, items: [{ name, body, at }], on, rest }. `body` is undefined for a name
// that is no figure of that track; `at` is where notes stand in the line.
function parse(line, figs) {
  const m = /^(\s*)(\w+)\s+(.*?)\s*$/.exec(line);
  if (!m || !Object.hasOwn(figs.all, m[2])) return null;
  const who = m[2], items = [];
  let t = line.trimEnd().slice(line.length - line.trimStart().length + who.length).trimStart();
  const here = () => line.trimEnd().length - t.length;
  for (;;) {
    const bare = bareSteps(t), n = bare || (t[0] === "{" ? pastBrace(t, 0) : /^[^\s+]*/.exec(t)[0].length), w = t.slice(0, n);
    if (bare) items.push({ body: (LANE[who] && /(^|[\s{<])[xXo]/.test(w) ? LANE[who] + ": " : "") + w, at: [here(), here() + n] });
    else if (w[0] === "{") items.push({ body: w.slice(1, -1).trim(), at: [here() + 1, here() + n - 1] });
    else items.push({ name: w, body: Object.hasOwn(figs.all[who], w) ? figs.all[who][w] : undefined });
    t = t.slice(n).trimStart();
    if (t[0] !== "+") break;
    t = t.slice(1).trimStart();
  }
  const on = takeOn(t);
  return { who, items, on: on?.notes, rest: on ? on.rest : t };
}
// What an order plays, a loop after the other: [{ body, parts, on }], with the
// numbers of the key as notes. Figures joined with + are one long one, unless
// they are drums or move with the chords.
function loops(o, { key, chords }, figs) {
  const low = figs.low[o.who], on = o.on?.map((c) => chordAt(key, low, c)) ?? follow(o.who, chords).split(" ").filter(Boolean), some = o.items.some((x) => holed(x.body));
  if (o.items.length > 1 && !o.items.some((x) => laned(x.body)) && (!some || on.length === 1))
    return [{ body: o.items.map((x) => spelt(x.body, key, low)).join("   "), parts: o.items, on: some ? on : [] }];
  return o.items.map((x) => ({ body: spelt(x.body, key, low), parts: [x], on: holed(x.body) ? on : [] }));
}

// One order as the engine reads it, or { error }. `named` leaves the names of
// the figures in place of their notes, for a file that has them as patterns.
function order(l, ctx, figs, named) {
  const f = /^\s*filter\s+(\w+)\s+(.+?)\s+over\s+(\d+)\s*$/.exec(l), o = parse(l, figs), one = l.trim();
  if (f) return f[1] === "all" ? `auto master dj cutoff ${f[2].split(">").map((x) => hertz(x.trim())).join(" > ")} over ${f[3]}` : `auto ${f[1]} lp cutoff ${f[2]} over ${f[3]}`;
  if (!o) {
    if (Object.hasOwn(figs.all, one)) return { error: `${one} necesita una figura: ${Object.keys(figs.all[one]).join(", ")}.` };
    if (/^[a-z]+(\s+[a-z]+)?$/.test(one)) return { error: `No conozco ${one.split(/\s+/)[0]}. Los instrumentos son ${Object.keys(figs.all).join(", ")}.` };
    return l;
  }
  const missing = o.items.find((x) => x.body === undefined);
  if (missing) return { error: `${o.who} no tiene la figura ${missing.name || "vacía"}. Tiene ${Object.keys(figs.all[o.who]).join(", ")}.` };
  const turns = loops(o, ctx, figs);
  if (turns.some((x) => holed(x.body) && !x.on.length)) return { error: `${o.who} no sabe qué notas tocar: agregá una línea chords, o on y una nota.` };
  const play = turns.map((x) => (named && x.parts.length === 1 && x.parts[0].name ? `${o.who}_${x.parts[0].name}` : `{ ${x.body} }`) + (x.on.length ? " on " + x.on.join(" ") : "")).join(", ");
  // What a figure brings gives way to what the line says.
  let brings = figs.extra[o.who + " " + o.items[0].name] ?? "";
  if (/\bout\b/.test(o.rest)) brings = "";
  else if (/\blevel\b/.test(o.rest)) brings = brings.replace(/ level [\d.]+/, "");
  return `track ${o.who} { play ${[play, o.rest, brings].filter(Boolean).join(" ")} }`;
}
// The key is the engine's `scale`, for the words that count in it (`up 2`).
const headline = (h) => (h.kind === "key" ? "scale " + h.key.name : "#");

// The orders as the engine reads them, a line for each: { text } or { error, line }.
function toSynth(text, figs, named = false) {
  let ctx = noHeads(figs);
  const out = [];
  for (const [i, l] of text.split("\n").entries()) {
    const h = heads(ctx, l);
    if (h?.kind === "chords" && h.wrong !== undefined) return { error: `${h.wrong ? `No conozco el acorde ${h.wrong}.` : "Faltan los acordes."} Es un grado del 1 al 7 y su tamaño: 1, 1'7, 1'9, 5'sus4. O un nombre, como C#m9.`, line: i + 1 };
    if (h?.wrong) return { error: `No conozco ese tono. Es una nota y un modo, como C# minor. Los modos son ${Object.keys(MODES).join(", ")}.`, line: i + 1 };
    if (h) ctx = h;
    const s = h ? headline(h) : !l.trim() || isOff(l) ? l : order(l, ctx, figs, named);
    if (s.error) return { error: s.error, line: i + 1 };
    out.push(s);
  }
  return { text: out.join("\n") };
}
// The orders with their notes in sight: what toOrders undoes. What is quiet is
// opened too, and a line that is wrong stays as it is.
function toNotes(text, figs) {
  let ctx = noHeads(figs);
  return text.split("\n").flatMap((l) => {
    const h = heads(ctx, l);
    if (h) { ctx = h; return h.wrong ? l : h.kind === "key" ? headline(h) : []; }
    const s = l.trim() ? order(bare(l), ctx, figs) : l;
    return s.error ? l : (isOff(l) ? "# " : "") + s;
  }).join("\n");
}
// The key and the chords a text in orders ends up with.
const headsOf = (text, figs) => text.split("\n").reduce((ctx, l) => heads(ctx, l) ?? ctx, noHeads(figs));
// The patterns with their numbers as notes, for the engine: a line for a line.
function playable(text, figs, key) {
  let out = "", at = 0;
  for (const m of text.matchAll(/^[ \t]*pattern\s+([a-z]+)_\w+\s*\{/gm)) {
    const open = m.index + m[0].length, end = pastBrace(text, open - 1);
    if (open < at) continue;
    out += text.slice(at, open) + text.slice(open, end).split("\n").map((l) => spelt(l, key, figs.low[m[1]])).join("\n");
    at = end;
  }
  return out + text.slice(at);
}

// The figures as patterns, a line each, and back: { all, extra, broken }, with
// the line of a brace that nothing closes. Any `pattern bass_name` is a figure.
const library = (figs) => Object.entries(figs.all).flatMap(([who, set]) => Object.entries(set).map(([name, body]) => `pattern ${who}_${name} { ${body} }`)).join("\n");
function readFigures(text, { all: tracks, ...same }) {
  const t = text.replace(/#(?![\d])(?<![A-G]#).*/g, (m) => " ".repeat(m.length)), all = Object.fromEntries(Object.keys(tracks).map((k) => [k, {}]));
  let broken = 0;
  for (const m of t.matchAll(/^[ \t]*pattern\s+(\w+)\s*\{/gm)) {
    const open = m.index + m[0].length - 1, end = pastBrace(t, open), body = t.slice(open + 1, end - 1), [, who, name] = /^([a-z]+)_(\w+)$/.exec(m[1]) ?? [];
    if (t[end - 1] !== "}" || /^[ \t]*pattern\s/m.test(body)) { broken ||= t.slice(0, open).split("\n").length; continue; }
    if (Object.hasOwn(all, who)) all[who][name] = body.trim().replace(/\s*\n\s*/g, "  ");
  }
  return { all, ...same, broken };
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
