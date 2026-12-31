//! The live input: what a guitar on the sound card's input hands to the
//! song's `module input`s.
//!
//! The device's input callback pushes into a ring and the output callback
//! pulls out of it, at the engine's rate. Nothing here knows what the signal
//! is for, and the engine does not know where it came from: another front
//! end (a browser, a board) brings its own version of this file and nothing
//! else.
//!
//! The delay a player feels is the two callbacks' buffers plus what waits in
//! the ring, so the ring is kept as empty as the devices allow. It starts
//! with nothing to spare; every time the output finds it short, the wait
//! grows by what was missing, and what turns out never to be needed is
//! trimmed off again. That also absorbs two devices whose clocks disagree.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

use crate::audio::format_rank;
use crate::resample::Resampler;
use crate::ring::Ring;

/// Times the output asked for more input than had arrived.
pub static GAPS: AtomicU64 = AtomicU64::new(0);

/// Samples a gap fades out over, and the signal back in after it.
const EDGE: f32 = 64.0;

/// Frames left over at the emptiest moment that are never trimmed, to begin
/// with: a callback that runs a hair late. Each gap doubles it.
const SPARE: usize = 48;
const MOST_SPARE: usize = 2048;

/// The most trimmed in one go, crossfaded over the chunk it happens in.
const TRIM: usize = BLOCK_SIZE;

/// The output callback's end of the input. Nothing in it allocates once made.
pub struct Capture {
    ring: Arc<Ring>,
    resampler: Option<Resampler>,
    /// The device's rate, which the ring runs at.
    rate: u32,
    /// Fewest frames left waiting after a pull in this stretch, how long the
    /// stretch has run, and how long it is.
    low: usize,
    seen: usize,
    stretch: usize,
    spare: usize,
    /// Frames still to trim.
    excess: usize,
    /// Something has arrived: a gap before that is only the device starting.
    started: bool,
    /// The last frame played and how loud: a gap fades it out.
    last: (f32, f32),
    heard: f32,
}

impl Capture {
    pub fn new(ring: Arc<Ring>, rate: u32) -> Self {
        let engine = SAMPLE_RATE as u32;
        Self {
            ring,
            resampler: (rate != engine).then(|| Resampler::new(rate, engine)),
            rate,
            low: usize::MAX,
            seen: 0,
            // The first look is a short one: what piled up while the output
            // was starting is all delay.
            stretch: rate as usize / 4,
            spare: SPARE,
            excess: 0,
            started: false,
            last: (0.0, 0.0),
            heard: 0.0,
        }
    }

    /// Fill `l`/`r`, at most a block, with the next samples at the engine's
    /// rate.
    pub fn pull(&mut self, l: &mut [f32], r: &mut [f32]) {
        let Some(mut rs) = self.resampler.take() else { return self.take(l, r) };
        let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        while rs.can_push() {
            let n = rs.needed(l.len()).min(BLOCK_SIZE);
            if n == 0 {
                break;
            }
            self.take(&mut bl[..n], &mut br[..n]);
            rs.push(&bl[..n], &br[..n]);
        }
        rs.pull(l, r);
        self.resampler = Some(rs);
    }

