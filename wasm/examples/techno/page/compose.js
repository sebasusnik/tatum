// A techno track out of a number: the same number is always the same track.
// Chance picks among figures written by hand, one set per style, and writes
// the melodies by rule: few notes, a question and an answer, always in key.

const HEX = "0123456789ABCDEF";
const RIG_NAMES = ["niebla", "hipnosis", "metal", "subsuelo", "detroit", "maquina", "robo"];

function dice(seed) {
  let a = 2166136261;
  for (const c of "tatum" + seed) a = Math.imul(a ^ c.charCodeAt(0), 16777619);
  const next = () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const r = { next, int: (n) => Math.floor(next() * n), odds: (p) => next() < p, pick: (list) => list[Math.floor(next() * list.length)] };
  for (let i = 0; i < 4; i++) next();
  return r;
}

// ---- notes
const SHARP = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLAT = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
const DO = ["Do", "Do#", "Re", "Mib", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "Sib", "Si"];
const SHARP_KEYS = [1, 4, 6, 8, 9, 11];
const names = (key) => (SHARP_KEYS.includes(key) ? SHARP : FLAT);
const pc = (key, semis) => names(key)[(((key + semis) % 12) + 12) % 12];
const note = (key, midi) => names(key)[midi % 12] + (Math.floor(midi / 12) - 1);
// The octave of a pitch class that falls from `low` up.
const from = (low, p) => low + ((((p - low) % 12) + 12) % 12);
const vel = (v) => (v === 0.8 ? "" : ":" + +v.toFixed(2));

