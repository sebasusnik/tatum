//! The live session held whole, driven by messages: a planner, a player,
//! the files a song is made of, and the loop of `tatum compose` when one
//! is open. This is what a shell with no threads and no filesystem -- the
//! browser's AudioWorklet -- runs: every operation the terminal's live
//! session does is one JSON message in and one JSON answer out, and the
//! audio comes from [`Live::process`]. The CLI keeps its own threads and
//! channels; this is the single-threaded reading of the same planner.
//!
//! A message is `{"op": "...", ...}`. An answer is `{"ok": true, ...}` or
//! `{"ok": false, "error": "..."}`. The operations are the planner's, by
//! their names; what each takes and gives is in the match in [`Live::run`].

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::compose::{self, Action, Library, Session, GROOVE_ROLE};
use crate::dsl::ast::{Param, PatternDef, RoutingNode, Step, VoiceMove};
use crate::include::{dir_of, normalize, Files, Source};
use crate::json::{self, Obj, Value};
use crate::live::{Applied, LivePlanner, LivePlayer, Plan};
use crate::midi::{decode, Message, DRUM_CHANNEL};
use crate::song_engine::DslError;

/// The files handed over so far, by normalized path.
struct Map<'a>(&'a [(String, String)]);

impl Files for Map<'_> {
    fn read(&self, path: &str) -> Option<String> {
        self.0.iter().find(|(p, _)| p == path).map(|(_, t)| t.clone())
    }
}

pub struct Live {
    planner: LivePlanner,
    player: LivePlayer,
    files: Vec<(String, String)>,
    /// The file playing, once one was loaded.
    root: Option<String>,
    compose: Option<Session>,
    /// The compose row the controller's knobs are on.
    focus: usize,
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

impl Live {
    pub fn new() -> Self {
        Self {
            planner: LivePlanner::new(),
            player: LivePlayer::new(),
            files: Vec::new(),
            root: None,
            compose: None,
            focus: 1,
        }
    }

    pub fn player(&self) -> &LivePlayer {
        &self.player
    }

    pub fn player_mut(&mut self) -> &mut LivePlayer {
        &mut self.player
    }

    pub fn planner(&self) -> &LivePlanner {
        &self.planner
    }

