//! `tatum-mcp` — a Model Context Protocol server over stdio.
//!
//! Gives an AI author everything it needs to write valid `.synth` songs:
//! the DSL reference, the parameter registry, the example library, a strict
//! `check` with line-numbered errors, and `render` with a loudness report per
//! section so it can judge its own arrangement.
//!
//! Wire format: newline-delimited JSON-RPC 2.0 on stdin/stdout. Logs go to
//! stderr only. Register in Claude Code with the repo's `.mcp.json`, or:
//!
//! ```text
//! claude mcp add tatum -- cargo run -q --release -p tatum-mcp
//! ```

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::{Component, Path, PathBuf};

use tatum_core::analysis::{self, BAND_NAMES};
use tatum_core::dsl::{self, compiler, lint};
use tatum_core::params::{self, ModuleKind};
use tatum_core::song_engine::{DslError, SongEngine};
use tatum_core::SAMPLE_RATE;

/// The language, then how to read what a render and an audit report: what an
/// agent writing a song needs, without the pages on playing it live.
const DSL_DOC: &str = concat!(include_str!("../../docs/DSL.md"), "\n\n", include_str!("../../docs/MIX.md"));

/// The server compiles the docs, the parser and the registries in. A client
/// that connected before the last build keeps talking to all of them, and
/// nothing in the protocol says so: two agents spent most of a session writing
/// what `tatum_docs` told them to write and being told it was a syntax error.
/// Every response carries this, and `staleness()` compares it against the
/// source on disk.
const BUILD_STAMP: &str = concat!(env!("CARGO_PKG_VERSION"), " built ", env!("SYNTH_BUILD_TIME"));

/// A warning when the sources are newer than this binary, so the mismatch is
/// visible in the one place the client is already reading.
fn staleness() -> Option<String> {
    let built: u64 = env!("SYNTH_BUILD_EPOCH").parse().ok()?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?;
    let mut newest = 0u64;
    let mut newest_name = String::new();
    for rel in ["core/src", "mcp/src", "docs"] {
        let mut stack = vec![root.join(rel)];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let path = e.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let Ok(meta) = e.metadata() else { continue };
                let Ok(modified) = meta.modified() else { continue };
                let Ok(secs) = modified.duration_since(std::time::UNIX_EPOCH) else { continue };
                if secs.as_secs() > newest {
                    newest = secs.as_secs();
                    newest_name = path.strip_prefix(root).unwrap_or(&path).display().to_string();
                }
            }
        }
    }
    if newest > built + 5 {
        Some(format!(
            "this server was built before {} was last changed, so its parser, its docs and its parameter registry are all out of date. Restart the MCP connection (or rebuild with `cargo build --release -p tatum-mcp`) before trusting anything below.",
            newest_name
        ))
    } else {
        None
    }
}
const PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];
const MAX_RENDER_BARS: u32 = 512;
/// The longest song the server renders. Bars alone do not bound it: 512 bars
/// of 16/4 at 20 BPM are seven hours, and a render holds all of it in memory.
/// The level is measured over the whole song even when `bars` asks for less,
/// so the whole song is what counts.
const MAX_RENDER_MINUTES: f32 = 20.0;
/// Where the engine's output limiter holds the peak, less the margin it keeps
/// and a little more: a section whose sample peak reaches this is being limited.
const LIMITER_CEILING: f32 = 0.85;

const INSTRUCTIONS: &str = "\
Tatum writes music as `.synth` files: modules (instruments), patterns, tracks, \
scenes and an arrangement. Workflow: read `tatum_docs` once (it has sound-design \
recipes, and ends with how to read a render), look at one example from `tatum_examples` for the target genre, write the file, \
run `tatum_check` and fix every error it reports (they carry line numbers and suggestions), \
act on its design warnings, then `tatum_render` and read the per-section loudness report to \
judge the arrangement. The engine brings every song to -18 LUFS and limits its true peak \
at -1 dB after the master chain, so the master is for colour, not loudness: no `limiter` \
on it, and no makeup gain to make the song louder. Parameter names and ranges come from `tatum_params`; never invent a \
parameter. Write values in their units where `tatum_params` lists one — `cutoff 800hz`, \
`attack 20ms`, `osc2_pitch -12st`, `resonance 80%`, `makeup=6db` — rather than normalized \
floats; a wrong unit is an error, a wrong float is not. A compressor's `makeup` only takes \
decibels (`makeup=3db`); a bare number is an error. Nothing that sustains \
should stay static: pads and leads get an LFO on the filter, vibrato, an `auto` sweep or an \
arp, plus sends and sidechain against the kick. On `keys`, only `voice_mode poly` holds a chord: \
unison, octave and fifth stack their voices on one note, so a chord sent to them plays its last \
note alone. When something sounds wrong -- a noise, a click, a part you cannot place -- run \
`tatum_debug`: it renders every track, bus and send return apart and returns a report of clicks \
and parts that do not go quiet between notes, with the bar of each, plus the path of a PNG \
with every part's spectrogram stacked over the mix. Open that picture to see where it is. \
When the user names a record to sound like, you cannot hear it, and neither can you hear your \
render: ask for a WAV of it, measure it with `tatum_analyze`, and close in with `tatum_compare`, \
which says what differs and what in the file moves it. Never claim a likeness from a name alone. \
Those two measure a mix. For one sound of yours -- pings, bubbles, a drop, a bell, a pad -- render \
it alone and run `tatum_events`: it finds each event on no grid and reads it from the inside (attack, \
decay, the bend of its pitch, the Q of its partial, how much of it is its partial, what is left after \
it, echoes), measures what holds, and says what should not be in a render at all (aliasing, steps, \
zipper). It is for clean, isolated, tonal events: a part rendered solo, or a clean one-shot. It is \
not for reading one instrument inside a record's mix: there most of its figures are refused, and \
say why. With `against` it holds one solo render next to another and states the differences it \
measured, not their causes: read the difference, then look at the patch. Give it three events or \
more a side. Open the sheet it writes: the events of both, up close, on one scale.";

fn main() {
    let ctx = Ctx::from_env();
    let stdin = io::stdin();
    let stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle_message(&ctx, &msg),
            Err(e) => Some(error_response(Value::Null, -32700, &format!("parse error: {}", e))),
        };
        if let Some(resp) = response {
            let mut out = stdout.lock();
            let _ = writeln!(out, "{}", resp);
            let _ = out.flush();
        }
    }
}

/// The example songs as they were when the server was built: an installed
/// server has them without the repo. `SYNTH_EXAMPLES_DIR` reads a directory
/// instead.
const EMBEDDED_EXAMPLES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/examples.rs"));

/// Where to find examples and where to put renders.
struct Ctx {
    /// `None`: the examples compiled in.
    examples_dir: Option<PathBuf>,
    render_dir: PathBuf,
}

impl Ctx {
    fn from_env() -> Self {
        let examples_dir = std::env::var("SYNTH_EXAMPLES_DIR").ok().map(PathBuf::from);
        let render_dir = std::env::var("SYNTH_RENDER_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("tatum-renders"));
        Self { examples_dir, render_dir }
    }
}

/// Where a tool may write: `name`, inside the render directory. The server runs
/// with the user's permissions and whoever calls it is a model, so an output
/// is a name, not a path: nothing absolute and no `..` out of the directory.
fn in_render_dir(ctx: &Ctx, name: &str) -> Result<PathBuf, String> {
    let rel = Path::new(name);
    let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
    if name.is_empty() || !plain {
        return Err(format!(
            "output: a name inside the render directory ({}), like \"song.wav\" or \"drafts/v2.wav\"; absolute paths and '..' are not allowed",
            ctx.render_dir.display()
        ));
    }
    Ok(ctx.render_dir.join(rel))
}

// ── JSON-RPC plumbing ──

fn handle_message(ctx: &Ctx, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);

