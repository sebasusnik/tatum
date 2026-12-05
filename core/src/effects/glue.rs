//! `glue`: a bus compressor for the master, set against the song's own level.
//!
//! The master chain runs before the engine levels the song, so a threshold
//! written in dB there means something different in every file: the mixes of
//! the examples arrive anywhere from 13 to 22 dB under full scale. This one
//! has no threshold to write. It keeps a reference, the loudest fifth of a
//! second the song has had lately, and works on what stands over that: the
//! same file mixed 12 dB quieter comes out the same, 12 dB quieter (down to
//! a mix at about -85 dBFS, where the level nears `FLOOR`).
//!
//! What it is otherwise is the usual bus compressor: it reads the level
//! (mean square over a few milliseconds) and not the peak, through a highpass
//! so that the kick's body does not duck the mix; a soft knee, a low ratio, an
//! attack slow enough to let a hit's front through, and a release that is
//! quick after one hit and slow after a loud passage. It never takes more
//! than its range and it adds no gain of its own: the output stage levels the
//! song after it.

use crate::math;
use crate::stereo::SideFloor;
use crate::SAMPLE_RATE;

pub const DEFAULT_AMOUNT: f32 = 0.5;
pub const DEFAULT_RATIO: f32 = 2.0;
pub const DEFAULT_ATTACK_MS: f32 = 30.0;
/// Hz the detector's highpass sits at. 0 takes it out.
pub const DEFAULT_HP: f32 = 120.0;

/// The knee's width, in dB, centred on the threshold.
const KNEE_DB: f32 = 6.0;
/// Mean square under which there is nothing to measure: -90 dB.
const FLOOR: f32 = 1.0e-9;
/// Seconds the level is read over.
const LEVEL_S: f32 = 0.005;
/// Seconds of song the reference is the loudest of.
const BODY_S: f32 = 0.2;
/// Seconds the reference takes to fall 4.3 dB towards a quieter song (one
/// time constant of a mean square: 8 dB of gap take about a minute). Long: a
/// break is under the threshold, as with a threshold set for the drop.
const FALL_S: f32 = 20.0;
/// The release when none is written: this after a single hit ...
const QUICK_RELEASE_S: f32 = 0.12;
/// ... and this after a loud passage, which the slow stage has followed.
const SLOW_UP_S: f32 = 0.8;
const SLOW_DOWN_S: f32 = 1.5;
/// A rise from a cold start: the body has gone up by `RISE_STEP` (3%) at
/// least every `RISE_GAP_S` for `RISE_MIN_S`, and by `RISE_BY` (1 dB) in
/// all. That is 2.6 dB a second at the least (measured: 3 dB a second and
/// up is a rise in tones and in noise at every rate, 2.6 is not in tones and
/// now and then is in noise): under it the fifth of a second trails the
/// level by half a dB and there is little to mend, and a steady sound whose
/// mean is still settling does not count. A hit is over sooner: the mean of
/// what has sounded is at its top within milliseconds of the hit's own and
/// falls from there. Before `RISE_GAP_S` of sound the mean is of too little
/// to read. This is looked for until the sound has arrived, not at one
/// moment. The rise is over when nothing has gone up for `RISE_OVER_S`: a
/// chorus or a beat between notes stalls a fade for a few tenths of a
/// second, and it goes on.
const RISE_GAP_S: f32 = 0.05;
const RISE_MIN_S: f32 = 0.1;
const RISE_STEP: f32 = 1.03;
const RISE_BY: f32 = 1.26;
const RISE_OVER_S: f32 = 0.5;
/// What a rise that is known for one may still do: what it has reached goes
/// up `RISE_FAST` at the most, in dB a second (a straight fade does 58 at
/// the 150 ms it takes to know it, and less from there), and the level
/// stands less than `RISE_HIT` times over that, as a ratio of mean squares:
/// 4 is 6 dB. More is a hit landing on the rise, or a sound that came in on
/// it to stay.
const RISE_FAST: f32 = 60.0;
const RISE_HIT: f32 = 4.0;
/// Seconds over which a glue reads what the nodes in front of it do to the
/// level (see `hear`), and seconds of sound a glue kept behind an edit of
/// them takes to settle on its own reading of that.
const THROUGH_S: f32 = 1.0;