    /// Render the next block. On the bar a swap lands, the loop's knobs
    /// are held on the new engine again, and what the player retired is
    /// freed here: there is one thread, so this is where it has to be.
    pub fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32]) -> Option<usize> {
        let swapped = self.player.process(out_l, out_r);
        if swapped.is_some() {
            if let Some(session) = &self.compose {
                let generation = self.player.generation();
                for plan in session.reapply(&mut self.planner, generation) {
                    self.player.apply(plan);
                }
            }
        }
        while self.player.take_retired().is_some() {}
        swapped
    }

    /// One message in, one answer out.
    pub fn command(&mut self, text: &str) -> String {
        match self.run(text) {
            Ok(answer) => answer,
            Err(e) => Obj::new().bool("ok", false).str("error", &e).finish(),
        }
    }

    fn run(&mut self, text: &str) -> Result<String, String> {
        let msg = Value::parse(text)?;
        let op = msg.get("op").and_then(Value::str).ok_or("a message has an \"op\"")?;
        let generation = self.player.generation();
        match op {
            // `{"files": {"session.synth": "...", "grooves/dub.synth": "..."}}`:
            // files handed over, added to or replacing what was.
            "files" => {
                let files = msg.get("files").and_then(Value::obj).ok_or("files takes an object of path: text")?;
                for (path, text) in files {
                    let text = text.str().ok_or("a file's text is a string")?;
                    self.put_file(path, text);
                }
                Ok(ok().int("files", self.files.len() as i64).finish())
            }
            "forget" => {
                let path = normalize(msg.get("path").and_then(Value::str).ok_or("forget takes a path")?);
                self.files.retain(|(p, _)| *p != path);
                Ok(ok().finish())
            }
            // `{"root": "session.synth"}`: the song to play, its `use` lines
            // resolved over the files. A text that does not compile is
            // reported and the last good one keeps playing.
            "load" => {
                let root = msg.get("root").and_then(Value::str).ok_or("load takes a root")?;
                self.root = Some(normalize(root));
                self.load()
            }
            "reload" => self.load(),
            // `{"source": "..."}`: a whole text, no `use` lines, as the first
            // browser shell sent it. What `load` does for a file.
            "text" => {
                let source = msg.get("source").and_then(Value::str).ok_or("text takes a source")?;
                match self.planner.plan(source, generation) {
                    Ok(plan) => {
                        let kind = plan.describe();
                        let applied = self.player.apply(plan);
                        Ok(ok().str("plan", kind).str("applied", applied_word(&applied)).finish())
                    }
                    Err(err) => Ok(Obj::new().bool("ok", false).raw("errors", &errors_json(&err)).finish()),
                }
            }
            "start" => {
                self.player.start();
                Ok(ok().finish())
            }
            "stop" => {
                self.player.stop();
                Ok(ok().finish())
            }
            // `{"bytes": [176, 74, 100]}`: one message from a controller.
            "midi" => {
                let bytes: Vec<u8> = msg
                    .get("bytes")
                    .and_then(Value::arr)
                    .ok_or("midi takes bytes")?
                    .iter()
                    .filter_map(|b| b.int().map(|n| n as u8))
                    .collect();
                let Some(message) = decode(&bytes) else { return Ok(ok().strs("readings", &[]).finish()) };
                let readings = self.midi(message, generation);
                Ok(ok().strs("readings", &readings).finish())
            }
            "knob" => {
                let cc = int(&msg, "cc")? as u8;
                let value = int(&msg, "value")? as u8;
                let turn = self.planner.knob(cc, value, generation);
                self.send(turn.plans);
                Ok(ok().strs("readings", &turn.readings).finish())
            }
            "try_knob" => {
                let target = msg.get("target").and_then(Value::str).ok_or("try_knob takes a target")?.to_string();
                let value = int(&msg, "value")? as u8;
                let turn = self.planner.try_knob(&target, value, generation);
                self.send(turn.plans);
                Ok(ok().strs("readings", &turn.readings).finish())
            }
            // A target put at a value as the engine reads it: a hand on a graph.
            "put" => {
                let target = msg.get("target").and_then(Value::str).ok_or("put takes a target")?.to_string();
                let value = msg.get("value").and_then(Value::num).ok_or("put takes a value")? as f32;
                if !value.is_finite() {
                    return Err("put takes a finite value".into());
                }
                let plans = self.planner.put(&target, value, generation);
                let found = !plans.is_empty();
                self.send(plans);
                Ok(ok().bool("found", found).finish())
            }
            // `{"bar"}`: stopped there, with the keys heard.
            "stand" => {
                self.player.stand_at(int(&msg, "bar")?.max(0) as usize);
                Ok(ok().finish())
            }
            // A key on one track's instrument, by the track's name.
            "note" => {
                let track = msg.get("track").and_then(Value::str).ok_or("note takes a track")?.to_string();
                let note = int(&msg, "note")?.clamp(0, 127) as u8;
                let velocity = int(&msg, "velocity")?.clamp(0, 127) as u8;
                let plans = self.planner.play_on(&track, note, velocity, generation);
                let found = !plans.is_empty();
                self.send(plans);
                Ok(ok().bool("found", found).finish())
            }
            // The hand off a target: back to the text, and to its lane.
            "let_go" => {
                let target = msg.get("target").and_then(Value::str).ok_or("let_go takes a target")?.to_string();
                let plans = self.planner.let_go(&target, generation);
                self.send(plans);
                Ok(ok().finish())
            }
            // Where the text leaves a target and what it reads there.
            "probe_knob" => {
                let target = msg.get("target").and_then(Value::str).ok_or("probe_knob takes a target")?;
                match self.planner.probe_knob(target) {
                    Some(knob) => {
                        let rest = self.planner.song().and_then(|s| knob.rest_position(s));
                        let reading = rest.map(|r| knob.reading(r));
                        let mut out = ok().bool("found", true);
                        out = match rest {
                            Some(r) => out.int("rest", r as i64),
                            None => out.raw("rest", "null"),
                        };
                        Ok(out.opt_str("reading", reading.as_deref()).finish())
                    }
                    None => Ok(ok().bool("found", false).finish()),
                }
            }
            "mute" => {
                let track = msg.get("track").and_then(Value::str).ok_or("mute takes a track")?.to_string();
                let plans = self.planner.toggle_mute(&track, generation);
                self.send(plans);
                Ok(ok().finish())
            }
            "solo" => {
                let track = msg.get("track").and_then(Value::str).ok_or("solo takes a track")?.to_string();
                let plans = self.planner.toggle_solo(&track, generation);
                self.send(plans);
                Ok(ok().strs("soloed", self.planner.soloed()).finish())
            }
            "reset_knobs" => {
                let plans = self.planner.reset_knobs(generation);
                self.send(plans);
                Ok(ok().finish())
            }
            // A performance scene, with its values, now.
            "scene" => {
                let name = msg.get("name").and_then(Value::str).ok_or("scene takes a name")?.to_string();
                let plans =
                    self.planner.enter_scene(&name, generation).ok_or_else(|| format!("no scene named {}", name))?;
                self.send(plans);
                if let Some(values) = self.planner.scene_values(&name, None, generation) {
                    self.send(values);
                }
                Ok(ok().str("scene", &self.planner.describe_scene(&name)).finish())
            }
            "scenes" => Ok(ok().strs("scenes", &self.planner.scene_names()).finish()),
            "pages" => {
                let pages: Vec<String> = self
                    .planner
                    .pages()
                    .iter()
                    .map(|(name, on, alive)| {
                        Obj::new().str("name", name).bool("on", *on).bool("alive", *alive).finish()
                    })
                    .collect();
                Ok(ok().raw("pages", &json::array(&pages)).finish())
            }
            // `{"to": "next" | "prev" | "<page>"}`: the knobs onto a page.
            "voice" => {
                let to = msg.get("to").and_then(Value::str).ok_or("voice takes a page, or next or prev")?;
                let mv = match to {
                    "next" => VoiceMove::Next,
                    "prev" => VoiceMove::Prev,
                    name => VoiceMove::To(name.to_string()),
                };
                let said = self.planner.voice(&mv, generation).ok_or("no knob pages in this song")?;
                Ok(ok().str("said", &said).finish())
            }
            // `tracks` is where each track is in the pattern it plays, the
            // step sounding now: a track's count starts over when a new
            // text takes over, so the song's step is not where a pattern is.
            "position" => {
                let (bar, step, tempo, tracks) = match self.player.engine() {
                    Some(e) => {
                        let mut tracks = Obj::new();
                        for i in 0..e.track_count() {
                            tracks = tracks.int(e.track_name(i), e.track_step(i) as i64);
                        }
                        (e.current_bar(), e.global_step(), e.tempo(), tracks.finish())
                    }
                    None => (0, 0, 0.0, String::from("{}")),
                };
                Ok(ok()
                    .int("bar", bar as i64)
                    .int("step", step as i64)
                    .raw("tracks", &tracks)
                    .num("tempo", tempo as f64)
                    .int("generation", generation as i64)
                    .bool("running", self.player.running())
                    .int("swaps", self.player.swaps() as i64)
                    .finish())
            }
            // `{"gain"}`: the song's output gain, measured before by `survey`.
            // Without it the first load renders the whole song to find it.
            "output_gain" => {
                let gain = msg.get("gain").and_then(Value::num).ok_or("output_gain takes a gain")?;
                self.planner.set_output_gain(gain as f32);
                Ok(ok().finish())
            }
            // `{"bar"}`: play from there; with `"on_bar": true`, when the
            // bar playing ends.
            "seek" => {
                let bar = int(&msg, "bar")?.max(0) as usize;
                if msg.get("on_bar").and_then(Value::bool) == Some(true) {
                    self.player.seek_on_bar(bar);
                } else {
                    self.player.seek(bar);
                }
                Ok(ok().finish())
            }
            // `{"from", "to"}`: those bars again and again, `to` not
            // included; without them, on to the end.
            "loop" => {
                let bar = |k| msg.get(k).and_then(Value::int).map(|b| b.max(0) as usize);
                self.player.set_loop(bar("from").zip(bar("to")));
                Ok(ok().finish())
            }
            // `{"source"}`: the song rendered once, off the live one, to be
            // drawn: its gain, and levels per bar. Takes a fraction of its
            // length, so a shell asks a second engine, off the audio thread.
            "survey" => {
                let source = msg.get("source").and_then(Value::str).ok_or("survey takes a source")?;
                survey_json(source)
            }
            // Every parameter, node, effect and option there is, with its
            // range and what it does: what `tatum params --json` prints.
            "catalog" => {
                use crate::params::ModuleKind::*;
                Ok(ok()
                    .raw("modules", &crate::params::json(&[Bass, Fm, Keys, Beats]))
                    .raw("nodes", &crate::nodes::json())
                    .raw("track", &crate::params::track_json())
                    .finish())
            }
            // The peak of each track since it was last asked.
            "meters" => {
                let mut peaks = Obj::new();
                if let Some(e) = self.player.engine_mut() {
                    for i in 0..e.track_count() {
                        peaks = peaks.num(e.track_name(i), e.track_peak(i) as f64);
                    }
                    e.reset_meters();
                }
                Ok(ok().raw("peaks", &peaks.finish()).finish())
            }
            "song" => self.song(),
            // The loop: the library is every `grooves/*.synth` and
            // `voices/<role>/*.synth` beside the session file among the
            // files handed over; the session is its text, or new.
            "compose_open" => {
                let root = normalize(msg.get("root").and_then(Value::str).ok_or("compose_open takes a root")?);
                let knob_ccs: Vec<u8> = match msg.get("knob_ccs").and_then(Value::arr) {
                    Some(ccs) => ccs.iter().filter_map(|c| c.int().map(|n| n as u8)).collect(),
                    None => compose::DEFAULT_KNOB_CCS.to_vec(),
                };
                let library = self.library(&root)?;
                let session = match Map(&self.files).read(&root) {
                    Some(text) => Session::from_text(library, &root, knob_ccs, &text),
                    None => {
                        let s = Session::new(library, &root, knob_ccs);
                        self.put_file(&root, &s.text());
                        s
                    }
                };
                let text = session.text();
                self.compose = Some(session);
                self.root = Some(root);
                self.focus = 1;
                let loaded = self.load()?;
                let view = self.view_json();
                Ok(ok().raw("loaded", &loaded).raw("view", &view).str("session", &text).finish())
            }
            // `{"action": "choose", "row": 1, "by": 1}`, `turn` with `knob`
            // and `value`, `mute`, `reset`, `compare`, `save` with `name`.
            "compose" => {
                let action = match msg.get("action").and_then(Value::str).ok_or("compose takes an action")? {
                    "choose" => Action::Choose { row: int(&msg, "row")? as usize, by: int(&msg, "by")? as i32 },
                    "turn" => Action::Turn {
                        row: int(&msg, "row")? as usize,
                        knob: int(&msg, "knob")? as usize,
                        value: int(&msg, "value")? as u8,
                    },
                    "mute" => Action::Mute(int(&msg, "row")? as usize),
                    "solo" => Action::Solo(int(&msg, "row")? as usize),
                    // `{"action": "mix", "row": 1, "what": "pan", "value": 80}`
                    "mix" => Action::Mix {
                        row: int(&msg, "row")? as usize,
                        what: msg.get("what").and_then(Value::str).ok_or("mix takes what")?.to_string(),
                        value: int(&msg, "value")?.clamp(0, 127) as u8,
                    },
                    "reset" => Action::Reset(int(&msg, "row")? as usize),
                    "compare" => Action::Compare,
                    "save" => Action::Save {
                        row: int(&msg, "row")? as usize,
                        name: msg.get("name").and_then(Value::str).ok_or("save takes a name")?.to_string(),
                    },
                    // `{"action": "scale", "root": "A", "kind": "minor"}`;
                    // without a root, the groove's scale again.
                    "scale" => Action::Scale(msg.get("root").and_then(Value::str).map(|root| {
                        (root.to_string(), msg.get("kind").and_then(Value::str).unwrap_or("minor").to_string())
                    })),
                    other => return Err(format!("no compose action called {}", other)),
                };
                let session = self.compose.as_mut().ok_or("no loop open: compose_open first")?;
                let outcome = session.act(action, &mut self.planner, generation)?;
                self.send(outcome.plans);
                let mut reload = false;
                let mut writes = Vec::new();
                for (path, text) in &outcome.writes {
                    self.put_file(path, text);
                    reload |= self.root.as_deref() == Some(normalize(path).as_str());
                    writes.push(Obj::new().str("path", path).str("text", text).finish());
                }
                let loaded = if reload { self.load()? } else { String::from("null") };
                let view = self.view_json();
                Ok(ok()
                    .str("said", &outcome.said)
                    .raw("writes", &json::array(&writes))
                    .raw("loaded", &loaded)
                    .raw("view", &view)
                    .finish())
            }
            // The rows and the knobs of the row chosen; `focus` chooses it,
            // for the controller's knobs too.
            // The pattern a track plays, as a grid: one lane, or one per
            // drum, every step as its token and what it is.
            "pattern_get" => {
                let track = msg.get("track").and_then(Value::str).ok_or("pattern_get takes a track")?.to_string();
                Ok(ok().raw("pattern", &self.pattern_json(&track)?).finish())
            }
            // `{"track", "lane", "step", "token"}`, or `{"track", "edits":
            // [{"lane", "step", "token"}, ...]}`: steps of the track's
            // pattern rewritten, in the file that defines the pattern, and
            // the song reloaded once. A token the parser refuses, or a file
            // that does not compile with them, is refused and nothing
            // changes: the edits are taken whole or not at all.
            "pattern_set" => {
                let track = msg.get("track").and_then(Value::str).ok_or("pattern_set takes a track")?.to_string();
                let edit = |m: &Value| -> Result<(usize, usize, String), String> {
                    let token = m.get("token").and_then(Value::str).ok_or("pattern_set takes a token")?;
                    Ok((int(m, "lane")? as usize, int(m, "step")? as usize, token.to_string()))
                };
                let edits = match msg.get("edits").and_then(Value::arr) {
                    Some(list) => list.iter().map(edit).collect::<Result<Vec<_>, _>>()?,
                    None => vec![edit(&msg)?],
                };
                if edits.is_empty() {
                    return Err(String::from("pattern_set takes at least one edit"));
                }
                let (writes, loaded) = self.pattern_set(&track, &edits)?;
                let writes: Vec<String> =
                    writes.iter().map(|(p, t)| Obj::new().str("path", p).str("text", t).finish()).collect();
                Ok(ok()
                    .raw("writes", &json::array(&writes))
                    .raw("loaded", &loaded)
                    .raw("pattern", &self.pattern_json(&track)?)
                    .finish())
            }
            // Every effect a chain takes, with its arguments, for a picker.
            "fx_catalog" => Ok(ok().raw("catalog", &fx_catalog_json()).finish()),
            // A track's chain: its effects in order, and where it ends.
            "fx_get" => {
                let track = msg.get("track").and_then(Value::str).ok_or("fx_get takes a track")?.to_string();
                Ok(ok().raw("fx", &self.chain_json(&track)?).finish())
            }
            // `{"track", "nodes": [{kind, label?, words?, args?}]}`: the
            // track's chain rewritten in the file that defines the track,
            // where it ends kept, the song reloaded; refused whole when a
            // node is not an effect or the file would not compile.
            "fx_set" => {
                let track = msg.get("track").and_then(Value::str).ok_or("fx_set takes a track")?.to_string();
                let nodes = msg.get("nodes").and_then(Value::arr).ok_or("fx_set takes nodes")?.to_vec();
                let (writes, loaded) = self.chain_set(&track, &nodes)?;
                let writes: Vec<String> =
                    writes.iter().map(|(p, t)| Obj::new().str("path", p).str("text", t).finish()).collect();
                Ok(ok()
                    .raw("writes", &json::array(&writes))
                    .raw("loaded", &loaded)
                    .raw("fx", &self.chain_json(&track)?)
                    .raw("view", &self.view_json())
                    .finish())
            }
            "compose_view" => {
                if let Some(focus) = msg.get("focus").and_then(Value::int) {
                    self.focus = focus.max(0) as usize;
                }
                self.compose.as_ref().ok_or("no loop open: compose_open first")?;
                Ok(ok().raw("view", &self.view_json()).finish())
            }
            other => Err(format!("no operation called {}", other)),
        }
    }

    /// The pattern `track` plays first, from the latest text.
    fn pattern_of(&self, track: &str) -> Result<PatternDef, String> {
        let ast = self.planner.song().ok_or("nothing loaded yet")?;
        let def =
            ast.tracks.iter().rev().find(|t| t.name == track).ok_or_else(|| format!("no track called {}", track))?;
        ast.patterns
            .iter()
            .rev()
            .find(|p| p.name == def.play)
            .cloned()
            .ok_or_else(|| format!("{} plays {}, which is not a pattern", track, def.play))
    }

    /// The pattern as a grid, with the song's scale: its root's pitch class
    /// and its seven intervals, so a piano roll can lay out a row per degree
    /// and every note carries the MIDI note it sounds.
    fn pattern_json(&self, track: &str) -> Result<String, String> {
        let p = self.pattern_of(track)?;
        let song = self.planner.song().ok_or("nothing loaded yet")?;
        let scale = crate::dsl::compiler::scale_context(song);
        let (lanes, length): (Vec<String>, usize) = if p.lane_labels.is_empty() {
            let steps: Vec<&Step> = p.rows.iter().flatten().collect();
            (vec![lane_json(None, &steps, scale)], steps.len())
        } else {
            let lanes: Vec<String> = p
                .lane_labels
                .iter()
                .zip(&p.rows)
                .map(|(label, row)| lane_json(Some(label), &row.iter().collect::<Vec<_>>(), scale))
                .collect();
            (lanes, p.rows.iter().map(Vec::len).max().unwrap_or(0))
        };
        let intervals: Vec<String> = scale.0.iter().map(|i| i.to_string()).collect();
        let name = song.globals.scale.as_ref().map(|s| format!("{} {}", s.root, s.kind));
        Ok(Obj::new()
            .str("track", track)
            .str("name", &p.name)
            .bool("drums", !p.lane_labels.is_empty())
            .int("steps_per_bar", 16)
            .int("length", length as i64)
            .raw(
                "scale",
                &Obj::new()
                    .int("root", scale.1 as i64)
                    .raw("intervals", &json::array(&intervals))
                    .opt_str("name", name.as_deref())
                    .finish(),
            )
            .raw("lanes", &json::array(&lanes))
            .finish())
    }

    /// Steps of `track`'s pattern set to their tokens, in the file that
    /// defines the pattern; the song reloaded over it once. Returns the
    /// file to write and the reload's answer.
    fn pattern_set(
        &mut self,
        track: &str,
        edits: &[(usize, usize, String)],
    ) -> Result<(Vec<(String, String)>, String), String> {
        let mut p = self.pattern_of(track)?;
        let drums = !p.lane_labels.is_empty();
        for (lane, step, token) in edits {
            let (lane, step) = (*lane, *step);
            // The token through the parser itself, as the one step of a
            // pattern of its own: every form the language has, with its
            // own errors.
            let probe = if drums {
                format!("pattern _t {{ {}: {} }}\n", p.lane_labels.get(lane).ok_or("no such lane")?, token)
            } else {
                format!("pattern _t {{ {} }}\n", token)
            };
            let parsed = crate::dsl::parse(&probe)
                .map_err(|e| e.first().map(|e| e.message.clone()).unwrap_or_else(|| String::from("not a step")))?;
            let steps: Vec<Step> =
                parsed.patterns.first().map(|t| t.rows.iter().flatten().cloned().collect()).unwrap_or_default();
            if steps.len() != 1 {
                return Err(format!("`{}` is {} steps; one at a time", token, steps.len()));
            }
            let new = steps.into_iter().next().unwrap_or(Step::Rest);
            if drums {
                let row = p.rows.get_mut(lane).ok_or("no such lane")?;
                *row.get_mut(step).ok_or("no such step")? = new;
            } else {
                let mut at = step;
                let mut placed = false;
                for row in &mut p.rows {
                    if at < row.len() {
                        row[at] = new.clone();
                        placed = true;
                        break;
                    }
                    at -= row.len();
                }
                if !placed {
                    return Err(String::from("no such step"));
                }
            }
        }
        let (path, before, start, end) = self.defining("pattern", &p.name)?;
        let after = format!("{}{}{}", &before[..start], crate::dsl::write::pattern_body(&p), &before[end..]);
        self.rewrite(path, &before, after)
    }

    /// The file that defines `<what> <name> { }`, its text, and the inside
    /// of the block: the last file in `use` order that has it, since a
    /// later definition wins.
    fn defining(&self, what: &str, name: &str) -> Result<(String, String, usize, usize), String> {
        let root = self.root.clone().ok_or("nothing loaded yet")?;
        let source = Source::load(&root, &Map(&self.files))?;
        for path in source.files.iter().rev() {
            let Some(text) = Map(&self.files).read(path) else { continue };
            if let Some((start, end)) = compose::edit::block(&text, what, name) {
                return Ok((path.clone(), text, start, end));
            }
        }
        Err(format!("no file defines {} {}", what, name))
    }

    /// `path` rewritten from `before` to `after` and the song reloaded over
    /// it; put back as it was, and refused, when it does not compile.
    fn rewrite(
        &mut self,
        path: String,
        before: &str,
        after: String,
    ) -> Result<(Vec<(String, String)>, String), String> {
        self.put_file(&path, &after);
        let loaded = self.load()?;
        if Value::parse(&loaded).ok().and_then(|v| v.get("ok").and_then(Value::bool)) != Some(true) {
            self.put_file(&path, before);
            let _ = self.load();
            let why = Value::parse(&loaded)
                .ok()
                .and_then(|v| {
                    v.get("lines")
                        .and_then(Value::arr)
                        .map(|l| l.iter().filter_map(Value::str).map(String::from).collect::<Vec<_>>())
                })
                .unwrap_or_default();
            return Err(format!("that does not compile: {}", why.join(" · ")));
        }
        if let Some(session) = self.compose.as_mut() {
            session.reread(&path, &after);
        }
        Ok((vec![(path, after)], loaded))
    }

    /// The track's chain from the latest text: its effects, and where it
    /// ends (`master`, a bus), which are kept as they are.
    fn chain_of(&self, track: &str) -> Result<(Vec<RoutingNode>, Vec<RoutingNode>), String> {
        let ast = self.planner.song().ok_or("nothing loaded yet")?;
        let def =
            ast.tracks.iter().rev().find(|t| t.name == track).ok_or_else(|| format!("no track called {}", track))?;
        let (fx, to): (Vec<_>, Vec<_>) =
            def.routing.iter().cloned().partition(|n| crate::nodes::lookup(&n.kind).is_some_and(|s| s.in_chains));
        Ok((fx, to))
    }

    /// The chain as a list of effects, each with its arguments by name,
    /// their ranges and docs, and the words it was written with.
    fn chain_json(&self, track: &str) -> Result<String, String> {
        let (fx, to) = self.chain_of(track)?;
        let nodes: Vec<String> = fx.iter().map(fx_node_json).collect();
        let to: Vec<String> = to.iter().map(|n| json::string(&n.kind)).collect();
        Ok(Obj::new().str("track", track).raw("nodes", &json::array(&nodes)).raw("to", &json::array(&to)).finish())
    }

    /// The track's chain set to `nodes`, in the file that defines the
    /// track; where it ends is kept. Refused whole, nothing changed, when a
    /// node is not an effect or the file would not compile.
    fn chain_set(&mut self, track: &str, nodes: &[Value]) -> Result<(Vec<(String, String)>, String), String> {
        let (_, to) = self.chain_of(track)?;
        let mut routing = Vec::new();
        for n in nodes {
            routing.push(fx_node_from(n)?);
        }
        routing.extend(to);
        let (path, before, start, end) = self.defining("track", track)?;
        let after = compose::edit::set_routing(&before, (start, end), |indent| {
            crate::dsl::write::routing_text(&routing, indent)
        });
        self.rewrite(path, &before, after)
    }

    fn put_file(&mut self, path: &str, text: &str) {
        let path = normalize(path);
        match self.files.iter_mut().find(|(p, _)| *p == path) {
            Some(entry) => entry.1 = text.to_string(),
            None => self.files.push((path, text.to_string())),
        }
    }

    /// Plan the root over the files and hand the plan to the player.
    fn load(&mut self) -> Result<String, String> {
        let root = self.root.clone().ok_or("nothing loaded yet: load takes a root")?;
        let source = Source::load(&root, &Map(&self.files))?;
        let generation = self.player.generation();
        match self.planner.plan(&source.text, generation) {
            Ok(plan) => {
                let kind = plan.describe();
                let applied = self.player.apply(plan);
                Ok(ok().str("plan", kind).str("applied", applied_word(&applied)).strs("files", &source.files).finish())
            }
            Err(err) => Ok(Obj::new()
                .bool("ok", false)
                .raw("errors", &errors_json(&err))
                .strs("lines", &source.error_lines(&err))
                .finish()),
        }
    }

    fn send(&mut self, plans: Vec<Plan>) {
        for plan in plans {
            self.player.apply(plan);
        }
    }

    /// A controller's message, as the terminal's live loop reads it: on
    /// the compose screen a knob the loop maps turns the chosen row's macro.
    fn midi(&mut self, message: Message, generation: u64) -> Vec<String> {
        match message {
            Message::Cc(cc, value) => {
                let macro_on = self.compose.as_ref().and_then(|s| s.knob_index(cc));
                if let (Some(session), Some(knob)) = (self.compose.as_mut(), macro_on) {
                    let action = Action::Turn { row: self.focus, knob, value };
                    return match session.act(action, &mut self.planner, generation) {
                        Ok(outcome) => {
                            self.send(outcome.plans);
                            vec![outcome.said]
                        }
                        Err(e) => vec![e],
                    };
                }
                let turn = self.planner.knob(cc, value, generation);
                self.send(turn.plans);
                turn.readings
            }
            Message::Note { channel, note, velocity } => {
                let pad = channel == DRUM_CHANNEL;
                let plans = if pad {
                    self.planner.pad(note, velocity, generation)
                } else {
                    self.planner.key(note, velocity, generation)
                };
                match plans {
                    Some(plans) => {
                        self.send(plans);
                        Vec::new()
                    }
                    None if velocity > 0 => vec![format!("{} {} (not mapped)", if pad { "pad" } else { "key" }, note)],
                    None => Vec::new(),
                }
            }
            Message::Bend(value) => {
                let plans = self.planner.bend(value, generation);
                self.send(plans);
                vec![self.planner.bend_reading()]
            }
            Message::Pressure { channel, note, value } => {
                let plans = self.planner.pressure(channel == DRUM_CHANNEL, note, value);
                self.send(plans);
                Vec::new()
            }
            Message::Other { .. } => Vec::new(),
        }
    }

    /// The song as a screen needs it: its tracks with what each offers a
    /// knob, the knobs the text maps, its scenes.
    fn song(&self) -> Result<String, String> {
        let ast = self.planner.song().ok_or("nothing loaded yet")?;
        let engine = self.player.engine();
        let tracks: Vec<String> = ast
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let targets: Vec<String> = crate::knobs::targets(ast, &t.name)
                    .iter()
                    .map(|k| Obj::new().str("words", &k.words).str("target", &k.dotted()).str("doc", &k.doc).finish())
                    .collect();
                let mut o = Obj::new().str("name", &t.name).str("instrument", &t.using_instrument).str("play", &t.play);
                if let Some(e) = engine {
                    if i < e.track_count() {
                        o = o
                            .num("level", e.track_level(i) as f64)
                            .num("pan", e.track_pan(i) as f64)
                            .bool("muted", e.track_muted(i));
                    }
                }
                o.raw("knobs", &json::array(&targets)).finish()
            })
            .collect();
        let bindings: Vec<String> = crate::knobs::bindings(ast)
            .iter()
            .map(|(cc, target)| Obj::new().int("cc", *cc as i64).str("target", target).finish())
            .collect();
        let patterns: Vec<String> = ast.patterns.iter().map(|p| p.name.clone()).collect();
        Ok(ok()
            .num("tempo", ast.globals.tempo as f64)
            .raw("tracks", &json::array(&tracks))
            .raw("bindings", &json::array(&bindings))
            .strs("patterns", &patterns)
            .strs("scenes", &self.planner.scene_names())
            .finish())
    }

    /// The library beside `root` among the files: `grooves/*.synth` and
    /// `voices/<role>/*.synth`, relative to the session's directory.
    fn library(&self, root: &str) -> Result<Library, String> {
        let dir = dir_of(root);
        let prefix = if dir.is_empty() { String::new() } else { format!("{}/", dir) };
        let mut entries: Vec<(String, &str, &str)> = Vec::new();
        for (path, text) in &self.files {
            let Some(rel) = path.strip_prefix(&prefix) else { continue };
            if !rel.ends_with(".synth") {
                continue;
            }
            let parts: Vec<&str> = rel.split('/').collect();
            match parts.as_slice() {
                ["grooves", _] => entries.push((GROOVE_ROLE.to_string(), path, text)),
                ["voices", role, _] => entries.push((role.to_string(), path, text)),
                _ => {}
            }
        }
        entries.sort_by(|a, b| a.1.cmp(b.1));
        let (library, _skipped) = Library::from_files(entries.iter().map(|(r, p, t)| (r.as_str(), *p, *t)))?;
        Ok(library)
    }

    fn view_json(&self) -> String {
        let Some(session) = &self.compose else { return String::from("null") };
        let view = session.view(&self.planner, self.focus);
        let rows: Vec<String> = view
            .rows
            .iter()
            .map(|r| {
                let o = Obj::new()
                    .str("role", &r.role)
                    .opt_str("name", r.name.as_deref())
                    .str("kind", &r.kind)
                    .str("doc", &r.doc)
                    .str("track", &r.track);
                let o = match r.index {
                    Some(i) => o.int("index", i as i64),
                    None => o.raw("index", "null"),
                };
                o.int("count", r.count as i64)
                    .bool("held", r.held)
                    .bool("muted", self.planner.is_muted(&r.track))
                    .bool("soloed", self.planner.soloed().contains(&r.track))
                    .finish()
            })
            .collect();
        let knob = |m: &compose::MacroRow| {
            Obj::new()
                .str("label", &m.label)
                .int("position", m.position as i64)
                .str("reading", &m.reading)
                .bool("held", m.held)
                .finish()
        };
        let macros: Vec<String> = view.macros.iter().map(knob).collect();
        // A channel per row, level, pan and sends; `[]` for a row with nothing.
        let mix: Vec<String> =
            view.mix.iter().map(|channel| json::array(&channel.iter().map(knob).collect::<Vec<_>>())).collect();
        let ccs: Vec<String> = view.knob_ccs.iter().map(|c| c.to_string()).collect();
        // The song's key as the text has it, whether the session set it
        // over the groove's, and every scale the language knows.
        let scale = self.planner.song().and_then(|s| s.globals.scale.clone());
        let key = Obj::new()
            .opt_str("root", scale.as_ref().map(|s| s.root.as_str()))
            .opt_str("kind", scale.as_ref().map(|s| s.kind.as_str()))
            .bool("own", session.own_scale())
            .finish();
        let kinds: Vec<String> = crate::perform::scale::SCALES.iter().map(|(name, _)| json::string(name)).collect();
        Obj::new()
            .int("focus", self.focus as i64)
            .raw("rows", &json::array(&rows))
            .raw("macros", &json::array(&macros))
            .raw("mix", &json::array(&mix))
            .bool("comparing", view.comparing)
            .raw("knob_ccs", &json::array(&ccs))
            .raw("key", &key)
            .raw("scales", &json::array(&kinds))
            .finish()
    }
}