    // Notifications carry no id and get no response.
    let id = match id {
        Some(id) if !id.is_null() => id,
        _ => {
            if method == "notifications/initialized" || method.starts_with("notifications/") {
                return None;
            }
            return Some(error_response(Value::Null, -32600, "requests need an id"));
        }
    };

    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => call_tool(ctx, &params),
        "resources/list" => Ok(json!({ "resources": resource_list(ctx) })),
        "resources/read" => read_resource(ctx, &params),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        other => Err((-32601, format!("method not found: {}", other))),
    };

    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => error_response(id, code, &message),
    })
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn initialize(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
    let version =
        if PROTOCOL_VERSIONS.contains(&requested) { requested } else { PROTOCOL_VERSIONS[PROTOCOL_VERSIONS.len() - 1] };
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": { "listChanged": false },
            "resources": { "subscribe": false, "listChanged": false }
        },
        "serverInfo": { "name": "tatum-mcp", "version": env!("CARGO_PKG_VERSION"), "build": BUILD_STAMP },
        "instructions": match staleness() {
            Some(w) => format!("STALE SERVER: {}\n\n{}", w, INSTRUCTIONS),
            None => INSTRUCTIONS.to_string(),
        }
    })
}

// ── Tools ──

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "tatum_docs",
            "description": "The .synth language reference: globals, modules, patterns (ties, slides, chords, drum lanes), tracks, arpeggiator, scenes, automation, arrangement and livecoding semantics. Read this once before writing a song.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "tatum_params",
            "description": "Parameter registry. module = bass|fm|keys|beats gives every valid module parameter with range, default, option names and meaning; module = track gives the track options (level, pan, gate, sends, sidechain, arp, choke, out); module = fx gives every effect and graph node with its arguments and options. This is the only source of valid names.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "module": { "type": "string", "enum": ["bass", "fm", "keys", "beats", "track", "fx"], "description": "One module type, track for track options, or fx for effects and nodes. Omit for all modules." },
                    "format": { "type": "string", "enum": ["markdown", "json"], "description": "Default markdown." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "tatum_examples",
            "description": "Example songs. Without a name: the list of examples with their one-line description. With a name: the full .synth source, useful as a template for a genre.",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "Example name without extension, e.g. acid_arp" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "tatum_check",
            "description": "Parse and compile .synth source without rendering. Returns ok=true with a summary (tempo, bars, duration, counts) plus design warnings (static_pad, dry_mix, no_sidechain, single_scene, master_limiter, unused_*) with a hint each, or ok=false with every error, each carrying a line number and often a suggestion. Fix all errors before rendering; treat warnings as things a producer would fix.",
            "inputSchema": {
                "type": "object",
                "properties": { "source": { "type": "string", "description": "Full .synth source text" } },
                "required": ["source"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "tatum_render",
            "description": "Compile and render .synth source to a 16-bit stereo WAV file. Returns the file path plus a mix report: overall peak, RMS and clipped samples; per arrangement section the RMS, peak, dB, crest factor and low/mid/high energy balance; per track its peak, RMS and dB below the loudest track; and hints about limiting, buried or silent tracks and boxy midrange. Use it to check that builds rise, drops hit hardest, nothing clips, and every track is audible. For quick level checks pass bars (e.g. 8) to render only the start.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "Full .synth source text" },
                    "output": { "type": "string", "description": "File name for the WAV, inside the render directory (\"song.wav\", \"drafts/v2.wav\"); no absolute paths or '..'. Default: a name derived from the first comment line or 'song'." },
                    "bars": { "type": "integer", "minimum": 1, "maximum": MAX_RENDER_BARS, "description": "Render only the first N bars (default: the whole arrangement)." }
                },
                "required": ["source"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "tatum_debug",
            "description": "Take a song apart to find where a problem is. One render with every track, bus and send return kept apart, as each sits in the mix. Writes to a directory: sheet.png (every part's spectrogram stacked on one time axis over the mix, bar and section lines, clicks marked in cyan, parts that do not go quiet between notes marked in yellow), one PNG and WAV per part, report.txt. Also zoom.<part>.click.png / zoom.<part>.not-quiet.png: the worst moment of a part up close, 80 ms of wave (a click is a visible step) over half a second of spectrum. Returns the report: per part its peak and level, the clicks (sudden corners in the wave that are not a note starting) with the bar of the loudest and how many fall on a section change, the gaps where a track should have gone quiet and did not (hiss or a tone), the mix per section (each part's level against the loudest track, buried tracks, and pairs of parts level with each other on top of the same frequency range for most of a section, with the range and the sections; sheet.png has a matching crowded strip), parts with a lot of energy below 25 Hz (a note pitched too low, an FM ratio under 1) or, on tonal tracks, above 16 kHz (aliasing, clipping), and parts with DC. Open sheet.png with your image reader to look. Use solo/mute to isolate, bars to zoom in on a passage (the picture gets finer), dry to add each track before its insert chain.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "Full .synth source text" },
                    "solo": { "type": "array", "items": { "type": "string" }, "description": "Keep only these tracks (the kick still drives the sidechain)." },
                    "mute": { "type": "array", "items": { "type": "string" }, "description": "Take these tracks out." },
                    "bars": { "type": "string", "description": "\"16\" for the first 16 bars, \"17-24\" for bars 17 to 24. Default: the whole song." },
                    "dry": { "type": "boolean", "description": "Also keep each track before its insert chain." },
                    "output": { "type": "string", "description": "Directory to write into, inside the render directory (\"debug/take2\"); no absolute paths or '..'. Default: debug/<song name>." }
                },
                "required": ["source"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "tatum_analyze",
            "description": "Measure a reference track from a WAV file: tempo (and its span when it moves), key, the notes under 250 Hz, loudness and peak-to-loudness (density), stereo width above 250 Hz and under 150 Hz, the kick (the frequency it hits at, the note its sweep lands on, how long the sweep and the body take, how much click, and how much else fills its band), and the spectrum per octave against the whole. A track named as a reference is only a word to you: you cannot hear it. Ask the user for a WAV of it and measure it, so 'like that record' becomes numbers. Point from/to at a stretch where the kick plays alone (an intro) for the cleanest kick reading.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to a .wav file (8 to 384 kHz, PCM or float). A relative path is read from the render directory, so a tatum_render output can be named as it was written. An MP3 has to be converted first: ffmpeg -i song.mp3 song.wav." },
                    "from": { "type": "number", "minimum": 0, "description": "Start of the stretch to measure, in seconds." },
                    "to": { "type": "number", "minimum": 0, "description": "End of the stretch to measure, in seconds. At most 15 minutes are measured at once; for a longer file, pick a stretch." }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "tatum_compare",
            "description": "The tatum_analyze measures for a reference WAV and for a song (rendered from source) side by side, then what differs by enough to hear, each with what in the .synth file moves it: the kick's tail note in Hz for the `kick` node's note or `pitch_osc`'s end frequency, the sweep (the `kick` node's `body=`), how long it holds within 1 dB of its peak (`hold=`) and the body's decay, timed from the hit, the octave bands to take down or bring up, the density, the low end's width, the tempo. Loudness itself is not compared: the engine brings every song to -18 LUFS and a record is mastered louder; density (peak to loudness) is. Iterate: change what it names, compare again. solo a track (e.g. the drums) to compare one part against the reference's kick.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "reference": { "type": "string", "description": "Path to the reference .wav; a relative path is read from the render directory." },
                    "source": { "type": "string", "description": "Full .synth source text of your song." },
                    "from": { "type": "number", "minimum": 0, "description": "Start of the reference stretch, in seconds." },
                    "to": { "type": "number", "minimum": 0, "description": "End of the reference stretch, in seconds." },
                    "bars": { "type": "string", "description": "Stretch of the song: \"16\" for the first 16 bars, \"17-24\". Default: the whole song." },
                    "solo": { "type": "array", "items": { "type": "string" }, "description": "Keep only these tracks of the song." },
                    "mute": { "type": "array", "items": { "type": "string" }, "description": "Take these tracks of the song out." }
                },
                "required": ["reference", "source"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "tatum_events",
            "description": "For comparing clean, isolated, tonal events: one of our own sounds rendered solo (tatum_render with solo) against another render of it or a clean one-shot. NOT for reading one instrument inside a dense mix: over a bed, under other events or on noise most figures are refused, by design, and that is the tool working. Events on no grid (pings, bubbles, drops, struck notes) are found where a band jumps over its own floor, then each is read along its own partial: attack (10-90%) and how much sits above the partial in its first 5 ms (a click reads high), decay in dB/ms of its first stage and how exponential, a slower second stage under it with its level and rate, the decay of the whole sound with every partial together (what an FM bell still has), pitch at the start and end with the bend and its shape, the -3 dB width and Q, the partial against the rest of the event (clean reads high), 2nd and 3rd harmonics as lines, level over what was in its band before it and against the whole mix, left over right, side over mid and correlation, the energy left in its band 50-400 ms after it beyond its own decay, and echoes (interval, loss per repeat; a repeat has to be a quieter copy of its event, never the spacing of the notes, and repeats are not counted as events). THE ISOLATION GATE: a figure that needs its event alone is a number only when (1) the event stands 40 dB (50 for what is read 40 dB down) over what was sounding in its band before it, and 30 dB over the whole spectrum for what is read from the whole spectrum, (2) nothing else starts inside the stretch the figure is read over (the onset function is run again 12 dB under the event threshold, so a missed quieter strike still counts), and (3) a second reading of it on another sub-band or window agrees within its tolerance (else `unstable: X vs Y`). Otherwise it is `not measurable here` with the check that failed and the numbers (JSON `why` and `detail`), or a bound (`< -40 dB`, `> 172 Hz`; JSON `median: null` with `at_most`/`at_least`); never steer by a bound as if it were a value. With under 3 events, or `sustained`, also what holds: third-octave spectrum, the note or notes its partials fit, the partials of the steadiest stretch and how each one's level and pitch move, beats, flux, width per octave. Always: what should not be in a render -- partials folded back from above Nyquist, DC, steps in the wave, a modulation that moves in stairs, a tone left in the quiet -- each in dB under the signal. `against` measures a second WAV the same way (`path` is the reference, `against` is yours) and returns both side by side and lines for what differs. A line is given only when both sides are values (or a bound against a value that decides it) from 3 gated events or more each, each median outside the other file's middle half, the difference past both readings' tolerances and half as much again, and shown by the figure's second estimator where it has one (decay by rate and by fall time, Q by decay and by width): one or two events get a table and no lines, so render the note three times. THE LINES STATE MEASURED DIFFERENCES, NOT CAUSES: `B rings longer` is a measurement; whether that is an envelope, a resonance or a reverb is not in a WAV, so read the difference and then look at the patch. Writes a PNG sheet with events of each file up close on the same time and frequency scales, at two resolutions, and their median level and pitch curves: open it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to a .wav file (8 to 384 kHz); a relative path is read from the render directory. At most 2 minutes are read at once." },
                    "against": { "type": "string", "description": "A second .wav, measured the same way and held against the first." },
                    "from": { "type": "number", "minimum": 0, "description": "Start of the stretch of `path`, in seconds." },
                    "to": { "type": "number", "minimum": 0, "description": "End of the stretch of `path`, in seconds." },
                    "against_from": { "type": "number", "minimum": 0, "description": "Start of the stretch of `against`, in seconds." },
                    "against_to": { "type": "number", "minimum": 0, "description": "End of the stretch of `against`, in seconds." },
                    "band": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Look for events between these two frequencies in Hz. Default: where the onsets are." },
                    "threshold": { "type": "number", "description": "How far over its bin's floor an event has to stand, dB. Default 24; lower it for events deep in a mix." },
                    "sustained": { "type": "boolean", "description": "Measure what holds too, even when events are found." },
                    "json": { "type": "boolean", "description": "Return JSON instead of text." },
                    "sheet": { "type": "string", "description": "Where to write the PNG, inside the render directory (\"events/take2.png\"); no absolute paths or '..'. Default: events/<file name>.png." }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
    ]
}

