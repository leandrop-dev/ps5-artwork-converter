//! Exact size math for the 2 MiB `snd0.at9` limit.

use crate::{Error, Result};

/// Largest `snd0.at9` the home screen accepts (community-reported).
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Stereo ATRAC9 bitrates at 48 kHz, in kb/s.
pub const BITRATES: [u32; 6] = [72, 96, 120, 144, 168, 192];
pub const DEFAULT_BITRATE: u32 = 192;

/// RIFF header plus `fmt `, `fact`, `smpl` and the `data` chunk header.
const HEADER_BYTES: usize = 168;
/// Margin the encoder itself reserves for the header when checking the limit.
const HEADER_MARGIN: usize = 256;
const SUPERFRAME_SAMPLES: usize = 1024;
const ENCODER_DELAY: usize = 256;

fn superframe_bytes(kbps: u32) -> Result<usize> {
    if !BITRATES.contains(&kbps) {
        return Err(Error::Invalid(format!(
            "unsupported bitrate {kbps} kb/s (use one of {BITRATES:?})"
        )));
    }
    // A superframe is 1024 samples at 48 kHz.
    Ok(kbps as usize * 1000 * SUPERFRAME_SAMPLES / 48_000 / 8)
}

/// Longest clip, in samples per channel, that fits [`MAX_BYTES`].
pub fn max_samples(kbps: u32) -> Result<usize> {
    let superframes = (MAX_BYTES - HEADER_MARGIN) / superframe_bytes(kbps)?;
    Ok(superframes * SUPERFRAME_SAMPLES - ENCODER_DELAY)
}

/// Size in bytes of the file produced for `samples` samples per channel.
pub fn file_size(samples: usize, kbps: u32) -> Result<usize> {
    let superframes = (samples + ENCODER_DELAY).div_ceil(SUPERFRAME_SAMPLES);
    Ok(superframes * superframe_bytes(kbps)? + HEADER_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maximum_durations_match_community_figures() {
        let seconds = |kbps| max_samples(kbps).unwrap() as f64 / 48_000.0;
        assert!((seconds(192) - 87.354_666).abs() < 0.001);
        assert!((seconds(144) - 116.47).abs() < 0.01);
    }

    #[test]
    fn longest_clip_fits_at_every_bitrate_and_one_more_sample_does_not_shrink() {
        for kbps in BITRATES {
            let max = max_samples(kbps).unwrap();
            assert!(file_size(max, kbps).unwrap() <= MAX_BYTES);
            assert!(file_size(max + 1, kbps).unwrap() > file_size(max, kbps).unwrap());
        }
    }

    #[test]
    fn unknown_bitrate_is_rejected() {
        assert!(max_samples(128).is_err());
    }
}
