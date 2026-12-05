//! Moving through a set while it plays, for `tatum set play`.
//!
//! The performer asks for a step (a pad, the space bar, a number) and it
//! comes in on the next phrase line, not at once: the set keeps its phrasing
//! whoever is at the controls. A step that needs a new engine is built during
//! the last bar of the phrase and handed over on the bar line, the way a save
//! is; one that only changes values is held and sent on the line itself. A
//! step at another tempo starts at the tempo that was playing and ramps to
//! its own over a few bars, so the floor never hears the tempo jump.

use std::path::PathBuf;

use tatum_core::live::{FastOp, Generation, LivePlanner, Plan};

use crate::include::Source;
use crate::set::Step;

/// Where the set is asked to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Next,
    Prev,
    /// By position, counting from 1.
    To(usize),
}

struct Ramp {
    from: f32,
    to: f32,
    /// Seconds into the session, as the caller counts them.
    start: f32,
    secs: f32,
    generation: Generation,
}

pub struct SetNav {
    pub steps: Vec<Step>,
    /// The step playing.
    pub current: usize,
    /// Asked for and not yet sent.
    queued: Option<usize>,
    /// Bars in a phrase: a step lands on a bar that is a multiple of this.
    pub phrase: usize,
    /// Bars a tempo change takes. 0 jumps.
    pub ramp_bars: f32,
    /// Bars the outgoing step keeps playing under a new engine, DJ style; a
    /// step's own `# set: blend=` wins. 0 hands over on the line.
    pub blend_bars: f32,
    /// A step that only changes values, waiting for the phrase line.
    held: Option<(Plan, usize, f32, f32)>,
    /// A swap sent and not yet landed: the step, and the tempo to ramp from and to.
    in_flight: Option<(usize, f32, f32)>,
    ramp: Option<Ramp>,
    /// The bar a queued step was last built on, so it is built once.
    built_on: Option<usize>,
    /// The step the bar count below belongs to, and the bar it started on.
    counted: usize,
    started: usize,
    /// `set play --auto`: each step asks for the next on its own when its
    /// header's bars run out, the way `set render` walks a set, so the
    /// performer's hands are free for the music. A key or a pad still moves.
    pub auto: bool,
    /// A step whose header says `auto` moves on by itself after its passes.
    /// Off where something else walks the set (`set render`).
    pub headers: bool,
    /// The performer kept the step playing: no move on its own until they
    /// let it go. Every step lands with it off.
    pub looping: bool,
    /// The bar a move the step asked for itself lands on: where its bars
    /// end, which need not be a phrase line.
    land_at: Option<usize>,
    /// A loop of bars caught by hand (`l` held): the bar it starts on and,
    /// once closed, how many bars it is. The engine plays them again; the
    /// bar count here keeps going, and `music` says where the step is.
    pub bar_loop: Option<(usize, Option<usize>)>,
    /// Build each step from the text loaded with the set, not from its file
    /// as it is when the step is built: a render, and a take, which has to
    /// play back what was heard however the files change meanwhile.
    pub frozen: bool,
}

impl SetNav {
    pub fn new(steps: Vec<Step>, phrase: usize, ramp_bars: f32) -> Self {
        Self {
            steps,
            current: 0,
            queued: None,
            phrase: phrase.max(1),
            ramp_bars,
            blend_bars: 0.0,
            held: None,
            in_flight: None,
            ramp: None,
            built_on: None,
            counted: 0,
            started: 0,
            auto: false,
            headers: true,
            looping: false,
            land_at: None,
            bar_loop: None,
            frozen: false,
        }
    }

    /// The bar the music is on: inside a closed loop, the loop's bar.
    fn music(&self, bar: usize) -> usize {
        match self.bar_loop {
            Some((start, Some(len))) if bar >= start + len => start + (bar - start) % len,
            _ => bar,
        }
    }

    /// `l` down (or a `loop` pad): a loop starts on the bar playing; with
    /// one open, it closes on this bar; with one playing, it is let go and
    /// the step goes on from where the music is. Returns what to send the
    /// engine and what to tell the performer.
    pub fn loop_press(&mut self, bar: usize) -> (FastOp, String) {
        match self.bar_loop {
            None => {
                self.bar_loop = Some((bar, None));
                (FastOp::LoopIn, format!("loop in: bar {}", self.bar_in_step(bar)))
            }
            Some((_, None)) => self.loop_close(bar).expect("open"),
            Some((_, Some(_))) => {
                // The bars looped do not count against the step's own.
                self.started += bar - self.music(bar);
                self.bar_loop = None;
                (FastOp::LoopExit, String::from("loop out: on from here"))
            }
        }
    }

    /// `l` let go: an open loop is the bars it was held over, this one
    /// included.
    pub fn loop_release(&mut self, bar: usize) -> Option<(FastOp, String)> {
        self.loop_close(bar)
    }

    fn loop_close(&mut self, bar: usize) -> Option<(FastOp, String)> {
        let (start, None) = self.bar_loop? else { return None };
        let bars = bar.saturating_sub(start) + 1;
        self.bar_loop = Some((start, Some(bars)));
        let from = start.saturating_sub(self.started) + 1;
        Some((
            FastOp::LoopOut { bars },
            format!(
                "loop: bar{} {} · l lets it go",
                if bars == 1 { "" } else { "s" },
                if bars == 1 { from.to_string() } else { format!("{}-{}", from, from + bars - 1) }
            ),
        ))
    }

    /// The loop on screen: its first bar in the step, and its length once
    /// closed.
    pub fn loop_view(&self) -> Option<(usize, Option<usize>)> {
        self.bar_loop.map(|(start, len)| (start.saturating_sub(self.started) + 1, len))
    }

    /// Whether the step playing moves on by itself: `--auto`, or its own
    /// `auto` header, and not kept by the performer.
    pub fn moves_on(&self) -> bool {
        self.own() && !self.looping && self.bar_loop.is_none() && self.current + 1 < self.steps.len()
    }

