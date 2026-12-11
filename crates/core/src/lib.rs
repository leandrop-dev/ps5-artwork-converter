//! Conversion core shared by the spike CLI and the desktop app.

pub mod audio;
pub mod image_conv;
pub mod param;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("audio decode error: {0}")]
    Decode(#[from] symphonia::core::errors::Error),
    #[error("AT9 encoder error: {0}")]
    At9(#[from] at9codec::Error),
    #[error("loudness measurement error: {0}")]
    Loudness(#[from] ebur128::Error),
    #[error("resampler error: {0}")]
    Resample(String),
    #[error("DDS error: {0}")]
    Dds(String),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