fn call_tool(ctx: &Ctx, params: &Value) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let outcome = match name {
        "tatum_docs" => Ok(match staleness() {
            Some(w) => format!("> **STALE SERVER.** {}\n\n{}", w, DSL_DOC),
            None => DSL_DOC.to_string(),
        }),
        "tatum_params" => tool_params(&args),
        "tatum_examples" => tool_examples(ctx, &args),
        "tatum_check" => tool_check(&args),
        "tatum_render" => tool_render(ctx, &args),
        "tatum_debug" => tool_debug(ctx, &args),
        "tatum_analyze" => tool_analyze(ctx, &args),
        "tatum_compare" => tool_compare(ctx, &args),
        "tatum_events" => tool_events(ctx, &args),
        other => return Err((-32602, format!("unknown tool: {}", other))),
    };
    Ok(match outcome {
        Ok(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
        Err(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
    })
}

fn tool_params(args: &Value) -> Result<String, String> {
    if matches!(args.get("module").and_then(Value::as_str), Some("track")) {
        return Ok(match args.get("format").and_then(Value::as_str) {
            Some("json") => params::track_json(),
            _ => params::track_markdown(),
        });
    }
    if matches!(args.get("module").and_then(Value::as_str), Some("fx") | Some("nodes")) {
        return Ok(match args.get("format").and_then(Value::as_str) {
            Some("json") => tatum_core::nodes::json(),
            _ => tatum_core::nodes::markdown(),
        });
    }
    let kinds: Vec<ModuleKind> = match args.get("module").and_then(Value::as_str) {
        Some(m) => {
            vec![ModuleKind::from_str(m).ok_or_else(|| format!("unknown module '{}' (bass, fm, keys, beats)", m))?]
        }
        None => ModuleKind::ALL.to_vec(),
    };
    Ok(match args.get("format").and_then(Value::as_str) {
        Some("json") => params::json(&kinds),
        _ => params::markdown(&kinds),
    })
}

/// Every example as (name, source), sorted by name.
fn example_sources(ctx: &Ctx) -> Vec<(String, String)> {
    let Some(dir) = &ctx.examples_dir else {
        return EMBEDDED_EXAMPLES.iter().map(|(n, s)| (n.to_string(), s.to_string())).collect();
    };
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("synth") {
                continue;
            }
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
            if let Ok(source) = std::fs::read_to_string(&path) {
                out.push((name, source));
            }
        }
    }
    out.sort();
    out
}

fn list_examples(ctx: &Ctx) -> Vec<(String, String)> {
    example_sources(ctx)
        .into_iter()
        .map(|(name, source)| {
            // First comment line that has words in it (skips box-drawing banners).
            let first_line = source
                .lines()
                .take(8)
                .map(|l| {
                    l.trim_start_matches('#').trim().trim_matches(|c: char| !c.is_alphanumeric()).trim().to_string()
                })
                .find(|l| l.chars().filter(|c| c.is_alphabetic()).count() >= 4)
                .unwrap_or_default();
            (name, first_line)
        })
        .collect()
}

fn tool_examples(ctx: &Ctx, args: &Value) -> Result<String, String> {
    let examples = example_sources(ctx);
    match args.get("name").and_then(Value::as_str) {
        Some(name) => examples.iter().find(|(n, _)| n == name).map(|(_, s)| s.clone()).ok_or_else(|| {
            let names: Vec<&str> = examples.iter().map(|(n, _)| n.as_str()).collect();
            format!("no example '{}'. Available: {}", name, names.join(", "))
        }),
        None => {
            if examples.is_empty() {
                let dir = ctx.examples_dir.as_deref().map(|d| d.display().to_string()).unwrap_or_default();
                return Err(format!("no examples found in {} (SYNTH_EXAMPLES_DIR)", dir));
            }
            Ok(list_examples(ctx).iter().map(|(n, d)| format!("- {}: {}", n, d)).collect::<Vec<_>>().join("\n"))
        }
    }
}

/// Parse + compile, returning the compiled song or a JSON error report.
fn compile_source(source: &str) -> Result<compiler::CompiledSong, String> {
    let ast = dsl::parse(source).map_err(|errs| DslError::Parse(errs).to_json())?;
    compiler::compile(&ast).map_err(|errs| DslError::Compile(errs).to_json())
}

