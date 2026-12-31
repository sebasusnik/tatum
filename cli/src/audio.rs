//! What the live session asks of the system's audio: which of its audio
//! systems to use, and an output stream in whatever samples it takes.
//!
//! Windows has two. WASAPI is the one every program shares, in periods of
//! about 10 ms whatever is asked for. ASIO is the sound card's own driver,
//! with buffers of a millisecond or two, which is what playing an instrument
//! through the computer needs; it is there in a build with `--features asio`
//! and used with `--asio`. It has two rules of its own: one driver at a time
//! is both the input and the output, and it hands over the card's integers
//! rather than floats.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use cpal::traits::DeviceTrait;

static ASIO: AtomicBool = AtomicBool::new(false);

/// Errors the streams reported: dropouts, as a rule.
pub static STREAM_ERRORS: AtomicU32 = AtomicU32::new(0);

/// The device went away or changed under the stream, not told yet.
static RESET: AtomicBool = AtomicBool::new(false);

/// `--asio`: every device from here on is an ASIO driver.
pub fn use_asio() -> Result<(), String> {
    if !cfg!(windows) {
        return Err("--asio is for Windows; here the system's own audio is already the short way".into());
    }
    if !cfg!(feature = "asio") {
        return Err("this tatum was built without ASIO: cargo build --release -p tatum-cli --features asio \
             (docs/CLI.md, \"ASIO on Windows\")"
            .into());
    }
    ASIO.store(true, Ordering::Relaxed);
    Ok(())
}

pub fn is_asio() -> bool {
    ASIO.load(Ordering::Relaxed)
}

/// The audio system the session runs on.
pub fn host() -> Result<cpal::Host, String> {
    #[cfg(all(windows, feature = "asio"))]
    if is_asio() {
        return cpal::host_from_id(cpal::HostId::Asio).map_err(|e| format!("cannot start ASIO: {}", e));
    }
    Ok(cpal::default_host())
}

/// The output to open. An ASIO driver is both ways at once, so naming the
/// input alone names the output too.
pub fn output_name<'a>(device: Option<&'a str>, input: Option<&'a str>) -> Option<&'a str> {
    device.or(if is_asio() { input.filter(|&n| n != "default") } else { None })
}

/// What a stream calls with its errors. Counted, not printed: a line written
/// over the screen would tear it.
pub fn stream_error(err: cpal::Error) {
    if matches!(err.kind(), cpal::ErrorKind::StreamInvalidated | cpal::ErrorKind::DeviceNotAvailable) {
        RESET.store(true, Ordering::Relaxed);
    }
    STREAM_ERRORS.fetch_add(1, Ordering::Relaxed);
}

/// What to say if the device changed under the session since last asked.
pub fn reset_notice() -> Option<&'static str> {
    RESET.swap(false, Ordering::Relaxed).then_some(
        "the sound card was reset: its buffer or rate changed, or it was unplugged. If the sound stopped, quit and start again",
    )
}

/// How good a sample format is to us; `None` is one we do not speak.
pub fn format_rank(f: cpal::SampleFormat) -> Option<u8> {
    match f {
        cpal::SampleFormat::F32 => Some(0),
        cpal::SampleFormat::I32 => Some(1),
        cpal::SampleFormat::I24 => Some(2),
        cpal::SampleFormat::I16 => Some(3),
        _ => None,
    }
}

/// The largest float under 1: full scale is one step past what an integer
/// holds.
const FULL: f32 = 1.0 - f32::EPSILON / 2.0;

/// `fill` a callback's worth of floats and hand them over as `T`. `floats`
/// only grows, so past the first of the biggest callback nothing allocates.
fn convert<T>(floats: &mut Vec<f32>, data: &mut [T], fill: &mut impl FnMut(&mut [f32]))
where
    T: cpal::Sample + cpal::FromSample<f32>,
{
    if floats.len() < data.len() {
        floats.resize(data.len(), 0.0);
    }
    let floats = &mut floats[..data.len()];
    fill(floats);
    for (out, &x) in data.iter_mut().zip(floats.iter()) {
        *out = T::from_sample(x.clamp(-1.0, FULL));
    }
}

fn converted<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut fill: impl FnMut(&mut [f32]) + Send + 'static,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    // The biggest `--buffer`, in stereo.
    let mut floats = vec![0.0f32; 8192 * 2];
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| convert(&mut floats, data, &mut fill),
        stream_error,
        None,
    )
}

/// An output stream that `fill` writes stereo floats into, once a callback,
/// whatever samples the device takes.
pub fn open_output(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    format: cpal::SampleFormat,
    mut fill: impl FnMut(&mut [f32]) + Send + 'static,
) -> Result<cpal::Stream, String> {
    match format {
        cpal::SampleFormat::I32 => converted::<i32>(device, config, fill),
        cpal::SampleFormat::I24 => converted::<cpal::I24>(device, config, fill),
        cpal::SampleFormat::I16 => converted::<i16>(device, config, fill),
        _ => device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| fill(data),
            stream_error,
            None,
        ),
    }
    .map_err(|e| format!("cannot open output stream: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn through<T>(x: &[f32]) -> Vec<T>
    where
        T: cpal::Sample + cpal::FromSample<f32>,
    {
        let mut out = vec![T::EQUILIBRIUM; x.len()];
        // Starts too small: a callback bigger than expected still comes out.
        convert(&mut Vec::new(), &mut out, &mut |floats| floats.copy_from_slice(x));
        out
    }

    #[test]
    fn floats_reach_an_integer_card_at_the_same_level_and_never_wrap() {
        let x = [0.0, 0.5, -0.5, 1.0, -1.0, 1.7, -1.7];
        let i32s = through::<i32>(&x);
        assert_eq!(i32s[..3], [0, 1 << 30, -(1 << 30)]);
        assert!(i32s[3] > i32::MAX - 256 && i32s[5] == i32s[3], "{i32s:?}");
        assert_eq!((i32s[4], i32s[6]), (i32::MIN, i32::MIN));
        let i24s: Vec<i32> = through::<cpal::I24>(&x).into_iter().map(|v| v.inner()).collect();
        assert_eq!(i24s[..3], [0, 1 << 22, -(1 << 22)]);
        assert!(i24s[3] >= (1 << 23) - 2 && i24s[3] < 1 << 23 && i24s[5] == i24s[3], "{i24s:?}");
        assert_eq!((i24s[4], i24s[6]), (-(1 << 23), -(1 << 23)));
        assert_eq!(through::<i16>(&x), [0, 16384, -16384, 32767, -32768, 32767, -32768]);
    }

    /// `--asio` where there is none says what to do, and leaves the session
    /// on the system's own audio.
    #[cfg(not(all(windows, feature = "asio")))]
    #[test]
    fn asio_is_refused_where_there_is_none() {
        assert!(use_asio().is_err());
        assert!(!is_asio());
        assert_eq!(output_name(None, Some("scarlett")), None);
        assert_eq!(output_name(Some("a"), Some("b")), Some("a"));
    }
}
