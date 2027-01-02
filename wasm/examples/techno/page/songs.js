// A song out of a number, written in tatum over `use techno` or another kit: the
// same number is always the same song. Chance picks among the figures of the kit
// and writes the melodies by rule, by degrees, so the scale moves all of it.

const HEX = "0123456789ABCDEF";
function dice(seed) {
  let a = 2166136261;
  for (const c of "tatum" + seed) a = Math.imul(a ^ c.charCodeAt(0), 16777619);
  const next = () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  for (let i = 0; i < 4; i++) next();
  const int = (n) => Math.floor(next() * n);
  return { int, odds: (p) => next() < p, pick: (list) => list[int(list.length)] };
}

// Every track of each kit and the figures made for it, the first one the plainest.
const TRACKS = {};
TRACKS.techno = {
  kick: ["four"], hat: ["offbeat", "ghost", "shuffle", "sixteen"], openhat: ["offbeat"], clap: ["backbeat", "late"], perc: ["tumble", "climb"],
  bass: ["rolling", "root", "pulse", "run"], stab: ["chase", "push", "early"], lead: ["riff", "answer"], pad: ["hold"],
};
TRACKS.psytrance = {
  ...TRACKS.techno, perc: ["scatter", "clave"], bass: ["rolling", "hop", "gallop", "lean"], stab: ["bounce", "skip", "flick"], lead: ["talk", "answer", "jump", "sing"],
};
const kitOf = (seed) => dice("kit" + seed).pick(Object.keys(TRACKS));
// A number whose kit has not just been heard.
let recent = [];
function newSeed() {
  for (;;) {
    const s = Array.from({ length: 4 }, () => HEX[Math.floor(Math.random() * 16)]).join("");
    if (recent.includes(kitOf(s))) continue;
    recent = [kitOf(s), ...recent].slice(0, Object.keys(TRACKS).length - 1);
    return s;
  }
}

const ROOTS = ["A", "Bb", "B", "C", "C#", "D", "Eb", "E", "F"]; // a bass is in reach of a small speaker, and not over it
const CHORDS = {
  minor: ["1'9", "1'9 1'9 6'9 4'9", "1'9 6'9 4'9 5'7", "1'9 4'9 7'9 3'9", "1'9 3'9 6'9 7'6", "1'9 1'9 6'7 1'9"],
  dorian: ["1'9", "1'9 4'9", "1'9 1'9 4'9 1'9", "1'9 3'9 4'9 1'9"],
  phrygian: ["1'7", "1'7 1'7 2'7 1'7", "1'7 2'7 1'7 7'7"],
};
// Chords stand between A2 and G#3: one that would start higher goes down an octave.
const placed = (key, c) => { const { n, flat } = chordOf(c); return c + (height(key, n) - (flat ? 1 : 0) >= 9 ? "/2" : ""); };

const inFours = (s) => Array.from({ length: s.length / 4 }, (_, i) => s.slice(4 * i, 4 * i + 4)).map((g) => (g.every((x) => x === "-") ? "-*4" : g.join(" "))).join("  ");
// A bar of melody: few notes, one leap at the most, and at least three of them
// different.
function phrase(r, mode) {
  const pool = mode === "phrygian" ? [8, 9, 10, 12, 14] : [8, 10, 11, 12, 14];
  const at = r.pick([[2, 5, 10], [3, 6, 12], [0, 3, 6, 11], [2, 7, 10, 13], [4, 7, 10, 14], [3, 8, 11, 14], [2, 5, 8, 11, 14]]);
  for (;;) {
    let i = r.int(4), leaps = 0;
    const line = at.map((step, n) => {
      let by = n ? r.pick([-1, -1, 1, 1, 1, 2, -2, leaps ? 1 : 3]) : 0;
      if (i + by < 0 || i + by >= pool.length) by = -by;
      if (Math.abs(by) === 3) leaps++;
      i = Math.max(0, Math.min(pool.length - 1, i + by));
      return [step, pool[i], n ? r.pick(["", ":0.7", ":0.6"]) : ""];
    });
    if (new Set(line.map((x) => x[1])).size < 3) continue;
    const s = Array(16).fill("-");
    for (const [step, d, v] of line) s[step] = d + v;
    return `{ ${inFours(s)} }`;
  }
}