fn summary(song: &compiler::CompiledSong) -> Value {
    let bars: u32 = song.arrangement.iter().map(|(_, r)| *r).sum();
    let meter_beats = song.globals.meter.0 as f32;
    let duration = bars as f32 * meter_beats * 60.0 / song.globals.tempo;
    json!({
        "tempo": song.globals.tempo,
        "bars": bars,
        "duration_s": (duration * 10.0).round() / 10.0,
        "instruments": song.instruments.len(),
        "patterns": song.patterns.len(),
        "tracks": song.tracks.len(),
        "scenes": song.scenes.len(),
        "arrangement": song.arrangement.iter().map(|(si, r)| {
            json!({ "scene": song.scenes.get(*si).map(|s| s.name.as_str()).unwrap_or("?"), "bars": r })
        }).collect::<Vec<_>>()
    })
}

fn tool_check(args: &Value) -> Result<String, String> {
    let source = args.get("source").and_then(Value::as_str).ok_or("missing 'source'")?;
    match compile_source(source) {
        Ok(song) => {
            let warnings: Vec<Value> = dsl::parse(source)
                .map(|ast| lint::lint_song(&ast))
                .unwrap_or_default()
                .into_iter()
                .map(|l| json!({ "code": l.code, "message": l.message, "hint": l.hint }))
                .collect();
            Ok(serde_json::to_string_pretty(&json!({
                "ok": true,
                "stale_server": staleness(),
                "summary": summary(&song),
                "warnings": warnings
            }))
            .unwrap())
        }
        Err(err_json) => Err(match staleness() {
            Some(w) => format!("STALE SERVER: {}\n\n{}", w, pretty(&err_json)),
            None => pretty(&err_json),
        }),
    }
}

fn pretty(json_text: &str) -> String {
    serde_json::from_str::<Value>(json_text)
        .map(|v| serde_json::to_string_pretty(&v).unwrap())
        .unwrap_or_else(|_| json_text.to_string())
}

fn tool_debug(ctx: &Ctx, args: &Value) -> Result<String, String> {
    let source = args.get("source").and_then(Value::as_str).ok_or("missing 'source'")?;
    let names = |key: &str| -> Vec<String> {
        args.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default()
    };
    let isolation = tatum_debug::Isolation { solo: names("solo"), mute: names("mute") };
    let song = tatum_core::dsl::isolate::compile(source, &isolation).map_err(|e| pretty(&e.to_json()))?;
    short_enough(&song)?;
    let slug = slug_from_source(source);
    let dir = match args.get("output").and_then(Value::as_str) {
        Some(name) => in_render_dir(ctx, name)?,
        None => ctx.render_dir.join("debug").join(&slug),
    };
    let mut opts = tatum_debug::Options::new(dir);
    opts.gain = tatum_core::dsl::isolate::output_gain(source).map_err(|e| pretty(&e.to_json()))?;
    opts.dry = args.get("dry").and_then(Value::as_bool).unwrap_or(false);
    if let Some(b) = args.get("bars") {
        let text = b.as_str().map(String::from).or_else(|| b.as_u64().map(|n| n.to_string())).unwrap_or_default();
        let range = match text.split_once('-') {
            Some((a, b)) => a.trim().parse().ok().zip(b.trim().parse().ok()),
            None => text.trim().parse().ok().map(|n| (1, n)),
        };
        opts.bars = Some(
            range
                .filter(|(a, b): &(u32, u32)| *a >= 1 && b >= a)
                .ok_or("bars: a count (\"16\") or a range (\"17-24\")")?,
        );
    }
    let outcome = tatum_debug::run(song, &slug, &isolation, &opts)?;
    Ok(format!("{}\nsheet: {}\n", outcome.report, outcome.sheet.display()))
}

/// A reference WAV, measured. Reading is all the server does with the path:
/// it has to name a `.wav`, and what comes back is numbers, never the file.
/// A relative path is read from the render directory, where `tatum_render`
/// writes, so a render can be measured by the name it was given.
fn reference_profile(ctx: &Ctx, args: &Value, key: &str) -> Result<tatum_debug::reference::Profile, String> {
    let path = args.get(key).and_then(Value::as_str).ok_or(format!("missing '{key}'"))?;
    if !path.to_lowercase().ends_with(".wav") {
        return Err(format!("{key}: a path to a .wav file; convert other formats first (ffmpeg -i song.mp3 song.wav)"));
    }
    let seconds = |k: &str| args.get(k).and_then(Value::as_f64).map(|v| v as f32);
    let file = ctx.render_dir.join(path);
    let audio = tatum_debug::wav::read(&file)?;
    tatum_debug::reference::analyze(&audio, seconds("from"), seconds("to"))
}

fn tool_analyze(ctx: &Ctx, args: &Value) -> Result<String, String> {
    let profile = reference_profile(ctx, args, "path")?;
    let path = args.get("path").and_then(Value::as_str).unwrap_or_default();
    Ok(tatum_debug::reference::describe(&profile, path))
}

fn tool_compare(ctx: &Ctx, args: &Value) -> Result<String, String> {
    let reference = reference_profile(ctx, args, "reference")?;
    let source = args.get("source").and_then(Value::as_str).ok_or("missing 'source'")?;
    let names = |key: &str| -> Vec<String> {
        args.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default()
    };
    let isolation = tatum_debug::Isolation { solo: names("solo"), mute: names("mute") };
    let song = tatum_core::dsl::isolate::compile(source, &isolation).map_err(|e| pretty(&e.to_json()))?;
    short_enough(&song)?;
    let gain = tatum_core::dsl::isolate::output_gain(source).map_err(|e| pretty(&e.to_json()))?;
    let bars = match args.get("bars").and_then(Value::as_str) {
        None => None,
        Some(text) => Some(
            match text.split_once('-') {
                Some((a, b)) => a.trim().parse().ok().zip(b.trim().parse().ok()),
                None => text.trim().parse().ok().map(|n| (1, n)),
            }
            .filter(|(a, b): &(u32, u32)| *a >= 1 && b >= a)
            .ok_or("bars: a count (\"16\") or a range (\"17-24\")")?,
        ),
    };
    let (l, r) = tatum_debug::reference::render(song, gain, bars)?;
    if l.len() < SAMPLE_RATE as usize * 2 {
        return Err("the render is under two seconds; give `bars` more of the song".into());
    }
    let mine = tatum_debug::reference::measure(&l, &r).rendered_from(source);
    let ref_name = args.get("reference").and_then(Value::as_str).unwrap_or_default();
    Ok(tatum_debug::reference::compare(&reference, &mine, ref_name, &slug_from_source(source)))
}