fn ok() -> Obj {
    Obj::new().bool("ok", true)
}

/// One lane of a pattern: every step as its token, and what it is for a
/// grid to draw it -- its kind, its note and the MIDI notes it sounds, its
/// velocity.
fn lane_json(label: Option<&str>, steps: &[&Step], scale: ([u8; 7], u8)) -> String {
    use crate::dsl::write::{note_ref_text, step_text};
    let midi = |n: &crate::dsl::ast::NoteRef| crate::dsl::compiler::resolve_note(n, &scale.0, scale.1).to_string();
    let items: Vec<String> = steps
        .iter()
        .map(|s| {
            let o = Obj::new().str("token", &step_text(s));
            match s {
                Step::Rest => o.str("kind", "rest"),
                Step::Tie => o.str("kind", "tie"),
                Step::Note(n) => {
                    let o = o
                        .str("kind", "note")
                        .str("note", &note_ref_text(&n.note))
                        .raw("midi", &json::array(&[midi(&n.note)]))
                        .bool("slide", n.slide);
                    match n.velocity {
                        Some(v) => o.num("velocity", v as f64),
                        None => o.raw("velocity", "null"),
                    }
                }
                Step::Chord(c) => {
                    let notes: Vec<String> = c.notes.iter().map(|n| note_ref_text(&n.note)).collect();
                    let midis: Vec<String> = c.notes.iter().map(|n| midi(&n.note)).collect();
                    let o = o.str("kind", "chord").str("note", &notes.join(" ")).raw("midi", &json::array(&midis));
                    match c.velocity {
                        Some(v) => o.num("velocity", v as f64),
                        None => o.raw("velocity", "null"),
                    }
                }
                Step::DrumHit(d) => o.str("kind", "hit").num("velocity", d.velocity as f64).int("roll", d.roll as i64),
                Step::Subdiv(notes) => {
                    let names: Vec<String> = notes.iter().map(|n| note_ref_text(&n.note)).collect();
                    let midis: Vec<String> = notes.iter().map(|n| midi(&n.note)).collect();
                    o.str("kind", "sub").str("note", &names.join(" ")).raw("midi", &json::array(&midis))
                }
                Step::DrumSub(_) => o.str("kind", "drumsub"),
            }
            .finish()
        })
        .collect();
    Obj::new().opt_str("label", label).raw("steps", &json::array(&items)).finish()
}

