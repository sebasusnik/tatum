// A theme is a whole colour system: the metal of the window, the display, the
// editor and its words, and a colour per track. index.html derives the rest.
// A track's colour is also the ground of the step that sounds, with `paper`
// written on it, so each stands at 4.5 or more against `paper`.
const TRACKS = ["kick", "hats", "open", "clap", "perc", "bass", "stab", "lead", "air"];
const THEMES = {
  "Clásico": { scheme: "dark", metal: "#34364d", ink: "#eceef6", soft: "#b4b7cc", paper: "#14151e", text: "#d5d9e8", dim: "#888da8",
    lcd: "#000000", led: "#2fe434", vu: ["#1fb825", "#d8c21c", "#ef4a1f"], hot: "#f2b632", bad: "#ff8b78", top: "#6fdc74", verb: "#f2c45a", num: "#93b5ff",
    tracks: ["#ff8f3f", "#f0d23c", "#c9d94a", "#ff8c96", "#d9a4ff", "#5fc4ff", "#4fe0a6", "#2fe434", "#a9b4d6"] },
  "Ámbar": { scheme: "dark", metal: "#33240f", ink: "#ffd9a0", soft: "#d2a05c", paper: "#120b03", text: "#f7bd6a", dim: "#a87a3d",
    lcd: "#090501", led: "#ffb020", vu: ["#a8690a", "#ffb020", "#ffe2a8"], hot: "#ffb020", bad: "#ff8a5c", top: "#ffe0a6", verb: "#ffb020", num: "#e0a050",
    tracks: ["#ffb020", "#ffd98f", "#e6b566", "#ffc65c", "#d9963a", "#ffa03a", "#ffe6b8", "#ffcf4d", "#c99a5a"] },
  "Papel": { scheme: "light", metal: "#d5d5d0", ink: "#1d1d1b", soft: "#54534e", paper: "#fbfbf8", text: "#262622", dim: "#6f6e67",
    lcd: "#bcc7ae", led: "#1d2a19", vu: ["#3d5135", "#2a3a24", "#1d2a19"], hot: "#c93a0e", bad: "#b3200b", top: "#a82a12", verb: "#7b5600", num: "#1f55ad",
    tracks: ["#c23a0c", "#7f6400", "#5f6f00", "#b81f4a", "#8536a8", "#1f5fbf", "#007562", "#2c7a1c", "#5c6478"] },
  "Noche": { scheme: "dark", metal: "#33302d", ink: "#f1e9dc", soft: "#b9afa1", paper: "#1c1a18", text: "#e6ddcf", dim: "#978d80",
    lcd: "#121110", led: "#f0e2c4", vu: ["#8d8372", "#e3b765", "#ec7357"], hot: "#ec7357", bad: "#ff8f7a", top: "#ec8570", verb: "#e3b765", num: "#a5c295",
    tracks: ["#ec7357", "#e3b765", "#d3c17a", "#e88fa0", "#c49be0", "#7fb2dc", "#83c4a6", "#a5c26a", "#b3a998"] },
  "Solar": { scheme: "dark", metal: "#12424f", ink: "#e6efe9", soft: "#a3bcbd", paper: "#062c37", text: "#b9c9c8", dim: "#7f9a9f",
    lcd: "#031c24", led: "#67d6c6", vu: ["#2f9e92", "#cda93a", "#e8705a"], hot: "#e0aa2e", bad: "#ff9080", top: "#a5c945", verb: "#e0b445", num: "#6bbcf2",
    tracks: ["#f08a4b", "#e0b445", "#b9c943", "#f28a9c", "#b7a2ee", "#5fb8f0", "#4fd0bf", "#a5c945", "#9db4b8"] },
  "Cuarto rojo": { scheme: "dark", metal: "#351312", ink: "#ffc4b8", soft: "#d98a7e", paper: "#160504", text: "#f79a8b", dim: "#b36258",
    lcd: "#0b0101", led: "#ff5344", vu: ["#99201a", "#ff5344", "#ffb3a6"], hot: "#ff5344", bad: "#ffd0b0", top: "#ffc0b2", verb: "#ff6a57", num: "#e58a7a",
    tracks: ["#ff5344", "#ff9d8f", "#e07a6c", "#ff7f8a", "#d9705f", "#ff6f3f", "#ffb8aa", "#ff8a66", "#c97b70"] },
};