/// The events of one WAV, or of two side by side, and the sheet that shows
/// them. Like `reference_profile`, it reads only `.wav` files and returns
/// numbers; the sheet is written inside the render directory.
fn tool_events(ctx: &Ctx, args: &Value) -> Result<String, String> {
    use tatum_debug::events;
    let mut opts = events::Options::default();
    if let Some(band) = args.get("band") {
        let ends: Vec<f32> =
            band.as_array().map(|a| a.iter().filter_map(Value::as_f64).map(|v| v as f32).collect()).unwrap_or_default();
        let [lo, hi] = ends.as_slice() else { return Err("band: two frequencies in Hz, low then high".into()) };
        opts.band = Some((*lo, *hi));
    }
    if let Some(t) = args.get("threshold").and_then(Value::as_f64) {
        opts.threshold_db = (t as f32).clamp(3.0, 80.0);
    }
    opts.sustained = args.get("sustained").and_then(Value::as_bool).unwrap_or(false);
    let seconds = |k: &str| args.get(k).and_then(Value::as_f64).map(|v| v as f32);
    let measure = |key: &str, from: &str, to: &str| -> Result<(String, events::Report), String> {
        let path = args.get(key).and_then(Value::as_str).ok_or(format!("missing '{key}'"))?;
        if !path.to_lowercase().ends_with(".wav") {
            return Err(format!(
                "{key}: a path to a .wav file; convert other formats first (ffmpeg -i song.mp3 song.wav)"
            ));
        }
        let audio = tatum_debug::wav::read(&ctx.render_dir.join(path))?;
        let report = events::analyze(&audio, seconds(from), seconds(to), &opts).map_err(|e| format!("{path}: {e}"))?;
        Ok((path.to_string(), report))
    };
    let (name_a, a) = measure("path", "from", "to")?;
    let b = match args.get("against") {
        Some(_) => Some(measure("against", "against_from", "against_to")?),
        None => None,
    };
    let stem = |p: &str| Path::new(p).file_stem().and_then(|s| s.to_str()).unwrap_or("events").to_string();
    let sheet = match args.get("sheet").and_then(Value::as_str) {
        Some(name) => in_render_dir(ctx, name)?,
        None => ctx.render_dir.join("events").join(match &b {
            Some((name_b, _)) => format!("{}_against_{}.png", stem(name_b), stem(&name_a)),
            None => format!("{}.png", stem(&name_a)),
        }),
    };
    let json = args.get("json").and_then(Value::as_bool).unwrap_or(false);
    let mut out = match (&b, json) {
        (Some((name_b, b)), false) => events::report::against(&a, b, &name_a, name_b),
        (Some((name_b, b)), true) => events::report::json_against(&a, b, &name_a, name_b),
        (None, false) => events::report::describe(&a, &name_a, opts.first),
        (None, true) => events::report::json(&a, &name_a),
    };
    if a.events.is_empty() && b.as_ref().is_none_or(|b| b.1.events.is_empty()) {
        return Ok(out);
    }
    // A sheet that cannot be written does not lose the report: it is said instead.
    let saved = match sheet.parent() {
        Some(dir) => std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display())),
        None => Ok(()),
    }
    .and_then(|()| events::draw::sheet(&a, &name_a, b.as_ref().map(|(n, r)| (r, n.as_str())), 6).save(&sheet));
    // JSON stays one document: the sheet's path, or why it was not
    // written, goes in as its last member.
    if json {
        let member = match saved {
            Ok(()) => format!(",\"sheet\":{}", Value::from(sheet.display().to_string())),
            Err(e) => format!(",\"sheet\":null,\"sheet_error\":{}", Value::from(e)),
        };
        if let Some(end) = out.rfind('}') {
            out.insert_str(end, &member);
        }
    } else {
        match saved {
            Ok(()) => out.push_str(&format!("sheet: {}\n", sheet.display())),
            Err(e) => out.push_str(&format!("sheet: not written ({e})\n")),
        }
    }
    Ok(out)
}

/// Refuse a song longer than `MAX_RENDER_MINUTES`, before rendering any of it.
fn short_enough(song: &tatum_core::dsl::compiler::CompiledSong) -> Result<(), String> {
    let mut bpm = song.globals.tempo;
    let seconds: f32 = song
        .arrangement
        .iter()
        .map(|(si, r)| {
            if let Some(t) = song.scenes.get(*si).and_then(|s| s.tempo) {
                bpm = t;
            }
            *r as f32 * song.globals.meter.0 as f32 * 60.0 / bpm
        })
        .sum();
    if seconds > MAX_RENDER_MINUTES * 60.0 {
        return Err(format!(
            "the song is {:.0} minutes long; the server renders up to {} minutes. Shorten the arrangement or raise the tempo.",
            seconds / 60.0, MAX_RENDER_MINUTES
        ));
    }
    Ok(())
}