fn arg_json(a: &crate::nodes::Arg, value: f32, named: bool, set: bool) -> String {
    Obj::new()
        .str("name", a.name)
        .num("value", value as f64)
        .num("min", a.min as f64)
        .num("max", a.max as f64)
        .num("default", a.default as f64)
        .str("doc", a.doc)
        .bool("named", named)
        .bool("set", set)
        .finish()
}

/// Every chain node's `wet`, which no spec lists: dry to wet, 1 unless written.
const WET_ARG: crate::nodes::Arg =
    crate::nodes::Arg { name: crate::nodes::WET, min: 0.0, max: 1.0, default: 1.0, whole: false, doc: "dry to wet" };

/// What the language has to put in a chain, for a picker: every effect
/// and filter a track, bus or master chain takes, with its arguments.
fn fx_catalog_json() -> String {
    let nodes: Vec<String> = crate::nodes::NODES
        .iter()
        .filter(|n| n.in_chains && !matches!(n.name, "capture" | "mix"))
        .map(|n| {
            let pos: Vec<String> = n.positional.iter().map(|a| arg_json(a, a.default, false, true)).collect();
            let named: Vec<String> = n.named.iter().map(|a| arg_json(a, a.default, true, false)).collect();
            Obj::new()
                .str("name", n.name)
                .str("category", n.category.as_str())
                .str("doc", n.doc)
                .bool("words", n.waveform || n.rhythm)
                .raw("positional", &json::array(&pos))
                .raw("named", &json::array(&named))
                .finish()
        })
        .collect();
    json::array(&nodes)
}

/// A chain node for an editor: every positional in the spec's order (its
/// default where the text leaves it out), every named one with whether
/// the text sets it, `wet`, and the words (`1/8`, `saw`) as written.
fn fx_node_json(n: &RoutingNode) -> String {
    let spec = crate::nodes::lookup(&n.kind);
    let numbers: Vec<f32> = n
        .params
        .iter()
        .filter_map(|p| match p {
            Param::Float(v) => Some(*v),
            Param::Expr(e) => Some(e.eval()),
            _ => None,
        })
        .collect();
    let named = |name: &str| {
        n.params.iter().find_map(|p| match p {
            Param::Named(k, v) if k == name => Some(*v),
            _ => None,
        })
    };
    let mut args = Vec::new();
    if let Some(spec) = spec {
        for (i, a) in spec.positional.iter().enumerate() {
            args.push(arg_json(a, numbers.get(i).copied().unwrap_or(a.default), false, i < numbers.len()));
        }
        for a in spec.named {
            let v = named(a.name);
            args.push(arg_json(a, v.unwrap_or(a.default), true, v.is_some()));
        }
    }
    let wet = named(crate::nodes::WET);
    args.push(arg_json(&WET_ARG, wet.unwrap_or(1.0), true, wet.is_some()));
    let words: Vec<String> = n
        .params
        .iter()
        .filter_map(|p| match p {
            Param::Waveform(w) => Some(json::string(w)),
            Param::RhythmDiv(a, b) => Some(json::string(&format!("{}/{}", a, b))),
            _ => None,
        })
        .collect();
    Obj::new()
        .str("kind", spec.map_or(n.kind.as_str(), |s| s.name))
        .opt_str("label", n.label.as_deref())
        .str("doc", spec.map_or("", |s| s.doc))
        .str("category", spec.map_or("", |s| s.category.as_str()))
        .raw("words", &json::array(&words))
        .raw("args", &json::array(&args))
        .finish()
}

