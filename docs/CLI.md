# The command line

`tatum <command>`; `tatum help` prints the short version of this page. With cargo,
`cargo run --release -p tatum-cli -- <command>`.

| command | what it does |
|---------|--------------|
| [`check`](#check) | compile a song and report errors and design warnings, without sound |
| [`render`](#render) | render a song to a WAV, with a report of the mix |
| [`play`](#play-and-watch) | play a song on the audio device |
| [`watch`](#play-and-watch) | play it, and play every save of the file on the next bar |
| [`debug`](#debug) | render every part apart, with spectrograms and a report of clicks and mud |
| [`audit`](#audit) | measure every note of every tonal track for what is not its harmonics |
| [`analyze`](#analyze-and-compare) | measure a reference track: tempo, key, the kick, the spectrum, density |
| [`compare`](#analyze-and-compare) | a reference and your song side by side, and what in the file moves each difference |
| [`events`](#events) | one sound's events read from the inside, or two files side by side: attack, decay, Q, purity, level in the mix, tail, and what should not be in a render |
| [`design`](#design) | design any sound -- a graph or a module -- in the browser, against a record's kick, and keep it in `sounds/` |
| [`set`](#set) | render, check, gate and play a live set |
| [`tui-shot`](#tui-shot) | a picture of the live screen at any second |
| [`params`](#params) | every module parameter, its range and units |
| [`fmt`](#fmt) | rewrite knob positions in their units |

Every command that reads a song resolves its `use "..."` lines first, so a song
built on a rig compiles as one file.

## check

```
tatum check song.synth
```

Parses and compiles, and prints what is wrong with the line it is on and a suggestion.
Then the design warnings: things that compile and will not sound the way they read,
like a track ducked by a sidechain in a scene with no kick. They are listed in
[DSL.md](DSL.md#design-warnings). It exits 1 on an error, 0 with warnings.

## render

```
tatum render song.synth [-o out.wav] [--bars N] [--solo a,b] [--mute c]
```

Renders the whole arrangement to a WAV (`output.wav` by default; `--bars N` renders
only the first N bars).
Every song leaves at -18 LUFS with its true peak limited at -1 dB, after the master
chain. On the way it prints the mix: each track's peak, RMS, crest, width and band, the
tracks that share a band at a similar level, each section's loudness against the
loudest, and what the master chain did to the peaks. At the end it lists what it heard
that sounds wrong: clicks, tracks that do not go quiet between notes. How to read that
report is in [MIX.md](MIX.md#reading-a-mix).

## play and watch

```
tatum play  song.synth [--tui] [--device <name>] [--rate <hz>] [--midi <name>] [--buffer <frames>]
tatum watch song.synth [--tui] [--device <name>] [--rate <hz>] [--midi <name>] [--buffer <frames>]
tatum midi monitor [<song.synth> | <set dir> [--step N]] [--midi <name>]
tatum midi list
```

`play` plays the song on the default output device until it ends or you type `q`.
`watch` does the same and plays every save of the file. A value edit applies at once.
Anything else takes over on the next bar, keeping every tail and voice the edit did not
touch, and a save that does not compile is reported while the last good version keeps
playing. A song without `scene` and `arrange` loops: that is a live set in one file.
See "Livecoding semantics" in [DSL.md](DSL.md#livecoding-semantics).

- `--device <name>` picks the output device; `--list-devices` lists them.
- The engine renders at 44.1 kHz. A device that only offers another rate, as every
  Bluetooth headphone does at 48 kHz, gets the output resampled; `--rate` forces one.
- A MIDI controller plays the song through its `midi { }` block: knobs and faders on
  parameters, the keys on a track, the pads on drums. Every MIDI input is read unless
  `--midi` names one; `--list-midi` lists them. See [DSL.md](DSL.md#midi-knobs-keys-and-pads).
- `--tui` runs full screen; `--glass` is the same for a terminal with translucent cells.
  See [TUI.md](TUI.md).
- `--buffer 1024` asks the device for that many frames a callback, for headroom when
  its default leaves too little.
- `tatum midi monitor` prints every message a controller sends (notes, pads, knobs, the
  pitch strip, aftertouch, program changes) with its channel and bytes, and, given a
  song or a set, what its `midi` block, zones and trigger keys do with it: the way to
  find out what a controller really sends before mapping it. `i` on the live screen
  shows the same.

On exit both print the worst audio callback time against its budget, and how many
dropouts the device reported.

## debug

```
tatum debug song.synth [--bars N | A-B] [--dry] [-o dir] [--solo a,b] [--mute c]
```

For finding where a noise comes from. It renders once with every track, bus and send
return kept apart, each as it sits in the mix, and writes into
`test_output/debug/<song>/` (or `-o`):

- a WAV and a spectrogram per part;
- `sheet.png`, all of them stacked on one time axis over the mix, with a "crowded"
  strip where three or more parts pile up on the same range;
- `report.txt`: clicks (and which fall on a section change), tracks that do not go
  quiet between notes, energy below 25 Hz and fizz above 16 kHz, each with its bar,
  and per section each part's level against the loudest and which parts sit level
  with each other on top of the same range;
- `zoom.*.png`, the worst moment of each part up close, its wave and its spectrum.

`--bars 17-24` zooms in on those bars; `--dry` adds each track before its insert chain.

![sheet.png for dark_techno: each part's spectrogram on one time axis, sections on top, clicks marked, the crowded strip and the mix](img/debug-sheet.png)

## audit

```
tatum audit song.synth [--bars N] [--json] [--strict]
```

Renders every tonal track on its own and dry, and reports per note how much of its
energy is not at a harmonic of the note the pattern asked for. That finds two things:
a note going wrong against the other notes of the same voice, and an effect dirtying a
whole voice, by rendering it with and without each effect. The absolute number is a
fingerprint of a timbre and means nothing next to another track's. `--json` prints the
same numbers for a script; `--strict` exits 1 if anything is reported. More in
[MIX.md](MIX.md#auditing-a-mix).

## analyze and compare

```
tatum analyze reference.wav [--from 1:04] [--to 1:36]
tatum compare reference.wav song.synth [--from S] [--to S] [--bars N | A-B] [--solo a,b] [--mute c]
tatum compare reference.wav other.wav
```

A record named as a reference is a word to whoever writes the song, and more so to a
model, which cannot hear it or its own render. `analyze` turns it into numbers: the
tempo (and its span when it moves), the key, the notes under 250 Hz, the loudness and
how far the peaks sit over it, the width above 250 Hz and under 150 Hz, the spectrum per
octave against the whole, and the kick -- the frequency it hits at, the note its sweep
lands on, the note it is heard as (the sweep weighted by its loudness), how long the
sweep takes, how long the body holds and then falls (all timed from the hit), how much click, and how much else fills its band. It reads a WAV from 8 to 384 kHz, PCM or float; an MP3 has to be converted
first (`ffmpeg -i song.mp3 song.wav`). `--from`/`--to` take a stretch, in seconds or
`m:ss`. At most 15 minutes are measured at once, enough for a long extended mix; a longer
file, such as a DJ set, is refused with a pointer to `--from`/`--to`, and only the stretch
picked is ever converted.

What it says about `dark_techno` rendered, the engine's own song:

```
dark_techno.wav: 300.7 s
  tempo        137.0 BPM (137..150)
  key          F minor / G# major, weakly: little in it is tonal
  low notes    D# 19%, E 14%, G 10%   (under 250 Hz, the kick's tail included)
  loudness     -18.0 LUFS, peak -1.2 dBFS, peak to loudness 16.8 dB
  width        3% above 250 Hz, 0.1% under 150 Hz
  kick         1016 hits, measured on the 50 with the least under them
    hit        89 Hz (the first half cycle)
    tail       39.0 Hz (D#1)
    sweep      33 ms to within 10% of the tail
    heard      43.8 Hz (F1), +2.0 semitones from the tail: the sweep weighted by its loudness
    hold       none: it falls from the hit
    decay      -12 dB at 95 ms, -24 dB at 111 ms
    click      -26.5 dB (first 10 ms over 2 kHz against the body)
    under it   -45.6 dB (the band under 400 Hz late in the beat)
  spectrum     31.5    63   125   250   500    1k    2k    4k    8k   16k
  (dB)         -2.2  -7.0 -10.9 -12.6 -16.7 -19.5 -22.9 -21.1 -21.3 -22.6
```

The kick is measured on every hit averaged together, so the bass, the pads and the reverb
under its tail cancel and the kick is left; and only on the hits with the least else in
its band late in the beat, which in a track made for DJs are the intro and the outro,
where the kick plays alone. A bass that starts with every kick is locked to it and
survives the average; when one fills the band throughout, the report says so and the
tail and the decay are not to be trusted -- point `--from`/`--to` at a stretch where the
kick plays alone. The tail is measured on the stretch where the kick is within 12 dB of
its peak, and when the sweep is still falling there, from where it is heading: a pitch
sweep is an exponential towards its end note. A sweep that lands in a few milliseconds
is quicker than a cycle, so `hit` reads lower than where it starts. The key comes with
its relative, which has the same notes; the two cannot be told apart by the notes alone.

`compare` measures your song the same way (rendered as `render` renders it, or a second
WAV) and prints both side by side, then what differs by enough to hear, each with what in
the file moves it: the note to put at the end of `pitch_osc`'s sweep, the factor for the
sweep's decay and the body's `perc`, the octave bands to take down or bring up, the
density, the low end's width, the tempo. Loudness itself is not compared: every song
leaves the engine at -18 LUFS and a record is mastered far louder. How far the peaks sit
over the loudness is, because that is the density a master hears as punch, and it comes
from saturating, clipping and compressing the drums, not from the level. `--solo drums`
compares the kit alone against the record's kick; `--bars` picks the stretch of the song,
counted as `debug` counts it, each scene at its own tempo, and a first bar past the end is
an error. `--bars`, `--solo` and `--mute` pick parts of a song, so with a second WAV they
are an error rather than ignored; that WAV is measured whole.

## events

```
tatum events a.wav [--from 1:04] [--to 1:36] [--band LO HI] [--min-gap MS] [--threshold DB]
                   [--sustained] [--first N] [--png sheet.png] [--show N] [--json]
tatum events a.wav --against b.wav [--b-from S] [--b-to S] ...
```

**What it is good for:** comparing clean, isolated, tonal events -- one of our own sounds
rendered solo (`tatum render x.synth --solo part`) against another render of it, or against
a clean one-shot. On an event that is alone in its band and its time, its figures are right
within the tolerances in the table at the end of this section.

**What it is not:** a way to read one instrument inside a dense mix. Over a bed, under
other events, on noise, the estimators are not robust, and three reviews in a row found
wrong numbers there. So the tool is conservative by construction: every figure that needs
its event alone passes the same three checks (the isolation gate, below) or is `not
measurable here`, with the reason and the numbers that decided it. In a mix most of them
are refused. That is the tool working.

**What `--against` says:** measured differences, not causes. `decay 0.087 dB/ms against
0.174: B rings longer` is a measurement. Whether B rings longer because of an envelope, a
resonance, a reverb or a longer sample is not something a WAV says, and the tool does not
guess. Read the difference, then look at the patch.

`analyze` and `compare` measure a mix, and a kick on its grid. `events` measures one
sound: what each of its events is like inside. Pings, bubbles, a drop, a struck bell are
on no grid, and two renders can match in when their events come and how long they last and
still not sound alike: one clicks at the start and the other does not, one rings pure and
the other carries noise. Those are numbers too.

An event is found where the spectrum in a band jumps over its own floor -- the level each
bin sits at a tenth of the time -- and followed along its strongest partial until that
partial is back in the floor. The band is where the onsets are unless `--band` gives one.
Each event is then demodulated by its own partial, which leaves its level and pitch sample
by sample however far it glides:

| row | what it is |
|---|---|
| attack 10-90% | milliseconds from a tenth to nine tenths of the peak, in a band from an octave under the partial to two over; where another partial starts with it in that band (a harmonic within 26 dB), in a band of the partial alone (two thirds of its frequency to one and a half times it) |
| burst over the resonance | the energy above 1.5 times the partial's frequency in the first 5 ms, less what the bed puts there, what the partial's own onset spreads there, and what is still there 10 to 15 ms on (a saw's harmonics, or noise that lasts, are there all along and are no burst), against the energy at the partial: a click or a noise burst at the start reads high |
| fall to -20 / -40 dB, decay | the falls from the peak the decay itself had; the decay in dB per millisecond of the event's first stage, and how straight the first 30 dB are in dB (1 is an exponential). The whole fall, as far as it stands over the bed (to -60 dB), is fitted with two exponentials and with one line: where two explain it and one does not, the first stage's rate is the two-stage fit's |
| second stage, its decay | the slower stage under the first when two are found: its level at the peak against the peak, and its own rate; with none found, `< x dB`: none over that |
| decay of the whole sound | every partial together: the fall of the event's power from 20 Hz up, averaged over four cycles of its pitch (4 to 40 ms), as a line through its first 30 dB. What a sound whose strongest partial changes as it rings (an FM bell) still has. Not read from a fall in two stages |
| start pitch, end pitch, bend | the partial's frequency, and the shape of the way between: flat, straight, fast then slow, slow then fast, arch, dip; a vibrato's rate and depth when there is one. The bend is over the stretch above -20 dB |
| -3 dB width, Q | of the partial, on a note that does not bend; and the Q a resonator needs to ring with the decay read, at the pitch the event ends on (pi f tau) |
| partial over the rest | the partial against everything else the event adds to the spectrum -- the bed just before it taken off bin by bin, and the partial's own skirt (from its rise and decay) taken off what lies beside it: noise, other partials, splatter. Clean reads high |
| 2nd, 3rd harmonic | against the partial: what stands at 2 f and 3 f as a line, over the bed, over the partial's own skirt and over what lies just beside it. What is there without standing over its sides is a bound on a harmonic, not one |
| over the bed, against the mix | the partial at its peak over what was in its own band just before it (a bed, when it holds still; not read where it is the event before, still falling); and against the mix over the second around it, its own span left out |
| left over right, side over mid, correlation | where the event sits; side against mid in its band (a mono event has no side); and the correlation of the two channels' signals in its band |
| tail | the energy in the partial's band from 50 to 400 ms after its first stage is 20 dB down, beyond what that stage itself still leaves there (its own model put through the same band), against the event. Whatever it is: the tool measures that it is there, not what put it there |
| centroid | of what the event adds over the bed, at its peak, and how far it has moved when the partial is 12 dB down |
| repeats | echoes: the interval, the first repeat against the event, and what each repeat after loses. A repeat is a quieter copy of its event (below); never the spacing of the notes |

Each row is the median over the events with the quarter either side, then the first
events one by one. With fewer than three events, or with `--sustained`, what holds is
measured as well: the spectrum in third octaves, the note or notes the partials of the
steadiest stretch fit, those partials with how far and how fast each one's level and pitch
move, beats, how much the spectrum changes from frame to frame, the width per octave. And
always, what should not be in a render: partials folded back from above Nyquist, DC, steps
in the wave, a modulation that moves in stairs, a tone left in the quiet -- each in dB
under the signal, with where.

### The isolation gate

A figure that needs its event alone is a number only when the event passes three checks.
They are the same for every figure; what differs is how far each one reads, so how much
room it needs.

1. **It stands over what was sounding before it.** The partial at its peak has to stand N
   dB over what was in its own band in the 120 ms before it (read clear of the band's own
   ringing ahead of the onset). A figure read from the whole spectrum also has to stand W
   dB over everything that was sounding before it, all bins together. A figure read down
   to 20 dB under the peak needs the bed 20 dB under that again: N is 40. One read to 40 dB
   under needs 50.
2. **Nothing else starts inside the stretch it is read over.** The detector's own onset
   function is run a second time 12 dB under the event threshold, over every bin: a strike
   too quiet to be an event is found there. Any such onset inside the figure's window
   (within an octave of the partial for a figure read along it; anywhere for one read from
   the whole spectrum) and within S dB of the event's peak refuses the figure. So does the
   level in the event's own band rising 3 dB out of a dip inside the window. For what is
   itself a measure of what comes under or after the event (a second stage, a tail), a
   quieter onset is what is being measured, and only one within 12 dB of the peak --
   another strike -- refuses it.
3. **A second reading agrees.** Each figure is read twice, on another sub-band or another
   window, and the two have to agree within the figure's tolerance. Where they do not, the
   figure is `unstable: X vs Y`: both readings are printed, neither as the answer. A value
   and a bound it is inside are not a disagreement, but the value is not confirmed: what
   is printed is the bound.

And before the three: a band that holds noise is no partial. Where the pitch readings
scatter more than 25 cents from one to the next (the middle of each three taken out, so a
glide or a vibrato is not scatter), nothing read along a partial is printed.

| figure | N: over its own band | W: over the whole spectrum | S: nothing starts within | window | second reading, and how close |
|---|---|---|---|---|---|
| burst | 40 dB | 30 dB | 40 dB | its first 20 ms | what lasts read 10-15 ms and 15-20 ms on: 3 dB |
| fall to -20 dB | 40 | - | 40 | to where it is 20 dB down | a band half as wide again: 10% |
| fall to -40 dB, length | 50 | - | 50 | its whole length | the same: 10% |
| decay, straightness, Q from the decay | 40 | - | 40 | the fall the decay is read from (30 dB at most) | the same stretch in a band half as wide again: 10% |
| second stage | 40 | - | 12 | its whole length | as the decay |
| second stage's decay | 50 | - | 12 | its whole length | as the decay |
| decay of the whole sound | - | 40 | 40 | to where it is 20 dB down | its power averaged over four cycles and over six: 10% |
| start pitch, end pitch, bend | 40 | - | 40 | the stretch above -20 dB | a band half as wide again: 1% (the end always; the start on a steady note -- a glide's start is held against its first whole cycle, 8%) |
| -3 dB width, Q | 40 | - | 40 | its whole length | a band half as wide again: 15% |
| partial over the rest, harmonics | 40 | 30 | 40 | every spectrum frame it touches | the bed read over the stretch before it and over the last half of that: 2 dB |
| centroid, its move | 40 | 30 | 40 | every spectrum frame it touches | the same: 3%, 1 st |
| tail | 40 | - | 12 | 400 ms past where its first stage is 20 dB down | a band half as wide again: 3 dB |

A bound is a claim too, and is gated like a value. The attack has its own rule (its 10%
point three of the bed's deviations clear of the bed), as do where the event sits between
the speakers and its level over the bed and in the mix, which are measures of how it sits
in what is around it.

A refusal says which check failed and by how much (a tom struck twice a sixteenth apart;
a ping 20 dB over pink noise; a ping with a second partial 17% above it):

```
  length                     not measurable here: not alone: the level in its own band rises again inside the stretch the figure is read over (the event at 1.692 s: the level in its band rises again 131 ms after its start, to 5 dB under its peak, inside its whole length (347 ms))
  end pitch                  not measurable here: not alone: it does not stand far enough over what was sounding before it in its band (the event at 0.700 s: it stands 34 dB over what was sounding in its band in the 120 ms before it; this figure needs 40)
  fall to -20 dB             not measurable here: unstable: a second reading of it, on another band or window, disagrees (the event at 0.600 s: unstable: 138.118 vs 120.771 ms (in its own band and in one half as wide again; they have to agree within 10%))
```

In JSON each event's refused figures are under its `limits`, with `why` (the check) and
`detail` (the numbers).

The low tom of `sounds/toms/low.synth`, one strike a bar, rendered alone (a four-line
file: the `use`, a pattern with one `C3` in it, a track). Its patch says what to expect: a
sine that drops from 157 Hz onto 98 Hz within 45 ms, 20 dB down at 131 ms and 40 at 238
from its start (0.19 dB/ms between). The tool reads the decay at 0.19 dB/ms, the end at
98.5 Hz, the length at 238 ms, and of the start only that it is above 127 Hz (one event
153): the drop is faster than it reads a start from. What it cannot read here it says, and
why. (The refusals above are the same tom in `sounds/node_kit.synth`, where it is struck
twice a sixteenth apart: one event with two strikes in it, and said to be.)

```
tom1.wav: 7.7 s, 4 events in 38-532 Hz (where the onsets are), 0.52 a second
                                   median   25%..75%                n
  over its floor                  84.5 dB   78.2..84.8              4
  length                           238 ms   238..238                4
  attack 10-90%                 < 5.18 ms   under its floor         4
  burst over the resonance     < -6.41 dB   under its floor         4
  fall to -20 dB                   107 ms   107..107                4
  fall to -40 dB                   213 ms   213..213                4
  decay (its first stage)      0.19 dB/ms   0.19..0.19              4
  decay straightness                 1.00   1.00..1.00              4
  second stage, at the peak    < -48.1 dB   under its floor         4
  second stage's decay       not measurable here: no second stage
  decay of the whole sound   not measurable here: as a whole it falls within 12 cycles of its pitch (or 12 ms): partials beating against each other are not averaged out in less
  start pitch                    > 127 Hz   past what is read       3
  end pitch                       98.5 Hz   98.4..98.5              4
  bend                         < -4.40 st   under its floor         3
  bend, either way              > 4.40 st   past what is read       3
  -3 dB width                not measurable here: its pitch bends more than half a semitone: its width with the glide taken out is the tracker's, not the partial's
  Q (f / width)              not measurable here: its pitch bends more than half a semitone: its width with the glide taken out is the tracker's, not the partial's
  Q (from the decay)                 14.4   14.3..14.4              4
  partial over the rest      not measurable here: its pitch moves more within one spectrum frame than its partial is wide
  2nd harmonic               not measurable here: its pitch moves more within one spectrum frame than its partial is wide
  3rd harmonic               not measurable here: its pitch moves more within one spectrum frame than its partial is wide
  over the bed in its band        65.0 dB   62.8..74.6              4
  against the whole mix      not measurable here: alone: nothing sounds under it (a solo render), so the mix around it is itself
  left over right                 0.00 dB   0.00..0.00              4
  off centre, either side         0.00 dB   0.00..0.00              4
  side over mid in its band      -60.0 dB   -60.0..-60.0            4
  L/R correlation in its band         1.00   1.00..1.00              4
  tail beyond its decay        < -30.8 dB   under its floor         4
  centroid at the peak       not measurable here: its pitch moves more within one spectrum frame than its partial is wide
  centroid by -12 dB         not measurable here: its pitch moves more within one spectrum frame than its partial is wide
  pitch shape                fast then slow 100%; 100% fall and 0% rise by more than a semitone (of the 1 whose pitch is read)
  repeats                    none found (looked for up to 1.6 s after each event)
  alone                      4 of 4 events pass every check of the isolation gate; a figure refused on an event is `-` below and says why above
first 4 events
    #     at s      Hz bend st  len ms  att ms  burst   dB/ms      Q  tonal    bed    mix    L-R   tail
    1    0.000    >127  <-4.40     237   <3.93 <-7.33    0.19      -      -   99.0      -   +0.0 <-30.9
    2    1.934    >127  <-4.36     238   <5.17 <-6.34    0.19      -      -   60.8      -   +0.0 <-30.8
    3    3.870     153   -7.64     238   <5.19 <-6.36    0.19      -      -   63.5      -   +0.0 <-30.7
    4    5.805    >127  <-4.40     238   <5.21 <-6.45    0.19      -      -   66.5      -   +0.0 <-30.8
clean
  nothing found: DC 120 dB under the signal, no steps, no zipper, nothing in the quiet
  aliasing not examined: no note steady and alone long enough
```

### Two files

`--against` measures a second file the same way and prints both side by side. A is the
reference. A row is starred, and comes back as a line under the table, only when all of
this holds:

- both sides are values, or one is a bound and the other a value and the bound alone
  decides it (`< -30 dB` in A against `-19 dB` in B: B is at least 11 dB more). Never two
  bounds, never a figure that is not measurable on either side;
- each side has the figure from **three events or more** that passed the gate. One or
  two events are a reading, not a population: nothing is said from them. Render the note
  three times;
- each file's median is outside the other's middle half;
- the difference is past both readings' tolerances together and half as much again (the
  table at the end has each tolerance; a bound has none), and never under the least worth
  a line;
- where the figure has a second, independent estimator, that one shows the same
  difference: the decay by its rate and by its fall time to -20 dB; the Q by the decay
  and by the partial's width; the whole sound's decay by the partial's, and the tail by
  the second stage, wherever those are read. A row that is off by enough but that its
  second estimator does not show is marked `?`, named under the table, and nothing is
  said from it.

The lines say what was measured in both files and which way they differ. They do not say
what to turn: a difference has more than one cause, and the tool measures only the
difference. The one exception is a delay, whose time, first repeat and loss per repeat
are read from repeats that are copies of their events, and are named as the delay's.

Repeats are found as events too. They are the delay's: marked as repeats of their source,
left out of every row and of the count of events (`7 events ...; 19 more are repeats of
those`). Onsets as loud as the events that stand under the event threshold are counted
and said, and a file that has them has no `events a second` to compare.

Rows compare like with like: a first stage with a first stage, and what holds only
between two files that both hold -- the partials' level and pitch swing and the noise
between them only on the same note (within a quarter tone), the spectrum in third octaves
(each band against its own file's level) only on the same note or the same partials, or
noise against noise. Otherwise the report says what each file is (`A is 110 Hz (A2), B is
123 Hz (B2)`) and compares no spectrum: another note is not an EQ.

That tom against the same with its release twice as long (`release=640ms`), four
strikes each. The decay is said because its fall time shows it too; the Q from the decay
is off by as much, but its second estimator, the partial's width, is not read on a note
that bends, so it is marked `?` and nothing is said from it:

```
A  tom1.wav: 7.7 s, 4 events in 38-532 Hz (where the onsets are), 0.52 a second
B  tom2.wav: 7.7 s, 4 events in 38-532 Hz (where the onsets are), 0.52 a second
                                        A            B  B against A
length                             238 ms       448 ms        x1.88  *
fall to -20 dB                     107 ms       214 ms        x2.00  *
decay (its first stage)        0.19 dB/ms   0.09 dB/ms        x0.50  *
end pitch                         98.5 Hz      98.0 Hz        x1.00
Q (f / width)                         n/m          n/m            -
Q (from the decay)                   14.4         28.6        x1.99  ?
tail beyond its decay          < -30.8 dB   < -26.5 dB            -
...
  *: a difference: 3 events or more a side with the figure as a value (or a bound against a value that decides: >= and <=, at least that far), each median outside the other file's middle half, off by more than both readings' tolerances and half as much again, and shown by the figure's second estimator where it has one. ?: off by that much, but the second estimator does not show it: nothing is said. n/m: not measurable here
  ? Q (from the decay): not shown by Q (f / width)

what differs most, B against A (what was measured, not what causes it):
  - decay 0.09 dB/ms against 0.19 (the fall to -20 dB: 214 ms against 107 ms): B rings longer
  - length 448 ms against 238 ms: B rings longer
```

`--png` writes a sheet to open and look at: `--show` events of each file (six unless
told), each from 1/8 of the panel before its start, A's row above B's on the same time
and frequency scales, once with a window short enough to show an attack or an echo and
once with one long enough to show a partial and what is beside it; under them the
median level of the partial and the median pitch against each event's own start, A and
B over each other. The scales are printed on it. `--json` gives every number, each
event's included.

### What each figure is trusted for

Inside its domain a figure is right within the tolerance given; outside it the figure is
not printed as a number. It is a bound (`< -40 dB`: the truth is at most that; `> 172 Hz`:
at least) or `not measurable here:` with the reason. In JSON a bound or a reason is
`median: null` with `at_most`, `at_least` or `why`. Every figure in the gate's table
above also needs the gate. At most two minutes are read at once.

| measure | domain where it is trusted, and its tolerance | what it prints outside it |
|---|---|---|
| events, start | a start to 2 ms from 400 Hz up, on events that stand the threshold (24 dB) over their bin's floor: its 10th percentile over three seconds, or a tenth of what the 17 bins around it held on average over the 100 ms before, whichever is higher | events that sound in one bin nine tenths of the time are not found (`--sustained` reads those); nor is a strike that does not top the ring before it by the threshold (a pluck every 1.5 s that rings 20 dB down: one of five is an event, the rest are counted as onsets under the threshold), nor a ping on a steady tone at its own frequency |
| attack 10-90% | over 1.25 times 0.8 of a period (1 ms at 1 kHz, 9 ms at 110 Hz). Within 1% on a partial alone in the attack's band, on linear and exponential rises of 2 to 30 ms; within 3% where another partial starts with it (read then in a band of the partial alone, from 3.3 periods up) | `< x ms` under those floors (a pluck struck with no rise; 2.4 ms at 600 Hz with a 2nd harmonic 15 dB down; an FM bell's sidebands: `< 1.45 ms`); not measurable when the start is in the bed |
| burst | the gate; the excess standing twice its uncertainty clear; the event still within 20 dB of its start 10 to 15 ms on. Within 2 dB | `< x dB` under that floor, or when the event is over within 10 ms; not measurable when its decay is not read, or 1.5 f is past Nyquist. Noise that lasts as long as the event is not a burst: it is in `partial over the rest` |
| decay (first stage), r2 | the gate; at least 10 dB of fall, slower than the band around the partial follows (0.8 of `3 / (2 pi cutoff)`, cutoff 0.12 f within 30..500 Hz: 0.44 dB/ms at 110 Hz, 1.7 at 1 kHz). Within 3% from 50 Hz to 12 kHz on one stage, and on a first stage struck with no rise over a slower one (300 ms) 20, 30 or 40 dB under it (3.1% was read at 400 Hz with a 2 ms rise ahead of the two stages) | not measurable when faster (the reading errs either way there, so no bound holds), under 10 dB of fall, when a second stage takes over before the first has fallen 10 dB, or when the partial is lost |
| fall to -20 / -40 dB | as the decay: within 5% on one stage, 8% with a second stage under it | not measurable where the fall gets there on a slow second stage, or as the decay |
| second stage, its decay | two exponentials explaining the whole fall where one line misses it by 0.5 dB rms and twice as much, the second slower than 0.6 of the first and lifting the end of the fall 2 dB, the first not on the edge of the rates searched: its level within 2 dB, its rate within 5% once it is read over 6 dB of its own fall | `< x dB` when none is found down to where the fall was read; not measurable when the decay is not |
| decay of the whole sound | the gate, over the whole spectrum; a time constant of 15 cycles of the event's pitch and 15 ms or more, one stage, every reading within 1 dB of the line: within 3% on damped sines and on an FM bell | not measurable in two stages (it read the first stage 3 to 7% fast, and once 0.23 for 0.43: the partial's decay row has both stages), when faster than that, or when the partials do not fall together as one decay (an additive bell, a pluck) |
| start pitch, bend | the gate; steady notes (within 1.5%, six cycles or more above -20 dB); a glide whose first reading is within one cycle of its start, that moves under a tenth of its frequency per cycle there, and whose start agrees within 8% with its first whole cycle: a glide's start is within 8%, its bend within 1.5 st | `> x Hz` for a fall (what it was first read at) and `< x st` for its bend; not measurable under four cycles above -20 dB, or when the partial moves faster than its band follows (an FM bell). Partials that hold still under a filter that moves (a voice) are not a bend: refused by the gate |
| end pitch, shape, vibrato | the gate; the stretch above -20 dB (within 1.5%); vibrato 2.5-45 Hz, 8 cents and more | not measurable as above |
| -3 dB width, Q (f / width) | the gate; one stage; a note that bends under half a semitone; its span 1.5 times longer than the window's own width (0.886 / T): within 5% | `< x Hz` near the window floor, `> x Hz` when the decay is faster than the band; not measurable on a glide (with the glide taken out by the tracker, what is left is as wide as the tracker's own miss), in two stages, or without a pitch |
| Q (from the decay) | wherever the first stage's decay and the end pitch are values: pi times the pitch the event ends on times the time constant (within 3%; a tom that lands on 90 Hz with a level time constant of 120 ms reads 33.9) | follows the decay and the pitch |
| partial over the rest | the gate (the event 30 dB over the whole bed before it); the partial standing over the bed's spectrum; the figure twice its uncertainty clear. Within 1 dB | `> x dB`: the bed-limited floor; not measurable with no bed before it in the file, its decay not read (its skirt is modelled from it), or a pitch that moves more in a frame than the partial is wide |
| 2nd / 3rd harmonic | as the row above, and a line: what its place holds standing over what lies just beside it. Within 1.5 dB on a harmonic 20 dB down, 2 dB on one 30 dB down or under noise struck with the event | `< x dB`: what is at its place, when that is not a line (noise struck with the event, another partial's skirt: never a harmonic's value). Not measurable as the row above, or when harmonics are closer than the spectrum resolves |
| over the bed in its band | a bed that holds still: within 1.5 dB | over silence both files read 40-90 dB: nothing is said when both are over 35. Not measurable where what is in the band is the event before, still falling |
| against the whole mix | something sounding under the event (within 40 dB in the 120 ms before) | not measurable alone: a solo render's mix is the event itself |
| left over right, side over mid | always (left over right clamps at 40 dB) | side over mid `> 60 dB` when there is no mid at all |
| correlation | both channels within 30 dB of each other | not measurable when one side is more than 30 dB down |
| tail | the gate; the event's own decay a value; the excess twice its uncertainty clear, the uncertainty including how far the level itself has left the decay's line by the time it is 20 dB down: within 1.5 dB of what a second stage 20 to 40 dB down leaves | `< x dB` (a dry event of any decay; a clipped one; a broadband noise that barely reaches the partial's band); not measurable otherwise. A strike in the window within 12 dB of the event, an event or not, refuses it |
| centroid, its move | the gate; the bed could move it by under a quarter of a semitone (under a semitone for the move): within 2% from Q 30 up. A damped sine of low Q that starts at a zero crossing has its centroid under its pitch (3.5% at Q 9), and is read there | not measurable |
| repeats | up to 1.6 s after each event, from where the typical event is 10 dB down. A repeat is found along its event's own partial one interval on, and has to be a copy of it: its demodulated wave correlating with the event's own over 30 ms (0.8), its level curve shaped the same, a peak of its own within 15 ms and a spectrum frame of where it was looked for (not the rising side of the next note), rising out of a 3 dB dip, and quieter. An interval is a delay when that holds after three events or more and half of the notes, the copies quieter by one step (within 2 dB of their median). A 250 ms delay losing 8 dB a repeat reads 250.0 ms, -8.0 dB and -8.0 dB | `none found`: six dry pings at uneven times have none. `ambiguous with the note grid` when the notes are one pitch on a grid and the interval a multiple of half its spacing, or when other notes start one interval on as loud as the events; `a pattern` when as loud as the event: nothing is said of either |
| held: note | the partials of the steadiest stretch (the 40 strongest): one series is a note (within 0.1 Hz at 110 Hz, under noise 30 dB down too), series within a quarter tone of each other one note in detuned voices or a vibrato, anything else several notes | `no one note:` with the series; `none` when no partial stands clear |
| held: partials, swings, beats | level against the loudest partial (a saw's harmonics 2 to 8 within 0.5 dB); level and pitch swing from the partial brought to 0 Hz over three seconds; a vibrato's side lines are not partials, nor beats | a stretch whose level swings over 15 dB is said not to hold, and nothing of it is compared. Partials over the rest reads `> 90 dB` with nothing found between them: a bound |
| held, against another file | both hold; swings and the noise between partials only on the same note, and the noise not when one has 8 cents more vibrato or 2 dB more level swing than the other (a vibrato and a tremolo both put side lines between the partials); third octaves only on the same note, the same partials, or noise against noise | `their spectra are not compared band by band: A is ..., B is ...`; a band under -100 dB of its file is `<`, and the line says `at least` |
| aliasing | a file at the engine's rate whose events stand 30 dB over their bed; a steady note alone, held long enough to put six bins between its folds and its harmonics; a held sound only when it is one note in one series. The note is first refined from every harmonic of it that stands 10 dB over the bins around it (three or more), with how unsure that leaves it; a fold is looked for only where harmonic `k` lands within a bin and a half, and only five bins clear, and both uncertainties clear, of the note's own nearest harmonic; it is a line when it stands 10 dB over the bins around it with each harmonic's window leakage taken off; six lines are aliasing. Held naive saws from 1 to 5 kHz read within 3 dB of what folds, under noise 40 dB down too; a band-limited saw under white noise 30 to 50 dB down reads none | `aliasing not examined:` and why (not one note; under three harmonics standing to place its folds by; folds on its own harmonics; lines where folds would land louder than the note); `nothing folded back over x dB at the n fold positions examined` only when some were |
| DC | an offset through most of the file: the median of the Hann-windowed mean of every fifth of a second, standing three of its own standard errors off zero. An offset over what the noise could hide is read within 1.5 dB | an offset under half the file is not DC; under noise with a low end of its own: `DC: none over x dB under the signal` |
| steps | a sample the band-limited interpolation of its neighbours misses eight times more than any other within 3 ms, not at an onset, not coming back every period | -- |
| zipper | a miss at the same place in every block of 16-2048 samples, in every other block and in the blocks between alike (a few clipped notes whose corners fall on one place are not a zipper), the wave itself not repeating at a few blocks | -- |

Known and not fixed: a strike that comes before the ring of the one before at its pitch
has fallen 6 dB is not a new event (rolls faster than their ring merge, and the merged
event's attack is the roll's); a median over two kinds of event (two streams at two
pitches) is the middle of both and a figure neither has -- give `--band` one of them; a
median leaves out the minority of its events that are bounds (its `n` counts the values);
a one-shot, or two, gets a table and no lines; the whole file is decoded before it is
trimmed.

The level and the pitch are read in a band about two semitones either side of the
partial; the level curve on the sheet rises a few milliseconds before the event does.

## design

```
tatum design sounds/kicks/deep.synth [--library sounds] [--port 7350] [--no-open]
```

A sound designer in the browser, served from this machine (127.0.0.1 only), for every
sound tatum has. A sound is a file with one `instrument` graph or one `module` (`beats`,
`bass`, `fm`, `keys`) in it and a comment on top that says what it is; a file that does
not exist yet starts as a deep kick, and Save creates it. A file with anything else in
it is not opened, since Save writes the comment on top and the one definition and
nothing more: a song (a `tempo`, patterns, tracks) with one instrument in it, or a sound
with a comment inside the definition or after it, is refused with the line to move.

**Knobs.** A graph gets a knob for every argument of every node, a module one for every
parameter, from the same tables `params` prints and the compiler checks against. A
module's knob shows its value in its unit (`hz`, `ms`, `st`, `x`, a gain in dB) and a
choice is a menu; an fm module also has knobs for each operator's `opN_envelope`. A
knob's × takes the parameter out of the file, back to its default. A value past its
range is held to it; NaN is refused. A module's parameter is written back in the style
its file uses: one written `80%` stays a percentage, one in dB stays in dB, one written
as a plain number stays one, and one set for the first time is written in its unit (a
gain in dB, a choice by name). Reading what it writes gives back the same sound, but
Save does not keep the text byte for byte. It normalises how things are written, on
the first Save of a file made by hand: a number is written the shortest way (`1.0`
becomes `1`), a time in `ms` (`1.2s` becomes `1200ms`) and a frequency in `hz`
(`3khz` becomes `3000hz`) or as its note when it is one (`440` becomes `A4`); a graph
is one node or one wire a line, every node named (the `lowpass(800hz)` of a chain
`a > lowpass(800hz) > out` gets a name such as `lowpass1`, and the chain becomes two
wires), an expression its value (`55 * 2` becomes `110`); a wire into a port keeps
its port, written with the dot (`sweep > filt.cutoff`); a
parameter written twice is written once; the comment on top becomes one paragraph
wrapped at 78 columns; blank lines and spacing go. A file Save wrote is not changed
by saving it again.

**Graph editing.** Add a node (any kind an instrument line can hold, every argument at
its default), pick an oscillator's waveform, remove a node with its connections, and
connect or disconnect `a > b`, all from buttons. The file's text is on the page too, for
anything the buttons do not do: edit it and apply. Every change is compiled; an error is
shown at the top of the page, and the knobs stay as they are.

**What the loop plays.** A single hit, four on the floor, a held note, or a chord (a
minor triad on the note; on `keys` only `voice_mode poly` holds it), on a note from C1
to C6, at the BPM given. A `beats` module plays a lane (kick, snare, clap, hat, ...)
once or on every beat, or a groove of kick, hat and clap. It is rendered through the
instrument alone, with no master chain and no loudness, and looped a bar at a time.
Beside the knobs, one hit's pitch over time on a log scale and its level in dB, and the
figures `analyze` reports for a kick: the tail and its note, the sweep, the hold, the
falls, and the click: the first 10 ms over 2 kHz against the first 100 ms under 400 Hz.
That figure counts everything up there in those milliseconds -- the top of the sweep, a
chirp, a phase's step, drive -- so a quiet `click=` barely moves it: on a plain kick,
`click=-30db` reads within half a dB of no click at all.

**Reference.** A record can be laid next to it. Load a WAV, give the stretch (an intro
or an outro where the kick plays alone or nearly) and how many milliseconds of each hit
to keep (as many as come before an offbeat bass); its hits are averaged on the beat
grid, so what comes with every hit stays and the rest thins out. The two are drawn on
the same axes, and the loop can play the record's hit, yours, or the two in turn. The
record's click is read on that averaged hit, as yours is on its one hit, so the two
compare. `tatum analyze` reads the record's hits one by one instead and takes the median,
which keeps a hat or a hiss that comes with every hit: on a full mix it can print a click
10 dB over the one shown here, and is not the number to tune yours to.

Once a record is loaded, **Fit to reference** sets the kick node's knobs to what
`tatum kick fit` finds for it (see below), and says what error is left.

**Library.** The `sounds/` directory the file sits in, or one beside a directory above
it (or `--library <dir>`), is listed as `sounds/<type>/<name>.synth`. Open one, or
duplicate the sound open to `<type>/<new-name>`: the new file takes its name as the
sound's name (`pad-dark` plays as `pad_dark`), and Save writes it from then on. A
duplicate never overwrites a file, and a type or name is lower-case letters, digits,
`_` and `-` only: no `..`, no slashes, no absolute paths, and no link out of the library
is followed.

**Save** writes only a sound that compiles and makes a sound (a graph with nothing
wired to `out` is refused; a drum kit is saved when any of its lanes sounds, whichever
one the loop is playing). The text is the sound: a song plays it with
`use "../sounds/kicks/deep.synth"` and `play ... using deep_kick`.

It answers only its own page. Any site open in the same browser can send a request to
127.0.0.1, so a request whose `Host` or `Origin` is not this server, or a POST without
the page's own header, is refused (403). It writes only the file it was started on and
files inside the library. A request is refused on its head, before any of its body is
read; a WAV is taken up to 400 MB, and only on `/api/reference`, anything else up to
1 MB. A request has a deadline as a whole, not for each read: 10 seconds for its head,
then 30 for its body (two minutes for a WAV), so one that stops sending, or sends a
byte now and then, is let go. Sixteen connections are read at once; one more is
answered 503.

The page talks to it over a small JSON API: `GET /api/sound`, `/api/kinds` (the node
kinds a graph can add), `/api/library`; `POST /api/set` (knobs and graph edits, one a
line: `alias.arg=v`, `-alias.arg`, `+node kind [alias]`, `-node alias`, `+wire a b`,
`-wire a b` (`+wire a b.fm` and `-wire a b.fm` into a port of `b`; the page lists
each node's ports after it in the "to" box), `word alias=saw`, `param=v`, `envN.a=seconds`, `name=`, `description=`),
`/api/text`, `/api/audition` (`pattern=`, `note=`, `bpm=`, `lane=`), `/api/save`,
`/api/open` and `/api/duplicate` (`type/name`), `/api/reference`, `/api/fit`.

## kick fit

```
tatum kick fit <reference.wav> [--from S] [--to S] [--bpm N] [--ms 230] [--effort 1] [--hit hit.wav]
```

The `kick(...)` line whose hit matches a record's kick. The record's hits between
`--from` and `--to` (seconds or `m:ss`) are averaged on its beat grid, the first `--ms`
of each: pick a stretch where the kick plays alone or nearly, an intro or an outro, and
only as many milliseconds as come before an offbeat bass. The tempo is measured unless
`--bpm` gives it; a tempo measured a hundredth of a BPM off still averages cleanly,
since every hit is aligned again on its own attack.

The node's note, start, knee, snap, chirp, body, hold, sag, release, phase and click are
then fitted to that average: its pitch in semitones on an even grid from 0.6 to 215 ms
(the attack, to 10 ms, counted again on its own) and its level in dB. After the first
10 ms both are read through an 800 Hz low-pass, so hats on the beat are not taken for
the kick, and the pitch is only compared while the record's hit is within 30 dB of its
peak. The search starts from what the curves say (the tail, where the sweep starts, the
hold, the fall) and from four guesses around it; the click comes last, as the one whose
whole score is best, so the highs a master adds are reported, not chased.

The line is then rendered by the whole engine, measured against the record again, and
refined while that render is further off than the node alone was. It prints the line,
ready to paste, the error left, and the two hits side by side:

```
$ tatum kick fit outro.wav --from 5:40 --to 6:10 --ms 200
outro.wav: hits averaged at 124.00 BPM, the first 200 ms of each
5389 kicks tried in 2.9 s
  round 1: the engine's render is off by 0.08 st in pitch (0.31 st over the attack), 0.03 dB in level, click +1.3 dB
kick(F#1, start=1.66khz, knee=172.3hz, snap=2.12ms, chirp=3.24khz, chirp_time=0.61ms, body=79.4ms, hold=95ms, sag=-1.9db, release=209.9ms, phase=6, click=-32.5db)
# left: pitch 0.08 st (attack 0.31 st), level 0.03 dB, click +1.3 dB (the record's has more)
```

`--hit` writes the averaged hit to a WAV, to hear what was fitted to. `drive=` and
`attack=` are not fitted: a record's saturation comes back as phase and click. In
`tatum design`, **Fit to reference** does the same to the sound's kick node once a record
is loaded, and its knobs move to the result.

## set

A set is a directory of numbered `.synth` files, each the whole rig at a moment,
walked in filename order. A step's header says how long it holds and what it is:
`# set: bars=32 phase=build energy=5`; every step is a song in the language of
[DSL.md](DSL.md), usually a rig (`use "_rig.synth"`) and what changes.

```
tatum set check  <dir> [--bars N] [--json]
tatum set render <dir> [-o set.wav] [--bars N] [--phrase 1] [--ramp 4] [--blend 0] [--perform script.txt]
tatum set next   <dir> <candidate.synth> [--json] [--max-voices N]
tatum set play   <dir> [--tui] [--auto] [--phrase 8] [--ramp 4] [--blend 0] [--device <name>] [--midi <name>] [--buffer <frames>] [--record <name>]
tatum set controls <dir> [--step N] [--bars 2]
```

- **`check`** validates every step and reports the set's arc.
- **`render`** walks the set the way it would be played, with real hot swaps, tempo
  ramps and blends, into one continuous WAV, and prints where each step starts.
  `--perform` plays a script of knobs, pads, keys and step moves on top, for review
  audio without the hardware.
- **`controls`** tries every control of every step the way a hand would -- each knob
  on each page turned end to end, each pad and trigger key held, the strip and the
  wheel thrown, with the key or pad a voice needs held when it needs one -- and prints
  per step the ones that changed nothing (`NOTHING`) and how much the others did.
- **`next`** is the gate a proposed step has to pass against the last one: it says yes
  or no and why. It is meant for an agent writing a set step by step.
- **`play`** plays it live. The space bar, a key or a pad asks for the next step, which
  lands on the next phrase line (`--phrase`, 8 bars by default). `--auto` lets the set
  walk itself by its headers, `--ramp` is how many bars a tempo change takes, `--blend`
  mixes two steps the way a DJ does. `--tui` runs full screen, with the steps and their
  cues ([TUI.md](TUI.md)). `--record take1` records the take: `take1.wav`, and
  `take1.txt`, a script of everything played that `render --perform` renders again
  sample for sample (see "Recording a take" below).

### Playing a set live

A set is a directory of numbered `.synth` files, each the whole rig at one moment
(`sets/` has five). `tatum set play <dir>` plays it with a controller in hand:

```
tatum set play sets/mine --phrase 8 --ramp 4
```

It starts on the first step. The space bar (or `n`, or →) asks for the next one, ←
for the one before, a digit for a step by number, and a pad can do the same with
`pad 48 > next`, `prev` or `step 3`; a song's `keyboard { }` block binds the
computer's keys to its performance scenes and to these moves (see "Zones, scenes and
the computer's keys" in [DSL.md](DSL.md)). A step's header can bring a scene in as it
lands: `# set: perform=drop`. What was asked for does not come in at once: it
lands on the next phrase line, the next bar that is a multiple of `--phrase` (8 by
default), so the set keeps its phrasing whoever is at the controls. The status line
counts down the bars to it. Asking for the step that plays cancels the move.

A step that needs a new engine is built in the last bar of the phrase and handed over
on the line, the way a save is: what the two steps share keeps playing and what leaves
rings out. A step that only changes values is sent on the line itself. A step at another
tempo starts at the tempo that was playing and ramps to its own over `--ramp` bars (4
by default; 0 jumps). Knobs, toggled tracks and held pads carry from step to step.

`--blend 8` mixes instead of handing over, the way a DJ does: the step that was playing
keeps going under the new one for 8 bars while it fades out and the new one fades in,
the two on the same tempo through the ramp, and the low end changes hands at the
midpoint in 50 ms so two basses never play at once. A step can ask for its own with
`# set: blend=8` in its header. It is for going between steps that have little in
common; steps built on one rig hand over well on the line.

`--auto` lets the set walk itself, the way `set render` does: each step holds the bars
its header gives and asks for the next in its last bar, so the hands are free for the
music. The phrase becomes 1 bar unless `--phrase` says otherwise, because a step's bars
need not be a multiple of 8. A key or a pad still moves the set at any time.

A bridge, a break or a build should not have to be watched. `# set: bars=16 auto`
makes one step walk on its own without `--auto`: it plays its bars and the next step
lands where they end, even off the phrase line. `auto=2` plays them twice first (and
`set render` plays the step for its bars times two). The TUI counts down to it
(`AUTO → next in 4 bars`, flashing in the last two). Shift+L keeps the whole step
looping instead; pressed again, it lets it go, at the end of its bars or, if they
have passed, on the next phrase line. Under `--auto` the same key keeps any step.

`# set: max=2` caps a step instead: it loops for the performer like any other, but
left alone it moves on by itself after two passes of its bars, so a set never sits on
one step waiting for a hand. The TUI says so quietly (`max x2 → next in 40 bars`) and
louder in its last four bars; Shift+L keeps it. `set render` plays such a step once,
as written.

`l` loops bars, the way a looper or a DJ player's loop does. Held, the bar it went
down in is the loop's first and the bar it comes up in its last; from the next bar
line those bars play again and again (`⟲ LOOP bars 5-8`). A tap lets it go and the
step plays on from where the music is: the bars looped do not count against its own,
so a step that moves on by itself waits while it loops. It is the sequence that
loops, not a recording: the knobs and faders still move what plays, and the `auto`
lanes go back with it. Knowing when a key comes up needs a terminal with the kitty
keyboard protocol (Ghostty, kitty, WezTerm, iTerm2); elsewhere one tap is the in and
the next the out. A pad or trigger key with `> loop` works the same way, held. A step
that lands ends the loop.

A step can carry its own practice sheet. `# cue: <bar> <what>` lines, with the bar of
the step counted from 1 and a fraction for the beat (`8.75` is bar 8, beat 4), show
under the steps in `set play --tui`: the bar of the step and its beat, the cue whose
bar is playing, and the next one counting down.

```
# set: bars=24 phase=08-amoladora energy=8
# cue: 17 B1 held + K3 from 0 to the top · the grinder: idle, scream, cut
# cue: 20.75 let go of B1
```

The file of the step playing is watched like `tatum watch` watches one: save it and the
edit plays. `q` or Ctrl-C quits and leaves the terminal as it was.

A step builds tension with `auto ... over N` (see "Lanes in a song without scenes" in [DSL.md](DSL.md#lanes-in-a-song-without-scenes)):
its lanes start on the step's first bar, whenever the step lands, and hold once done.

`tatum set render <dir> -o set.wav` walks the set the same way with nobody at the
controls: each step is asked for a bar before its header's `bars` run out, so it lands
there, the tempo ramps (`--ramp 4`), `blend=` in a header blends (`--blend` sets it for
every step), and the render is the set as it would be played. `--phrase 8` lands steps
on phrase lines as `play` does, moving a step whose predecessor ends off the line to
the next one; the default, 1, keeps every step to its header. It prints where each
step starts, `m:ss  name  bars  phase  note`, one line per step.

`--perform script.txt` plays a performance on top, for review audio without the
hardware. The script is one event a line, `<bar> <what>`, the bar counted from 0 at the
set's first downbeat and fractional:

```
# hiperespacio, one take
12.0   cc 74 64        # a knob or fader to 64
18.0   pad 44 110      # a pad down, struck at 110
19.0   pad 44 0        # and up
20.5   key 48 100      # a key down (velocity 0 lets it go)
21.0   bend 12000      # the pitch strip, 0..16383, 8192 at rest
35.0   next            # ask for the next step; also `prev`, `step 3`
40.0   perform drop    # a scene, as its computer key would call it
41.0   press pad 40 90 # aftertouch on a held pad (or `press key 45 90`; `press key 90`
                       # with no note is the whole channel's)
42.0   voice bass      # the knobs' page (also `voice next`, `voice prev`)
43.0   reset           # every knob back to the text, as the reset key does
50.0   loop down       # `l` down: a loop of bars; `loop up` is `l` let go
60.0   keep            # Shift+L: keep a step that would move on by itself
61.0   mute lead       # a track muted from the screen; `solo bass lead` solos
96.0   end             # stop here
```

The events go through the same planner the live session uses, against the `midi`
blocks of the step playing: knobs, toggles and held pads carry from step to step as in
`set play`, and a pad mapped to `next` moves the set. An event lands on the sample its
bar falls on, to within a block (3 ms). A script that moves through the set (`next`,
`prev`, `step`, or a pad mapped to one) is the only thing that does, and a move lands
on the next phrase line as it would live; one that does not leaves the steps to their
headers. Without `end`, a scripted walk stops when the last step reached has played its
header's bars and every event has happened. The render prints what the script did
under the step markers, in the script's bars, from 0: `bar 12.00: acid cutoff 1.2khz`,
`bar 35.00: asked for 4/12 04.synth, lands on bar 36`, `bar 36: now 4/12 04.synth`.
(`set play`'s status line counts bars from 1, as a performer does.)

### Recording a take

`tatum set play <dir> --record take1` plays the set as `set play` does and writes two
files as it goes: `take1.wav`, what came out, and `take1.txt`, every knob, fader, pad,
key, the strip and aftertouch, every step asked for, scene called, loop, page, reset,
mute and solo, each on the bar and the sample it landed on. Neither file may exist
already: a take is not written over another. `take1.wav` or `take1.txt` names the same
take; any other dot is part of the name (`--record take.v1` writes `take.v1.wav`).
`q` ends the take. A WAV cannot hold more than about 6 h 46 min; past that the WAV
stops, readable, and the script goes on.
If the WAV can no longer be written while the take plays (the disk full, the drive gone),
the status line says so then, in red on the screen, and the script goes on to the end: it
renders the whole take again. The WAV left behind opens, as far as it was written.

```
# take: phrase=8 ramp=4 blend=0 auto=off bars=32 steps=8c3f0e5a1d2b4c67
# a take of sets/mine, from `tatum set play --record`
# set render <dir> --perform <this file> plays it back, sample for sample
0.000000@0  cc 30 5                 # bass level 0.04
1.249524@110208  pad 41 110
1.500590@132352  next               # next: 2/9 02.synth, on bar 9
2.007075@177024  perform drop       # scene drop, on bar 4
6.218594@548480  cc 74 98           # acid cutoff 2.1khz
6.999365@617344  end
```

(At 120 BPM a bar is 88200 samples; an act lands on the first sample of the
128-sample block it was handed in on, which is why the samples are multiples of 128.)

`tatum set render <dir> --perform take1.txt -o again.wav` renders it again, and
`again.wav` is `take1.wav` byte for byte. A take's line gives its time as
`<bar>@<sample>`: the bar to read, from 0 as in any script, and the sample of the set
the act landed on, which is where the render lands it again (a script's bar alone is
only good to a block). A script whose every line has a sample acts in sample order,
any other in bar order, as before; a hand-written script can mix both. What follows
a `#` is what the act did, for the reader. The `# take:` line, read as such only as the
script's first line and only with its `key=value` fields (elsewhere it is a comment),
is how the set was played (`--phrase`, `--ramp`, `--blend`, `--auto`, the bars a step without `bars=`
holds) and `set render` plays it back that way, the set walked as `set play` walks it:
a step whose header says `auto` or `max=` moves on by itself and nothing but the take
asks for one. A flag given to `render` wins over the line, and the render says it is
then not the take; so it does when the steps' files have changed since (`steps=` is
their fingerprint). A take plays the files as they were when it started: they are
not watched while it records, the screen's edit keys say no, and a step edited
meanwhile still plays as it was loaded (as `set render` builds every step from the
text it loaded, not from the file when the step comes up).

To come back sample for sample the take is played the way `set render` plays: the
main thread renders the set a block at a time, a little ahead of the device, and
what the controller sent acts between two blocks. The audio callback only copies
those blocks out of a lock-free ring, and a thread of its own writes the WAV and the
script, so nothing in the callback allocates, waits or touches a file. Two things
follow. What the hands do is heard about 23 ms later than without `--record` (1024
frames, or two of the device's callbacks when they are bigger, counted at the
engine's rate when the device runs at another). And a dropout heard
live -- the machine late with a block -- is not in the take: the take is the set as
it was rendered, and the summary says how much silence the device played instead.

## tui-shot

```
tatum tui-shot <song.synth | set dir> [--step N] [--at <seconds>] [--size 160x48] [--font f.ttf] [--frames N] [-o shot.png]
```

A PNG of the `--tui` screen at a moment of a song or a set's step, without a terminal
or an audio device. Every picture in [TUI.md](TUI.md) was taken with it; its other
flags are there too.

## params

```
tatum params [bass|fm|keys|beats|track|fx] [--json]
```

Every module parameter with its range, units, default and what it does, as markdown, or
JSON with `--json`. [PARAMS.md](PARAMS.md) is its output, checked in CI.

## fmt

```
tatum fmt --units song.synth
```

Rewrites every module parameter written as a knob position (`cutoff 0.1`) in its units
(`cutoff 800hz`), with as few decimals as read back to the same knob, so the song sounds
the same.

## Solo and mute

`render`, `play`, `watch` and `debug` take `--solo` and `--mute` with track names,
comma-separated or with the flag repeated. A muted track is taken to level 0
everywhere, level automation included. A muted kick still drives the sidechain, so
what is left pumps the way it does in the mix.

## Building for another sample rate

The engine renders at 44.1 kHz. A build can choose another rate, for a machine
that cannot afford that many samples a second or a sound card that runs at
48 kHz without resampling:

```
TATUM_SAMPLE_RATE=32000 cargo build --release -p tatum-cli
```

Without the variable the build is the one there has always been: every song
renders bit for bit as before. With it, what is tuned in time stays in time:
the reverb, the chorus and the limiter keep their lengths in milliseconds, a
drum's decay its time constant, a glide its speed, and the loudness every song
is brought to is measured with filters designed for that rate.

What a lower rate costs is treble. The highest frequency a rate can carry is
half of it:

| rate | treble up to | CPU against 44.1 kHz | sounds |
|---|---|---|---|
| 48 kHz | 24 kHz | about 8% more | the same |
| 44.1 kHz | 22 kHz | — | the reference |
| 32 kHz | 16 kHz | about 30% less | close: a little less air on hats and cymbals |
| 22.05 kHz | 11 kHz | about half | audibly duller |

The click finder in the render's report is tuned at 44.1 kHz. Below it, a fast
attack falls on fewer samples and can read as a click; the report says so when
the build is at another rate. It is a build setting rather than an option
because several buffers have a fixed size in samples; a microcontroller's
firmware is built for one rate anyway.
