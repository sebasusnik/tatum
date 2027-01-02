// Reads the lines of a song for the screen: `bass rolling every 4 rev` is a
// track, its figure and what is done to it. Nothing here changes what the engine
// gets, which is the text as it stands: this is for drawing it, and for swapping
// the name of a figure for its notes and back, both of which are tatum. It takes
// `lanes` and `pastBrace` from code.js, `isOff` from moves.js and KITS from kit.js.

const flat = (s) => s.trim().replace(/\s+/g, " ");
// The same text with its comments as spaces: `#` opens one, but in F# or #2.
const uncommented = (t) => t.replace(/#(?![\d])(?<![A-G]#).*/g, (m) => " ".repeat(m.length));

// The blocks at the top of a text, each on its lines: [{ line, text, key }].
// `key` is what a later block replaces: `pattern rolling`, `track kick`, `delay`.
function blocks(text) {
  const t = uncommented(text), out = [];
  for (let i = 0; i < t.length;) {
    const skip = /^\s*/.exec(t.slice(i))[0].length;
    i += skip;
    if (i >= t.length) break;
    let end = i;
    while (end < t.length && t[end] !== "\n") end = t[end] === "{" ? pastBrace(t, end) : end + 1;
    const said = text.slice(i, end).trimEnd(), words = said.match(/[\w]+/g) ?? [];
    out.push({ line: t.slice(0, i).split("\n").length, text: said, key: words.slice(0, /^(pattern|track|module|instrument|bus)$/.test(words[0]) ? 3 : 1).join(" ") });
    i = end;
  }
  return out;
}
// What a text says that the kit does not: the blocks to write in a song so that
// it has them.
function changed(text, kit) {
  const has = new Set(blocks(kit).map((b) => flat(b.text)));
  return blocks(text).filter((b) => !has.has(flat(b.text)));
}
// A kit's text as two: its figures, and its sounds with their mix. The tempo, the
// scale and the chords are the song's to say.
function halves(kit) {
  const at = kit.search(/^# Sounds\./m), figs = kit.search(/^# Figures\./m), mix = kit.search(/^# The mix/m);
  const head = kit.slice(0, at).split("\n").filter((l) => !/^(#|tempo\b|scale\b|chords\b)/.test(l)).join("\n").trim();
  return { figs: kit.slice(figs, mix).trim(), sound: `${kit.slice(at, figs).trim()}\n\n${kit.slice(mix).trim()}\n\n# The room.\n${head}` };
}
// The kit a song uses, if it is one there is. The last one said has the last word.
const kitIn = (song) => song.split("\n").map((l) => /^\s*use\s+(\w+)\s*(#.*)?$/.exec(l)?.[1]).filter((k) => Object.hasOwn(KITS, k)).at(-1);
// The song with those blocks in it, right under its `use`: the kit comes first and
// what the song says after them still wins. `whose` tells a line of it back.
function whole(song, extra) {
  const lines = song.split("\n"), at = lines.findLastIndex((l) => /^\s*use\s/.test(l)) + 1, out = [], whose = [];
  const add = (doc, line, text) => text.split("\n").forEach((l, i) => { out.push(l); whose.push({ doc, line: line + i }); });
  lines.slice(0, at).forEach((l, i) => add("song", i + 1, l));
  if (extra.length) { add("song", at, ""); for (const b of extra) add(b.doc, b.line, b.text); add("song", at + 1, ""); }
  lines.slice(at).forEach((l, i) => add("song", at + i + 1, l));
  return { text: out.join("\n"), whose };
}

// { name: its notes } of the patterns of a text, spaced as they are written.
const notesOf = (braces) => uncommented(braces.slice(1, -1)).trim().replace(/\s*\n\s*/g, "  ");
const figuresIn = (text) => Object.fromEntries(blocks(text).filter((b) => /^pattern\s+\w+\s*\{/.test(b.text)).map((b) => [b.key.split(" ")[1], notesOf(b.text.slice(b.text.indexOf("{")))]));

// ---- a line of a track
const OPTIONS = "level pan gate velocity delay_send reverb_send sidechain arp choke out using".split(" ");
const VERBS = "on every rev fast slow shift up octave transpose degrade ply iter sometimes palindrome".split(" ");
// `who` and what it plays, or null for a line that is not a track's:
// { who, items: [{ name, body, at, on, tail }], rest }. `at` is where the name or
// the braces stand in the line. `body` is undefined for a name nobody wrote.
function parse(line, figs, who) {
  const m = /^\s*(\w+)\s+(?=\S)/.exec(line);
  if (!m || !who.includes(m[1]) || isOff(line)) return null;
  const t = uncommented(line), items = [];
  let i = m[0].length;
  for (;;) {
    while (/\s/.test(t[i] ?? "")) i++;
    const end = t[i] === "{" ? pastBrace(t, i) : i + /^[\w]*/.exec(t.slice(i))[0].length, word = line.slice(i, end);
    if (!word || OPTIONS.includes(word) || (VERBS.includes(word) && !Object.hasOwn(figs, word))) { if (!items.length) items.rest = flat(t.slice(i)); break; }
    const item = word[0] === "{" ? { body: notesOf(word), at: [i, end], open: true } : { name: word, body: Object.hasOwn(figs, word) ? figs[word] : undefined, at: [i, end] };
    items.push(item);
    // Up to the comma that says another one: not one inside `lowpass(2khz, 0.1)`.
    let deep = 0;
    for (i = end; i < t.length && (deep || t[i] !== ","); i++) deep += "([{<".includes(t[i]) ? 1 : ")]}".includes(t[i]) || (t[i] === ">" && deep) ? -1 : 0;
    item.tail = flat(t.slice(end, i));
    if (t[i] !== ",") break;
    i++;
  }
  return { who: m[1], items, rest: items.map((x) => x.tail).concat(items.rest ?? []).filter(Boolean).join(" ") };
}
// The line with its figures as notes, or with the names of those that have one.
function swap(line, figs, who, how) {
  const off = isOff(line) ? /^\s*#\s?/.exec(line)[0] : "", l = line.slice(off.length), o = parse(l, figs, who);
  if (!o) return line;
  let out = "", at = 0;
  for (const x of o.items) { const to = how(x); if (to) { out += l.slice(at, x.at[0]) + to; at = x.at[1]; } }
  return off + out + l.slice(at);
}
const named = (body, figs) => Object.keys(figs).find((k) => flat(figs[k]) === flat(body));
const opened = (line, figs, who) => swap(line, figs, who, (x) => !x.open && x.body !== undefined && `{ ${x.body} }`);
const closed = (line, figs, who) => swap(line, figs, who, (x) => x.open && named(x.body, figs));
const eachLine = (text, change, ...rest) => text.split("\n").map((l) => change(l, ...rest)).join("\n");

// Which of the figures of a line one of the engine's positions is at: it calls it
// `rolling`, `{rolling on D2} [bass #1]`, or `{bass}` and `{bass 2}` for notes.
function itemAt(o, pattern) {
  const plain = pattern.replace(/ \[\w+ #\d+\]$/, ""), base = /^\{(\{[^{}]*\}|\w+) on /.exec(plain)?.[1] ?? plain;
  const nth = /^\{\w+(?: (\d+))?\}$/.exec(base);
  return nth ? o.items.filter((x) => x.open)[(nth[1] ?? 1) - 1] : o.items.find((x) => x.name === base);
}
// The chord it is on, as the song writes it, if it is on one.
const chordIn = (pattern) => / on ([^\s@{}]+)[^{}]*\}/.exec(pattern)?.[1];
// The turn of an `every N rev` is an odd one of its versions.
const turned = (pattern) => +(/ \[\w+ #(\d+)\]$/.exec(pattern)?.[1] ?? 0) % 2 === 1;

// The steps of some notes, to draw: { v: how loud, 0 a rest, -1 held; p: how high }.
function drawn(body) {
  const out = [], lane = lanes(body, 0, body.length)[0] ?? [];
  for (let i = 0; i < lane.length;) {
    const w = body.slice(...lane[i]), e = /\((\d+),(\d+)(?:,(-?\d+))?\)/.exec(w);
    const v = w[0] === "-" ? 0 : w[0] === "." ? -1 : +(/:([\d.]+)/.exec(w)?.[1] ?? (w[0] === "X" ? 1 : w[0] === "o" ? 0.35 : 0.8));
    const n = /^~?([A-G])([#b]?)(\d)/.exec(w), h = /^~?_([+-]\d+)?/.exec(w), d = /^~?(\d{1,2})(?:\.(\d))?/.exec(w);
    const p = n ? "C D EF G A B".indexOf(n[1]) + (n[2] === "#" ? 1 : n[2] === "b" ? -1 : 0) + 12 * n[3] : h ? +(h[1] ?? 0) : d ? +d[1] + 7 * (d[2] ? d[2] - 3 : 0) : null;
    if (!e) { out.push({ v, p }); i++; continue; }
    const [k, all, turn] = [+e[1], +e[2], +(e[3] ?? 0)];
    for (let j = 0; j < all; j++) out.push({ v: ((((j - turn) % all) + all) % all) * k % all < k ? v : 0, p });
    i += all;
  }
  return out;
}
// What the words after a figure do to its drawing, where they do it always.
function shaped(steps, rest) {
  if (/\b(every|sometimes|iter)\b/.test(rest)) return steps;
  const n = steps.length, by = +(/\bshift (-?\d+)/.exec(rest)?.[1] ?? 0), fast = +(/\bfast (\d)/.exec(rest)?.[1] ?? 1);
  let out = steps.map((_, i) => steps[(((i - by) % n) + n) % n]);
  if (/\brev\b/.test(rest)) out = [...out].reverse();
  return out.map((_, i) => { const some = Array.from({ length: fast }, (_, j) => out[(i * fast + j) % n]); return some.find((x) => x.v > 0) ?? some[0]; });
}

// ---- the names of the chords, to say them small beside their degrees
const SCALES = {
  minor: [0, 2, 3, 5, 7, 8, 10], major: [0, 2, 4, 5, 7, 9, 11], dorian: [0, 2, 3, 5, 7, 9, 10], phrygian: [0, 1, 3, 5, 7, 8, 10], lydian: [0, 2, 4, 6, 7, 9, 11],
  mixolydian: [0, 2, 4, 5, 7, 9, 10], locrian: [0, 1, 3, 5, 6, 8, 10], harmonic_minor: [0, 2, 3, 5, 7, 8, 11],
};
const LETTERS = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const pitchOf = (n) => (LETTERS[n[0]] + (n[1] === "#" ? 1 : n[1] === "b" ? 11 : 0)) % 12;
const SHARPS = "C C# D D# E F F# G G# A A# B".split(" "), FLATS = "C Db D Eb E F Gb G Ab A Bb B".split(" ");
// `scale D minor` as { root, steps, name }, or null for one with no seven degrees.
function scaleOf(line) {
  const m = /^\s*scale\s+([A-G][#b]?)\s+(\w+)/.exec(line);
  return m && Object.hasOwn(SCALES, m[2]) ? { root: pitchOf(m[1]), steps: SCALES[m[2]], sharp: [1, 4, 6, 8, 9, 11].includes(pitchOf(m[1])), name: m[1], mode: m[2] } : null;
}
const scaleIn = (text) => text.split("\n").filter((l) => !isOff(l)).map(scaleOf).filter(Boolean).at(-1) ?? null;
const letter = (key, semis) => (key.sharp ? SHARPS : FLATS)[(((key.root + semis) % 12) + 12) % 12];
const over = (key, d) => key.steps[(((d - 1) % 7) + 7) % 7] + 12 * Math.floor((d - 1) / 7);
// How far over middle-octave C a degree is, written with no octave.
const height = (key, d) => key.root + over(key, d);
const noteName = (key, d) => letter(key, over(key, d));
// A chord in its parts, or null: { flat, n, size, oct }.
function chordOf(c) {
  const m = /^(b?)(\d{1,2})'(\w+)(?:\/(\d))?$/.exec(c);
  return m && { flat: m[1], n: +m[2], size: m[3], oct: m[4] ?? "" };
}
const STACKS = { 5: [4], 6: [4, 5], 7: [4, 6], 9: [4, 6, 8], 11: [4, 6, 8, 10], 13: [4, 6, 8, 10, 12], add9: [4, 8] };
const PLAIN = { 6: "6", 7: "maj7", 9: "maj9", add9: "add9" };
// What a chord by degree is called: `6'9` in D minor is Bbmaj9.
function chordName(key, c) {
  const { flat, n, size } = chordOf(c);
  if (size === "1") return flat ? letter(key, SCALES.major[n - 1] - 1) : noteName(key, n);
  const low = flat ? SCALES.major[n - 1] - 1 : over(key, n), d = flat ? key.steps.indexOf(low) + 1 : n, root = letter(key, low);
  if (!Object.hasOwn(STACKS, size)) return root + size.replace(/^dom/, "");
  if (!d) return root + (PLAIN[size] ?? "");
  const up = (k) => over(key, d + k) - over(key, d), third = up(2), fifth = up(4), seventh = up(6);
  const small = third === 3 ? "m" : "", dim = third === 3 && fifth === 6 ? "b5" : "", tall = { 9: [8, 14], 11: [10, 17], 13: [12, 21] };
  if (size === "5") return root + (dim ? "dim" : small);
  if (size === "6") return root + small + (up(5) === 9 ? "6" : "b6") + dim;
  if (size === "add9") return root + small + (up(8) === 14 ? "add9" : "addb9") + dim;
  const plain = size === "7" || STACKS[size].slice(2).every((k) => Object.values(tall).some(([at, s]) => at === k && up(k) === s));
  return root + small + (seventh === 11 ? "maj" : "") + (plain ? size : "7") + dim + (plain ? "" : up(8) === 14 ? "" : "b9");
}
