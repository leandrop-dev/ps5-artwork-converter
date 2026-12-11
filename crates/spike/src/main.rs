//! Command-line harness for checking converted assets on a real console.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use ps5conv_core::audio::at9::{At9CodecEncoder, At9Encoder};
use ps5conv_core::audio::{SAMPLE_RATE, budget, decode, process};
use ps5conv_core::image_conv::{self, Fit};

const USAGE: &str = "\
usage:
  ps5conv-spike audio <input> <out-dir> [--start SECONDS] [--length SECONDS] [--bitrate KBPS]
  ps5conv-spike image <input> <out-dir> [--contain] [--rgba]";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [command, input, out_dir, flags @ ..] = args.as_slice() else {
        bail!(USAGE);
    };
    let input = Path::new(input);
    let out_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&out_dir)?;
    match command.as_str() {
        "audio" => audio(input, &out_dir, flags),
        "image" => image(input, &out_dir, flags),
        _ => bail!(USAGE),
    }
}

fn value<T: std::str::FromStr>(flags: &[String], name: &str, default: T) -> Result<T> {
    let Some(at) = flags.iter().position(|f| f == name) else {
        return Ok(default);
    };
    flags
        .get(at + 1)
        .and_then(|v| v.parse().ok())
        .with_context(|| format!("{name} needs a number"))
}

fn audio(input: &Path, out_dir: &Path, flags: &[String]) -> Result<()> {
    let kbps = value(flags, "--bitrate", budget::DEFAULT_BITRATE)?;
    let rate = f64::from(SAMPLE_RATE);
    let max_seconds = budget::max_samples(kbps)? as f64 / rate;
    // 85 s leaves headroom below the reported 87.35 s ceiling.
    let start: f64 = value(flags, "--start", 0.0)?;
    let length: f64 = value(flags, "--length", max_seconds.min(85.0))?;

    let source = decode::decode_file(input).context("could not decode the input")?;
    let clip = process::prepare(
        &source,
        &process::Options {
            start: (start * rate) as usize,
            length: (length * rate) as usize,
            fade_in_ms: 10,
            fade_out_ms: 10,
            normalise: true,
        },
    )?;
    let file = At9CodecEncoder.encode(&clip, kbps)?;
    let path = out_dir.join("snd0.at9");
    std::fs::write(&path, &file)?;

    let levels = process::measure(&clip)?;
    println!("wrote {}", path.display());
    println!("  length   {:.2} s of {:.2} s source", clip.seconds(), source.seconds());
    println!("  size     {} bytes (limit {})", file.len(), budget::MAX_BYTES);
    println!("  bitrate  {kbps} kb/s");
    println!("  loudness {:.2} LUFS, true peak {:.2} dBTP", levels.lufs, levels.true_peak_dbtp);
    println!("param.json: set \"loudnessSnd0\": \"{:.2}\" under \"pubtools\"", levels.lufs);
    Ok(())
}

fn image(input: &Path, out_dir: &Path, flags: &[String]) -> Result<()> {
    let fit = if flags.iter().any(|f| f == "--contain") {
        Fit::Contain
    } else {
        Fit::Cover
    };
    let keep_alpha = flags.iter().any(|f| f == "--rgba");
    let source = image_conv::load(input).context("could not read the input image")?;
    println!("source {}x{}", source.width(), source.height());
    image_conv::write_icon(&source, fit, None, keep_alpha, [0, 0, 0], &out_dir.join("icon0.png"))?;
    image_conv::write_background(&source, fit, None, [0, 0, 0], out_dir)?;
    println!("wrote icon0.png, pic0.dds, pic1.dds, pic0.png to {}", out_dir.display());
    Ok(())
}