    /// The bar the step playing runs out on.
    fn ends(&self) -> usize {
        let s = &self.steps[self.current];
        self.started + s.bars as usize * s.passes().unwrap_or(1) as usize
    }

    /// Whether the step playing moves on by itself, kept or not: `--auto`,
    /// or its own `auto` or `max` header.
    fn own(&self) -> bool {
        self.auto || (self.headers && self.steps[self.current].passes().is_some())
    }

    /// Bars until the step playing moves on by itself, while it will.
    pub fn moves_in(&self, bar: usize) -> Option<usize> {
        (self.moves_on() && self.waiting(bar).is_none()).then(|| self.ends().saturating_sub(self.music(bar)).max(1))
    }

    /// The pass of an `auto=N` step playing, from 1, and N.
    pub fn pass(&self, bar: usize) -> Option<(usize, usize)> {
        let step = &self.steps[self.current];
        let n = step.passes().filter(|n| *n > 1)? as usize;
        let into = self.music(bar).saturating_sub(self.started) / (step.bars as usize).max(1);
        Some(((into + 1).min(n), n))
    }

    /// Shift+L: keep the step playing, or let it move on again.
    /// A move it already asked for is called off while it can be. Returns
    /// what to tell the performer.
    pub fn toggle_loop(&mut self, bar: usize) -> String {
        if !self.own() {
            return format!("{} loops until you move", self.describe(self.current));
        }
        self.looping = !self.looping;
        if !self.looping {
            let left = self.ends().saturating_sub(bar);
            return if left > 0 {
                format!("auto: moves on in {} bar{}", left, if left == 1 { "" } else { "s" })
            } else {
                String::from("auto: moves on at the next line")
            };
        }
        // A move it asked for itself and that only waits for its line is
        // dropped; a new engine already sent cannot be called back.
        if self.land_at.is_some() {
            if self.in_flight.is_some() {
                self.looping = false;
                return String::from("too late: the next step is on its way");
            }
            self.queued = None;
            self.held = None;
            self.land_at = None;
        }
        format!("loop: {} stays until you move", self.describe(self.current))
    }

    /// The bar of the step playing, from 1, for a performer reading cues.
    pub fn bar_in_step(&self, bar: usize) -> usize {
        self.music(bar).saturating_sub(self.started) + 1
    }

    pub fn path(&self) -> PathBuf {
        self.steps[self.current].path.clone()
    }

    /// `3/20 001.synth murk` for a step.
    pub fn describe(&self, i: usize) -> String {
        let s = &self.steps[i];
        let mut d = format!("{}/{} {}", i + 1, self.steps.len(), s.name());
        if !s.phase.is_empty() {
            d += &format!("  {}", s.phase);
        }
        match (s.auto, s.max) {
            (Some(1), _) => d += "  (auto)",
            (Some(n), _) => d += &format!("  (auto x{})", n),
            (None, Some(n)) => d += &format!("  (max x{})", n),
            (None, None) => {}
        }
        d
    }

    /// Queue a move. Returns what to tell the performer.
    pub fn ask(&mut self, m: Move, bar: usize) -> String {
        self.land_at = None;
        self.ask_inner(m, bar)
    }

    fn ask_inner(&mut self, m: Move, bar: usize) -> String {
        let from = self.queued.unwrap_or(self.current);
        let last = self.steps.len() - 1;
        let to = match m {
            Move::Next if from >= last => return String::from("already on the last step"),
            Move::Prev if from == 0 => return String::from("already on the first step"),
            Move::Next => from + 1,
            Move::Prev => from - 1,
            Move::To(n) if n == 0 || n > self.steps.len() => {
                return format!("no step {}: the set has {}", n, self.steps.len())
            }
            Move::To(n) => n - 1,
        };
        if to == self.current && self.queued.is_some() {
            self.queued = None;
            self.built_on = None;
            return format!("stays on {}", self.describe(to));
        }
        self.queued = Some(to);
        self.built_on = None;
        format!("next: {}, on bar {}", self.describe(to), self.landing(bar) + 1)
    }

    /// The bar the next phrase starts on, counting from 0.
    fn next_line(&self, bar: usize) -> usize {
        (bar / self.phrase + 1) * self.phrase
    }

    /// The bar a move asked for now lands on: where the step's own bars end
    /// when it asked, else the next phrase line.
    fn landing(&self, bar: usize) -> usize {
        self.land_at.filter(|l| *l > bar).unwrap_or_else(|| self.next_line(bar))
    }

    /// Bars until the queued step lands, for the status line.
    pub fn waiting(&self, bar: usize) -> Option<(usize, usize)> {
        let q = self.queued.or(self.held.as_ref().map(|h| h.1)).or(self.in_flight.map(|f| f.0))?;
        Some((q, self.landing(bar).saturating_sub(bar).max(1)))
    }