fn tool_render(ctx: &Ctx, args: &Value) -> Result<String, String> {
    let source = args.get("source").and_then(Value::as_str).ok_or("missing 'source'")?;
    let song = compile_source(source).map_err(|e| pretty(&e))?;

    let sections: Vec<(String, u32)> = song
        .arrangement
        .iter()
        .map(|(si, r)| (song.scenes.get(*si).map(|s| s.name.clone()).unwrap_or_default(), *r))
        .collect();
    let total_bars: u32 = sections.iter().map(|(_, r)| *r).sum();
    if total_bars == 0 {
        return Err("nothing to render: the arrangement is empty (add `arrange { scene xN }`)".into());
    }
    short_enough(&song)?;
    let bars = args
        .get("bars")
        .and_then(Value::as_u64)
        .map(|b| b as u32)
        .unwrap_or(total_bars)
        .min(total_bars)
        .min(MAX_RENDER_BARS);
    let tempo = song.globals.tempo;
    let steps_per_bar = song.globals.meter.0 as usize * 4;

    let mut engine = SongEngine::normalized(song);
    engine.set_band_metering(true);
    engine.reset_meters();
    let mut listener = tatum_debug::Listener::new(&mut engine);
    let (l, r) = engine.render_each(bars, |e, bl, br| listener.feed(e, bl, br));
    let heard = listener.findings();
    // Per-track levels: post level and pan, before the master chain. Peak and
    // RMS both, because they rank differently: a sparse bass reads far below a
    // continuous drone on RMS while peaking higher, and trusting RMS alone once
    // sent me chasing the wrong track for three revisions.
    let mut track_report = Vec::new();
    let mut loudest_rms = 0.0f32;
    let mut loudest_peak = 0.0f32;
    for i in 0..engine.track_count() {
        loudest_rms = loudest_rms.max(engine.track_rms(i));
        loudest_peak = loudest_peak.max(engine.track_peak(i));
    }
    for i in 0..engine.track_count() {
        let (p, rr) = (engine.track_peak(i), engine.track_rms(i));
        let bands = engine.track_bands(i);
        track_report.push(json!({
            "track": engine.track_name(i),
            "peak": round3(p),
            "rms": round3(rr),
            "db": round1(20.0 * rr.max(1e-6).log10()),
            "vs_loudest_db": round1(20.0 * (rr.max(1e-6) / loudest_rms.max(1e-6)).log10()),
            "peak_vs_loudest_db": round1(20.0 * (p.max(1e-6) / loudest_peak.max(1e-6)).log10()),
            "crest": round1(analysis::crest(p, rr)),
            "band": engine.track_dominant_band(i).map(|b| BAND_NAMES[b]),
            "width_pct": round1(engine.track_width(i) * 200.0),
            "band_pct": { "sub": bands[0], "low": bands[1], "mid": bands[2], "harsh": bands[3], "air": bands[4] },
        }));
    }
    // Buses carry level too, and a track can meter fine on its own while the
    // bus chain it feeds swallows it before master.
    let bus_report: Vec<Value> = (0..engine.bus_count())
        .map(|i| {
            let (p, rr) = (engine.bus_peak(i), engine.bus_rms(i));
            json!({
                "bus": engine.bus_name(i),
                "peak": round3(p),
                "rms": round3(rr),
                "db": round1(20.0 * rr.max(1e-6).log10()),
                "crest": round1(analysis::crest(p, rr)),
            })
        })
        .collect();
    let bad = l.iter().chain(r.iter()).filter(|v| !v.is_finite()).count();
    if bad > 0 {
        return Err(format!(
            "render produced {} non-finite samples: an effect is unstable. Check reverb sizes, delay/phaser feedback and compressor makeup, then re-render.",
            bad
        ));
    }

    // Output path
    let output = match args.get("output").and_then(Value::as_str) {
        Some(name) => in_render_dir(ctx, name)?,
        None => ctx.render_dir.join(format!("{}.wav", slug_from_source(source))),
    };
    if output.extension().and_then(|e| e.to_str()) != Some("wav") {
        return Err(format!("output: a .wav file name, not {}", output.display()));
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
    }
    std::fs::write(&output, tatum_core::wav::encode_stereo_16(&l, &r, SAMPLE_RATE as u32))
        .map_err(|e| format!("cannot write {}: {}", output.display(), e))?;

    // Loudness report per section
    let samples_per_bar = (SAMPLE_RATE * 60.0 / tempo / 4.0 * steps_per_bar as f32) as usize;
    let mut report = Vec::new();
    let mut at_ceiling_sections: Vec<String> = Vec::new();
    let mut bar_cursor = 0u32;
    for (name, count) in &sections {
        if bar_cursor >= bars {
            break;
        }
        let count = (*count).min(bars - bar_cursor);
        let a = (bar_cursor as usize * samples_per_bar).min(l.len());
        let b = ((bar_cursor + count) as usize * samples_per_bar).min(l.len());
        let (rms, peak) = stats(&l[a..b], &r[a..b]);
        let at_ceiling = peak >= LIMITER_CEILING - 0.005;
        if at_ceiling {
            at_ceiling_sections.push(name.clone());
        }
        let [sub, lo, mid, harsh, air] = balance(&l[a..b], &r[a..b]);
        report.push(json!({
            "scene": name, "bars": count,
            "rms": round3(rms), "peak": round3(peak),
            "db": round1(20.0 * rms.max(1e-6).log10()),
            "crest": round1(peak / rms.max(1e-6)),
            "balance_pct": { "sub": sub, "low": lo, "mid": mid, "harsh": harsh, "air": air },
            "at_limiter_ceiling": at_ceiling
        }));
        bar_cursor += count;
    }
    let (rms, peak) = stats(&l, &r);
    let clipped = l.iter().chain(r.iter()).filter(|s| s.abs() >= 0.999).count();
    let mut hints: Vec<String> = Vec::new();
    if !at_ceiling_sections.is_empty() {
        hints.push(format!(
            "peak sits at the output limiter's ceiling in: {}. The engine brings every song to {} LUFS, and these sections have peaks too tall for that loudness, so the limiter is flattening them. Tame what spikes (a kick level, a resonant squelch, a compressor on the one track) rather than the whole mix.",
            at_ceiling_sections.join(", "), tatum_core::output::TARGET_LUFS
        ));
    }
    // Tracks buried more than 30 dB under the loudest are effectively inaudible;
    // a chain that silently reroutes or a missing make-up gain looks like this.
    let buried: Vec<String> = track_report
        .iter()
        .filter(|t| t["vs_loudest_db"].as_f64().unwrap_or(0.0) < -30.0 && t["rms"].as_f64().unwrap_or(0.0) > 0.0)
        .map(|t| t["track"].as_str().unwrap_or("").to_string())
        .collect();
    if !buried.is_empty() {
        hints.push(format!(
            "more than 30 dB below the loudest track, so effectively inaudible: {}. Raise their level, add gain() in their chain, or check that the chain reaches master.",
            buried.join(", ")
        ));
    }
    let silent: Vec<String> = track_report
        .iter()
        .filter(|t| t["rms"].as_f64().unwrap_or(1.0) <= 0.0)
        .map(|t| t["track"].as_str().unwrap_or("").to_string())
        .collect();
    if !silent.is_empty() {
        hints.push(format!(
            "silent for the whole render: {}. They play in no scene, or their pattern is all rests.",
            silent.join(", ")
        ));
    }
    if let Some(w) = report.iter().find(|s| s["balance_pct"]["mid"].as_f64().unwrap_or(0.0) >= 70.0) {
        hints.push(format!(
            "scene '{}' is {}% midrange (250 Hz-2 kHz): it will sound boxy and small. Give the bass room below 250 Hz and let something live above 5 kHz.",
            w["scene"].as_str().unwrap_or(""), w["balance_pct"]["mid"]
        ));
    }
    if let Some(w) = report.iter().find(|s| s["balance_pct"]["harsh"].as_f64().unwrap_or(0.0) >= 20.0) {
        hints.push(format!(
            "scene '{}' puts {}% of its energy in 2-5 kHz, where the ear is most sensitive: it will sound fatiguing. Usual causes are distortion with no filter after it, bright hats, or a negative master tilt (a positive `tilt` is the darker one).",
            w["scene"].as_str().unwrap_or(""), w["balance_pct"]["harsh"]
        ));
    }
    if let Some(w) = report.iter().find(|s| {
        s["balance_pct"]["low"].as_f64().unwrap_or(100.0) + s["balance_pct"]["sub"].as_f64().unwrap_or(0.0) <= 15.0
    }) {
        hints.push(format!(
            "scene '{}' has only {}% of its energy below 250 Hz: it will sound thin. Heavy distortion trades a fundamental for harmonics, so a distorted bass usually needs a clean sub layer under it.",
            w["scene"].as_str().unwrap_or(""), w["balance_pct"]["low"]
        ));
    }
    // Two tracks whose energy sits in the same band, at similar level, mask each
    // other. It took a lot of listening to work out that the kick was fighting
    // the drone; the numbers were there the whole time.
    let loudest_db = track_report.iter().filter_map(|t| t["db"].as_f64()).fold(f64::MIN, f64::max);
    let mut masking: Vec<(f64, String)> = Vec::new();
    for i in 0..track_report.len() {
        for j in (i + 1)..track_report.len() {
            let (a, b) = (&track_report[i], &track_report[j]);
            if a["band"] != b["band"] || a["band"].is_null() {
                continue;
            }
            let (da, db_) = (a["db"].as_f64().unwrap_or(-99.0), b["db"].as_f64().unwrap_or(-99.0));
            // Two quiet tracks sharing a band mask nothing anyone can hear.
            if da < loudest_db - 12.0 || db_ < loudest_db - 12.0 {
                continue;
            }
            let apart = (da - db_).abs();
            if apart > 6.0 {
                continue;
            }
            masking.push((
                apart,
                format!(
                    "{} and {} are {:.0} dB apart in {}",
                    a["track"].as_str().unwrap_or(""),
                    b["track"].as_str().unwrap_or(""),
                    apart,
                    a["band"].as_str().unwrap_or("")
                ),
            ));
        }
    }
    masking.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
    if !masking.is_empty() {
        let worst: Vec<String> = masking.iter().take(3).map(|(_, m)| m.clone()).collect();
        let more = if masking.len() > 3 { format!(" (and {} more pairs)", masking.len() - 3) } else { String::new() };
        hints.push(format!(
            "masking: {}{}. Carve one of each pair out of the other's band with eq() or a filter, or move them apart in level.",
            worst.join("; "), more
        ));
    }

    // What the master chain does to the dynamics. Raising the master gain used
    // to look like a free win: the peak barely moved because the limiter caught
    // it, and the punch quietly went with it.
    let (in_peak, in_rms) = engine.master_input_peak_rms();
    let crest_in = analysis::crest(in_peak, in_rms);
    let crest_out = analysis::crest(peak, rms);
    let crest_loss = if crest_in > 0.0 { 20.0 * (crest_out / crest_in).log10() } else { 0.0 };
    if crest_loss < -3.0 {
        hints.push(format!(
            "the master chain and the output limiter removed {:.1} dB of crest factor ({:.1} in, {:.1} out): they are eating the transients. Loudness is not the master chain's job, the engine levels every song; lower the compressor makeup or the ratio.",
            -crest_loss, crest_in, crest_out
        ));
    }

    let buried_buses: Vec<String> = bus_report
        .iter()
        .filter(|b| b["rms"].as_f64().unwrap_or(1.0) <= 0.0)
        .map(|b| b["bus"].as_str().unwrap_or("").to_string())
        .collect();
    if !buried_buses.is_empty() {
        hints.push(format!(
            "no signal reached these buses: {}. Check that a track routes into them.",
            buried_buses.join(", ")
        ));
    }

    // Two instruments in the same place in the stereo field cannot be told
    // apart, however well they are balanced. Twenty-one of the twenty-five
    // songs in this repo measured under 2% wide before anything reported it.
    // Above 250 Hz, because the low end is mono on purpose in most genres and
    // it carries most of the energy: a techno mix with a hard-panned pad still
    // reads 1% wide on the plain figure.
    let mix_width = analysis::stereo_width_above(&l, &r, 250.0, SAMPLE_RATE) * 200.0;
    let centred: Vec<String> = track_report
        .iter()
        .filter(|t| {
            t["width_pct"].as_f64().unwrap_or(0.0) < 4.0 && t["db"].as_f64().unwrap_or(-99.0) > loudest_db - 18.0
        })
        .map(|t| t["track"].as_str().unwrap_or("").to_string())
        .collect();
    if mix_width < 12.0 {
        hints.push(format!(
            "above 250 Hz the mix is only {:.0}% wide, so the instruments sit on top of each other. {} are within a few degrees of centre. Pan them apart, or give them autopan(), chorus or a stereo send. The kick and the sub should stay where they are.",
            mix_width,
            if centred.len() > 4 {
                format!("{} and {} others", centred[..3].join(", "), centred.len() - 3)
            } else if centred.is_empty() {
                String::from("Most tracks")
            } else {
                centred.join(", ")
            }
        ));
    }

    // Heavy on speakers and thin on headphones at the same time is 60-250 Hz
    // too loud against under 60 Hz too quiet. One "low" bucket could not say it.
    if let Some(w) = report.iter().find(|s| {
        let sub = s["balance_pct"]["sub"].as_f64().unwrap_or(0.0);
        let low = s["balance_pct"]["low"].as_f64().unwrap_or(0.0);
        low > 35.0 && sub < low / 4.0
    }) {
        hints.push(format!(
            "scene '{}' has {}% of its energy in 60-250 Hz against {}% below 60: that is the range speakers exaggerate and headphones do not, so it will sound like mud on speakers and thin on headphones at once. Move the weight down with a sub layer, or take 60-250 Hz out of whatever is filling it.",
            w["scene"].as_str().unwrap_or(""), w["balance_pct"]["low"], w["balance_pct"]["sub"]
        ));
    }

    if !heard.is_empty() {
        hints.push(format!(
            "heard in the render: {}. Run `tatum_debug` to see each one up close, with every part on its own.",
            heard.join("; ")
        ));
    }
    let hint = if hints.is_empty() { Value::Null } else { json!(hints.join(" | ")) };

    Ok(serde_json::to_string_pretty(&json!({
        "ok": true,
        "path": output.display().to_string(),
        "bars": bars,
        "duration_s": round1(l.len() as f32 / SAMPLE_RATE),
        "peak": round3(peak),
        "rms": round3(rms),
        "clipped_samples": clipped,
        "output_gain_db": round1(20.0 * engine.output_gain().max(1e-6).log10()),
        "master": {
            "peak_in": round3(in_peak),
            "rms_in": round3(in_rms),
            "crest_in": round1(crest_in),
            "crest_out": round1(crest_out),
            "crest_change_db": round1(crest_loss),
        },
        "stereo_width_above_250hz_pct": round1(mix_width),
        "heard": heard,
        "sections": report,
        "tracks": track_report,
        "buses": bus_report,
        "hint": hint
    }))
    .unwrap())
}