// ---- figures. `_` is the note of the bar; a bar is four groups of four.
const BASS = {
  niebla: [
    "- - _:0.9 .. .. .. .. -  - - _:0.7 .. .. - - -",
    "- - _:0.9 .. .. .. - -  - - - -  _:0.7 .. - _+12:0.4",
    "- - _:0.9 ..  .. - - _:0.55  - - _:0.75 ..  .. - - -",
    "- - - _:0.85  .. .. - -  - - _:0.7 ..  - _-5:0.65 .. -",
    "_:0.5 - _:0.9 .. .. .. - -  - - _:0.6 -  - - _-5:0.7 ..",
  ],
  hipnosis: [
    "- - _:0.9 _:0.5  - - _:0.8 -  - - _:0.9 _:0.5  - _:0.6 _:0.8 -",
    "- _:0.5 _:0.9 -  - _:0.5 _:0.85 -  - _:0.5 _:0.9 -  - _+12:0.5 _:0.85 -",
    "- - _:0.9 -  _:0.5 - _:0.8 -  - _:0.6 - _:0.85  - - _:0.6 -",
    "- _:0.7 - _:0.9  - - _:0.6 -  - _:0.7 - _:0.9  - - _+12:0.5 _:0.6",
    "- - _:0.9 _:0.45  - _:0.7 - -  - - _:0.9 _:0.45  - _-5:0.7 - _:0.5",
  ],
  metal: [
    "- - _:0.95 -  - - - _:0.6  - - _:0.9 -  - - - _+7:0.6",
    "- - _:0.95 _:0.5  - - - _:0.7  - _+12:0.6 - _:0.85  - - _:0.6 -",
    "- - - _:0.95  - - _:0.6 -  - - - _:0.9  - _+12:0.7 - _:0.5",
    "- - _:0.95 -  - _:0.6 - -  _+12:0.7 - - _:0.9  - - _:0.55 -",
    "- - _:0.9 -  _:0.5 - - _:0.9  - - _:0.5 -  - _+7:0.75 - -",
  ],
  subsuelo: [
    "- - - _:0.9  - - _:0.55 -  - - - _+12:0.7  - - _:0.6 -",
    "- - _+12:0.55 _:0.9  - - _:0.55 -  - - - _:0.8  - _:0.6 - -",
    "- - _:0.9 -  - - _:0.6 -  - - _:0.9 -  - - _:0.6 _:0.45",
    "- _:0.5 - _:0.9  - - _:0.6 -  - _:0.5 - _:0.9  - - _-5:0.7 -",
    "- - - _:0.9  - _:0.5 - -  _+12:0.6 - - _:0.85  - - _:0.55 _:0.7",
  ],
  detroit: [
    "_:0.9 - - -  - - - _:0.55  - - _+7:0.7 -  - - _:0.5 -",
    "- - _:0.9 -  - _:0.55 - _:0.8  - - _+12:0.6 -  - _+7:0.6 _:0.7 -",
    "- - _:0.85 _:0.5  - - _+12:0.7 -  - _:0.6 - _:0.85  - - _+7:0.6 -",
    "_:0.85 - - _:0.6  - - _+12:0.65 -  - - _:0.8 -  - _+7:0.65 - _+12:0.5",
    "- _:0.6 _:0.9 -  - - _:0.6 _+12:0.7  - - _:0.85 -  _+7:0.6 - _:0.7 -",
  ],
  maquina: [
    "- _:0.7 _:0.9 _:0.7  - _:0.7 _:0.9 _:0.7  - _:0.7 _:0.9 _:0.7  - _:0.7 _:0.9 _:0.7",
    "- _:0.7 _:0.95 _:0.6  - _:0.7 _+12:0.8 _:0.6  - _:0.7 _:0.95 _:0.6  - _:0.7 _+12:0.7 _:0.9",
    "- - _:0.95 _:0.7  - _:0.8 - _:0.7  - - _:0.95 _:0.7  - _:0.8 _:0.6 _:0.8",
    "- _:0.8 _:0.8 -  _:0.6 - _:0.95 _:0.6  - _:0.8 _:0.8 -  _:0.6 - _:0.95 _+12:0.7",
  ],
  robo: [
    "{- _:0.95 _:0.7 _:0.85}*4", "{- _:0.95 _:0.7 _:0.85}*3 - _:0.95 _+12:0.6 _:0.8",
    "{- _:0.95 _:0.7 _:0.85}*3 - _:0.9 _+1:0.7 _:0.85", "{- _:0.95 _:0.7 _:0.85 - _:0.95 _+12:0.55 _:0.8}*2",
  ],
};
// Over one note, the bass may also walk: an answer to the figure above.
const WALK = [
  "- - _:0.9 -  - - _:0.6 -  - - _+3:0.75 -  - _-2:0.65 - -",
  "- - _:0.9 _:0.5  - - _+3:0.7 -  - - _:0.85 -  - _-5:0.7 _-2:0.6 -",
  "- - - _:0.9  - - _:0.55 -  - - - _+3:0.75  - _-5:0.55 - _-2:0.6",
];
const HATS = [
  "{- - x -}*4", "{- o x -}*4", "{o - x o}*4", "{o o x o}*4", "{- - x o}*4", "{- - x -  - - x o}*2",
];
const HATS_BUSY = ["{o x X x}*4", "{x:0.5 o x x:0.5}*4", "{o x:0.6 X o}*3 o x X x*2", "{x o x:0.6 o  x o x:0.6 x*2}*2"];
const CLAPS = ["{- - - -  X - - -}*2", "- - - -  X - - -  - - - -  X - - o", "- - - -  X - - -  - - - o  X - - -"];
const PERC = [
  "- - - x:0.7  - - x -  - - - -  - x:0.5 - -", "x:0.7 - - x:0.5  - - x:0.7 -  - - x:0.5 -  - x:0.7 - -",
  "- - - -  - - - x  - - x:0.6 -  - - - x?0.5", "- x:0.6 - -  - - - x:0.7  - - - -  - - x:0.7 x?0.4",
  "x(5,16,2)", "- - x:0.6 -  - x:0.5 - -  x:0.7 - - x?0.5  - - x:0.6 -",
];
const TOMS = [ // the same place, for a rig whose perc is a drum with a note
  "- - T:0.8 -  - T+7:0.5 - -  T:0.6 - - T+3:0.6  - - T+7:0.5 -",
  "- T:0.5 - T+7:0.7  - - T:0.8 -  - - - T+3:0.6  - T:0.6 - -",
  "T+7:0.6 - - T:0.8  - - T+7:0.5 -  - T:0.7 - -  T+3:0.6 - T:0.5 -",
  "- - - T:0.8  - - - T+7:0.6  - - T:0.7 -  - T+10:0.5 T+7:0.6 -",
];
const STAB = {
  niebla: ["- - _:0.85 -  - - - -  - - _:0.5 -  - - - -", "- - - _:0.85  - - - -  - - - -  - - _:0.5 -", "- - _:0.85 -  - - _:0.5 -  - - _:0.7 -  - - - -", "- - - -  - - _:0.85 -  - - - _:0.5  - - - -"],
  hipnosis: ["- - - -  - - _:0.85 -  - - - _:0.5  - - - -", "- - - _:0.8  - - - -  - - - -  - _:0.55 - -", "- - - -  - - - -  - - _:0.85 -  - _:0.5 - -"],
  metal: ["- - - -  - - _:0.85 -  - - - -  - - - -", "- - - _:0.8  - - _:0.5 -  - - - -  - - - -", "- - - -  - - - -  - - _:0.85 _:0.45  - - - -"],
  subsuelo: ["- - - -  - - _:0.85 -  - - - -  - - - -", "- - - _:0.85  - - - -  - - _:0.6 -  - - - -", "- - _:0.8 -  - _:0.5 - -  - - - -  - - - -"],
  detroit: ["- - - _:0.85  - - _:0.6 -  - _:0.8 - -  - - - -", "- - _:0.85 -  - _:0.6 - -  _:0.8 - - _:0.55  - - - -", "_:0.85 - - _:0.7  - - _:0.8 -  - - - -  - - _:0.5 -", "- - - -  - - _:0.85 -  - - _:0.6 -  - _:0.75 - -"],
  maquina: ["- - - _:0.85  - - _:0.6 -  - - - _:0.85  - - - -", "- - _:0.85 _:0.5  - - - -  - _:0.7 - -  - - - -", "- - - -  - - _:0.9 _:0.6  - - - -  - _:0.7 - -"],
  robo: ["{_:0.85 - - _:0.6 - - _:0.75 -}*2", "- - _:0.85 _:0.5  - - - _:0.7  - _:0.6 - -  _:0.8 - - -", "- - - _:0.85  - - _:0.6 -  - _:0.8 - -  _*3 - - -"],
};
// Chords, as [semitones over the key, quality]. One per bar.
const STILL = [[[0, "m9"]]];
const DARK = [
  [[0, "m9"], [0, "m9"], [8, "maj7"], [0, "m9"]], [[0, "m9"], [0, "m9"], [5, "m9"], [0, "m9"]],
  [[0, "m9"], [8, "maj9"], [0, "m9"], [10, "6"]], [[0, "m7"], [0, "m7"], [1, "maj7"], [0, "m7"]],
];
const WARM = [
  [[0, "m9"], [5, "m9"], [10, "9"], [3, "maj9"]], [[0, "m9"], [8, "maj9"], [5, "m9"], [7, "m7"]],
  [[0, "m9"], [3, "maj9"], [8, "maj9"], [10, "6"]], [[0, "m9"], [0, "m9"], [8, "maj9"], [5, "m9"]],
  [[0, "m9"], [5, "m9"], [0, "m9"], [8, "maj7"]],
];
const STYLE = {
  niebla: { bpm: [117, 121], chords: [...STILL, ...DARK], walk: 0.4, lead: "eco" },
  hipnosis: { bpm: [122, 126], chords: [...STILL, ...DARK], walk: 0.3, lead: "vuelta" },
  metal: { bpm: [124, 128], chords: [...STILL, ...DARK], walk: 0.35, lead: "eco" },
  subsuelo: { bpm: [125, 129], chords: [...STILL, ...DARK], walk: 0.35, lead: "acida" },
  detroit: { bpm: [127, 131], chords: WARM, walk: 0, lead: "eco" },
  maquina: { bpm: [134, 139], chords: [...STILL, ...DARK.slice(0, 2)], walk: 0.2, lead: "gancho" },
  robo: { bpm: [140, 146], chords: STILL, walk: 0, lead: "robot" },
};