    /// Called every tick with the bar the player is in, the tempo playing,
    /// the generation it runs and the seconds since the session started.
    /// Returns plans to send, and lines to print.
    pub fn tick(
        &mut self,
        bar: usize,
        tempo: f32,
        generation: Generation,
        now: f32,
        planner: &mut LivePlanner,
    ) -> (Vec<Plan>, Vec<String>) {
        let (mut plans, mut said) = (Vec::new(), Vec::new());
        // A step lands on a bar line and the next tick sees it in that same
        // bar, so this is where it started.
        if self.current != self.counted {
            self.counted = self.current;
            self.started = bar;
            self.looping = false;
            self.land_at = None;
            // A step that only changed values runs on the same engine: its
            // loop has to be let go.
            if self.bar_loop.take().is_some() {
                plans.push(Plan::Control { base: generation, op: FastOp::LoopExit });
            }
        }
        // In its last bar, a step asks for the next one, which then lands
        // on the line its bars end on.
        let ends = self.ends();
        if self.moves_on()
            && self.queued.is_none()
            && self.held.is_none()
            && self.in_flight.is_none()
            && bar + 1 >= ends
            && self.built_on.is_none_or(|b| b < self.started)
        {
            // Let go after its bars ran out, it waits for the phrase line.
            self.land_at = Some(ends).filter(|e| *e > bar);
            said.push(format!("auto {}", self.ask_inner(Move::Next, bar)));
        }

        // A values-only step waiting for its line: the bar after the one it
        // was built in.
        if let Some((_, _, _, _)) = &self.held {
            if self.built_on.is_some_and(|b| bar > b) {
                let (plan, step, from, to) = self.held.take().expect("held");
                plans.push(plan);
                self.current = step;
                said.push(format!("now {}", self.describe(step)));
                if from != to && self.ramp_bars > 0.0 {
                    // The edit set the new tempo; put the old one back in the
                    // same breath and walk there.
                    plans.push(Plan::Control { base: generation, op: FastOp::Tempo(from) });
                    self.ramp = Some(self.new_ramp(from, to, generation, now));
                }
            }
        }

        // A queued step, built in the last bar of the phrase.
        if let Some(step) = self.queued {
            let last_bar = bar + 1 >= self.landing(bar);
            if (last_bar || self.phrase == 1) && self.built_on != Some(bar) {
                self.built_on = Some(bar);
                self.queued = None;
                // Live, the file as it is now: a step can be edited before it
                // plays. Frozen, the text loaded with the set.
                let loaded = if self.frozen { Ok(None) } else { Source::load(&self.steps[step].path).map(Some) };
                match loaded {
                    Err(e) => said.push(format!("{}: {}", self.describe(step), e)),
                    Ok(source) => match planner
                        .plan(source.as_ref().map_or(self.steps[step].src.as_str(), |s| s.text.as_str()), generation)
                    {
                        Err(err) => {
                            match &source {
                                Some(src) => src.print_errors(&err),
                                None => said.push(format!("{}: {}", self.describe(step), crate::set::describe(&err))),
                            }
                            said.push(format!("{} does not compile; staying", self.describe(step)));
                        }
                        Ok(Plan::Unchanged) => {
                            self.current = step;
                            said.push(format!("now {} (same as before)", self.describe(step)));
                        }
                        Ok(mut plan @ Plan::Swap { .. }) => {
                            let mut to = tempo;
                            if let Plan::Swap { engine, blend_bars, .. } = &mut plan {
                                *blend_bars = self.steps[step].blend.unwrap_or(self.blend_bars);
                                to = engine.tempo();
                                if to != tempo && self.ramp_bars > 0.0 {
                                    engine.set_tempo(tempo);
                                }
                            }
                            plans.push(plan);
                            self.in_flight = Some((step, tempo, to));
                        }
                        Ok(plan) => {
                            // Values only: it would apply the moment it is
                            // sent, so it waits for the line. Its tempo is
                            // read from the text.
                            let text = source.as_ref().map_or(self.steps[step].src.as_str(), |s| s.text.as_str());
                            let to = src_tempo(text).unwrap_or(tempo);
                            self.held = Some((plan, step, tempo, to));
                        }
                    },
                }
            }
        }

        if let Some(r) = &self.ramp {
            let t = ((now - r.start) / r.secs).clamp(0.0, 1.0);
            let bpm = r.from + (r.to - r.from) * t;
            plans.push(Plan::Control { base: r.generation, op: FastOp::Tempo(bpm) });
            if t >= 1.0 {
                self.ramp = None;
            }
        }
        (plans, said)
    }

    /// The player swapped in a new engine. Returns what to print, if it was
    /// a step landing.
    pub fn landed(&mut self, generation: Generation, now: f32) -> Option<String> {
        let (step, from, to) = self.in_flight.take()?;
        self.current = step;
        if from != to && self.ramp_bars > 0.0 {
            self.ramp = Some(self.new_ramp(from, to, generation, now));
        }
        Some(format!("now {}", self.describe(step)))
    }

    fn new_ramp(&self, from: f32, to: f32, generation: Generation, now: f32) -> Ramp {
        let bars = self.ramp_bars.max(0.0);
        // Seconds for `bars` bars at the tempo halfway through the ramp.
        let secs = bars * 4.0 * 60.0 / ((from + to) / 2.0);
        Ramp { from, to, start: now, secs: secs.max(0.01), generation }
    }
}