fn rate(seconds: f32) -> f32 {
    1.0 - math::exp(-1.0 / (seconds.max(1.0e-5) * SAMPLE_RATE))
}

pub struct Glue {
    /// dB the threshold sits over the reference.
    offset: f32,
    /// The most it takes, dB.
    range: f32,
    /// `1 - 1/ratio`.
    slope: f32,
    k_attack: f32,
    k_release: f32,
    /// No release written: the quick one and the slow stage together.
    auto: bool,
    filtered: bool,
    /// Where the detector's highpass sits, 0 for none: what a kept glue
    /// compares to know whether it heard what this one hears.
    hp_hz: f32,
    hp: [SideFloor; 2],
    /// The same highpass for what enters the chain, the mean square of that
    /// for the sample in hand, and the two means `through` is the ratio of:
    /// of what reaches this glue and of what enters the chain. See `hear`.
    fed_hp: [SideFloor; 2],
    fed: f32,
    through: [f32; 2],
    /// Behind a live edit of what stands in front (see `keep`): samples of
    /// sound left before it settles, and the `through` of the glue it took
    /// over from.
    settling: u32,
    was: f32,

    /// Mean square over `LEVEL_S`.
    level: f32,
    /// Mean square over `BODY_S`, and how many samples of sound it has seen
    /// while it is younger than that.
    body: f32,
    age: u32,
    reference: f32,
    /// From a cold start until the sound has arrived (see `rise`): the
    /// highest the body has been, samples since it last set a new high and
    /// samples the unbroken rise it is on has lasted; and the level a rise
    /// has reached, which stands in for the reference while it is over it.
    top: f32,
    base: f32,
    still: u32,
    run: u32,
    ceiling: f32,
    arrived: bool,
    /// Gain reduction in dB, 0 or more: the quick stage and the slow one.
    quick: f32,
    slow: f32,
}

impl Glue {
    pub fn new(amount: f32) -> Self {
        let mut g = Glue {
            offset: 0.0,
            range: 0.0,
            slope: 1.0 - 1.0 / DEFAULT_RATIO,
            k_attack: rate(DEFAULT_ATTACK_MS * 0.001),
            k_release: rate(QUICK_RELEASE_S),
            auto: true,
            filtered: true,
            hp_hz: DEFAULT_HP,
            hp: [SideFloor::at(DEFAULT_HP), SideFloor::at(DEFAULT_HP)],
            fed_hp: [SideFloor::at(DEFAULT_HP), SideFloor::at(DEFAULT_HP)],
            fed: 0.0,
            through: [0.0; 2],
            settling: 0,
            was: 1.0,
            level: 0.0,
            body: 0.0,
            age: 0,
            reference: 0.0,
            top: 0.0,
            base: 0.0,
            still: u32::MAX,
            run: 0,
            ceiling: 0.0,
            arrived: false,
            quick: 0.0,
            slow: 0.0,
        };
        g.set_amount(amount);
        g
    }

    /// 0 does nothing; 0.5 takes about a dB on average and three off what
    /// stands out most (measured on four of the examples); 1 is heavy. The
    /// threshold goes from 3 dB over the reference to 9 dB under it, and the
    /// range from nothing to 8 dB.
    pub fn set_amount(&mut self, amount: f32) {
        let a = math::clamp(amount, 0.0, 1.0);
        self.offset = 3.0 - 12.0 * a;
        self.range = 8.0 * a;
    }

    pub fn set_ratio(&mut self, ratio: f32) {
        self.slope = 1.0 - 1.0 / math::clamp(ratio, 1.0, 20.0);
    }

    pub fn set_attack(&mut self, ms: f32) {
        self.k_attack = rate(math::clamp(ms, 0.1, 300.0) * 0.001);
    }

    /// Milliseconds, or 0 for the release that follows the programme. A
    /// written one is at least 10 ms.
    pub fn set_release(&mut self, ms: f32) {
        self.auto = ms <= 0.0;
        self.k_release = rate(if self.auto { QUICK_RELEASE_S } else { math::clamp(ms, 10.0, 3000.0) * 0.001 });
    }