// A song over another kit: the figures the other does not have, by name or as
// notes, give way to the plainest it has for that track.
function moved(song, from, to, own = {}) {
  const old = { ...figuresIn(KITS[from].text), ...own }, has = { ...figuresIn(KITS[to].text), ...own }, who = Object.keys(TRACKS[to]);
  return song.split("\n").map((l) => {
    if (/^\s*use\s+\w+/.test(l)) return l.replace(/(use\s+)\w+/, "$1" + to);
    return swap(l, old, who, (x) => {
      const name = x.open ? named(x.body, old) : x.name, plain = TRACKS[to][/\w+/.exec(bare(l))[0]][0];
      if (!name || !Object.hasOwn(old, name)) return null;
      const next = Object.hasOwn(has, name) ? name : plain;
      return x.open ? `{ ${has[next]} }` : next;
    });
  }).join("\n");
}

// In bars: how long a change is heard with nobody writing, and how long what is
// written waits, whole, to be evaluated.
const LISTEN = 2, REST = 0.75;

// Every line a song may have, by what it is for.
function techno(r) {
  const mode = r.pick(["minor", "minor", "minor", "dorian", "phrygian"]), scale = `scale ${r.pick(ROOTS)} ${mode}`;
  const bpm = 126 + r.int(9), list = r.pick(CHORDS[mode]).split(" "), chords = "chords " + list.map((c) => placed(scaleOf(scale), c)).join(" ");
  const TR = TRACKS.techno, other = (who, not) => r.pick(TR[who].filter((f) => f !== not)), some = (p, words) => (r.odds(p) ? " " + r.pick(words) : "");
  const bass = r.pick(TR.bass), bass2 = other("bass", bass), stab = r.pick(TR.stab), clap = r.pick(TR.clap), hat = r.pick(["offbeat", "ghost", "shuffle"]);
  const lead = r.odds(0.4) ? r.pick(TR.lead) : phrase(r, mode);
  let lead2 = lead;
  while (lead2 === lead) lead2 = r.odds(0.3) ? r.pick(TR.lead) : phrase(r, mode);
  const stabs = `stab ${stab}${some(0.35, ["shift 2", "every 4 shift 2", "every 2 rev"])}`;
  return { bpm, scale, chords,
    kick: "kick four", hat: `hat ${hat}`, busy: "hat sixteen", openhat: "openhat offbeat", clap: `clap ${clap}`, rise: "clap backbeat fast 2",
    perc: `perc ${r.pick(TR.perc)}${some(0.4, ["shift 3", "every 4 rev", "shift 6"])}`,
    bass: `bass ${bass}${some(0.3, ["every 4 rev"])}`, bass2: `bass ${r.odds(0.4) ? `${bass}, ${bass2}` : bass2}`,
    stab: stabs, alone: `${stabs} level 0.8`, thrown: `${stabs} delay_send 0.9`,
    lead: `lead ${lead}${some(0.4, ["every 4 rev"])}`, lead2: `lead ${lead2}`, pad: "pad hold",
  };
}
// Psytrance stays on one note, and so says no chords: what changes is the rhythm,
// and what the robot says. It speaks in the key note, the one over it and the octave.
const SPEAK = ["- - 1 ..  - 1:0.6 - 8:0.7  - - 1 ..  .. - 1:0.7 -", "- - 1 ..*3 - -  - - 1 -  1:0.7 - 8:0.7 -", "1 .. 1:0.6 -  - - 8:0.8 -  - - 1 ..  .. - 1:0.7 -", "- - 1 -  1:0.7 - 8:0.8 ..  - - 1 ..  - 2:0.7 1 -"];
function psytrance(r) {
  const TR = TRACKS.psytrance, scale = `scale ${r.pick(["E", "F", "F#", "G", "Ab", "A"])} phrygian`, some = (p, words) => (r.odds(p) ? " " + r.pick(words) : "");
  const bass = r.pick(TR.bass), stab = `stab ${r.pick(TR.stab)}${some(0.4, ["shift 2", "every 4 rev", "every 2 shift 3"])}`, clap = `clap ${r.pick(TR.clap)}`;
  const line = () => (r.odds(0.45) ? r.pick(["talk, answer", "jump, answer", "talk, jump", "jump, talk"]) : `{ ${r.pick(SPEAK)} }, ${r.pick(["answer", "answer", "jump"])}`);
  const lead = line();
  let lead2 = lead;
  while (lead2 === lead) lead2 = line();
  return {
    bpm: 140 + r.int(7), scale,
    kick: "kick four", hat: `hat ${r.pick(["offbeat", "ghost", "shuffle"])}`, busy: "hat sixteen", openhat: "openhat offbeat", clap, rise: "clap backbeat fast 2",
    perc: `perc ${r.pick(TR.perc)}${some(0.4, ["shift 3", "every 4 rev"])}`,
    bass: `bass ${bass}`, bass2: `bass ${bass}, ${r.pick(TR.bass.filter((f) => f !== bass))}`,
    stab, alone: `${stab} level 1.3`, lead: `lead ${lead}`, lead2: `lead ${lead2}`, sing: "lead sing level 1.1", pad: "pad hold",
  };
}
const WRITE = { techno, psytrance };