fn stats(l: &[f32], r: &[f32]) -> (f32, f32) {
    let (peak, rms) = analysis::peak_rms(l, r);
    (rms, peak)
}

/// Band split of a stereo slice, in percent, via the engine's calibrated meter.
fn balance(l: &[f32], r: &[f32]) -> [f32; 5] {
    let mut m = analysis::BandMeter::new(SAMPLE_RATE);
    for (a, b) in l.iter().zip(r) {
        m.push_stereo(*a, *b);
    }
    m.percentages()
}

fn round3(v: f32) -> f64 {
    ((v as f64) * 1000.0).round() / 1000.0
}
fn round1(v: f32) -> f64 {
    ((v as f64) * 10.0).round() / 10.0
}

/// File name from the first `# Title` comment, else "song".
fn slug_from_source(source: &str) -> String {
    let title = source.lines().next().unwrap_or("").trim_start_matches('#').trim();
    let title = title.split(['—', '-', ':']).next().unwrap_or("").trim();
    let slug: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    if slug.is_empty() {
        "song".into()
    } else {
        slug
    }
}

// ── Resources ──

fn resource_list(ctx: &Ctx) -> Vec<Value> {
    let mut out = vec![
        json!({ "uri": "tatum://docs/dsl", "name": "DSL reference", "mimeType": "text/markdown", "description": "The .synth language reference" }),
        json!({ "uri": "tatum://docs/params", "name": "Parameter registry", "mimeType": "text/markdown", "description": "Every module parameter with range, default and meaning" }),
    ];
    for (name, desc) in list_examples(ctx) {
        out.push(json!({ "uri": format!("tatum://examples/{}", name), "name": name, "mimeType": "text/plain", "description": desc }));
    }
    out
}