    /// Hz of the detector's highpass, 20 at the least; 0 for none.
    pub fn set_hp(&mut self, hz: f32) {
        self.filtered = hz > 0.0;
        self.hp_hz = 0.0;
        if self.filtered {
            let hz = math::clamp(hz, 20.0, 1000.0);
            self.hp_hz = hz;
            self.hp = [SideFloor::at(hz), SideFloor::at(hz)];
            self.fed_hp = [SideFloor::at(hz), SideFloor::at(hz)];
        }
    }

    /// dB it is taking now.
    pub fn reduction_db(&self) -> f32 {
        if self.auto {
            self.quick.max(self.slow)
        } else {
            self.quick
        }
    }

    /// Its reading of the level is exactly nothing: where silence has to
    /// leave it, not on a subnormal.
    pub fn level_is_at_rest(&self) -> bool {
        self.level == 0.0
    }

    /// What enters the chain this glue stands in, before any node of it:
    /// the chain says so for every sample, ahead of `process_stereo`. Read
    /// through the detector's own highpass and set beside what reaches the
    /// glue, it tells what the nodes in front do to the level: `through`,
    /// the ratio of the two over the last second. A plain `gain` is that
    /// ratio exactly, whatever is playing; an eq or a filter is it for the
    /// sound of that second. It changes nothing in what the glue does until
    /// a live edit puts other nodes in front (see `keep`).
    #[inline]
    pub fn hear(&mut self, l: f32, r: f32) {
        let (l, r) = if self.filtered { (self.fed_hp[0].process(l), self.fed_hp[1].process(r)) } else { (l, r) };
        self.fed = 0.5 * (l * l + r * r);
    }

    /// Behind an edit, for a sample of sound that reaches the glue: the
    /// level as the old glue would have read it. The second is counted in
    /// these samples, from the first one after the edit at which something
    /// entered the chain.
    #[inline]
    fn settle(&mut self, power: f32) -> f32 {
        let heard = rate_const::THROUGH_LEN - self.settling;
        self.settling -= 1;
        // The detector's highpass still holds the sound on the old scale:
        // 5 ms for that to ring out, 5 ms more to have something to read.
        // Until then, what enters the chain, by what the old nodes did to
        // it: with a `gain` in front that is the old reading to the sample.
        // The two means are of the same samples as when nothing is settling
        // (see `gain`): the ones where something enters the chain.
        if heard >= rate_const::LEVEL_LEN && self.fed > FLOOR {
            self.through[0] += (power - self.through[0]) * rate_const::THROUGH;
            self.through[1] += (self.fed - self.through[1]) * rate_const::THROUGH;
        }
        if heard < 2 * rate_const::LEVEL_LEN {
            return self.was * self.fed;
        }
        let to_old = self.was * self.through[1] / self.through[0];
        if self.settling > 0 {
            return power * to_old;
        }
        // Settled: what it holds of the song goes over to its own scale,
        // once, and it reads the level as it comes from here on.
        let to_new = 1.0 / to_old;
        for held in
            [&mut self.level, &mut self.body, &mut self.reference, &mut self.top, &mut self.base, &mut self.ceiling]
        {
            *held *= to_new;
        }
        power
    }