    /// The next frames at the device's rate.
    fn take(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len()).min(BLOCK_SIZE);
        let mut got = 0;
        let cut = self.excess.min(TRIM);
        if cut > 0 && self.ring.waiting() >= n + cut {
            // Skip `cut` frames: from what comes next to what comes after
            // them, over this chunk.
            let (mut tl, mut tr) = ([0.0f32; BLOCK_SIZE + TRIM], [0.0f32; BLOCK_SIZE + TRIM]);
            self.ring.pull(&mut tl[..n + cut], &mut tr[..n + cut]);
            for i in 0..n {
                let t = (i + 1) as f32 / n as f32;
                l[i] = tl[i] + (tl[i + cut] - tl[i]) * t;
                r[i] = tr[i] + (tr[i + cut] - tr[i]) * t;
            }
            self.excess -= cut;
            got = n;
        }
        if got == 0 {
            got = self.ring.pull(&mut l[..n], &mut r[..n]);
        }
        self.started |= got > 0;
        for i in 0..n {
            if i < got {
                self.last = (l[i], r[i]);
                self.heard = (self.heard + 1.0 / EDGE).min(1.0);
            } else {
                self.heard = (self.heard - 1.0 / EDGE).max(0.0);
            }
            l[i] = self.last.0 * self.heard;
            r[i] = self.last.1 * self.heard;
        }
        if !self.started {
            return;
        }
        if got < n {
            GAPS.fetch_add(1, Ordering::Relaxed);
            self.spare = (self.spare * 2).min(MOST_SPARE);
            self.excess = 0;
        }
        self.low = self.low.min(self.ring.waiting());
        self.seen += n;
        if self.seen >= self.stretch {
            self.excess = self.low.saturating_sub(self.spare);
            self.low = usize::MAX;
            self.seen = 0;
            self.stretch = self.rate as usize * 2;
        }
    }
}

/// An input stream, running for as long as this lives.
pub struct Input {
    _stream: cpal::Stream,
    pub name: String,
    pub rate: u32,
    /// The device has one input channel, heard on both sides.
    pub mono: bool,
}

fn describe(device: &cpal::Device) -> String {
    device.description().map(|d| d.to_string()).unwrap_or_else(|_| "?".into())
}

fn open_device(wanted: &str) -> Result<cpal::Device, String> {
    let host = crate::audio::host()?;
    if wanted == "default" {
        return host.default_input_device().ok_or_else(|| "no default input device".to_string());
    }
    let needle = wanted.to_lowercase();
    let mut names = Vec::new();
    for d in host.input_devices().map_err(|e| e.to_string())? {
        let name = describe(&d);
        if name.to_lowercase().contains(&needle) {
            return Ok(d);
        }
        names.push(name);
    }
    Err(format!("no input device matching '{}'. Available: {}", wanted, names.join(", ")))
}

/// The device's configuration nearest to `rate`, the output's: one device
/// can only run at one rate, and two are resampled either way.
fn pick_config(device: &cpal::Device, rate: u32) -> Result<cpal::SupportedStreamConfig, String> {
    let default = device.default_input_config().ok();
    let native = default.as_ref().map_or(2, |c| c.channels());
    let ranges: Vec<_> = device
        .supported_input_configs()
        .map_err(|e| e.to_string())?
        .filter(|r| format_rank(r.sample_format()).is_some())
        .collect();
    let wanted = [Some(rate), Some(SAMPLE_RATE as u32), default.as_ref().map(|c| c.sample_rate())];
    for rate in wanted.into_iter().flatten() {
        let best = ranges
            .iter()
            .filter(|r| r.min_sample_rate() <= rate && r.max_sample_rate() >= rate)
            // The device as it is, else the fewest channels that make a pair.
            .min_by_key(|r| {
                (r.channels() != native, r.channels() < 2, r.channels(), format_rank(r.sample_format()).unwrap_or(9))
            });
        if let Some(c) = best.and_then(|r| (*r).try_with_sample_rate(rate)) {
            return Ok(c);
        }
    }
    default.filter(|c| format_rank(c.sample_format()).is_some()).ok_or_else(|| "no usable input format".to_string())
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, ring: Arc<Ring>) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    use cpal::Sample;
    let channels = config.channels.max(1) as usize;
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
            for block in data.chunks(BLOCK_SIZE * channels) {
                let mut n = 0;
                for frame in block.chunks_exact(channels) {
                    l[n] = f32::from_sample(frame[0]);
                    // One channel is heard on both sides.
                    r[n] = f32::from_sample(frame[usize::from(channels > 1)]);
                    n += 1;
                }
                ring.push(&l[..n], &r[..n]);
            }
        },
        crate::audio::stream_error,
        None,
    )
}