fn read_resource(ctx: &Ctx, params: &Value) -> Result<Value, (i64, String)> {
    let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
    let (mime, text) = match uri {
        "tatum://docs/dsl" => ("text/markdown", DSL_DOC.to_string()),
        "tatum://docs/params" => (
            "text/markdown",
            params::markdown(&ModuleKind::ALL) + &params::track_markdown() + &tatum_core::nodes::markdown(),
        ),
        _ => match uri.strip_prefix("tatum://examples/") {
            Some(name) => ("text/plain", tool_examples(ctx, &json!({ "name": name })).map_err(|e| (-32002, e))?),
            None => return Err((-32002, format!("unknown resource: {}", uri))),
        },
    };
    Ok(json!({ "contents": [{ "uri": uri, "mimeType": mime, "text": text }] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx { examples_dir: None, render_dir: std::env::temp_dir().join("tatum-mcp-tests") }
    }

    fn example(name: &str) -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples").join(format!("{}.synth", name)),
        )
        .unwrap()
    }

    fn call(ctx: &Ctx, msg: Value) -> Value {
        handle_message(ctx, &msg).expect("response")
    }

    #[test]
    fn initialize_and_list_tools() {
        let c = ctx();
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }),
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "tatum-mcp");
        let r = call(&c, json!({ "jsonrpc": "2.0", "id": "x", "method": "tools/list" }));
        let names: Vec<&str> =
            r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            vec![
                "tatum_docs",
                "tatum_params",
                "tatum_examples",
                "tatum_check",
                "tatum_render",
                "tatum_debug",
                "tatum_analyze",
                "tatum_compare",
                "tatum_events"
            ]
        );
        assert_eq!(r["id"], "x");
    }

    #[test]
    fn notifications_get_no_response() {
        let c = ctx();
        assert!(handle_message(&c, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
    }

    #[test]
    fn unknown_method_is_an_error() {
        let c = ctx();
        let r = call(&c, json!({ "jsonrpc": "2.0", "id": 2, "method": "nope" }));
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn check_reports_errors_with_lines() {
        let c = ctx();
        let src = "tempo 120\nmodule bass b { cutof 0.3 }\n";
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "tatum_check", "arguments": { "source": src } } }),
        );
        assert_eq!(r["result"]["isError"], true);
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Did you mean 'cutoff'"), "{}", text);
        assert!(text.contains("\"line\": 2"), "{}", text);
    }

    #[test]
    fn check_and_render_an_example() {
        let c = ctx();
        let src = example("acid_arp");
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "tatum_check", "arguments": { "source": src } } }),
        );
        assert_eq!(r["result"]["isError"], false, "{}", r);
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        let v: Value = serde_json::from_str(text).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["summary"]["bars"], 12);

        let out = c.render_dir.join("acid_arp_test.wav");
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "tatum_render", "arguments": { "source": src, "output": "acid_arp_test.wav", "bars": 4 } } }),
        );
        assert_eq!(r["result"]["isError"], false, "{}", r);
        let v: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(v["bars"], 4);
        assert!(v["peak"].as_f64().unwrap() > 0.01);
        let sections = v["sections"].as_array().unwrap();
        assert_eq!(sections[0]["scene"], "intro");
        assert_eq!(sections[0]["bars"], 2);
        assert_eq!(sections[1]["scene"], "groove");
        assert!(out.exists());
    }

    #[test]
    fn a_render_measured_as_a_reference_compares_with_its_song() {
        let c = ctx();
        // Eight bars, so the test renders seconds and not a whole song.
        let src = "tempo 124\nscale A minor\nmodule beats kit { kick_decay 40% }\n\
                   module bass sub { cutoff 300hz decay 200ms }\n\
                   pattern four { kick: X - - - X - - - X - - - X - - - }\n\
                   pattern line { - - A1 - - - A1 - - - C2 - - - A1 - }\n\
                   track drums { play four using kit }\ntrack bass { play line using sub level 0.5 }\n\
                   scene a { track drums { play four using kit } track bass { play line using sub } }\n\
                   arrange { a x8 }\n";
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 20, "method": "tools/call", "params": { "name": "tatum_render", "arguments": { "source": src, "output": "reference_test.wav" } } }),
        );
        assert_eq!(r["result"]["isError"], false, "{}", r);
        // A relative path is read where the render was written.
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 21, "method": "tools/call", "params": { "name": "tatum_analyze", "arguments": { "path": "reference_test.wav" } } }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(r["result"]["isError"], false, "{text}");
        assert!(text.contains("124.0 BPM"), "{text}");
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 22, "method": "tools/call", "params": { "name": "tatum_compare", "arguments": { "reference": c.render_dir.join("reference_test.wav").to_str().unwrap(), "source": src } } }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(r["result"]["isError"], false, "{text}");
        assert!(text.contains("nothing differs"), "{text}");

        // Only a WAV is read.
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 23, "method": "tools/call", "params": { "name": "tatum_analyze", "arguments": { "path": "/etc/passwd" } } }),
        );
        assert_eq!(r["result"]["isError"], true);
    }

    #[test]
    fn the_events_of_a_render_are_read_and_held_against_another() {
        let c = ctx();
        // Hats on no grid worth the name, alone: events to find.
        let src = "tempo 120\nmodule beats kit { }\n\
                   pattern hits { hat: X - - X - - - X - X - - - - X - }\n\
                   track drums { play hits using kit }\n\
                   scene a { track drums { play hits using kit } }\narrange { a x4 }\n";
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 30, "method": "tools/call", "params": { "name": "tatum_render", "arguments": { "source": src, "output": "events_test.wav" } } }),
        );
        assert_eq!(r["result"]["isError"], false, "{}", r);
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 31, "method": "tools/call", "params": { "name": "tatum_events", "arguments": { "path": "events_test.wav", "sheet": "events_test/one.png" } } }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(r["result"]["isError"], false, "{text}");
        assert!(text.contains("attack 10-90%") && text.contains("clean"), "{text}");
        assert!(c.render_dir.join("events_test/one.png").exists(), "{text}");
        // Against itself nothing differs, and the JSON is JSON.
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 32, "method": "tools/call", "params": { "name": "tatum_events", "arguments": { "path": "events_test.wav", "against": "events_test.wav", "sheet": "events_test/two.png" } } }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("nothing differs by enough to matter"), "{text}");
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 33, "method": "tools/call", "params": { "name": "tatum_events", "arguments": { "path": "events_test.wav", "against": "events_test.wav", "json": true, "sheet": "events_test/three.png" } } }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        let v: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"));
        assert!(v["a"]["events"].as_array().unwrap().len() >= 8, "{text}");
        assert_eq!(v["advice"].as_array().unwrap().len(), 0, "{text}");
        assert!(v["rows"].as_array().unwrap().iter().all(|r| r["flagged"] == false));
        // In JSON the sheet's path is a member of the document.
        assert!(v["sheet"].as_str().is_some_and(|p| p.ends_with("events_test/three.png")), "{text}");
        assert!(c.render_dir.join("events_test/three.png").exists());
        // Only a WAV is read, and the sheet stays inside the render directory.
        for args in [
            json!({ "path": "/etc/passwd" }),
            json!({ "path": "events_test.wav", "sheet": "../out.png" }),
            json!({ "path": "events_test.wav", "band": [900] }),
        ] {
            let r = call(
                &c,
                json!({ "jsonrpc": "2.0", "id": 34, "method": "tools/call", "params": { "name": "tatum_events", "arguments": args } }),
            );
            assert_eq!(r["result"]["isError"], true, "{}", r);
        }
    }

    #[test]
    fn tools_write_only_inside_the_render_directory() {
        let c = ctx();
        let src = example("acid_arp");
        let outside = std::env::temp_dir().join("tatum-mcp-escape.wav");
        let _ = std::fs::remove_file(&outside);
        for (tool, output) in [
            ("tatum_render", outside.to_str().unwrap()),
            ("tatum_render", "../tatum-mcp-escape.wav"),
            ("tatum_render", "drafts/../../tatum-mcp-escape.wav"),
            ("tatum_render", "song.txt"),
            ("tatum_render", ""),
            ("tatum_debug", std::env::temp_dir().to_str().unwrap()),
            ("tatum_debug", "../escape"),
        ] {
            let r = call(
                &c,
                json!({ "jsonrpc": "2.0", "id": 12, "method": "tools/call", "params": { "name": tool,
                "arguments": { "source": src, "output": output, "bars": 1 } } }),
            );
            assert_eq!(r["result"]["isError"], true, "{} wrote to {:?}: {}", tool, output, r);
            assert!(r["result"]["content"][0]["text"].as_str().unwrap().starts_with("output:"), "{}", r);
        }
        assert!(!outside.exists());
        assert!(!std::env::temp_dir().join("escape").exists());

        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 13, "method": "tools/call", "params": { "name": "tatum_render",
            "arguments": { "source": src, "output": "drafts/v2.wav", "bars": 1 } } }),
        );
        assert_eq!(r["result"]["isError"], false, "{}", r);
        assert!(c.render_dir.join("drafts/v2.wav").exists());
    }

    #[test]
    fn a_song_too_long_to_hold_is_refused_before_rendering() {
        let c = ctx();
        let src = "tempo 20\nmeter 16/4\nmodule bass b { cutoff 1khz }\npattern p { 1.1 - - - }\ntrack t { play p using b out > master }\nscene a { track t { play p using b } }\narrange { a x512 }\n";
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 14, "method": "tools/call", "params": { "name": "tatum_render",
            "arguments": { "source": src, "bars": 1 } } }),
        );
        assert_eq!(r["result"]["isError"], true, "{}", r);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("minutes long"), "{}", r);
    }

    #[test]
    fn debug_takes_an_example_apart() {
        let c = ctx();
        let src = example("acid_arp");
        let dir = c.render_dir.join("debug_test");
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": { "name": "tatum_debug",
            "arguments": { "source": src, "output": "debug_test", "bars": "3-4", "mute": ["drums"] } } }),
        );
        assert_eq!(r["result"]["isError"], false, "{}", r);
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("bars 3-4 of 12") && text.contains("muted: drums"), "{}", text);
        assert!(text.contains("silent, left out: drums"), "{}", text);
        assert!(text.contains("levels by section") && text.contains("in each other's way"), "{}", text);
        assert!(dir.join("sheet.png").exists() && dir.join("mix.wav").exists());

        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 11, "method": "tools/call", "params": { "name": "tatum_debug",
            "arguments": { "source": src, "solo": ["nope"] } } }),
        );
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("no track named nope"));
    }

    #[test]
    fn examples_and_resources() {
        let c = ctx();
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": { "name": "tatum_examples", "arguments": {} } }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("- acid_arp:"), "{}", text);
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 7, "method": "resources/read", "params": { "uri": "tatum://examples/acid_arp" } }),
        );
        assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("tempo 126"));
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 8, "method": "resources/read", "params": { "uri": "tatum://docs/params" } }),
        );
        assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("| `cutoff` |"));
        let r = call(
            &c,
            json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "tatum_examples", "arguments": { "name": "../secret" } } }),
        );
        assert_eq!(r["result"]["isError"], true);
    }

    #[test]
    fn the_compiled_in_examples_are_the_repo_examples() {
        let embedded = example_sources(&ctx());
        let on_disk = example_sources(&Ctx {
            examples_dir: Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples")),
            ..ctx()
        });
        assert!(embedded.len() > 10);
        assert_eq!(embedded, on_disk);
    }

    #[test]
    fn slug() {
        assert_eq!(slug_from_source("# Acid Arp — a showcase\ntempo 1"), "acid_arp");
        assert_eq!(slug_from_source("tempo 120"), "tempo_120");
        assert_eq!(slug_from_source(""), "song");
    }
}