    #[inline]
    fn gain(&mut self, power: f32) -> f32 {
        let mut power = power;
        // Settling, a sample counts once something has entered the chain
        // since the edit, whether or not anything enters it now: the tail of
        // an echo over a silent input is sound to be read on the old scale
        // like any other, and part of the second.
        if power > FLOOR && (self.fed > FLOOR || (self.settling > 0 && self.through[1] > 0.0)) {
            if self.settling > 0 {
                power = self.settle(power);
            } else {
                self.through[0] += (power - self.through[0]) * rate_const::THROUGH;
                self.through[1] += (self.fed - self.through[1]) * rate_const::THROUGH;
            }
        }
        // Flushed: in silence it would fall for ever through the subnormals.
        self.level = math::flush(self.level + (power - self.level) * rate_const::LEVEL);
        if power > FLOOR {
            if self.age < rate_const::BODY_LEN {
                // Until there is a fifth of a second of sound to average, the
                // average of what there is, and the reference is that
                // average, up or down: the first hit of a song is its own
                // reference and passes, and at a fifth of a second the
                // reference is the mean of that fifth. (Holding the loudest
                // the average had been, as below, latched the first
                // milliseconds of a hit, 8 dB over where the reference
                // settles, and the song had a fifth of its glue for a minute.)
                self.age += 1;
                self.body += (power - self.body) / self.age as f32;
                self.reference = self.body;
            } else {
                self.body += (power - self.body) * rate_const::BODY;
                if self.body > self.reference {
                    self.reference = self.body;
                } else {
                    self.reference += (self.body - self.reference) * rate_const::FALL;
                }
            }
        }
        let reference = if self.arrived { self.reference } else { self.rise() };
        let want = if reference > FLOOR && self.level > FLOOR {
            let over = 10.0 * math::log10(self.level / reference) - self.offset;
            let half = KNEE_DB * 0.5;
            let take = if over <= -half {
                0.0
            } else if over < half {
                self.slope * (over + half) * (over + half) / (2.0 * KNEE_DB)
            } else {
                self.slope * over
            };
            take.min(self.range)
        } else {
            0.0
        };
        let k = if want > self.quick { self.k_attack } else { self.k_release };
        self.quick = math::flush(self.quick + (want - self.quick) * k);
        let taken = if self.auto {
            let k = if want > self.slow { rate_const::SLOW_UP } else { rate_const::SLOW_DOWN };
            self.slow = math::flush(self.slow + (want - self.slow) * k);
            self.quick.max(self.slow)
        } else {
            self.quick
        };
        math::db_to_linear(-taken)
    }

    /// The reference from a cold start until the sound has arrived.
    ///
    /// A sound that rises from nothing (a fade-in, a pad's slow attack) is
    /// over everything before it all the way up: the mean of a fifth of a
    /// second trails a rising level (4.8 dB behind a straight fade, 3.8 dB
    /// behind one of 30 dB a second), and read against that mean the rise
    /// was held close to the range for as long as it lasted, 3.4 to 3.7 dB
    /// of the 4 at `50%` where the same sound takes 1.6 once it is there.
    /// So while the body goes on up, the level the rise has reached is the
    /// reference: the rise is taken as the same sound steady is, and no
    /// more. A hit is not a rise (the mean of it is at its top in
    /// milliseconds) and is read as before, and so is the first 150 ms of a
    /// rise, which is what it takes to know one. A hit that lands on a rise
    /// (the drop a riser leads to) ends it: what the rise had reached is the
    /// reference the hit is read against, as after a steady opening. Once a
    /// rise stops, what it reached stands for a fifth of a second and falls
    /// to the reference proper; half a second with nothing going up and the
    /// glue is the one it always was. This happens once, until `reset` or a
    /// kept glue measuring again. What it does not cover is a fade of hits:
    /// each kick of a loop that fades in is a hit over the quieter one
    /// before it.
    #[inline]
    fn rise(&mut self) -> f32 {
        // The rise is read off the body, which a fifth of a second has
        // smoothed: the level itself ripples with the wave by more than a
        // slow fade grows in the same time.
        if self.age < rate_const::RISE_GAP {
            self.top = self.body;
            return self.reference;
        }
        if self.body > self.top * RISE_STEP {
            if self.still <= rate_const::RISE_GAP {
                self.run = self.run.saturating_add(self.still + 1);
            } else {
                self.run = 0;
                self.base = self.top;
            }
            self.top = self.body;
            self.still = 0;
        } else {
            self.still = self.still.saturating_add(1);
            // Younger than a fifth of a second the body is the mean of what
            // there is and goes down as well as up (a click on the first
            // note stands over the fade behind it): a high is over where
            // the body has been since.
            if self.age < rate_const::BODY_LEN && self.body < self.top {
                self.top = self.body;
            }
        }
        if self.ceiling == 0.0 {
            // Not known for a rise yet: it is one once the run it is on
            // has lasted and gone up enough.
            if self.still <= rate_const::RISE_GAP && self.run >= rate_const::RISE_MIN && self.top > self.base * RISE_BY
            {
                self.ceiling = self.level;
            }
        } else if self.still <= rate_const::BODY_LEN {
            // Known for one, it goes on being one while the body sets a new
            // high every fifth of a second, which is easier than what made
            // it one: noise in the sound does not turn it off and on. A
            // level that jumps over what the rise had reached is a hit on
            // top of it: the rise ends there and what it reached is the
            // reference. (Followed up as more rise, the hit's own level
            // was its reference: the first kick of a drop after a riser
            // lost 1.3 dB where the third lost 2.8.)
            if self.level > self.ceiling * RISE_HIT {
                self.reference = self.reference.max(self.ceiling);
                self.arrived = true;
                return self.reference;
            }
            if self.level > self.ceiling {
                self.ceiling = self.level.min(self.ceiling * rate_const::RISE_FAST);
            }
        } else {
            self.ceiling = math::flush(self.ceiling - self.ceiling * rate_const::BODY);
        }
        if self.ceiling > self.reference {
            return self.ceiling;
        }
        // Over: half a second with nothing going up.
        if self.age >= rate_const::BODY_LEN && self.still > rate_const::RISE_OVER {
            self.arrived = true;
        }
        self.reference
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (sl, sr) = if self.filtered { (self.hp[0].process(l), self.hp[1].process(r)) } else { (l, r) };
        let g = self.gain(0.5 * (sl * sl + sr * sr));
        (l * g, r * g)
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let s = if self.filtered { self.hp[0].process(x) } else { x };
        x * self.gain(s * s)
    }