/// A chain node from an editor's `{kind, label?, words?, args?: [{name,
/// value, named?, set?}]}`: words first, the positionals in the spec's
/// order, then each named one the editor set or moved off its default.
fn fx_node_from(v: &Value) -> Result<RoutingNode, String> {
    let kind = v.get("kind").and_then(Value::str).ok_or("an effect takes a kind")?;
    let spec = crate::nodes::lookup(kind)
        .filter(|s| s.in_chains)
        .ok_or_else(|| format!("{} is not an effect a chain takes", kind))?;
    let label = v.get("label").and_then(Value::str).map(String::from);
    if let Some(l) = &label {
        if l.is_empty() || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("`{}` is not a name: letters, digits and _", l));
        }
    }
    let args: Vec<&Value> = v.get("args").and_then(Value::arr).map(|a| a.iter().collect()).unwrap_or_default();
    let arg = |name: &str| args.iter().find(|a| a.get("name").and_then(Value::str) == Some(name)).copied();
    let mut params = Vec::new();
    for w in v.get("words").and_then(Value::arr).map(|a| a.to_vec()).unwrap_or_default() {
        let w = w.str().ok_or("a word is text")?;
        params.push(match w.split_once('/') {
            Some((a, b)) => Param::RhythmDiv(
                a.parse().map_err(|_| format!("{} is not a division", w))?,
                b.parse().map_err(|_| format!("{} is not a division", w))?,
            ),
            None => Param::Waveform(w.to_string()),
        });
    }
    for a in spec.positional {
        let value = arg(a.name).and_then(|x| x.get("value")).and_then(Value::num).map_or(a.default, |x| x as f32);
        params.push(Param::Float(value.clamp(a.min, a.max)));
    }
    for a in spec.named.iter().chain(core::iter::once(&WET_ARG)) {
        let Some(x) = arg(a.name) else { continue };
        let Some(value) = x.get("value").and_then(Value::num).map(|x| x as f32) else { continue };
        let set = x.get("set").and_then(Value::bool).unwrap_or(false);
        if set || (value - a.default).abs() > 1e-6 {
            params.push(Param::Named(a.name.to_string(), value.clamp(a.min, a.max)));
        }
    }
    Ok(RoutingNode { kind: spec.name.to_string(), params, label })
}

fn int(msg: &Value, key: &str) -> Result<i64, String> {
    msg.get(key).and_then(Value::int).ok_or_else(|| format!("{} takes a number", key))
}

/// [`SongEngine::survey`] as JSON: levels in dB with one decimal, so that a
/// song of hundreds of bars stays small.
fn survey_json(source: &str) -> Result<String, String> {
    let ast = crate::dsl::parse(source).map_err(|e| errors_json(&DslError::Parse(e)))?;
    let compiled = crate::dsl::compiler::compile(&ast).map_err(|e| errors_json(&DslError::Compile(e)))?;
    let names: Vec<String> = compiled.tracks.iter().map(|t| t.name.clone()).collect();
    let s = crate::song_engine::SongEngine::survey(compiled);
    let db = |v: f32| {
        let d = if v > 1e-6 { 20.0 * crate::math::log10(v) } else { -120.0 };
        json::number(crate::math::floor(d * 10.0 + 0.5) as f64 / 10.0)
    };
    let mix: Vec<String> = s.mix.iter().map(|&v| db(v)).collect();
    let mut tracks = Obj::new();
    for (name, bars) in names.iter().zip(&s.tracks) {
        let level: Vec<String> = bars.iter().map(|b| db(b.0)).collect();
        let bands: Vec<String> = bars
            .iter()
            .map(|b| {
                json::array(&b.1.iter().map(|&p| json::number(crate::math::floor(p + 0.5) as f64)).collect::<Vec<_>>())
            })
            .collect();
        tracks = tracks
            .raw(name, &Obj::new().raw("level", &json::array(&level)).raw("bands", &json::array(&bands)).finish());
    }
    Ok(ok()
        .num("gain", crate::output::gain_for(s.lufs) as f64)
        .raw("mix", &json::array(&mix))
        .raw("tracks", &tracks.finish())
        .finish())
}

fn applied_word(applied: &Applied) -> &'static str {
    match applied {
        Applied::Unchanged => "unchanged",
        Applied::Fast => "fast",
        Applied::Loaded => "loaded",
        Applied::Queued => "queued",
        Applied::Stale => "stale",
        Applied::Control => "control",
    }
}

/// `[{"line": 3, "col": 0, "msg": "..."}]`, as `tatum_check` reports them.
fn errors_json(err: &DslError) -> String {
    let items: Vec<String> = match err {
        DslError::Parse(errs) => errs
            .iter()
            .map(|e| Obj::new().int("line", e.line as i64).int("col", e.col as i64).str("msg", &e.message).finish())
            .collect(),
        DslError::Compile(errs) => errs
            .iter()
            .map(|e| Obj::new().int("line", e.line as i64).int("col", 0).str("msg", &e.message).finish())
            .collect(),
    };
    json::array(&items)
}

