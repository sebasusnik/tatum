# Shorter `.synth`: less to write, same score

> Written 2026-12-31 against `200154e`, before the work. Steps 1 to 5 are built;
> [what changed on the way](#what-changed-on-the-way) says where they differ from
> the text, and `docs/DSL.md` is the reference. Step 6 is not started. The web
> parts were read on `superficie/0-base` (#112), which was not on `main` then.
> **Checked** means run against the compiler or measured on the songs in
> `examples/`, as they were. Line savings are counted by script on five songs,
> not on the whole corpus.

## Summary

1. `scene { extends other }` parses today and does nothing, silently. Fix it first.
2. Let a scene track leave out `play` and `using`, as it already can `pan` and `level`.
3. Let a track hold its notes: `play { ... }`. Default the instrument.
4. Add `{ ... }*N` to repeat a group of steps.
5. Add `play riff on F#2 D2 B1 C#2`: one line of music moved along a progression.
6. The playground already exists as `compose`. Make it the way into a song.

Every step is additive. What it touches is the parser, the compiler and, for
some steps, the tools that rewrite files. The audio thread does not change.

## What changed on the way

- **Everything is written out at the end of parsing**
  (`core/src/dsl/parser/resolve.rs`). The compiler, the lints, the live diff and
  the audio thread see the long form and nothing else.
- `scene drop extends verse { ... }` works as well as `extends` inside the braces,
  and takes an inherited track's `play` as well as its options.
- The default instrument has a design warning, `default_instrument`, that names
  the one chosen when there is no module called as the track.
- `_-5` goes down as `_+12` goes up, and a `_` can sit in `[_ _+7]` and `<_ _+12>`
  when what fills it is a note.
- A pad cannot give an `on`; a pattern with a `_` on a pad is an error.
- A pattern whose closing brace was missing used to be read as an empty scene, with
  `check` saying OK. It came up while testing groups and is an error now.
- **Not done:** the `check` hint for scene options that repeat what they would
  inherit. The songs that exist were left as they are.
- `examples/short_form.synth` is a whole song in the short form.

## Where the lines go

Checked: `neon_arterial` is 831 lines, of which 259 are comments or blank. The
572 lines of code split like this:

| patterns | modules | tracks | scenes | the rest |
|---|---|---|---|---|
| 183 | 127 | 121 | 102 | 39 |

So no single change makes a produced song short. A short song is already
possible: three lines compile and render.

```
module beats kit {}
pattern beat { kick: X - - - X - - - }
track drums { play beat using kit }
```

## What Strudel has that this does not

- A sound with no instrument declared.
- Notes written where they are played.
- Nesting, and repeating a group ([mini-notation](https://strudel.cc/learn/mini-notation)).
- One pattern applied over a changing harmony.

One trap for newcomers: `<a b c>` alternates per cycle in Strudel. Here it plays
all three inside one step. Do not change it, but say so in the docs.

## 1. `extends`: fix a silent no-op

The parser stores it (`core/src/dsl/parser/blocks.rs:1357`) and nothing reads it.
Checked by rendering:

- A scene with `extends verse` is byte-identical to the same scene without it.
- `extends nosuchscene` passes `check` without a word.

Two ways out: make it an error, or make it work. Proposed rules:

- The scene starts with the parent's tracks. A track it names is merged with
  the parent's, as `merge_track` does for redefinitions.
- The parent must be defined earlier. That rules out cycles.
- `level 0` takes an inherited track out. It is already a mute.
- `auto` lanes, `tempo` and overrides are not inherited: they belong to one scene.

```
scene drop {
  extends verse
  track drums { play dr_drop }
  track pad   { level 0 }
}
```

Track lines needed in scenes, computed by script:

| song | today | with `extends` | fewer |
|---|---|---|---|
| `dark_techno` | 75 | 39 | 48% |
| `hitech_psy` | 125 | 84 | 33% |
| `warp_drive` | 67 | 54 | 20% |
| `neon_arterial` | 44 | 43 | 3% |
| `detroit` | 30 | 30 | 0% |

It pays off where scenes add and remove layers. In `neon_arterial` and
`detroit` almost every scene rebalances the levels, so it saves nothing there.

## 2. Scene tracks inherit `play` and `using`

Scene tracks already inherit `level`, `pan`, `gate`, `velocity`, sends, arp and
chain (`core/src/dsl/compiler/track.rs`). Leaving out `using` is an error today,
so allowing it breaks no file.

The songs also restate values they would inherit. Checked: removing them left
all five renders byte-identical.

| song | options in scenes | redundant |
|---|---|---|
| `hitech_psy` | 57 | 57 |
| `dark_techno` | 41 | 38 |
| `neon_arterial` | 90 | 36 |
| `warp_drive` | 32 | 31 |
| `detroit` | 58 | 17 |

This shortens lines, not files. A `check` hint could point them out.

## 3. Notes inside the track

```
track drums { play { kick: X - - - X - - - } }
track bass  { play { 1.2 - 5.2 - } using low level 0.3 }
```

- **`play { ... }`, not bare notes in the track.** The braces say where the notes
  end and the options start.
- **The hidden pattern takes the track's name**, in a namespace a file cannot
  write. Not `_p1`, `_p2`: a live swap matches tracks and instruments by name
  (`inherit_map`, `core/src/live.rs:2275`). With counters, a line inserted above
  renames everything below it, and those tracks lose their held notes and their
  place in the pattern.
- **Default instrument**, when there is no `using`: the module with the track's
  name; otherwise `beats` for drum lanes and `keys` for notes. `keys` is `poly`
  by default, so it holds chords. `check` should name the one it chose.
- **No bare top-level lanes** (`kick: X - - -` outside any track). They save one
  word and leave no track to mute, name or edit.

**Risk:** `cli/src/tui/edit.rs` rewrites the `play` clause from pattern names.
Given an inline pattern, it could replace the notes with a generated name. It
must refuse or keep the braces, and needs a test before this ships.

## 4. Repeat a group: `{ ... }*N`

```
pattern bass { {C2 - D2 -}*3 E2 - D2 - }
```

Braces, not parentheses: `C2 (` already opens that note's locks, so
`C2 (D2 -)*2` reads as a broken lock. Checked: `{` inside a pattern is an error
today, so it is free. Same rule on drum lanes. Expand it in the parser and cap
the total steps.

It would help `hitech_psy` most, where 40 of 184 pattern rows repeat an earlier
row of the same pattern exactly.

## 5. One riff, many chords: `on`

```
pattern riff  { _:0.90 - _:0.65 - _+12:0.75 - _:0.65 - }
pattern pulse { _:0.72 .. - - _:0.50 .. - - }

track bass  { play riff  on F#2 D2 B1 C#2 using low }
track brass { play pulse on Dmaj9 Gmaj7 C#7 F#m9 using brass }
```

- `_` is a hole. `_+12` is the same note twelve semitones up.
- Each loop of the pattern takes the next item and starts over at the end, as
  `play a, b, c` already does with patterns.
- An item is a note, a degree or a chord symbol. `_+12` with a chord is an error.
- `on` without a hole, or a hole without `on`, is an error.

**Why not `chords` plus `root`.** Deriving the bass from the harmony looks
neater and is wrong for this music: in `neon_arterial` the bass plays B under
Gmaj7. `root` would have changed the song to G. `on` states what is played.

Checked with a prototype outside the compiler, on five patterns of
`neon_arterial`:

| pattern | rows today | rows with `on` | notes | velocities that differ |
|---|---|---|---|---|
| `bs_verse` | 8 | 2 | identical | 1, by 0.02 |
| `bs_chorus` | 8 | 2 | identical | 2, by up to 0.04 |
| `br_chorus` | 8 | 2 | identical | 17, by up to 0.06 |
| `ar_verse` | 4 | 1 | identical | 1, by 0.03 |
| `ar_chorus` | 4 | 1 | identical | 1, by 0.02 |

32 rows become 8. The price is those small velocity differences: if they are
deliberate, keep the pattern written out.

How far it reaches, as rows that repeat an earlier one of the same pattern on
other notes or with other velocities. This is a ceiling, not a promise:

| `neon_arterial` | `detroit` | `hitech_psy` | `dark_techno` | `warp_drive` |
|---|---|---|---|---|
| 59 of 129 | 24 of 67 | 14 of 184 | 1 of 68 | 0 of 87 |

## 6. The playground

Most of it is built, on branches:

- **`use` is already in `core`** there (`core/src/include.rs`), so it works in the
  browser. The studio still does not open songs that `use` other files.
- **`compose`** starts from a groove that already sounds, with one voice per role
  to swap. It needs no server.
- **The studio** edits a whole song. It is too much to start one from
  nothing: a new song opens with only a kick, and each voice added is a bare
  sound to be shaped.

So the gap is not an editor. It is the path from nothing to a first song:

1. Start in `compose`, from a groove. Never from an empty page.
2. Duplicate the loop to make the next part, and change something in it. #58 has
   this: a song as a strip of loops.
3. Open the result in the studio only to refine it.

This is also where the short forms pay. `extends` is what "the same part with one
change" should write, and `play { ... }` keeps a voice's notes beside its track.

A "show the full version" view would need a printer from AST to `.synth`. None
exists: `tatum fmt` only knows `--units`. Leave it out.

## Order and size

| step | size | touches |
|---|---|---|
| 1. `extends` | small | compiler, docs |
| 2. scene `play` / `using` | small | compiler |
| 3. `play { ... }` and default instrument | medium | parser, compiler, TUI edits |
| 4. `{ ... }*N` | small | pattern parser |
| 5. `on` | medium | parser, compiler, TUI edits |
| 6. from loop to song | medium | web, builds on #58 |

Sizes are estimates. Steps 1 to 5 are worth doing whatever
happens with the web pages.

## Tests asked for

- `extends` equals the scene written out in full, byte for byte.
- `extends` of an unknown or later scene is an error with its line.
- `play { ... }` renders the same as the named pattern.
- Inserting a track above an inline one keeps the inline one's state on a swap.
- A TUI transform on an inline pattern never loses its notes.
- `{a b}*3` renders the same as writing it three times.
- `play riff on A B` renders the same as the notes written out.
- Errors inside `{ }` and `on` point at the line the user wrote.
- Every song in `examples/` renders the same as before.

## What to leave alone

- The explicit form stays valid and stays the reference.
- No harmony engine, no functions, no user macros. If a line cannot be read
  aloud as what will play, it does not belong here.