    /// Go on from where `old` is, with this one's own settings: its
    /// reference and what it is taking now. A live edit of the chain makes a
    /// new node; started from nothing it would give back in one sample what
    /// the old one was taking, and need a fifth of a second to find the
    /// song's level again.
    ///
    /// `same_input` false says that what stands in front of this glue in
    /// its chain is not what stood in front of the old one (an eq, a filter,
    /// an echo written in, taken out or turned; for a `gain` the chain knows
    /// the ratio and calls `keep_scaled`): the sound arrives on another
    /// scale. A reference read 6 dB higher, kept as it is, leaves the glue
    /// weak for a minute, since a reference falls slowly; and forgotten, the
    /// quiet part of a song becomes the reference of a glue edited in it. So
    /// the reference is kept and the scale is found: the old glue knows what
    /// its nodes did to what entered the chain (`through`), this one learns
    /// what the new ones do, and for a second of sound it reads the level by
    /// the ratio of the two, as the old one would have. Then what it holds
    /// goes over to its own scale.
    ///
    /// The two ratios are of two different seconds. Where the nodes do the
    /// same to any sound in the detector's band they are the same number
    /// and nothing moves; behind an eq, a filter in the band, a saturator,
    /// an echo or another glue they differ by what the music of the two
    /// seconds differs by, and the reference ends up to 2 dB from where it
    /// was (measured: a drop after a break up to 1 dB short at `50%`). Which
    /// is why the chain only says `false` when something in front did
    /// change.
    ///
    /// (The old engine cannot be asked: after the swap its instruments are
    /// the new engine's, and what it plays out under the crossfade is only
    /// what the edit took away.)
    ///
    /// When its own `hp` moved the two readings are not of the same band
    /// and there is no ratio to take: it keeps what it is taking and
    /// measures the level from the start, as at the start of a song.
    pub fn keep(&mut self, old: &Glue, same_input: bool) {
        self.hp[0].keep(&old.hp[0]);
        self.hp[1].keep(&old.hp[1]);
        // Its own `hp` moved, or the old one never heard its chain's input
        // (nothing has sounded yet): there is no scale to go by.
        let known = old.settling > 0 || (old.through[0] > FLOOR && old.through[1] > FLOOR);
        if self.hp_hz != old.hp_hz || !(same_input || known) {
            self.measure_again();
        } else {
            self.fed_hp[0].keep(&old.fed_hp[0]);
            self.fed_hp[1].keep(&old.fed_hp[1]);
            self.level = old.level;
            self.body = old.body;
            self.age = old.age;
            self.reference = old.reference;
            self.top = old.top;
            self.base = old.base;
            self.still = old.still;
            self.run = old.run;
            self.ceiling = old.ceiling;
            self.arrived = old.arrived;
            if same_input {
                self.through = old.through;
                self.settling = old.settling;
                self.was = old.was;
            } else {
                // An old one that had not settled yet holds the scale of
                // the one before it.
                self.was = if old.settling > 0 { old.was } else { old.through[0] / old.through[1] };
                self.through = [0.0; 2];
                self.settling = rate_const::THROUGH_LEN;
            }
        }
        // What it was taking, whichever stage held it: the new one may have
        // a written release and no slow stage.
        self.quick = old.reduction_db();
        self.slow = old.slow;
    }

