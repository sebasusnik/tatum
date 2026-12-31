// Prints rigs.js: the sounds the page offers, one rig a style, out of rigs/.
import fs from "node:fs";
const LABELS = { niebla: "Niebla", hipnosis: "Hipnosis", metal: "Metal", subsuelo: "Subsuelo", detroit: "Detroit", maquina: "Máquina", robo: "Robo" };
const text = (name) => fs.readFileSync(new URL(`rigs/${name}.synth`, import.meta.url), "utf8").trim();
const rigs = Object.fromEntries(Object.entries(LABELS).map(([name, label]) => [name, { label, text: text(name) }]));
console.log("// Made by rigs.mjs out of rigs/*.synth: edit those.\nconst RIGS = " + JSON.stringify(rigs, null, 1) + ";");