/// Open the input called `wanted` (`default` for the system's) and start it.
/// `rate` is what the output runs at, and `output` what it is.
pub fn open(wanted: &str, output: &cpal::Device, rate: u32) -> Result<(Input, Capture), String> {
    let asio = crate::audio::is_asio();
    let device = if asio && wanted == "default" { output.clone() } else { open_device(wanted)? };
    let name = describe(&device);
    if asio && name != describe(output) {
        return Err(format!(
            "ASIO runs one driver at a time: the input is {} and the output {}; name the same one in both",
            name,
            describe(output)
        ));
    }
    let found = pick_config(&device, rate).map_err(|e| format!("cannot listen to {}: {}", name, e))?;
    let mut config = found.config();
    if let Some(&frames) = crate::live::BUFFER.get() {
        config.buffer_size = cpal::BufferSize::Fixed(frames);
    }
    let (rate, mono) = (found.sample_rate(), found.channels() == 1);
    // A second: far more than is ever left waiting.
    let ring = Arc::new(Ring::new(rate as usize));
    let stream = match found.sample_format() {
        cpal::SampleFormat::I32 => build::<i32>(&device, config, Arc::clone(&ring)),
        cpal::SampleFormat::I24 => build::<cpal::I24>(&device, config, Arc::clone(&ring)),
        cpal::SampleFormat::I16 => build::<i16>(&device, config, Arc::clone(&ring)),
        _ => build::<f32>(&device, config, Arc::clone(&ring)),
    }
    .map_err(|e| format!("cannot open {} for input: {}", name, e))?;
    stream.play().map_err(|e| format!("cannot start listening to {}: {}", name, e))?;
    Ok((Input { _stream: stream, name, rate, mono }, Capture::new(ring, rate)))
}

/// Print the input devices, as `--list-devices` does the outputs.
pub fn list() {
    let host = match crate::audio::host() {
        Ok(host) => host,
        Err(e) => return eprintln!("error: {}", e),
    };
    let default = host.default_input_device().map(|d| describe(&d));
    match host.input_devices() {
        Ok(devices) => {
            for d in devices {
                let name = describe(&d);
                let note = match pick_config(&d, SAMPLE_RATE as u32) {
                    Ok(c) => format!("  [{} in, {} Hz]", c.channels(), c.sample_rate()),
                    Err(_) => "  [no usable input format]".to_string(),
                };
                println!("{}{}{}", name, if Some(&name) == default.as_ref() { "  (default)" } else { "" }, note);
            }
        }
        Err(e) => eprintln!("error: cannot list input devices: {}", e),
    }
}