    /// `keep` where what stands in front of this glue differs from what
    /// stood in front of `old` only by a `gain`, written in, taken out or
    /// turned: the sound arrives `by` times what it was (in amplitude), and
    /// that is known without listening. Everything is carried as with the
    /// same input, and what is held of the level goes over to the new scale
    /// on the spot: the glue is the one it would be had the `gain` always
    /// been what it is now.
    pub fn keep_scaled(&mut self, old: &Glue, by: f32) {
        self.keep(old, true);
        for hp in self.hp.iter_mut() {
            hp.scale(by);
        }
        if self.hp_hz != old.hp_hz {
            return;
        }
        let by = by * by;
        self.through[0] *= by;
        // One that is settling still holds the song on the scale of the
        // glue before it, and reads by `through`: that is all there is to
        // move.
        if self.settling == 0 {
            for held in
                [&mut self.level, &mut self.body, &mut self.reference, &mut self.top, &mut self.base, &mut self.ceiling]
            {
                *held *= by;
            }
        }
    }

    /// Forget the level of the song so far: a cold start, but for what it
    /// is taking.
    fn measure_again(&mut self) {
        self.level = 0.0;
        self.body = 0.0;
        self.age = 0;
        self.reference = 0.0;
        self.top = 0.0;
        self.base = 0.0;
        self.still = u32::MAX;
        self.run = 0;
        self.ceiling = 0.0;
        self.arrived = false;
        self.through = [0.0; 2];
        self.settling = 0;
        self.was = 1.0;
    }

    pub fn reset(&mut self) {
        self.hp[0].reset();
        self.hp[1].reset();
        self.fed_hp[0].reset();
        self.fed_hp[1].reset();
        self.fed = 0.0;
        self.measure_again();
        self.quick = 0.0;
        self.slow = 0.0;
    }
}

/// The rates that no setting moves. `exp` is not a `const fn`, so each is
/// the first-order `1 / (seconds * rate)`, which is within a thousandth of
/// the exact one at these lengths (220 samples and up at 44.1 kHz).
mod rate_const {
    use super::*;
    const fn per(seconds: f32) -> f32 {
        1.0 / (seconds * SAMPLE_RATE)
    }
    pub const LEVEL: f32 = per(LEVEL_S);
    pub const LEVEL_LEN: u32 = (LEVEL_S * SAMPLE_RATE) as u32;
    pub const THROUGH: f32 = per(THROUGH_S);
    pub const THROUGH_LEN: u32 = (THROUGH_S * SAMPLE_RATE) as u32;
    /// dB a second as the factor a mean square grows by in a sample.
    pub const RISE_FAST: f32 = 1.0 + super::RISE_FAST * 0.230_258_5 / SAMPLE_RATE;
    pub const BODY: f32 = per(BODY_S);
    pub const BODY_LEN: u32 = (BODY_S * SAMPLE_RATE) as u32;
    pub const FALL: f32 = per(FALL_S);
    pub const RISE_GAP: u32 = (RISE_GAP_S * SAMPLE_RATE) as u32;
    pub const RISE_MIN: u32 = (RISE_MIN_S * SAMPLE_RATE) as u32;
    pub const RISE_OVER: u32 = (RISE_OVER_S * SAMPLE_RATE) as u32;
    pub const SLOW_UP: f32 = per(SLOW_UP_S);
    pub const SLOW_DOWN: f32 = per(SLOW_DOWN_S);
}
