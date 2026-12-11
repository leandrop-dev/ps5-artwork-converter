//! Decode a local audio file to 48 kHz stereo.

use std::fs::File;
use std::path::Path;

use rubato::audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Fft, FixedSync, Resampler};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use super::{CHANNELS, Clip, SAMPLE_RATE};
use crate::{Error, Result};

pub fn decode_file(path: &Path) -> Result<Clip> {
    let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &options, &MetadataOptions::default())?
        .format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| Error::Invalid("the file has no audio track".into()))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())?;

    let mut stereo = Vec::new();
    let mut source_rate = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            // Symphonia reports a normal end of stream as an unexpected EOF.
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A corrupt packet is skippable; the rest of the track still decodes.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *decoded.spec();
        source_rate = spec.rate;
        let channels = spec.channels.count();
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        // Mono is duplicated; surround keeps front left and right.
        for frame in buffer.samples().chunks_exact(channels) {
            stereo.push(frame[0]);
            stereo.push(frame[if channels > 1 { 1 } else { 0 }]);
        }
    }

    if stereo.is_empty() {
        return Err(Error::Invalid("no audio could be decoded from the file".into()));
    }
    resample(stereo, source_rate)
}

fn resample(stereo: Vec<f32>, source_rate: u32) -> Result<Clip> {
    if source_rate == SAMPLE_RATE {
        return Ok(Clip { samples: stereo });
    }
    let fail = |e: &dyn std::fmt::Display| Error::Resample(e.to_string());
    let frames = stereo.len() / CHANNELS;
    let input = InterleavedOwned::new_from(stereo, CHANNELS, frames).map_err(|e| fail(&e))?;
    let mut resampler = Fft::<f32>::new(
        source_rate as usize,
        SAMPLE_RATE as usize,
        1024,
        CHANNELS,
        FixedSync::Input,
    )
    .map_err(|e| fail(&e))?;
    let output = resampler
        .process_all(&input, frames, None)
        .map_err(|e| fail(&e))?;
    Ok(Clip {
        samples: output.take_data(),
    })
}