/// The `tempo` line of a step, for a step that is applied as a value edit.
fn src_tempo(text: &str) -> Option<f32> {
    text.lines().find_map(|l| l.trim().strip_prefix("tempo ")?.split_whitespace().next()?.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tatum_core::live::LivePlayer;
    use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

    const BASE: &str = r#"
tempo 120
module beats kit { kick_level 100% }
module bass acid { cutoff 800hz }
pattern beat { kick: X - - - X - - - X - - - X - - - }
pattern line { 1.2 - 1.2 - 5.1 - 1.2 - }
track drums { play beat using kit out > master }
track bass  { play line using acid out > master }
"#;

    /// A set in a fresh directory: the base, the base with only a value
    /// changed, and the base faster with a track more.
    fn set_dir() -> std::path::PathBuf {
        // One directory per call: the tests run in parallel and each removes
        // its own when it is done.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tatum-setnav-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("01.synth"), BASE).unwrap();
        std::fs::write(dir.join("02.synth"), BASE.replace("cutoff 800hz", "cutoff 2khz")).unwrap();
        let faster =
            BASE.replace("tempo 120", "tempo 128") + "track echo { play line using acid level 0.3 out > master }\n";
        std::fs::write(dir.join("03.synth"), faster).unwrap();
        dir
    }

    /// Plays the set, calling `at_bar` once at the start of each bar with
    /// the navigation; returns, per bar, the step playing and the tempo.
    fn play(bars: usize, at_bar: impl FnMut(usize, &mut SetNav)) -> Vec<(usize, f32)> {
        let dir = set_dir();
        let steps = crate::set::load(&dir, 32).unwrap();
        let seen = play_nav(bars, SetNav::new(steps, 4, 2.0), at_bar);
        let _ = std::fs::remove_dir_all(&dir);
        seen
    }

    fn play_nav(bars: usize, nav: SetNav, mut at_bar: impl FnMut(usize, &mut SetNav)) -> Vec<(usize, f32)> {
        play_nav_ops(bars, nav, |bar, nav| {
            at_bar(bar, nav);
            Vec::new()
        })
    }

    /// `play_nav`, sending the engine what `at_bar` returns, as the session
    /// does for a key.
    fn play_nav_ops(
        bars: usize,
        mut nav: SetNav,
        mut at_bar: impl FnMut(usize, &mut SetNav) -> Vec<FastOp>,
    ) -> Vec<(usize, f32)> {
        let mut planner = LivePlanner::new();
        let mut player = LivePlayer::new();
        let first = Source::load(&nav.path()).unwrap();
        player.apply(planner.plan(&first.text, player.generation()).unwrap());
        player.start();
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let mut seen = Vec::new();
        let mut rendered = 0usize;
        while seen.len() < bars {
            let now = rendered as f32 / SAMPLE_RATE;
            let e = player.engine().unwrap();
            let (bar, tempo) = (e.current_bar(), e.tempo());
            let first_block = bar == seen.len();
            if first_block {
                for op in at_bar(bar, &mut nav) {
                    player.apply(Plan::Control { base: player.generation(), op });
                }
            }
            let (plans, _) = nav.tick(bar, tempo, player.generation(), now, &mut planner);
            for p in plans {
                player.apply(p);
            }
            if first_block {
                seen.push((nav.current, player.engine().unwrap().tempo()));
            }
            if player.process(&mut l, &mut r).is_some() {
                nav.landed(player.generation(), now);
            }
            while player.take_retired().is_some() {}
            rendered += BLOCK_SIZE;
        }
        seen
    }

    /// `--auto`: each step holds its header's bars and the next comes in on
    /// its own, on the bar it should, whatever the lengths.
    #[test]
    fn an_auto_set_walks_its_headers() {
        let dir = set_dir();
        for (f, bars) in [("01.synth", 3), ("02.synth", 2), ("03.synth", 5)] {
            let text = std::fs::read_to_string(dir.join(f)).unwrap();
            std::fs::write(dir.join(f), format!("# set: bars={bars}\n# cue: 2 B1 the grinder\n{text}")).unwrap();
        }
        let steps = crate::set::load(&dir, 32).unwrap();
        assert_eq!(steps[0].cues, [(2.0, String::from("B1 the grinder"))]);
        let mut nav = SetNav::new(steps, 1, 0.0);
        nav.auto = true;
        let mut counted = Vec::new();
        let seen = play_nav(9, nav, |bar, nav| counted.push(nav.bar_in_step(bar)));
        let _ = std::fs::remove_dir_all(&dir);
        let steps: Vec<usize> = seen.iter().map(|s| s.0).collect();
        assert_eq!(steps, [0, 0, 0, 1, 1, 2, 2, 2, 2], "{steps:?}");
        // The bar of the step a performer reads, one behind the landing:
        // the step is counted from the tick after it lands.
        assert_eq!(&counted[..3], &[1, 2, 3], "{counted:?}");
    }

    /// A set whose steps carry these headers, played with `phrase` bars to
    /// a phrase; `at_bar` runs at the start of each bar.
    fn play_headers(
        headers: [&str; 3],
        phrase: usize,
        bars: usize,
        at_bar: impl FnMut(usize, &mut SetNav),
    ) -> Vec<usize> {
        let dir = set_dir();
        for (f, h) in ["01.synth", "02.synth", "03.synth"].iter().zip(headers) {
            let text = std::fs::read_to_string(dir.join(f)).unwrap();
            std::fs::write(dir.join(f), format!("{h}\n{text}")).unwrap();
        }
        let steps = crate::set::load(&dir, 32).unwrap();
        let seen = play_nav(bars, SetNav::new(steps, phrase, 0.0), at_bar);
        let _ = std::fs::remove_dir_all(&dir);
        seen.iter().map(|s| s.0).collect()
    }

    /// A bridge moves on by itself where its bars end, off the phrase line,
    /// without `--auto`; the step after it, with no `auto`, stays.
    #[test]
    fn an_auto_step_moves_on_by_itself_where_its_bars_end() {
        let steps = play_headers(["# set: bars=3 auto", "# set: bars=2", "# set: bars=2"], 4, 10, |_, _| {});
        assert_eq!(steps, [0, 0, 0, 1, 1, 1, 1, 1, 1, 1], "{steps:?}");
    }

    #[test]
    fn auto_n_plays_the_step_n_times() {
        let steps = play_headers(["# set: bars=2 auto=3", "# set: bars=2", "# set: bars=2"], 8, 8, |_, _| {});
        assert_eq!(steps, [0, 0, 0, 0, 0, 0, 1, 1], "{steps:?}");
        let dir = set_dir();
        std::fs::write(dir.join("00.synth"), format!("# set: bars=4 auto=2 phase=x\n{BASE}")).unwrap();
        let loaded = crate::set::load(&dir, 32).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((loaded[0].auto, loaded[0].length()), (Some(2), 8));
        assert_eq!((loaded[1].auto, loaded[1].length()), (None, 32));
    }

    /// `max=2`: live, a step left alone moves on after two passes; the
    /// render plays it once.
    #[test]
    fn a_step_with_a_max_moves_on_after_that_many_passes() {
        let steps = play_headers(["# set: bars=2 max=2", "# set: bars=2", "# set: bars=2"], 1, 7, |_, _| {});
        assert_eq!(steps, [0, 0, 0, 0, 1, 1, 1], "{steps:?}");
        let dir = set_dir();
        std::fs::write(dir.join("00.synth"), format!("# set: bars=4 max=3\n{BASE}")).unwrap();
        let loaded = crate::set::load(&dir, 32).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((loaded[0].max, loaded[0].passes(), loaded[0].length()), (Some(3), Some(3), 4));
    }

    /// Kept before its end, the step loops; let go after its end has
    /// passed, it moves on at the next phrase line.
    #[test]
    fn a_kept_step_loops_until_it_is_let_go() {
        let steps = play_headers(["# set: bars=2 auto", "# set: bars=2", "# set: bars=2"], 4, 12, |bar, nav| {
            if bar == 1 {
                assert!(nav.moves_in(bar).is_some());
                nav.toggle_loop(bar);
                assert_eq!(nav.moves_in(bar), None);
            }
            if bar == 5 {
                nav.toggle_loop(bar);
            }
        });
        assert_eq!(steps, [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1], "{steps:?}");
    }

    /// Kept after it asked for the next, while that waits for its line:
    /// the move is called off.
    #[test]
    fn keeping_a_step_calls_off_the_move_it_asked_for() {
        let steps = play_headers(["# set: bars=2 auto", "# set: bars=2", "# set: bars=2"], 1, 5, |bar, nav| {
            if bar == 2 {
                assert!(nav.waiting(bar).is_some());
                nav.toggle_loop(bar);
            }
        });
        assert_eq!(steps, [0, 0, 0, 0, 0], "{steps:?}");
    }

    /// `l` held over bars 2 and 3 of a step that moves on by itself: they
    /// loop, the step stays, and let go it plays on from where the music is
    /// and moves on when its own bars are done.
    #[test]
    fn a_loop_of_bars_holds_the_step_and_lets_it_go_where_the_music_is() {
        let dir = set_dir();
        for (f, h) in
            ["01.synth", "02.synth", "03.synth"].iter().zip(["# set: bars=6 auto", "# set: bars=4", "# set: bars=4"])
        {
            let text = std::fs::read_to_string(dir.join(f)).unwrap();
            std::fs::write(dir.join(f), format!("{h}\n{text}")).unwrap();
        }
        let steps = crate::set::load(&dir, 32).unwrap();
        let mut music = Vec::new();
        let seen = play_nav_ops(15, SetNav::new(steps, 1, 0.0), |bar, nav| {
            let mut ops = Vec::new();
            if bar == 1 {
                ops.push(nav.loop_press(bar).0);
            }
            if bar == 2 {
                ops.push(nav.loop_release(bar).unwrap().0);
            }
            if bar == 9 {
                // Let go in bar 10, the loop's first bar again (bar 2 of the step).
                ops.push(nav.loop_press(bar).0);
            }
            music.push(nav.bar_in_step(bar));
            ops
        });
        let _ = std::fs::remove_dir_all(&dir);
        let steps: Vec<usize> = seen.iter().map(|s| s.0).collect();
        // Bars of the step as the music has them, from 1: 2 and 3 over and
        // over; let go on a 2, on to 3, 4, 5, 6 and then the next step.
        assert_eq!(&music[..10], &[1, 2, 3, 2, 3, 2, 3, 2, 3, 2], "{music:?}");
        assert_eq!(&music[10..14], &[3, 4, 5, 6], "{music:?}");
        assert_eq!(steps, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1], "{steps:?}");
    }

    #[test]
    fn a_step_asked_for_mid_phrase_lands_on_the_next_phrase_line() {
        let seen = play(14, |bar, nav| {
            if bar == 1 || bar == 5 {
                nav.ask(Move::Next, bar);
            }
        });
        let steps: Vec<usize> = seen.iter().map(|s| s.0).collect();
        // Asked in bar 2 and bar 6 (counting from 1): in on bars 5 and 9.
        assert_eq!(&steps[..4], &[0, 0, 0, 0]);
        assert_eq!(&steps[4..8], &[1, 1, 1, 1], "{steps:?}");
        assert_eq!(steps[8], 2, "{steps:?}");
    }

    #[test]
    fn a_faster_step_ramps_from_the_tempo_that_was_playing() {
        let seen = play(14, |bar, nav| {
            if bar == 1 {
                nav.ask(Move::To(3), bar);
            }
        });
        let tempos: Vec<f32> = seen.iter().map(|s| s.1).collect();
        // Lands on bar 5 at 120, not 128, and is at 128 two bars later.
        assert_eq!(seen[4].0, 2);
        assert!((tempos[4] - 120.0).abs() < 1.0, "jumped: {tempos:?}");
        assert!(tempos[5] > 120.5 && tempos[5] < 127.5, "no ramp: {tempos:?}");
        assert!((tempos[8] - 128.0).abs() < 0.01, "{tempos:?}");
    }

    /// A two-step set for the ear of a test: a hat every half bar, and in
    /// the step that has `echo` a bus that is only `delay(1/8)` with no
    /// feedback, so each hat is followed by one echo of it. The step
    /// without it plays the hat alone, or nothing at all (`silent`).
    fn echo_step(tempo: u32, echo: bool, silent: bool) -> String {
        let level = if silent { "level 0" } else { "" };
        let mut src = format!(
            "tempo {tempo}\nmodule beats kit {{ hihat_level 1.0 hihat_decay 0.02 }}\n\
             pattern b {{ hat: X - - - - - - - X - - - - - - - }}\n\
             track dry {{ play b using kit {level} out > master }}\n"
        );
        if echo {
            src += "bus echo\necho { in > delay(1/8, 0) > master }\ntrack wet { play b using kit out > echo }\n";
        }
        src
    }

    /// Plays the two steps, asking for the second in bar 2, so that it lands
    /// on bar 5. Returns the left channel from the landing on, and the tempo
    /// at every sample of it.
    fn hear_the_move(first: &str, second: &str, ramp_bars: f32, blend_bars: f32, bars: usize) -> (Vec<f32>, Vec<f32>) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tatum-setnav-echo-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("01.synth"), first).unwrap();
        std::fs::write(dir.join("02.synth"), second).unwrap();
        let mut nav = SetNav::new(crate::set::load(&dir, 32).unwrap(), 4, ramp_bars);
        nav.blend_bars = blend_bars;

        let mut planner = LivePlanner::new();
        let mut player = LivePlayer::new();
        let text = Source::load(&nav.path()).unwrap();
        player.apply(planner.plan(&text.text, player.generation()).unwrap());
        player.start();
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let (mut heard, mut tempos) = (Vec::new(), Vec::new());
        let (mut rendered, mut asked, mut landed) = (0usize, false, false);
        while player.engine().unwrap().current_bar() < bars {
            let now = rendered as f32 / SAMPLE_RATE;
            let e = player.engine().unwrap();
            let (bar, tempo) = (e.current_bar(), e.tempo());
            if bar == 1 && !asked {
                asked = true;
                nav.ask(Move::Next, bar);
            }
            let (plans, _) = nav.tick(bar, tempo, player.generation(), now, &mut planner);
            for p in plans {
                player.apply(p);
            }
            let tempo = player.engine().unwrap().tempo();
            if player.process(&mut l, &mut r).is_some() {
                nav.landed(player.generation(), now);
                landed = true;
                // The swap is somewhere inside this block; what is asked
                // about starts well after it.
            }
            while player.take_retired().is_some() {}
            if landed {
                heard.extend_from_slice(&l);
                tempos.extend(std::iter::repeat_n(tempo, BLOCK_SIZE));
            }
            rendered += BLOCK_SIZE;
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(landed, "the second step never came in");
        (heard, tempos)
    }

    /// Each hat and how long after it its echo came: (where the hat is, in
    /// samples, and the seconds to the next burst), for the bursts that have
    /// another within 0.4 s (the next hat is half a bar away). Bursts are
    /// found against the loudest of the second around them, so that a step
    /// fading out under a blend is still read.
    fn hats_and_echoes(l: &[f32]) -> Vec<(usize, f32)> {
        let window = SAMPLE_RATE as usize;
        let quiet = (SAMPLE_RATE * 0.03) as usize;
        let mut starts = Vec::new();
        let mut last_loud: Option<usize> = None;
        for (chunk, part) in l.chunks(window).enumerate() {
            let around =
                &l[(chunk * window).saturating_sub(window / 2)..((chunk + 1) * window + window / 2).min(l.len())];
            let peak = around.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            if peak < 1e-3 {
                continue;
            }
            for (k, s) in part.iter().enumerate() {
                let i = chunk * window + k;
                if s.abs() > peak * 0.2 {
                    if last_loud.is_none_or(|p| i - p > quiet) {
                        starts.push(i);
                    }
                    last_loud = Some(i);
                }
            }
        }
        starts.windows(2).map(|w| (w[0], (w[1] - w[0]) as f32 / SAMPLE_RATE)).filter(|(_, gap)| *gap < 0.4).collect()
    }

    /// Every echo is an eighth of the tempo that was playing while it was in
    /// the line: no shorter than an eighth at the fastest tempo between the
    /// hat and the echo, no longer than one at the slowest. A halved echo (a
    /// sixteenth) is far outside that.
    fn assert_eighths(what: &str, heard: &[f32], tempos: &[f32], at_least: usize) -> Vec<f32> {
        let pairs = hats_and_echoes(heard);
        assert!(pairs.len() >= at_least, "{what}: only {} hats with an echo: {pairs:?}", pairs.len());
        for &(at, gap) in &pairs {
            let until = (at + (gap * SAMPLE_RATE) as usize).min(tempos.len() - 1);
            let during = &tempos[at..=until];
            let fastest = during.iter().fold(f32::MIN, |m, t| m.max(*t));
            let slowest = during.iter().fold(f32::MAX, |m, t| m.min(*t));
            assert!(
                gap > 30.0 / fastest - 0.004 && gap < 30.0 / slowest + 0.004,
                "{what}: {:.2} s in, at {slowest:.1} to {fastest:.1} BPM, the echo is {gap:.4} s after its hat; an eighth is {:.4} to {:.4} s. All: {pairs:?}",
                at as f32 / SAMPLE_RATE,
                30.0 / fastest,
                30.0 / slowest
            );
        }
        pairs.iter().map(|p| p.1).collect()
    }

    /// A step comes in at the tempo of the one before it and walks to its
    /// own. Its chain delay plays the written eighth all the way: the line
    /// used to be cut to the step's own tempo (an eighth at 150 BPM and a
    /// fifth more, 0.24 s), so at the 120 it came in at (0.25 s) it played a
    /// sixteenth, and jumped to the eighth where the ramp passed 125 BPM.
    #[test]
    fn a_step_that_ramps_up_to_its_tempo_keeps_its_echo_whole() {
        let (heard, tempos) = hear_the_move(&echo_step(120, false, false), &echo_step(150, true, false), 4.0, 0.0, 12);
        assert!((tempos[0] - 120.0).abs() < 1.0 && (tempos[tempos.len() - 1] - 150.0).abs() < 0.01);
        let gaps = assert_eighths("120 up to 150", &heard, &tempos, 10);
        assert!((gaps[0] - 0.25).abs() < 0.01, "the first echo of the step: {gaps:?}");
        assert!((gaps[gaps.len() - 1] - 0.2).abs() < 0.002, "{gaps:?}");
    }

    /// The other way the step comes in faster than it is written, which a
    /// line cut to its own tempo held as well: here for the whole of the
    /// rule, not because it ever failed.
    #[test]
    fn a_step_that_ramps_down_to_its_tempo_keeps_its_echo_whole() {
        let (heard, tempos) = hear_the_move(&echo_step(150, false, false), &echo_step(120, true, false), 4.0, 0.0, 12);
        assert!((tempos[0] - 150.0).abs() < 1.0 && (tempos[tempos.len() - 1] - 120.0).abs() < 0.01);
        let gaps = assert_eighths("150 down to 120", &heard, &tempos, 10);
        assert!((gaps[0] - 0.2).abs() < 0.01, "the first echo of the step: {gaps:?}");
        assert!((gaps[gaps.len() - 1] - 0.25).abs() < 0.002, "{gaps:?}");
    }

    /// Under a blend the step going out follows the tempo of the one coming
    /// in. Here it goes out from 150 to 120 BPM with its echo ringing (the
    /// step coming in is silent, so what is heard is the old one fading):
    /// its line was cut for 150, and from 125 down it played a sixteenth.
    #[test]
    fn a_step_blended_out_towards_a_slower_one_keeps_its_echo_whole() {
        let (heard, tempos) = hear_the_move(&echo_step(150, true, false), &echo_step(120, false, true), 2.0, 8.0, 11);
        assert!((tempos[tempos.len() - 1] - 120.0).abs() < 0.01);
        // Only while it is well up: the first five bars of the eight.
        let well_up = (SAMPLE_RATE * 10.0) as usize;
        let gaps = assert_eighths("blended out, 150 down to 120", &heard[..well_up], &tempos[..well_up], 6);
        assert!((gaps[gaps.len() - 1] - 0.25).abs() < 0.002, "at 120 BPM, still an eighth: {gaps:?}");
    }

    #[test]
    fn asking_for_the_step_that_plays_cancels_the_move() {
        let seen = play(9, |bar, nav| {
            if bar == 1 {
                nav.ask(Move::Next, bar);
            }
            if bar == 2 {
                nav.ask(Move::Prev, bar);
            }
        });
        assert!(seen.iter().all(|s| s.0 == 0), "{seen:?}");
    }
}