/// Keeps the engine's boxes off the stack of whoever embeds this.
pub fn boxed() -> Box<Live> {
    Box::new(Live::new())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::BLOCK_SIZE;
    use std::path::Path;

    /// The repo's `compose/` directory as the browser would hand it over.
    fn files_message() -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../compose");
        let mut members = Vec::new();
        for sub in ["grooves", "voices/bass", "voices/lead", "voices/pad", "voices/perc"] {
            let mut names: Vec<_> = std::fs::read_dir(root.join(sub)).unwrap().flatten().map(|e| e.path()).collect();
            names.sort();
            for p in names {
                let text = std::fs::read_to_string(&p).unwrap();
                let rel = format!("{}/{}", sub, p.file_name().unwrap().to_string_lossy());
                members.push(format!("\"{}\":\"{}\"", json::escape(&rel), json::escape(&text)));
            }
        }
        format!("{{\"op\":\"files\",\"files\":{{{}}}}}", members.join(","))
    }

    fn render(live: &mut Live, blocks: usize) -> Vec<f32> {
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let mut out = Vec::new();
        for _ in 0..blocks {
            live.process(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        out
    }

    #[test]
    fn a_message_that_is_not_one_is_refused_not_crashed() {
        let mut live = Live::new();
        let bad = Value::parse(&live.command("{\"op\":\"nope\"}")).unwrap();
        assert_eq!(bad.get("ok").and_then(Value::bool), Some(false));
        assert!(bad.get("error").unwrap().str().unwrap().contains("nope"));
        let bad = Value::parse(&live.command("not json")).unwrap();
        assert_eq!(bad.get("ok").and_then(Value::bool), Some(false));
        let bad = Value::parse(&live.command("{\"op\":\"reload\"}")).unwrap();
        assert!(bad.get("error").unwrap().str().unwrap().contains("nothing loaded"));
    }

    #[test]
    fn a_song_loads_over_its_use_lines_and_plays_the_same_samples_as_the_text_whole() {
        let mut live = Live::new();
        live.command(&files_message());
        let session = "use \"grooves/dub.synth\"\nuse \"voices/bass/sub_dub.synth\"\n";
        let msg =
            Obj::new().str("op", "files").raw("files", &Obj::new().str("session.synth", session).finish()).finish();
        live.command(&msg);
        let loaded = Value::parse(&live.command("{\"op\":\"load\",\"root\":\"session.synth\"}")).unwrap();
        assert_eq!(loaded.get("ok").and_then(Value::bool), Some(true), "{:?}", loaded);
        assert_eq!(loaded.get("applied").and_then(Value::str), Some("loaded"));
        live.command("{\"op\":\"start\"}");
        let heard = render(&mut live, 200);

        // The same text resolved on disk, played by a player of its own.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../compose");
        let disk = std::fs::read_to_string(root.join("grooves/dub.synth")).unwrap()
            + &std::fs::read_to_string(root.join("voices/bass/sub_dub.synth")).unwrap();
        let mut planner = LivePlanner::new();
        let mut player = LivePlayer::new();
        player.apply(planner.plan(&disk, player.generation()).unwrap());
        player.start();
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let mut expected = Vec::new();
        for _ in 0..200 {
            player.process(&mut l, &mut r);
            expected.extend_from_slice(&l);
        }
        assert_eq!(heard, expected, "the files map and the disk play different samples");
        assert!(heard.iter().any(|s| s.abs() > 0.01), "silence");

        let position = Value::parse(&live.command("{\"op\":\"position\"}")).unwrap();
        assert_eq!(position.get("running").and_then(Value::bool), Some(true));
        assert!(position.get("tempo").and_then(Value::num) > Some(121.0));
        let song = Value::parse(&live.command("{\"op\":\"song\"}")).unwrap();
        let tracks = song.get("tracks").unwrap().arr().unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[1].get("name").and_then(Value::str), Some("bass"));
        let knobs = tracks[1].get("knobs").unwrap().arr().unwrap();
        assert_eq!(knobs[0].get("target").and_then(Value::str), Some("sub_dub.cutoff"));
    }

    #[test]
    fn a_save_that_does_not_compile_is_reported_and_the_last_good_one_plays_on() {
        let mut live = Live::new();
        live.command(&files_message());
        let good = Obj::new()
            .str("op", "files")
            .raw("files", &Obj::new().str("s.synth", "use \"grooves/dub.synth\"\n").finish())
            .finish();
        live.command(&good);
        assert!(live.command("{\"op\":\"load\",\"root\":\"s.synth\"}").contains("\"ok\":true"));
        let bad = Obj::new()
            .str("op", "files")
            .raw("files", &Obj::new().str("s.synth", "use \"grooves/dub.synth\"\ntempo nope\n").finish())
            .finish();
        live.command(&bad);
        let rejected = Value::parse(&live.command("{\"op\":\"reload\"}")).unwrap();
        assert_eq!(rejected.get("ok").and_then(Value::bool), Some(false));
        let lines = rejected.get("lines").unwrap().arr().unwrap();
        assert!(lines.iter().any(|l| l.str().unwrap().contains("s.synth:2")), "{:?}", lines);
        assert!(live.player.engine().is_some(), "the last good engine is gone");
        let missing = Obj::new()
            .str("op", "files")
            .raw("files", &Obj::new().str("s.synth", "use \"grooves/nope.synth\"\n").finish())
            .finish();
        live.command(&missing);
        let err = Value::parse(&live.command("{\"op\":\"reload\"}")).unwrap();
        assert!(err.get("error").unwrap().str().unwrap().contains("nope.synth"));
    }

    #[test]
    fn the_loop_opens_chooses_turns_and_saves_through_messages() {
        let mut live = Live::new();
        live.command(&files_message());
        let opened = Value::parse(&live.command("{\"op\":\"compose_open\",\"root\":\"session.synth\"}")).unwrap();
        assert_eq!(opened.get("ok").and_then(Value::bool), Some(true), "{:?}", opened);
        let view = opened.get("view").unwrap();
        let rows = view.get("rows").unwrap().arr().unwrap();
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[1].get("name").and_then(Value::str), Some("acid"));
        assert!(live.files.iter().any(|(p, _)| p == "session.synth"), "a new session file was written");
        live.command("{\"op\":\"start\"}");

        // The lead's next voice: the session file changes and reloads.
        let chosen =
            Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"choose\",\"row\":2,\"by\":1}")).unwrap();
        assert!(chosen.get("said").unwrap().str().unwrap().starts_with("lead: bell"));
        assert_eq!(chosen.get("loaded").unwrap().get("plan").and_then(Value::str), Some("swap"));
        let session_text = live.files.iter().find(|(p, _)| p == "session.synth").map(|(_, t)| t.clone()).unwrap();
        assert!(session_text.contains("use \"voices/lead/bell.synth\""), "{session_text}");

        // The controller's first knob turns the chosen row's first macro.
        live.command("{\"op\":\"compose_view\",\"focus\":1}");
        let turned = Value::parse(&live.command("{\"op\":\"midi\",\"bytes\":[176,74,127]}")).unwrap();
        let readings = turned.get("readings").unwrap().arr().unwrap();
        assert!(readings[0].str().unwrap().starts_with("bass cutoff"), "{:?}", readings);
        let view = Value::parse(&live.command("{\"op\":\"compose_view\"}")).unwrap();
        let macros = view.get("view").unwrap().get("macros").unwrap().arr().unwrap();
        assert_eq!(macros[0].get("position").and_then(Value::int), Some(127));
        assert_eq!(macros[0].get("held").and_then(Value::bool), Some(true));

        // Saved: the new voice is a file to write, and the session plays it.
        let saved =
            Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"save\",\"row\":1,\"name\":\"acid_open\"}"))
                .unwrap();
        assert_eq!(saved.get("ok").and_then(Value::bool), Some(true), "{:?}", saved);
        let writes = saved.get("writes").unwrap().arr().unwrap();
        assert_eq!(writes[0].get("path").and_then(Value::str), Some("voices/bass/acid_open.synth"));
        assert!(writes[0].get("text").unwrap().str().unwrap().contains("cutoff 20000hz"));
        assert_eq!(saved.get("loaded").unwrap().get("plan").and_then(Value::str), Some("swap"));
        let probe = Value::parse(&live.command("{\"op\":\"probe_knob\",\"target\":\"bass.cutoff\"}")).unwrap();
        assert_eq!(
            probe.get("rest").and_then(Value::int),
            Some(127),
            "the saved text leaves the knob where it was turned"
        );
    }

    #[test]
    fn a_pattern_reads_as_a_grid_and_a_step_set_rewrites_its_file() {
        let mut live = Live::new();
        live.command(&files_message());
        live.command("{\"op\":\"compose_open\",\"root\":\"session.synth\"}");
        let got = Value::parse(&live.command("{\"op\":\"pattern_get\",\"track\":\"bass\"}")).unwrap();
        let pattern = got.get("pattern").unwrap();
        assert_eq!(pattern.get("name").and_then(Value::str), Some("acid_line"));
        assert_eq!(pattern.get("drums").and_then(Value::bool), Some(false));
        assert_eq!(pattern.get("length").and_then(Value::int), Some(32));
        let steps = pattern.get("lanes").unwrap().arr().unwrap()[0].get("steps").unwrap().arr().unwrap();
        assert_eq!(steps[0].get("token").and_then(Value::str), Some("1.2:0.9"));
        assert_eq!(steps[0].get("kind").and_then(Value::str), Some("note"));
        assert_eq!(steps[2].get("slide").and_then(Value::bool), Some(true));

        // Step 1 of the bass line becomes a slide up; the voice file carries it.
        let set = Value::parse(
            &live.command("{\"op\":\"pattern_set\",\"track\":\"bass\",\"lane\":0,\"step\":1,\"token\":\"~5.2:0.7\"}"),
        )
        .unwrap();
        assert_eq!(set.get("ok").and_then(Value::bool), Some(true), "{:?}", set);
        let writes = set.get("writes").unwrap().arr().unwrap();
        assert_eq!(writes[0].get("path").and_then(Value::str), Some("voices/bass/acid.synth"));
        let text = writes[0].get("text").unwrap().str().unwrap();
        assert!(text.contains("1.2:0.9 ~5.2:0.7 ~2.2:0.8 1.2:0.6"), "{text}");
        assert!(text.contains("module bass acid {"), "the rest of the file is kept:\n{text}");
        let steps =
            set.get("pattern").unwrap().get("lanes").unwrap().arr().unwrap()[0].get("steps").unwrap().arr().unwrap();
        assert_eq!(steps[1].get("token").and_then(Value::str), Some("~5.2:0.7"));

        // The drums: a lane and a step; what is not one step is refused.
        let drums = Value::parse(&live.command("{\"op\":\"pattern_get\",\"track\":\"drums\"}")).unwrap();
        let lanes = drums.get("pattern").unwrap().get("lanes").unwrap().arr().unwrap();
        assert_eq!(lanes[0].get("label").and_then(Value::str), Some("kick"));
        let set = Value::parse(
            &live.command("{\"op\":\"pattern_set\",\"track\":\"drums\",\"lane\":0,\"step\":2,\"token\":\"o\"}"),
        )
        .unwrap();
        assert_eq!(set.get("ok").and_then(Value::bool), Some(true), "{:?}", set);
        assert!(writes_text(&set).contains("kick:"));
        let bad = Value::parse(
            &live.command("{\"op\":\"pattern_set\",\"track\":\"drums\",\"lane\":0,\"step\":2,\"token\":\"- -\"}"),
        )
        .unwrap();
        assert_eq!(bad.get("ok").and_then(Value::bool), Some(false));
        let bad = Value::parse(
            &live.command("{\"op\":\"pattern_set\",\"track\":\"bass\",\"lane\":0,\"step\":0,\"token\":\"nope!\"}"),
        )
        .unwrap();
        assert_eq!(bad.get("ok").and_then(Value::bool), Some(false), "{:?}", bad);
    }

    #[test]
    fn a_chain_reads_as_effects_and_an_edit_rewrites_the_tracks_routing() {
        let mut live = Live::new();
        live.command(&files_message());
        live.command("{\"op\":\"compose_open\",\"root\":\"session.synth\"}");
        let catalog = Value::parse(&live.command("{\"op\":\"fx_catalog\"}")).unwrap();
        let names: Vec<String> = catalog
            .get("catalog")
            .unwrap()
            .arr()
            .unwrap()
            .iter()
            .map(|n| n.get("name").and_then(Value::str).unwrap().to_string())
            .collect();
        assert!(names.iter().any(|n| n == "lowpass") && names.iter().any(|n| n == "chorus"), "{names:?}");
        assert!(!names.iter().any(|n| n == "osc"), "a source is not an effect");

        // acid: highpass, saturate as drive, autopan as pan, then master.
        let got = Value::parse(&live.command("{\"op\":\"fx_get\",\"track\":\"bass\"}")).unwrap();
        let fx = got.get("fx").unwrap();
        let nodes = fx.get("nodes").unwrap().arr().unwrap();
        let kinds: Vec<&str> = nodes.iter().map(|n| n.get("kind").and_then(Value::str).unwrap()).collect();
        assert_eq!(kinds, ["highpass", "saturate", "autopan"]);
        assert_eq!(nodes[1].get("label").and_then(Value::str), Some("drive"));
        assert_eq!(fx.get("to").unwrap().arr().unwrap()[0].str(), Some("master"));
        let hp = nodes[0].get("args").unwrap().arr().unwrap();
        assert_eq!(hp[0].get("name").and_then(Value::str), Some("cutoff"));
        assert_eq!(hp[0].get("value").and_then(Value::num), Some(150.0));

        // Drop the highpass, open the drive's filter... keep autopan as it is,
        // add a chorus at the end: one rewrite of the routing, master kept.
        let set = Value::parse(&live.command(
            "{\"op\":\"fx_set\",\"track\":\"bass\",\"nodes\":[\
             {\"kind\":\"saturate\",\"label\":\"drive\",\"args\":[{\"name\":\"drive\",\"value\":0.4}]},\
             {\"kind\":\"autopan\",\"label\":\"pan\",\"args\":[{\"name\":\"depth\",\"value\":0.35},\
               {\"name\":\"bars\",\"value\":4,\"named\":true,\"set\":true},{\"name\":\"wet\",\"value\":0,\"named\":true,\"set\":true}]},\
             {\"kind\":\"lowpass\",\"args\":[{\"name\":\"cutoff\",\"value\":1200},{\"name\":\"resonance\",\"value\":0.2}]},\
             {\"kind\":\"chorus\"}]}",
        ))
        .unwrap();
        assert_eq!(set.get("ok").and_then(Value::bool), Some(true), "{:?}", set);
        let text = writes_text(&set);
        assert!(!text.contains("highpass"), "{text}");
        assert!(text.contains("lowpass(1.2khz"), "{text}");
        assert!(text.contains("> chorus"), "{text}");
        assert!(text.contains("autopan(0.35, bars=4, wet=0) as pan"), "{text}");
        assert!(text.trim_end().ends_with("> master\n}") || text.contains("> master\n}"), "{text}");
        assert!(text.contains("module bass acid {"), "{text}");
        let kinds: Vec<String> = set
            .get("fx")
            .unwrap()
            .get("nodes")
            .unwrap()
            .arr()
            .unwrap()
            .iter()
            .map(|n| n.get("kind").and_then(Value::str).unwrap().to_string())
            .collect();
        assert_eq!(kinds, ["saturate", "autopan", "lowpass", "chorus"]);

        // The row's save starts from the new chain, not the one it opened with.
        let saved =
            Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"save\",\"row\":1,\"name\":\"acid_fx\"}"))
                .unwrap();
        let voice = saved
            .get("writes")
            .unwrap()
            .arr()
            .unwrap()
            .iter()
            .find(|w| w.get("path").and_then(Value::str).is_some_and(|p| p.ends_with("acid_fx.synth")))
            .map(|w| w.get("text").unwrap().str().unwrap().to_string())
            .unwrap();
        assert!(voice.contains("> chorus"), "{voice}");

        // Not an effect, or not a name: refused, and the chain is as it was.
        let bad = live.command("{\"op\":\"fx_set\",\"track\":\"bass\",\"nodes\":[{\"kind\":\"osc\"}]}");
        assert!(bad.contains("\"ok\":false"), "{bad}");
        let bad = live
            .command("{\"op\":\"fx_set\",\"track\":\"bass\",\"nodes\":[{\"kind\":\"chorus\",\"label\":\"no way\"}]}");
        assert!(bad.contains("\"ok\":false"), "{bad}");
    }

    #[test]
    fn the_mixer_holds_a_channel_a_save_writes_it_and_solo_toggles() {
        let mut live = Live::new();
        live.command(&files_message());
        let opened = Value::parse(&live.command("{\"op\":\"compose_open\",\"root\":\"session.synth\"}")).unwrap();
        let mix = opened.get("view").unwrap().get("mix").unwrap().arr().unwrap();
        assert_eq!(mix[1].arr().unwrap().len(), 4, "level, pan and the two sends");
        assert_eq!(mix[1].arr().unwrap()[1].get("label").and_then(Value::str), Some("pan"));

        let panned = Value::parse(
            &live.command("{\"op\":\"compose\",\"action\":\"mix\",\"row\":1,\"what\":\"pan\",\"value\":100}"),
        )
        .unwrap();
        assert_eq!(panned.get("ok").and_then(Value::bool), Some(true), "{:?}", panned);
        let channel = panned.get("view").unwrap().get("mix").unwrap().arr().unwrap()[1].arr().unwrap().to_vec();
        assert_eq!(channel[1].get("position").and_then(Value::int), Some(100));
        assert_eq!(channel[1].get("held").and_then(Value::bool), Some(true));
        live.command("{\"op\":\"compose\",\"action\":\"mix\",\"row\":1,\"what\":\"level\",\"value\":60}");

        // The row's save writes the channel into the voice's track.
        let saved =
            Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"save\",\"row\":1,\"name\":\"bass_mixed\"}"))
                .unwrap();
        assert_eq!(saved.get("ok").and_then(Value::bool), Some(true), "{:?}", saved);
        let voice = saved
            .get("writes")
            .unwrap()
            .arr()
            .unwrap()
            .iter()
            .find(|w| w.get("path").and_then(Value::str).is_some_and(|p| p.ends_with("bass_mixed.synth")))
            .map(|w| w.get("text").unwrap().str().unwrap().to_string())
            .unwrap();
        assert!(voice.contains("pan "), "{voice}");
        assert!(voice.contains("level "), "{voice}");

        let bad = live.command("{\"op\":\"compose\",\"action\":\"mix\",\"row\":1,\"what\":\"cutoff\",\"value\":10}");
        assert!(bad.contains("\"ok\":false"), "{bad}");

        let solo = Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"solo\",\"row\":1}")).unwrap();
        let soloed = |v: &Value| {
            v.get("view").unwrap().get("rows").unwrap().arr().unwrap()[1].get("soloed").and_then(Value::bool)
        };
        assert_eq!(soloed(&solo), Some(true));
        let back = Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"solo\",\"row\":1}")).unwrap();
        assert_eq!(soloed(&back), Some(false));
    }

    #[test]
    fn the_session_sets_the_songs_key_over_the_grooves_and_gives_it_back() {
        let mut live = Live::new();
        live.command(&files_message());
        let opened = Value::parse(&live.command("{\"op\":\"compose_open\",\"root\":\"session.synth\"}")).unwrap();
        let key = |v: &Value| {
            let k = v.get("view").unwrap().get("key").unwrap();
            (
                k.get("root").and_then(Value::str).unwrap_or("").to_string(),
                k.get("kind").and_then(Value::str).unwrap_or("").to_string(),
                k.get("own").and_then(Value::bool).unwrap(),
            )
        };
        let (groove_root, groove_kind, own) = key(&opened);
        assert!(!own);
        assert!(opened.get("view").unwrap().get("scales").unwrap().arr().unwrap().len() > 7);
        let first_midi = |live: &mut Live| {
            let got = Value::parse(&live.command("{\"op\":\"pattern_get\",\"track\":\"bass\"}")).unwrap();
            got.get("pattern").unwrap().get("lanes").unwrap().arr().unwrap()[0].get("steps").unwrap().arr().unwrap()[0]
                .get("midi")
                .unwrap()
                .arr()
                .unwrap()[0]
                .int()
                .unwrap()
        };
        let before = first_midi(&mut live);

        // A minor: the session carries the line, the degrees follow it.
        let set =
            Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"scale\",\"root\":\"A\",\"kind\":\"minor\"}"))
                .unwrap();
        assert_eq!(set.get("ok").and_then(Value::bool), Some(true), "{:?}", set);
        assert!(writes_text(&set).contains("\nscale A minor\n"), "{}", writes_text(&set));
        assert_eq!(set.get("loaded").unwrap().get("ok").and_then(Value::bool), Some(true));
        assert_eq!(key(&set), (String::from("A"), String::from("minor"), true));
        let after = first_midi(&mut live);
        assert_eq!((after - 9).rem_euclid(12), 0, "the bass line's first degree is A now");
        assert_ne!(before, after);

        // Again, and the session still has one scale line, not two.
        let set =
            Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"scale\",\"root\":\"D\",\"kind\":\"dorian\"}"))
                .unwrap();
        assert_eq!(writes_text(&set).matches("scale ").count(), 1, "{}", writes_text(&set));

        // No root: the groove's own scale back.
        let back = Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"scale\"}")).unwrap();
        assert!(!writes_text(&back).contains("scale "), "{}", writes_text(&back));
        assert_eq!(key(&back), (groove_root, groove_kind, false));
        assert_eq!(first_midi(&mut live), before);

        let bad =
            Value::parse(&live.command("{\"op\":\"compose\",\"action\":\"scale\",\"root\":\"H\",\"kind\":\"minor\"}"))
                .unwrap();
        assert_eq!(bad.get("ok").and_then(Value::bool), Some(false));
    }

    #[test]
    fn a_pattern_carries_its_scale_and_takes_edits_whole_or_not_at_all() {
        let mut live = Live::new();
        live.command(&files_message());
        live.command("{\"op\":\"compose_open\",\"root\":\"session.synth\"}");
        let got = Value::parse(&live.command("{\"op\":\"pattern_get\",\"track\":\"bass\"}")).unwrap();
        let pattern = got.get("pattern").unwrap();
        let scale = pattern.get("scale").unwrap();
        assert_eq!(scale.get("intervals").unwrap().arr().unwrap().len(), 7);
        let root = scale.get("root").and_then(Value::int).unwrap();
        let steps = pattern.get("lanes").unwrap().arr().unwrap()[0].get("steps").unwrap().arr().unwrap();
        // `1.2` is the root two octaves up from octave 0's: (2 + 1) * 12 + root.
        let first = steps[0].get("midi").unwrap().arr().unwrap()[0].int().unwrap();
        assert_eq!(first, 36 + root);

        // A note four steps long, written in one reload.
        let set = Value::parse(&live.command(
            "{\"op\":\"pattern_set\",\"track\":\"bass\",\"edits\":[\
             {\"lane\":0,\"step\":0,\"token\":\"3.2\"},{\"lane\":0,\"step\":1,\"token\":\"..\"},\
             {\"lane\":0,\"step\":2,\"token\":\"..\"},{\"lane\":0,\"step\":3,\"token\":\"..\"}]}",
        ))
        .unwrap();
        assert_eq!(set.get("ok").and_then(Value::bool), Some(true), "{:?}", set);
        assert!(writes_text(&set).contains("3.2 .. .. .."), "{}", writes_text(&set));

        // One bad token and none of the edits land.
        let before = Value::parse(&live.command("{\"op\":\"pattern_get\",\"track\":\"bass\"}")).unwrap();
        let bad = Value::parse(&live.command(
            "{\"op\":\"pattern_set\",\"track\":\"bass\",\"edits\":[\
             {\"lane\":0,\"step\":0,\"token\":\"5.2\"},{\"lane\":0,\"step\":1,\"token\":\"nope!\"}]}",
        ))
        .unwrap();
        assert_eq!(bad.get("ok").and_then(Value::bool), Some(false));
        let after = Value::parse(&live.command("{\"op\":\"pattern_get\",\"track\":\"bass\"}")).unwrap();
        assert_eq!(before, after);
    }

    /// Render until the song's position satisfies `until`, 128 samples at a time.
    fn render_until(live: &mut Live, until: impl Fn(&Value) -> bool) -> Value {
        let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
        for _ in 0..200_000 {
            live.process(&mut l, &mut r);
            let pos = Value::parse(&live.command("{\"op\":\"position\"}")).unwrap();
            if until(&pos) {
                return pos;
            }
        }
        panic!("the song never got there");
    }

    #[test]
    fn the_position_says_where_each_track_is_in_its_pattern_after_a_swap() {
        let mut live = Live::new();
        live.command(&files_message());
        live.command("{\"op\":\"compose_open\",\"root\":\"session.synth\"}");
        live.command("{\"op\":\"start\"}");
        let len = Value::parse(&live.command("{\"op\":\"pattern_get\",\"track\":\"bass\"}"))
            .unwrap()
            .get("pattern")
            .unwrap()
            .get("length")
            .and_then(Value::int)
            .unwrap();
        assert_eq!(len, 32, "a two-bar line, so a swap on an odd bar lands mid-pattern");
        let bar = |p: &Value| p.get("bar").and_then(Value::int).unwrap();
        let bass = |p: &Value| p.get("tracks").unwrap().get("bass").and_then(Value::int).unwrap();

        // Before any swap the track and the song agree.
        let pos = render_until(&mut live, |p| bar(p) == 0 && p.get("step").and_then(Value::int) == Some(5));
        assert_eq!(bass(&pos), 4, "the step sounding is the one before the song's next");

        // An edit in bar 2 swaps in on bar 3, and the bass line starts over there.
        render_until(&mut live, |p| bar(p) == 2);
        let set = live.command("{\"op\":\"pattern_set\",\"track\":\"bass\",\"lane\":0,\"step\":4,\"token\":\"5.2\"}");
        assert!(set.contains("\"ok\":true"), "{set}");
        let pos = render_until(&mut live, |p| bar(p) == 3 && p.get("step").and_then(Value::int) == Some(3 * 16 + 5));
        assert_eq!(bass(&pos), 4, "{:?}", pos);
        let song_step = pos.get("step").and_then(Value::int).unwrap();
        assert_ne!((song_step - 1) % len, bass(&pos), "the song's step is not where the pattern is");
    }

    fn writes_text(answer: &Value) -> String {
        answer.get("writes").unwrap().arr().unwrap()[0].get("text").unwrap().str().unwrap().to_string()
    }

    const PARTS: &str =
        "tempo 120\nmodule bass b { cutoff 0.8 }\npattern low { C2 - - - }\npattern high { C4 - - - }\n\
        track a { play low using b }\nscene one { track a { play low using b } }\n\
        scene two { track a { play high using b } }\narrange { one x4 two x4 }\n";

    fn said(live: &mut Live, m: &str) -> Value {
        let v = Value::parse(&live.command(m)).unwrap();
        assert_eq!(v.get("ok").and_then(Value::bool), Some(true), "{m}: {v:?}");
        v
    }
    fn parts() -> Live {
        let mut live = Live::new();
        said(&mut live, &Obj::new().str("op", "text").str("source", PARTS).finish());
        live
    }
    fn bars(live: &mut Live, n: f32) -> Vec<f32> {
        let (mut l, mut r) = ([0.0; 128], [0.0; 128]);
        let mut out = Vec::new();
        while (out.len() as f32) < n * 88200.0 {
            live.process(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        out
    }
    fn bar(live: &mut Live) -> i64 {
        said(live, "{\"op\":\"position\"}").get("bar").and_then(Value::int).unwrap()
    }

    #[test]
    fn a_seek_lands_in_the_scene_of_its_bar() {
        let mut live = parts();
        said(&mut live, "{\"op\":\"seek\",\"bar\":5}");
        said(&mut live, "{\"op\":\"start\"}");
        let far = bars(&mut live, 0.9);
        assert_eq!(bar(&mut live), 5);
        let mut whole = parts();
        said(&mut whole, "{\"op\":\"start\"}");
        let whole = bars(&mut whole, 7.0);
        let rms = |x: &[f32]| crate::math::sqrt(x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32);
        let (a, b) = (rms(&far), rms(&whole[5 * 88200..5 * 88200 + far.len()]));
        assert!((a / b - 1.0).abs() < 0.05, "{a} against {b}");
        // And from there, while it plays, back to the first part.
        said(&mut live, "{\"op\":\"seek\",\"bar\":0}");
        bars(&mut live, 0.5);
        assert_eq!(bar(&mut live), 0);
    }

    #[test]
    fn a_loop_goes_round_on_the_line_and_keeps_its_length() {
        let mut live = parts();
        said(&mut live, "{\"op\":\"loop\",\"from\":2,\"to\":4}");
        said(&mut live, "{\"op\":\"seek\",\"bar\":2}");
        said(&mut live, "{\"op\":\"start\"}");
        for round in 0..3 {
            bars(&mut live, 0.5);
            assert_eq!(bar(&mut live), 2, "round {round}");
            bars(&mut live, 1.0);
            assert_eq!(bar(&mut live), 3, "round {round}");
            bars(&mut live, 0.5);
        }
        // An edit while it goes round takes over and stays inside it.
        let louder = PARTS.replace("C2 - - -", "C2 - C2 -");
        said(&mut live, &Obj::new().str("op", "text").str("source", &louder).finish());
        for _ in 0..6 {
            bars(&mut live, 1.0);
            assert!((2..4).contains(&bar(&mut live)));
        }
        said(&mut live, "{\"op\":\"loop\"}");
        bars(&mut live, 3.0);
        assert!(bar(&mut live) >= 4);
    }

    #[test]
    fn a_jump_asked_for_on_the_bar_waits_for_the_line() {
        let mut live = parts();
        said(&mut live, "{\"op\":\"start\"}");
        bars(&mut live, 0.5);
        said(&mut live, "{\"op\":\"seek\",\"bar\":3,\"on_bar\":true}");
        said(&mut live, "{\"op\":\"seek\",\"bar\":2,\"on_bar\":true}");
        bars(&mut live, 0.4);
        assert_eq!(bar(&mut live), 0, "the bar playing ends first");
        bars(&mut live, 0.2);
        assert_eq!(bar(&mut live), 2, "the last one asked for");
        bars(&mut live, 1.0);
        assert_eq!(bar(&mut live), 3, "and on from there");
        // A jump at once forgets the one that waited, and so does a stop.
        said(&mut live, "{\"op\":\"seek\",\"bar\":3,\"on_bar\":true}");
        said(&mut live, "{\"op\":\"seek\",\"bar\":0}");
        bars(&mut live, 1.1);
        assert_eq!(bar(&mut live), 1);
        said(&mut live, "{\"op\":\"seek\",\"bar\":3,\"on_bar\":true}");
        said(&mut live, "{\"op\":\"stop\"}");
        said(&mut live, "{\"op\":\"start\"}");
        bars(&mut live, 1.1);
        assert_eq!(bar(&mut live), 1);
    }

    #[test]
    fn a_target_put_by_hand_goes_back_to_its_lane_when_let_go() {
        let song = PARTS.replace("scene one { ", "scene one { auto b cutoff 0.2 > 0.2 auto a level 0.5 > 0.5 ");
        let level = |live: &mut Live| {
            let x = bars(live, 1.0);
            crate::math::sqrt(x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32)
        };
        let mut live = Live::new();
        said(&mut live, &Obj::new().str("op", "text").str("source", &song).finish());
        said(&mut live, "{\"op\":\"loop\",\"from\":0,\"to\":4}");
        said(&mut live, "{\"op\":\"start\"}");
        bars(&mut live, 1.0);
        let before = level(&mut live);
        let put = said(&mut live, "{\"op\":\"put\",\"target\":\"a.level\",\"value\":0.05}");
        assert_eq!(put.get("found").and_then(Value::bool), Some(true));
        bars(&mut live, 1.0);
        assert!(level(&mut live) < before * 0.2, "the hand wins over the lane");
        said(&mut live, "{\"op\":\"let_go\",\"target\":\"a.level\"}");
        bars(&mut live, 1.0);
        let after = level(&mut live);
        assert!((after / before - 1.0).abs() < 0.05, "{after} against {before}");
    }

    #[test]
    fn a_note_sounds_on_the_track_it_names() {
        let mut live = Live::new();
        let song = "tempo 120\nmodule bass b { cutoff 0.8 }\npattern p { - }\npattern q { - }\n\
                    track quiet { play p using b }\ntrack a { play q using b }\n";
        said(&mut live, &Obj::new().str("op", "text").str("source", song).finish());
        said(&mut live, "{\"op\":\"start\"}");
        let loud = |live: &mut Live| bars(live, 0.25).iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(loud(&mut live) < 1e-4);
        let on = said(&mut live, "{\"op\":\"note\",\"track\":\"a\",\"note\":45,\"velocity\":100}");
        assert_eq!(on.get("found").and_then(Value::bool), Some(true));
        assert!(loud(&mut live) > 1e-3);
        said(&mut live, "{\"op\":\"note\",\"track\":\"a\",\"note\":45,\"velocity\":0}");
        bars(&mut live, 2.0);
        assert!(loud(&mut live) < 1e-3);
        // Stopped, only standing somewhere lets a key be heard, and no bar goes by.
        said(&mut live, "{\"op\":\"stop\"}");
        let press = "{\"op\":\"note\",\"track\":\"a\",\"note\":45,\"velocity\":100}";
        said(&mut live, press);
        assert_eq!(loud(&mut live), 0.0);
        said(&mut live, "{\"op\":\"stand\",\"bar\":2}");
        said(&mut live, press);
        assert!(loud(&mut live) > 1e-3);
        bars(&mut live, 2.0);
        assert_eq!(bar(&mut live), 2);
        said(&mut live, "{\"op\":\"stop\"}");
        assert_eq!(loud(&mut live), 0.0);
        let no = said(&mut live, "{\"op\":\"note\",\"track\":\"zz\",\"note\":45,\"velocity\":100}");
        assert_eq!(no.get("found").and_then(Value::bool), Some(false));
    }

    #[test]
    fn a_survey_measures_what_a_load_measures_bar_by_bar() {
        let mut live = Live::new();
        let s = said(&mut live, &Obj::new().str("op", "survey").str("source", PARTS).finish());
        assert_eq!(s.get("mix").unwrap().arr().unwrap().len(), 8);
        let a = s.get("tracks").unwrap().get("a").unwrap();
        assert_eq!(a.get("level").unwrap().arr().unwrap().len(), 8);
        let gain = s.get("gain").and_then(Value::num).unwrap() as f32;
        let played = parts();
        let measured = played.player().engine().unwrap().output_gain();
        assert!((gain / measured - 1.0).abs() < 1e-3, "{gain} against {measured}");
    }
}