function compose(seed) {
  seed = String(seed).toUpperCase().replace(/[^0-9A-F]/g, "0").padStart(4, "0").slice(-4);
  const r = dice(seed), kit = kitOf(seed), T = WRITE[kit](r), { bpm } = T;
  const sweep = (who, from, to, n) => `auto ${who} cutoff ${from} > ${to} over ${n}`;

  const TOP = ["use", "tempo", "scale", "chords"], ORDER = ["kick", "hat", "openhat", "clap", "perc", "bass", "stab", "lead", "pad", "auto"];
  const S = { use: "use " + kit, tempo: "tempo " + bpm, scale: T.scale, chords: T.chords }, steps = [];
  const text = () => TOP.filter((k) => S[k]).map((k) => S[k]).join("\n") + "\n\n" + ORDER.filter((k) => S[k]).map((k) => S[k]).join("\n");
  const off = (...keys) => Object.fromEntries(keys.filter((k) => S[k]).map((k) => [k, "# " + bare(S[k])]));
  const back = (...keys) => Object.fromEntries(keys.filter((k) => S[k]).map((k) => [k, bare(S[k])]));
  // A part: one [bars, changes] for each time the text is evaluated. The bars are
  // the least it is left to sound.
  const step = (...evals) => {
    const texts = [], lengths = [];
    for (const [least, change] of evals) { Object.assign(S, typeof change === "function" ? change() : change); texts.push(text()); lengths.push(least); }
    steps.push({ texts, lengths });
  };

  const opening = r.int(3);
  if (opening === 0) step([4, { kick: T.kick }], [4, { hat: T.hat }]);
  else if (opening === 1) { step([8, { kick: T.kick, bass: T.bass }]); step([4, { hat: T.hat }]); }
  else { step([4, { stab: T.alone }], [4, { pad: T.pad }]); step([4, { kick: T.kick, stab: T.stab }]); step([4, { hat: T.hat }]); }
  if (!S.bass) step([8, { bass: T.bass }]);
  step(...(r.odds(0.5) ? [[4, { clap: T.clap }], [4, { perc: T.perc }]] : [[4, { perc: T.perc }], [4, { clap: T.clap }]]));
  if (!S.stab) step([8, { stab: T.stab, auto: sweep("stab lp", "300hz", "5khz", 8) }], [4, { pad: T.pad }]);
  else step([8, { auto: r.odds(0.5) ? sweep("stab lp", "400hz", "5khz", 8) : sweep("bass lp", "300hz", "2400hz", 8) }]);
  step([8, { lead: T.lead }]);
  // The break: what is left goes to the echo, or the robot sings by itself.
  if (T.sing) step([8, () => ({ pad: T.pad, ...off("auto", "kick", "bass", "clap", "perc", "stab"), lead: T.sing })]);
  else step([4, () => off("auto", "kick", "bass", "clap")], [4, { stab: T.thrown }]);
  step(["rise", () => ({ ...back("perc", "stab"), clap: T.rise, auto: sweep("lead lp", "700hz", "6khz", 4), stab: T.stab, lead: T.lead })]);
  step([8, () => ({ ...back("kick", "bass"), clap: T.clap, ...off("auto") })], [4, { openhat: T.openhat }]);
  const full = text();
  step([8, { hat: T.busy }], [8, { bass: T.bass2 }]);
  step([8, { lead: T.lead2 }]);
  step([4, () => off("lead", "openhat")], [8, () => ({ auto: sweep("master dj", 16000, 260, 8), ...off("stab") })]);

  // Every change is heard for two bars before the next one starts being
  // written, and the next is written in time for its own phrase of four.
  const all = steps.flatMap((s) => s.texts.map((t, i) => ({ s, i, t }))), bar = 240000 / bpm;
  all.forEach(({ s, i, t }, n) => {
    const next = all[n + 1], hand = next ? writing(t, next.t) / bar + REST : 0;
    s.lengths[i] = s.lengths[i] === "rise" ? 4 : Math.max(s.lengths[i], 4 * Math.ceil((LISTEN + hand) / 4));
  });
  for (const s of steps) s.bars = s.lengths.reduce((a, b) => a + b, 0);
  return { seed, kit, title: `${kit} ${seed}`, bpm, bars: steps.reduce((n, s) => n + s.bars, 0), full, steps };
}