/// Not a check: a scripted performance rendered to a WAV, to hear the live
/// controls without a controller. `cargo test -p tatum-cli --release
/// performance_demo -- --ignored`; the file lands in `TATUM_DEMO_OUT`, and
/// `TATUM_DEMO_BLEND=8` blends the change of step over 8 bars.
#[cfg(test)]
mod demo {
    use super::*;
    use tatum_core::live::LivePlayer;
    use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

    const MIDI_DUB: &str = "\nmidi {\n  cc 70 > master dj cutoff 150hz..20khz..20khz\n  cc 70 > master hp cutoff 20hz..20hz..3khz\n  pad 44 > mute beat\n  pad 46 > throw stab\n  pad 47 > freeze\n}\n";
    const MIDI_DETROIT: &str = "\nmidi {\n  cc 70 > master dj cutoff 150hz..20khz..20khz\n  cc 70 > master hp cutoff 20hz..20hz..3khz\n  pad 44 > mute drums\n  pad 46 > throw stabs\n  pad 47 > freeze\n}\n";

    enum Act {
        Knob(u8, u8),
        Pad(u8, u8),
        Next,
    }

    /// A knob swept from `from` to `to` between two bars.
    fn sweep(out: &mut Vec<(f32, Act)>, cc: u8, bars: (f32, f32), from: u8, to: u8) {
        let n = ((bars.1 - bars.0) * 16.0) as usize;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let v = (from as f32 + (to as f32 - from as f32) * t).round() as u8;
            out.push((bars.0 + (bars.1 - bars.0) * t, Act::Knob(cc, v)));
        }
    }

    #[test]
    #[ignore]
    fn performance_demo() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let dir = std::env::temp_dir().join("tatum-demo-set");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dub = std::fs::read_to_string(root.join("examples/dub_techno.synth")).unwrap().replace(
            "       > compressor(-8, ratio=1.6, attack=30, release=280, makeup=1db)\n       > out",
            "       > compressor(-8, ratio=1.6, attack=30, release=280, makeup=1db)\n       > lowpass(20khz, 0.1) as dj > highpass(20hz, 0.1) as hp\n       > out",
        ) + MIDI_DUB;
        let detroit = std::fs::read_to_string(root.join("examples/detroit.synth")).unwrap().replace(
            "       > compressor(-7db, ratio=2.2, attack=18ms, release=140ms, makeup=4.23db)\n       > out",
            "       > compressor(-7db, ratio=2.2, attack=18ms, release=140ms, makeup=4.23db)\n       > lowpass(20khz, 0.1) as dj > highpass(20hz, 0.1) as hp\n       > out",
        ) + MIDI_DETROIT;
        assert!(dub.contains("as dj") && detroit.contains("as dj"));
        std::fs::write(dir.join("01-dub.synth"), dub).unwrap();
        std::fs::write(dir.join("02-detroit.synth"), detroit).unwrap();

        // Bars counted from 0.
        let mut script: Vec<(f32, Act)> = Vec::new();
        sweep(&mut script, 70, (0.0, 0.1), 64, 64); // the DJ filter starts open
        sweep(&mut script, 70, (12.0, 14.0), 64, 6); // closing: darker and darker
        sweep(&mut script, 70, (14.0, 15.0), 6, 64); // open again
        sweep(&mut script, 70, (15.0, 15.75), 64, 118); // thin: the lows go
        sweep(&mut script, 70, (15.75, 16.0), 118, 64); // and back on the one
        script.push((18.0, Act::Pad(44, 110))); // kick out for a bar
        script.push((19.0, Act::Pad(44, 0)));
        script.push((28.5, Act::Pad(46, 110))); // the chord thrown into the echo
        script.push((29.0, Act::Pad(46, 0)));
        script.push((32.0, Act::Pad(47, 110))); // the reverb frozen for two bars
        script.push((34.0, Act::Pad(47, 0)));
        script.push((35.0, Act::Next)); // detroit, on bar 41, ramping 122 -> 130
        sweep(&mut script, 70, (44.0, 46.0), 64, 10);
        sweep(&mut script, 70, (46.0, 47.0), 10, 64);
        script.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Long enough for an 8-bar blend to finish and be heard done.
        let end_bar = 56.0;

        let steps = crate::set::load(&dir, 32).unwrap();
        let mut nav = SetNav::new(steps, 8, 4.0);
        nav.blend_bars = std::env::var("TATUM_DEMO_BLEND").ok().and_then(|b| b.parse().ok()).unwrap_or(0.0);
        let mut planner = LivePlanner::new();
        let mut player = LivePlayer::new();
        let first = Source::load(&nav.path()).unwrap();
        player.apply(planner.plan(&first.text, player.generation()).unwrap());
        player.start();
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let (mut out_l, mut out_r) = (Vec::new(), Vec::new());
        let mut next = 0;
        loop {
            let e = player.engine().unwrap();
            let bar_f = e.global_step() as f32 / e.steps_per_bar() as f32;
            if bar_f >= end_bar {
                break;
            }
            let (bar, tempo, g) = (e.current_bar(), e.tempo(), player.generation());
            let now = out_l.len() as f32 / SAMPLE_RATE;
            while next < script.len() && script[next].0 <= bar_f {
                match script[next].1 {
                    Act::Knob(cc, v) => {
                        for p in planner.knob(cc, v, g).plans {
                            player.apply(p);
                        }
                    }
                    Act::Pad(note, v) => {
                        for p in planner.pad(note, v, g).unwrap_or_default() {
                            player.apply(p);
                        }
                    }
                    Act::Next => {
                        eprintln!("{}", nav.ask(Move::Next, bar));
                    }
                }
                next += 1;
            }
            let (plans, said) = nav.tick(bar, tempo, g, now, &mut planner);
            for p in plans {
                player.apply(p);
            }
            for s in said {
                eprintln!("bar {}: {}", bar + 1, s);
            }
            if player.process(&mut l, &mut r).is_some() {
                if let Some(s) = nav.landed(player.generation(), now) {
                    eprintln!("bar {}: {}", player.engine().unwrap().current_bar() + 1, s);
                }
            }
            while player.take_retired().is_some() {}
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        let out = std::env::var("TATUM_DEMO_OUT").unwrap_or_else(|_| "/tmp/tatum-actuacion.wav".into());
        std::fs::write(&out, tatum_core::wav::encode_stereo_16(&out_l, &out_r, SAMPLE_RATE as u32)).unwrap();
        eprintln!("wrote {} ({:.0} s)", out, out_l.len() as f32 / SAMPLE_RATE);
    }
}