// ---- melodies
const bars = (steps) => { // sixteen steps to text, in fours
  const out = [];
  for (let i = 0; i < steps.length; i += 4) out.push(steps.slice(i, i + 4).join(" "));
  return out.join("  ");
};
// A question of a bar and an answer that ends somewhere else.
function phrase(r, key, low, pool, onsets) {
  const at = r.pick(onsets), start = from(low, key), top = pool.length - 1;
  let line;
  do { // at least three different notes, and one leap at the most
    let i = r.int(4), leaps = 0;
    line = at.map((step, n) => {
      if (n) {
        let by = r.pick([-1, -1, 1, 1, 1, 2, -2, leaps ? 1 : 3, leaps ? -1 : -3]);
        if (i + by < 0 || i + by > top) by = -by;
        if (Math.abs(by) === 3) leaps++;
        i = Math.max(0, Math.min(top, i + by));
      }
      return [step, i, n === 0 ? 0.8 : r.pick([0.5, 0.6, 0.7, 0.75])];
    });
  } while (new Set(line.map((x) => x[1])).size < 3);
  const write = (l) => { const s = Array(16).fill("-"); for (const [step, k, v] of l) s[step] = note(key, start + pool[k]) + vel(v); return bars(s); };
  const answer = line.map((x) => [...x]);
  const last = answer[answer.length - 1], home = r.pick([0, pool.indexOf(7)]);
  last[1] = last[1] === home ? (home + 2) % pool.length : home;
  if (answer.length > 3 && r.odds(0.6)) answer.splice(1 + r.int(answer.length - 2), 1);
  const before = answer[answer.length - 2]; // the end is never the note before it again
  if (before[1] === last[1]) before[1] = before[1] === top ? top - 1 : before[1] + 1;
  return write(line) + "   " + write(answer);
}
// A run whose length does not fit the bar, so it comes round on another beat.
function loop(r, key, low, pool) {
  const n = r.pick([6, 7, 9, 10, 12, 12]), start = from(low, key), s = [];
  let i = r.int(pool.length);
  for (let k = 0; k < n; k++) {
    if (k > 0 && s.filter((x) => x === "-").length < n / 3 && s[k - 1] !== "-" && r.odds(0.4)) { s.push("-"); continue; }
    s.push(note(key, start + pool[i]) + vel(k === 0 ? 0.9 : r.pick([0.45, 0.55, 0.65, 0.8])));
    i = (i + r.pick([1, 1, 2, pool.length - 1, 3])) % pool.length;
  }
  if (s[n - 1] === "-" && s[n - 2] === "-") s[n - 1] = note(key, start) + ":0.5";
  return bars(s);
}
// A 303: mostly the key note, jumps of an octave, accents and slides.
function acid(r, key, phrygian) {
  const start = from(33, key), high = phrygian ? 13 : 15;
  const bag = [0, 0, 0, 0, 0, 12, 12, 12, 3, 3, 10, 7, phrygian ? 1 : 5, high];
  const one = () => {
    const s = [];
    for (let k = 0; k < 16; k++) {
      if (k % 4 !== 0 && r.odds(0.26)) { s.push("-"); continue; }
      const p = k === 0 ? 0 : r.pick(bag);
      const slide = k > 0 && s[k - 1] !== "-" && p !== 0 && r.odds(0.35);
      s.push((slide ? "~" : "") + note(key, start + p) + vel(k % 4 === 0 || p >= 12 ? r.pick([0.8, 0.9, 0.95]) : r.pick([0.45, 0.5, 0.6])));
    }
    return s;
  };
  const a = one(), b = [...a], tail = one();
  for (let k = 11; k < 16; k++) b[k] = tail[k];
  if (b[10] === "-" && b[11].startsWith("~")) b[11] = b[11].slice(1);
  return bars(a) + "   " + bars(b);
}
// The one that speaks: the key note, the note over it and the octave. The tune
// hardly moves, because the vowel does; a held note (..) lets it be heard.
function robot(r, key) {
  const start = from(46, key), one = note(key, start), flat = note(key, start + 1), high = note(key, start + 12);
  const bar = r.pick([
    "- - A:0.9 ..  .. - A:0.6 -  - - A:0.85 ..  .. - - A:0.7", "- - A:0.9 ..  - A:0.6 - H:0.75  - - A:0.85 ..  .. - A:0.7 -",
    "A:0.9 .. - A:0.6  - - A:0.8 ..  - - A:0.7 -  H:0.8 .. - -", "- - A:0.9 .. .. .. - -  - - A:0.8 -  A:0.7 - H:0.75 -",
  ]);
  const cut = bar.split("  ").slice(0, 2).join("  ");
  const turn = r.pick(["B:0.9 .. - A:0.7  A*3 - A*4 -", "- - B:0.9 ..  .. - A:0.8 -", "- - B:0.9 ..  A*2 - H*3 -"]);
  return (bar + "   " + cut + "  " + turn).replace(/A/g, one).replace(/B/g, flat).replace(/H/g, high);
}
function melody(r, kind, key, phrygian) {
  const five = [0, 3, 5, 7, 10, 12], dark = [0, 3, 7, 8, 10, 12];
  if (kind === "robot") return robot(r, key);
  if (kind === "acida") return acid(r, key, phrygian);
  if (kind === "vuelta") return loop(r, key, 50, r.pick([[0, 3, 7, 10, 12, 15], [0, 7, 10, 12, 14], [0, 5, 7, 12, 15]]));
  if (kind === "gancho") return phrase(r, key, 50, phrygian ? [0, 1, 3, 7, 8, 12] : dark, [[0, 3, 6, 8, 11, 14], [0, 2, 3, 6, 10, 11], [2, 3, 6, 10, 11, 14], [0, 3, 6, 9, 12, 14]]);
  return phrase(r, key, 60, r.odds(0.6) ? five : dark, [[2, 5, 10], [3, 6, 12], [0, 3, 6, 11], [2, 7, 10, 13], [4, 7, 10, 14], [3, 8, 11, 14], [2, 5, 8, 11, 14]]);
}

