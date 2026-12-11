//! Trim, fade and loudness-normalise a clip.

use ebur128::{EbuR128, Mode};

use super::{CHANNELS, Clip, SAMPLE_RATE};
use crate::{Error, Result};

pub const TARGET_LUFS: f64 = -28.0;
pub const MAX_TRUE_PEAK_DBTP: f64 = -2.0;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Excerpt start, in samples per channel at 48 kHz.
    pub start: usize,
    /// Excerpt length, in samples per channel.
    pub length: usize,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub normalise: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Levels {
    /// Integrated loudness; `-inf` for silence.
    pub lufs: f64,
    pub true_peak_dbtp: f64,
}

pub fn prepare(source: &Clip, options: &Options) -> Result<Clip> {
    if options.start >= source.len() {
        return Err(Error::Invalid("the excerpt starts after the end of the track".into()));
    }
    let end = source.len().min(options.start.saturating_add(options.length));
    let mut clip = Clip {
        samples: source.samples[options.start * CHANNELS..end * CHANNELS].to_vec(),
    };
    fade(&mut clip, options.fade_in_ms, options.fade_out_ms);
    if options.normalise {
        normalise(&mut clip)?;
    }
    Ok(clip)
}

fn fade(clip: &mut Clip, in_ms: u32, out_ms: u32) {
    let frames = clip.len();
    let to_frames = |ms: u32| (ms as usize * SAMPLE_RATE as usize / 1000).min(frames);
    let (fade_in, fade_out) = (to_frames(in_ms), to_frames(out_ms));
    for (i, frame) in clip.samples.chunks_exact_mut(CHANNELS).enumerate() {
        let mut gain = 1.0f32;
        if i < fade_in {
            gain *= i as f32 / fade_in as f32;
        }
        let from_end = frames - 1 - i;
        if from_end < fade_out {
            gain *= from_end as f32 / fade_out as f32;
        }
        frame.iter_mut().for_each(|s| *s *= gain);
    }
}

pub fn measure(clip: &Clip) -> Result<Levels> {
    let mut meter = EbuR128::new(CHANNELS as u32, SAMPLE_RATE, Mode::I | Mode::TRUE_PEAK)?;
    meter.add_frames_f32(&clip.samples)?;
    let peak = meter.true_peak(0)?.max(meter.true_peak(1)?);
    Ok(Levels {
        lufs: meter.loudness_global()?,
        true_peak_dbtp: 20.0 * peak.log10(),
    })
}

/// Apply one gain to reach [`TARGET_LUFS`], backing off if the peak ceiling
/// would be exceeded. No limiter, so dynamics are untouched.
fn normalise(clip: &mut Clip) -> Result<()> {
    let levels = measure(clip)?;
    if !levels.lufs.is_finite() {
        return Ok(());
    }
    let gain_db = (TARGET_LUFS - levels.lufs).min(MAX_TRUE_PEAK_DBTP - levels.true_peak_dbtp);
    let gain = 10f64.powf(gain_db / 20.0) as f32;
    clip.samples.iter_mut().for_each(|s| *s *= gain);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(seconds: usize, amplitude: f32) -> Clip {
        let samples = (0..seconds * SAMPLE_RATE as usize)
            .flat_map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                let v = amplitude * (t * 997.0 * std::f32::consts::TAU).sin();
                [v, v]
            })
            .collect();
        Clip { samples }
    }

    #[test]
    fn excerpt_is_normalised_below_the_peak_ceiling() {
        let source = sine(4, 0.9);
        let options = Options {
            start: SAMPLE_RATE as usize,
            length: 2 * SAMPLE_RATE as usize,
            fade_in_ms: 10,
            fade_out_ms: 10,
            normalise: true,
        };
        let out = prepare(&source, &options).unwrap();
        assert_eq!(out.len(), 2 * SAMPLE_RATE as usize);
        assert_eq!(out.samples[0], 0.0);
        assert_eq!(*out.samples.last().unwrap(), 0.0);
        let levels = measure(&out).unwrap();
        assert!((levels.lufs - TARGET_LUFS).abs() < 0.5, "{levels:?}");
        assert!(levels.true_peak_dbtp <= MAX_TRUE_PEAK_DBTP, "{levels:?}");
    }

    #[test]
    fn start_past_the_end_is_rejected() {
        let options = Options {
            start: 10 * SAMPLE_RATE as usize,
            length: 1,
            fade_in_ms: 0,
            fade_out_ms: 0,
            normalise: false,
        };
        assert!(prepare(&sine(1, 0.5), &options).is_err());
    }
}