/// Not a check: a set played straight through, each step for the bars its
/// header gives, moved on the way `set play` moves (phrase lines, tempo
/// ramps), to hear a sketch without anyone at the controls.
/// `TATUM_SET=sets/viaje TATUM_DEMO_OUT=out.wav cargo test -p tatum-cli
/// --release walk_a_set -- --ignored`.
#[cfg(test)]
mod walk {
    use super::*;
    use tatum_core::live::LivePlayer;
    use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

    #[test]
    #[ignore]
    fn walk_a_set() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let dir = root.join(std::env::var("TATUM_SET").unwrap_or_else(|_| "sets/viaje".into()));
        let steps = crate::set::load(&dir, 32).unwrap();
        let gain = crate::set::set_gain(&steps).unwrap();
        let phrase = 8;
        // The bar each step is asked for: one phrase before its predecessor's
        // bars run out, so it lands exactly on them.
        let mut starts = Vec::new();
        let mut at = 0usize;
        for s in &steps {
            starts.push(at);
            at += s.bars as usize;
        }
        let end = at;
        let mut nav = SetNav::new(steps, phrase, 4.0);
        nav.blend_bars = std::env::var("TATUM_DEMO_BLEND").ok().and_then(|b| b.parse().ok()).unwrap_or(0.0);
        let mut planner = LivePlanner::new();
        planner.set_output_gain(gain);
        planner.restart_lanes();
        let mut player = LivePlayer::new();
        let first = Source::load(&nav.path()).unwrap();
        player.apply(planner.plan(&first.text, player.generation()).unwrap());
        player.start();
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let (mut out_l, mut out_r) = (Vec::new(), Vec::new());
        let mut asked = 1;
        let mut marks = Vec::new();
        loop {
            let e = player.engine().unwrap();
            let (bar, tempo, g) = (e.current_bar(), e.tempo(), player.generation());
            if bar >= end {
                break;
            }
            let now = out_l.len() as f32 / SAMPLE_RATE;
            if asked < starts.len() && bar + phrase >= starts[asked] && bar < starts[asked] {
                nav.ask(Move::Next, bar);
                asked += 1;
            }
            let before = nav.current;
            let (plans, _) = nav.tick(bar, tempo, g, now, &mut planner);
            for p in plans {
                player.apply(p);
            }
            if player.process(&mut l, &mut r).is_some() {
                nav.landed(player.generation(), now);
            }
            if nav.current != before || (marks.is_empty() && out_l.is_empty()) {
                marks.push((out_l.len() as f32 / SAMPLE_RATE, nav.describe(nav.current)));
            }
            while player.take_retired().is_some() {}
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        let out = std::env::var("TATUM_DEMO_OUT").unwrap_or_else(|_| "/tmp/tatum-set.wav".into());
        std::fs::write(&out, tatum_core::wav::encode_stereo_16(&out_l, &out_r, SAMPLE_RATE as u32)).unwrap();
        for (t, name) in marks {
            eprintln!("{}:{:04.1}  {}", (t / 60.0) as u32, t % 60.0, name);
        }
        eprintln!("wrote {} ({:.0} s)", out, out_l.len() as f32 / SAMPLE_RATE);
    }
}