// ---- the sounds, in the key of the song
function rigText(rig, song) {
  const k = song.tonic, low = from(28, k), kick = low <= 34 ? low : low - 5;
  return RIGS[rig].text.replaceAll("KICK", note(k, kick)).replaceAll("LOW2", note(k, from(40, k))).replaceAll("LOW3", note(k, from(50, k))).replaceAll("VOCALES", song.vowels.join(", "));
}

let recent = [];
const rigOf = (seed) => { const r = dice(seed); return RIG_NAMES[r.int(RIG_NAMES.length)]; };
// A new number, in a style that has not just been heard.
function newSeed() {
  for (;;) {
    let s = "";
    for (let i = 0; i < 4; i++) s += HEX[Math.floor(Math.random() * 16)];
    if (recent.includes(rigOf(s))) continue;
    recent = [rigOf(s), ...recent].slice(0, 6);
    return s;
  }
}

// In bars: how long a change is heard with nobody writing, and how long what is
// written waits, whole, to be evaluated.
const LISTEN = 2, REST = 0.75;

function compose(seed) {
  seed = String(seed).toUpperCase().replace(/[^0-9A-F]/g, "0").padStart(4, "0").slice(-4);
  const r = dice(seed), rig = RIG_NAMES[r.int(RIG_NAMES.length)], style = STYLE[rig];
  const tonic = r.pick([0, 1, 2, 3, 4, 5, 5, 6, 7, 8, 9]);
  const bpm = style.bpm[0] + r.int(style.bpm[1] - style.bpm[0] + 1);
  const chords = r.pick(style.chords), still = chords.length === 1;
  const vowels = r.pick([["o", "i"], ["o", "i"], ["o", "a"], ["u", "a"], ["a", "i"], ["u", "i"]]), psy = rig === "robo";
  const phrygian = psy || chords.some(([s]) => s === 1) || (still && r.odds(0.4));
  const low = from(28, tonic);
  const root = ([s]) => note(tonic, from(28, tonic + s));
  const chord = ([s, q]) => { if (psy) return note(tonic, from(57, tonic)); const p = (((tonic + s) % 12) + 12) % 12; return pc(tonic, s) + q + (p >= 9 ? "/2" : /^\d/.test(q) ? "/3" : ""); };
  // The bass follows the chords or stays on the key note under them.
  const pedal = still || r.odds(rig === "detroit" ? 0.15 : 0.6);
  const bassOn = pedal ? note(tonic, low) : chords.map(root).join(" ");
  const chordsOn = chords.map(chord).join(" ");

  const figure = r.pick(BASS[rig]);
  const walks = pedal && r.odds(style.walk + 0.25);
  const bass2 = walks ? figure + "   " + r.pick(WALK) : r.pick(BASS[rig].filter((f) => f !== figure));
  const stab = r.pick(STAB[rig]);
  const lead = melody(r, style.lead, tonic, phrygian);
  let lead2 = lead;
  while (lead2 === lead) lead2 = melody(r, style.lead, tonic, phrygian);
  const hats = r.pick(HATS), busy = r.pick(HATS_BUSY), clap = r.pick(CLAPS);
  const tomAt = from(rig === "metal" ? 40 : 50, tonic);
  const perc = rig === "metal" || rig === "detroit"
    ? r.pick(TOMS).replace(/T(\+\d+)?/g, (_, up) => note(tonic, tomAt + (up ? +up : 0))) : "snare: " + r.pick(PERC);
  const has = { air: rig !== "metal" && rig !== "maquina" ? true : r.odds(0.6) };

  // What stands alone for a moment stands louder than it does in the mix.
  const loud = (who, by) => +(by * RIGS[rig].text.match(new RegExp(`track ${who} \\{ play nada level ([\\d.]+)`))[1]).toFixed(2);
  const T = {
    kick: "track kick { play { kick: {X - - -}*4 } }",
    kick4: "track kick { play { kick: {X - - -}*15 " + r.pick(["- - - -", "X - - x:0.6", "- - x:0.7 -", "X - x:0.6 -"]) + " } }",
    hats: `track hats { play { hat: ${hats} } }`,
    busy: `track hats { play { hat: ${busy} } }`,
    open: "track open { play { hat: {- - x -}*4 } }",
    clap: `track clap { play { clap: ${clap} } }`,
    rise: "track clap { play { clap: {x:0.25 - - -}*4  {x:0.35 - x:0.35 -}*4  {x:0.45}*16  {x:0.6}*12 - - - - } }",
    perc: `track perc { play { ${perc} } }`,
    bass: `track bass { play { ${figure} } on ${bassOn} }`,
    bass2: `track bass { play { ${bass2} } on ${bassOn} }`,
    stab: `track stab { play { ${stab} } on ${chordsOn} }`,
    alone: `track stab { play { ${stab} } on ${chordsOn} level ${loud("stab", 2.4)} }`,
    throw: `track stab { play { ${stab} } on ${chordsOn} delay_send 0.9 }`,
    lead: `track lead { play { ${lead} } }`,
    voice: `track lead { play { ${note(tonic, from(46, tonic))}:0.9 ..*31   ${note(tonic, from(46, tonic) + 1)}:0.9 ..*15  ${note(tonic, from(46, tonic))}:0.9 ..*15 } out > vowel(${vowels[1] === "a" ? "a, i" : "a, o"}, bars=2) > lowpass(7khz) as lp > master level ${loud("lead", 1.8)} }`,
    lead2: `track lead { play { ${lead2} } }`,
    air: `track air { play { _:0.6 ..*15 } on ${chordsOn} }`,
  };
  // `rise` is a second line for the clap and `voice` one for the lead: the
  // later of two lines that are not commented is the one that plays.
  const ORDER = ["tempo", "auto", "kick", "hats", "open", "clap", "rise", "perc", "bass", "stab", "lead", "voice", "air"];
  const S = { tempo: "tempo " + bpm }, steps = [];
  const text = () => {
    const has = ORDER.filter((k) => S[k]), top = has.filter((k) => k === "tempo" || k === "auto");
    return top.map((k) => S[k]).join("\n") + "\n\n" + has.slice(top.length).map((k) => S[k]).join("\n");
  };
  const off = (...keys) => Object.fromEntries(keys.filter((k) => S[k]).map((k) => [k, "# " + bare(S[k])]));
  const back = (...keys) => Object.fromEntries(keys.filter((k) => S[k]).map((k) => [k, bare(S[k])]));
  // A part: its name, what it says, and one [bars, changes] for each time the
  // text is evaluated. The bars are the least it is left to sound.
  const step = (name, say, ...evals) => {
    const texts = [], bars = [];
    for (const [least, change] of evals) { Object.assign(S, typeof change === "function" ? change() : change); texts.push(text()); bars.push(least); }
    steps.push({ name, say, texts, lengths: bars });
  };
  const sweep = (who, a, b, n) => `auto ${who} lp cutoff ${a} > ${b} over ${n}`;

  const talk = {
    clap: "Clap en el 2 y el 4.", perc: rig === "metal" || rig === "detroit" ? "Toms: llenan los huecos entre el bombo y el bajo." : "Un golpe seco que cae fuera del pulso.",
    bass: pedal ? `El bajo, siempre en ${DO[tonic]}. Cada _ es la nota que dice on.` : "El bajo. Una sola figura que se muda con los acordes.",
    stab: psy ? "Un chirrido elástico que rebota en el eco." : still ? "Un acorde solo, y el eco hace el resto." : "Acordes, uno por compás.",
    lead: { eco: "Una frase corta y su respuesta.", vuelta: `Una secuencia que no entra justa en el compás: cada vuelta cae en otro lado.`, acida: "Una línea ácida. La ~ es un deslizamiento de una nota a otra.", robot: `El robot. Cada golpe pasa por un filtro que hace vocales, entre la ${vowels[0]} y la ${vowels[1]}.`, gancho: "El gancho: pocas notas, muy marcadas." }[style.lead],
  };
  const drums = r.odds(0.5);

  // ---- the shape of the track
  const opening = r.int(has.air ? 3 : 2);
  const chordsName = psy ? "Chirrido" : "Acordes", moved = r.pick(["stab", "bass"]);
  if (opening === 2) {
    step(chordsName, psy ? "Arranca con un sonido elástico y su eco." : still ? "Arranca en el aire: un acorde y su eco." : "Arranca con los acordes, todavía sin ritmo.", [4, { stab: T.alone }], [4, { air: T.air }]);
    step("Bombo", psy ? "Entra el bombo, y el chirrido baja a su lugar." : "Entra el bombo, y los acordes bajan a su lugar.", [4, { kick: T.kick4, stab: T.stab }]);
    step("Hats", "Hi-hat. Las llaves con *4 repiten el grupo.", [4, { hats: T.hats }]);
  } else if (opening === 1) {
    step("Bombo", "Bombo y bajo desde el primer compás.", [8, { kick: T.kick4, bass: T.bass }]);
    step("Hats", "Hi-hat. Las llaves con *4 repiten el grupo.", [4, { hats: T.hats }]);
  } else {
    step("Bombo", "Un bombo y un hi-hat. Con tres líneas ya hay pulso.", [4, { kick: T.kick4 }], [4, { hats: T.hats }]);
  }
  if (!S.bass) step("Bajo", talk.bass, [8, { bass: T.bass }]);
  if (drums) { step("Clap", talk.clap, [4, { clap: T.clap }]); step("Perc", talk.perc, [4, { perc: T.perc }]); }
  else step("Perc", talk.clap + " " + talk.perc, [4, { clap: T.clap }], [4, { perc: T.perc }]);
  if (!S.stab) {
    step(chordsName, talk.stab + " Entra con el filtro cerrado y se abre en ocho compases.", [8, { stab: T.stab, auto: sweep("stab", "300hz", "5khz", 8) }],
      ...(has.air && r.odds(0.5) ? [[4, { air: T.air }]] : []));
  } else step("Filtro", moved === "stab" ? "El filtro " + (psy ? "del chirrido" : "de los acordes") + " se abre de a poco, en ocho compases." : "El filtro del bajo se abre de a poco, en ocho compases.",
    [8, { auto: moved === "stab" ? sweep("stab", "400hz", "5khz", 8) : sweep("bass", "300hz", "2.4khz", 8) }]);
  step(psy ? "Robot" : "Melodía", talk.lead, [8, { lead: T.lead }]);
  if (psy) {
    step("Corte", "Con # adelante una línea se calla. Queda la voz sola: vowel es la boca, probá otras vocales.",
      [8, () => ({ voice: T.voice, air: T.air, ...off("auto", "kick", "bass", "clap", "perc", "stab", "lead") })]);
    step("Subida", "Cuatro compases de tensión: el clap se acelera y el robot vuelve a hablar cortado.",
      ["rise", () => ({ rise: T.rise, auto: sweep("lead", "700hz", "7khz", 4), ...back("perc", "stab", "lead"), ...off("voice") })]);
  } else {
    step("Corte", "Con # adelante una línea se calla: se van el bombo, el bajo y el clap. Después, los acordes al eco.",
      [4, () => off("auto", "kick", "bass", "clap")], [4, { stab: T.throw, ...(has.air ? { air: T.air } : {}) }]);
    step("Subida", "Cuatro compases de tensión: el clap se acelera, la melodía se abre y el último golpe queda mudo.",
      ["rise", { rise: T.rise, auto: sweep("lead", "700hz", "6khz", 4), stab: T.stab }]);
  }
  step("Vuelve", "Se van los # y vuelve todo de una. Después, un hi-hat abierto arriba.",
    [8, () => ({ ...back("kick", "bass", "clap"), ...off("rise", "auto") })], [4, { open: T.open }]);
  const full = text();
  step("Variación", "Lo mismo, pero los hats y el bajo cambian de figura.", [8, { hats: T.busy }], [8, { bass: T.bass2 }]);
  step("Respuesta", psy ? "El robot contesta con otra frase." : "La melodía contesta con otra frase.", [8, { lead: T.lead2 }]);
  step("Salida", "Se va cerrando para dejarle lugar al próximo.",
    [4, () => off("lead", "open")], [8, () => ({ auto: "auto master dj cutoff 16000 > 260 over 8", ...off("stab") })]);

  // Every change is heard for two bars before the next one starts being
  // written, and the next is written in time for its own phrase of four.
  const all = steps.flatMap((s) => s.texts.map((t, i) => ({ s, i, t }))), bar = 240000 / bpm;
  all.forEach(({ s, i, t }, n) => {
    const next = all[n + 1], hand = next ? writing(t, next.t) / bar + REST : 0;
    s.lengths[i] = s.lengths[i] === "rise" ? 4 : Math.max(s.lengths[i], 4 * Math.ceil((LISTEN + hand) / 4));
  });
  for (const s of steps) s.bars = s.lengths.reduce((a, b) => a + b, 0);

  return { seed, rig, tonic, vowels, chords: chordsOn, title: `${rig} ${seed}`, key: DO[tonic] + " menor", bpm, bars: steps.reduce((n, s) => n + s.bars, 0), full, steps };
}
