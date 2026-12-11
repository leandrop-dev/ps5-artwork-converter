//! ATRAC9 encoding, behind a trait so the backend can be swapped.

use at9codec::encode::{EncodeOptions, SizeLimit, encode_pcm16};

use super::{CHANNELS, Clip, SAMPLE_RATE, budget};
use crate::{Error, Result};

pub trait At9Encoder {
    /// Encode a clip as a whole-file-looping `snd0.at9`.
    fn encode(&self, clip: &Clip, kbps: u32) -> Result<Vec<u8>>;
}

/// Backend using the `at9codec` crate by Slyfalco.
pub struct At9CodecEncoder;

impl At9Encoder for At9CodecEncoder {
    fn encode(&self, clip: &Clip, kbps: u32) -> Result<Vec<u8>> {
        let max = budget::max_samples(kbps)?;
        if clip.is_empty() {
            return Err(Error::Invalid("the clip is empty".into()));
        }
        // Checked here because the codec would silently lower the bitrate to fit.
        if clip.len() > max {
            return Err(Error::Invalid(format!(
                "clip is {:.2} s but {kbps} kb/s allows at most {:.2} s",
                clip.seconds(),
                max as f64 / SAMPLE_RATE as f64
            )));
        }
        let pcm: Vec<i16> = clip
            .samples
            .iter()
            .map(|s| (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
            .collect();
        let options = EncodeOptions {
            bitrate: kbps * 1000,
            size_limit: SizeLimit::PsCross,
            loop_start: Some(0),
            loop_end: None,
            progress: None,
        };
        Ok(encode_pcm16(&pcm, CHANNELS as u16, SAMPLE_RATE, &options)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(samples: usize) -> Clip {
        let mut state = 1u32;
        let samples = (0..samples * CHANNELS)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 16) as f32 / 65535.0 * 0.2 - 0.1
            })
            .collect();
        Clip { samples }
    }

    #[test]
    fn longest_clip_round_trips_at_every_bitrate() {
        for kbps in budget::BITRATES {
            let length = budget::max_samples(kbps).unwrap();
            let file = At9CodecEncoder.encode(&noise(length), kbps).unwrap();
            assert!(file.len() <= budget::MAX_BYTES, "{kbps}: {}", file.len());
            assert_eq!(file.len(), budget::file_size(length, kbps).unwrap());

            let info = at9codec::parse(&file).unwrap();
            assert_eq!(info.sample_rate, SAMPLE_RATE);
            assert_eq!(info.channels, 2);
            assert_eq!(info.total_samples as usize, length);
            assert!(info.loop_info.unwrap().is_whole);
            assert_eq!(at9codec::decode_to_pcm16(&file).unwrap().frames(), length);
        }
    }

    /// Catches silent, shifted or garbled output, which length checks miss.
    #[test]
    fn decoded_audio_matches_the_input() {
        let samples: Vec<f32> = (0..SAMPLE_RATE as usize)
            .flat_map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32 * std::f32::consts::TAU;
                [0.3 * (t * 440.0).sin(), 0.3 * (t * 1250.0).sin()]
            })
            .collect();
        let clip = Clip { samples };
        let file = At9CodecEncoder.encode(&clip, budget::DEFAULT_BITRATE).unwrap();
        let decoded = at9codec::decode_to_pcm16(&file).unwrap().samples;

        let (mut signal, mut noise) = (0f64, 0f64);
        for (input, output) in clip.samples.iter().zip(&decoded) {
            let want = f64::from(*input);
            signal += want * want;
            noise += (want - f64::from(*output) / 32767.0).powi(2);
        }
        let snr = 10.0 * (signal / noise).log10();
        println!("round-trip SNR: {snr:.1} dB");
        assert!(snr > 30.0, "round-trip SNR is only {snr:.1} dB");
    }

    #[test]
    fn over_long_clip_is_rejected() {
        let length = budget::max_samples(192).unwrap() + 1;
        assert!(At9CodecEncoder.encode(&noise(length), 192).is_err());
    }
}
