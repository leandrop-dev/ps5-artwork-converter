//! Source audio to PS5 `snd0.at9`.

pub mod at9;
pub mod budget;
pub mod decode;
pub mod process;

/// The only sample rate written to `snd0.at9`.
pub const SAMPLE_RATE: u32 = 48_000;
/// `snd0.at9` is always stereo.
pub const CHANNELS: usize = 2;

/// Interleaved stereo float samples at [`SAMPLE_RATE`].
#[derive(Debug, Clone)]
pub struct Clip {
    pub samples: Vec<f32>,
}

impl Clip {
    /// Length in samples per channel.
    pub fn len(&self) -> usize {
        self.samples.len() / CHANNELS
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn seconds(&self) -> f64 {
        self.len() as f64 / SAMPLE_RATE as f64
    }
}