/// A WAV as the live input of an offline render, at the engine's rate.
pub fn from_wav(path: &Path) -> Result<(Vec<f32>, Vec<f32>), String> {
    let audio = tatum_debug::wav::read(path)?;
    let engine = SAMPLE_RATE as u32;
    if audio.rate == engine {
        return Ok((audio.left, audio.right));
    }
    let mut rs = Resampler::new(audio.rate, engine);
    let frames = (audio.left.len() as u64 * engine as u64 / audio.rate as u64) as usize;
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    let mut at = 0;
    for (l, r) in l.chunks_mut(BLOCK_SIZE).zip(r.chunks_mut(BLOCK_SIZE)) {
        while rs.needed(l.len()) > 0 && rs.can_push() {
            let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
            let n = (audio.left.len() - at).min(BLOCK_SIZE);
            bl[..n].copy_from_slice(&audio.left[at..at + n]);
            br[..n].copy_from_slice(&audio.right[at..at + n]);
            rs.push(&bl, &br);
            at += n;
        }
        rs.pull(l, r);
    }
    Ok((l, r))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(at: usize, rate: u32) -> f32 {
        (std::f32::consts::TAU * 220.0 * at as f32 / rate as f32).sin() * 0.5
    }

    /// Two callbacks taking turns: the device brings `bring` frames, the
    /// output asks for `ask`, for `seconds`. `clock` is how much faster the
    /// input's clock runs. Returns what the output heard and the most and
    /// the least that was left waiting over the last second.
    fn run(rate: u32, bring: usize, ask: usize, seconds: f64, clock: f64, piled: usize) -> (Vec<f32>, usize, usize) {
        let ring = Arc::new(Ring::new(rate as usize));
        let mut c = Capture::new(Arc::clone(&ring), rate);
        let (mut brought, mut out) = (0usize, Vec::new());
        let bring_some = |n: usize, brought: &mut usize| {
            let x: Vec<f32> = (0..n).map(|i| sine(*brought + i, rate)).collect();
            ring.push(&x, &x);
            *brought += n;
        };
        bring_some(piled, &mut brought);
        let total = (seconds * SAMPLE_RATE as f64) as usize;
        let (mut most, mut least) = (0, usize::MAX);
        while out.len() < total {
            let now = (out.len() + ask) as f64 / SAMPLE_RATE as f64;
            while ((brought - piled) as f64) < now * rate as f64 * clock - bring as f64 {
                bring_some(bring, &mut brought);
            }
            let mut left = ask;
            while left > 0 {
                let n = left.min(BLOCK_SIZE);
                let (mut l, mut r) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
                c.pull(&mut l[..n], &mut r[..n]);
                assert_eq!(l, r);
                out.extend_from_slice(&l[..n]);
                left -= n;
            }
            if out.len() > total - SAMPLE_RATE as usize {
                most = most.max(ring.waiting());
                least = least.min(ring.waiting());
            }
        }
        (out, most, least)
    }

    /// The steepest a 220 Hz sine at 0.5 gets, doubled: past it is a click.
    fn clicks(x: &[f32]) -> usize {
        let steepest = 0.5 * std::f32::consts::TAU * 220.0 / SAMPLE_RATE;
        x.windows(2).filter(|w| (w[1] - w[0]).abs() > steepest * 2.0).count()
    }

    #[test]
    fn it_settles_with_no_clicks_whatever_the_buffers_and_rates() {
        let engine = SAMPLE_RATE as u32;
        for rate in [engine, 48_000, 96_000] {
            for (bring, ask) in [(64, 64), (128, 128), (512, 512), (480, 128), (128, 441), (100, 1024)] {
                let (out, most, _) = run(rate, bring, ask, 8.0, 1.0, 0);
                let end = &out[out.len() - SAMPLE_RATE as usize * 3..];
                let what = format!("{rate} Hz, {bring} in, {ask} out");
                assert_eq!(clicks(&out), 0, "{what}");
                let peak = end.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!((peak - 0.5).abs() < 0.01, "{what}: peak {peak}");
                // What waits is one delivery and some slack, not a pile.
                let room = 3 * (bring + ask * rate as usize / engine as usize) + 256;
                assert!(most < room, "{what}: {most} frames wait");
            }
        }
    }

    #[test]
    fn what_piled_up_before_the_output_started_is_let_go() {
        let (out, _, least) = run(SAMPLE_RATE as u32, 128, 128, 8.0, 1.0, 9000);
        assert_eq!(clicks(&out[64..]), 0);
        assert!(least < 512, "{least} frames of delay are left");
    }

    /// Two devices never agree on what a second is: 200 ppm either way is a
    /// bad pair. Nothing piles up and nothing runs dry for long.
    #[test]
    fn two_clocks_that_disagree_stay_together() {
        for clock in [0.9998, 1.0002] {
            let (out, most, _) = run(SAMPLE_RATE as u32, 128, 128, 40.0, clock, 0);
            assert_eq!(clicks(&out), 0, "clock {clock}");
            assert!(most < 1500, "clock {clock}: {most} frames wait");
        }
    }

    #[test]
    fn an_input_that_stops_fades_to_silence() {
        let ring = Arc::new(Ring::new(4096));
        let mut c = Capture::new(Arc::clone(&ring), SAMPLE_RATE as u32);
        ring.push(&[0.5; 256], &[0.5; 256]);
        let mut out = Vec::new();
        for _ in 0..6 {
            let (mut l, mut r) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
            c.pull(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        assert!((out[200] - 0.5).abs() < 1e-6);
        assert_eq!(out[256 + 128], 0.0);
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.02));
    }
}
