//! Tauri commands for the converter UI.

mod fetch;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ps5conv_core::audio::at9::{At9CodecEncoder, At9Encoder};
use ps5conv_core::audio::{CHANNELS, Clip, SAMPLE_RATE, budget, decode, process};
use ps5conv_core::image_conv::{self, Crop, Fit};
use ps5conv_core::param;
use serde::{Deserialize, Serialize};
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::{Channel, Response};
use image::DynamicImage;
use tauri::State;

const PREVIEW_EDGE: u32 = 1600;
const WAVEFORM_PEAKS: usize = 4000;

#[derive(Default)]
struct Assets {
    icon: Option<Arc<DynamicImage>>,
    background: Option<Arc<DynamicImage>>,
    audio: Option<Arc<Clip>>,
}

#[derive(Default)]
struct Store(Mutex<Assets>);

impl Store {
    fn lock(&self) -> MutexGuard<'_, Assets> {
        // The data is plain values, so it stays usable after a panic elsewhere.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn audio(&self) -> Result<Arc<Clip>, String> {
        self.lock().audio.clone().ok_or_else(|| "load a track first".into())
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    Icon,
    Background,
}

#[derive(Serialize)]
struct ImageInfo {
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct AudioInfo {
    seconds: f64,
    peaks: Vec<f32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioLimit {
    kbps: u32,
    max_seconds: f64,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AudioSettings {
    start: f64,
    length: f64,
    kbps: u32,
    fade_in_ms: u32,
    fade_out_ms: u32,
    normalise: bool,
}

impl AudioSettings {
    fn render(self, source: &Clip) -> Result<Clip, String> {
        let rate = f64::from(SAMPLE_RATE);
        let max = budget::max_samples(self.kbps).map_err(text)?;
        process::prepare(
            source,
            &process::Options {
                start: (self.start.max(0.0) * rate).round() as usize,
                // The UI works in seconds, so rounding must not overshoot the cap.
                length: ((self.length * rate).round() as usize).min(max),
                fade_in_ms: self.fade_in_ms,
                fade_out_ms: self.fade_out_ms,
                normalise: self.normalise,
            },
        )
        .map_err(text)
    }
}

#[derive(Deserialize)]
struct CropRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageSettings {
    fit: String,
    crop: Option<CropRect>,
    keep_alpha: bool,
    colour: [u8; 3],
}

impl ImageSettings {
    fn fit(&self) -> Result<Fit, String> {
        match self.fit.as_str() {
            "cover" => Ok(Fit::Cover),
            "contain" => Ok(Fit::Contain),
            "stretch" => Ok(Fit::Stretch),
            other => Err(format!("unknown fit mode {other}")),
        }
    }

    fn crop(&self) -> Option<Crop> {
        self.crop.as_ref().map(|c| Crop {
            x: c.x,
            y: c.y,
            width: c.width,
            height: c.height,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportRequest {
    dir: PathBuf,
    icon: Option<ImageSettings>,
    background: Option<ImageSettings>,
    audio: Option<AudioSettings>,
    param_json: Option<PathBuf>,
}

#[derive(Serialize)]
struct ExportResult {
    files: Vec<String>,
    lufs: Option<f64>,
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Run CPU-bound work off the UI thread.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    spawn_blocking(work).await.map_err(text)?
}

#[tauri::command]
async fn load_image(
    store: State<'_, Store>,
    source: String,
    targets: Vec<Target>,
) -> Result<ImageInfo, String> {
    let image = if fetch::is_url(&source) {
        let bytes = fetch::image(&source).await?;
        blocking(move || image::load_from_memory(&bytes).map_err(text)).await?
    } else {
        blocking(move || image_conv::load(Path::new(&source)).map_err(text)).await?
    };
    let info = ImageInfo {
        width: image.width(),
        height: image.height(),
    };
    let image = Arc::new(image);
    let mut assets = store.lock();
    for target in targets {
        match target {
            Target::Icon => assets.icon = Some(image.clone()),
            Target::Background => assets.background = Some(image.clone()),
        }
    }
    Ok(info)
}

/// A downscaled PNG of a loaded image, whatever its original format.
#[tauri::command]
async fn image_preview(store: State<'_, Store>, target: Target) -> Result<Response, String> {
    let image = {
        let assets = store.lock();
        match target {
            Target::Icon => assets.icon.clone(),
            Target::Background => assets.background.clone(),
        }
    }
    .ok_or("no image loaded")?;
    blocking(move || {
        let mut png = Cursor::new(Vec::new());
        let preview = if image.width().max(image.height()) > PREVIEW_EDGE {
            image.thumbnail(PREVIEW_EDGE, PREVIEW_EDGE)
        } else {
            (*image).clone()
        };
        DynamicImage::ImageRgba8(preview.into_rgba8())
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(text)?;
        Ok(Response::new(png.into_inner()))
    })
    .await
}

fn waveform(clip: &Clip) -> Vec<f32> {
    let per_peak = (clip.len() / WAVEFORM_PEAKS).max(1) * CHANNELS;
    clip.samples
        .chunks(per_peak)
        .map(|c| c.iter().fold(0f32, |m, s| m.max(s.abs())))
        .collect()
}

#[tauri::command]
async fn load_audio(
    store: State<'_, Store>,
    source: String,
    on_progress: Channel<String>,
) -> Result<AudioInfo, String> {
    // The download directory must outlive decoding; it is removed on drop.
    let (path, download) = if fetch::is_url(&source) {
        let (path, dir) = fetch_audio(source, on_progress.clone()).await?;
        (path, Some(dir))
    } else {
        (PathBuf::from(source), None)
    };
    let _ = on_progress.send("Decoding…".into());
    let (clip, peaks) = blocking(move || {
        let clip = decode::decode_file(&path).map_err(text)?;
        drop(download);
        let peaks = waveform(&clip);
        Ok((clip, peaks))
    })
    .await?;
    let info = AudioInfo {
        seconds: clip.seconds(),
        peaks,
    };
    store.lock().audio = Some(Arc::new(clip));
    Ok(info)
}

async fn fetch_audio(
    url: String,
    on_progress: Channel<String>,
) -> Result<(PathBuf, fetch::TempDir), String> {
    let dir = fetch::TempDir::new()?;
    let _ = on_progress.send("Downloading…".into());
    if let Some(path) = fetch::direct_audio(&url, &dir).await? {
        return Ok((path, dir));
    }
    blocking(move || {
        let path = fetch::site_audio(&url, &dir, |status| {
            let _ = on_progress.send(format!("Downloading {status}"));
        })?;
        Ok((path, dir))
    })
    .await
}

#[tauri::command]
fn audio_limits() -> Result<Vec<AudioLimit>, String> {
    budget::BITRATES
        .iter()
        .map(|&kbps| {
            Ok(AudioLimit {
                kbps,
                max_seconds: budget::max_samples(kbps).map_err(text)? as f64
                    / f64::from(SAMPLE_RATE),
            })
        })
        .collect()
}

#[tauri::command]
fn predicted_size(seconds: f64, kbps: u32) -> Result<usize, String> {
    let max = budget::max_samples(kbps).map_err(text)?;
    let samples = ((seconds * f64::from(SAMPLE_RATE)).round() as usize).min(max);
    budget::file_size(samples, kbps).map_err(text)
}

/// The processed excerpt for playback, as little-endian `f32`:
/// loudness, true peak, then interleaved stereo samples.
#[tauri::command]
async fn render_excerpt(
    store: State<'_, Store>,
    settings: AudioSettings,
) -> Result<Response, String> {
    let source = store.audio()?;
    blocking(move || {
        let clip = settings.render(&source)?;
        let levels = process::measure(&clip).map_err(text)?;
        let header = [levels.lufs as f32, levels.true_peak_dbtp as f32];
        let bytes: Vec<u8> = header
            .iter()
            .chain(&clip.samples)
            .flat_map(|s| s.to_le_bytes())
            .collect();
        Ok(Response::new(bytes))
    })
    .await
}

#[tauri::command]
async fn export(store: State<'_, Store>, request: ExportRequest) -> Result<ExportResult, String> {
    let (icon, background, audio) = {
        let assets = store.lock();
        (
            assets.icon.clone(),
            assets.background.clone(),
            assets.audio.clone(),
        )
    };
    blocking(move || run_export(request, icon, background, audio)).await
}

fn run_export(
    request: ExportRequest,
    icon: Option<Arc<DynamicImage>>,
    background: Option<Arc<DynamicImage>>,
    audio: Option<Arc<Clip>>,
) -> Result<ExportResult, String> {
    let dir = &request.dir;
    std::fs::create_dir_all(dir).map_err(text)?;
    let mut result = ExportResult {
        files: Vec::new(),
        lufs: None,
    };

    // Encode the audio first: it validates the excerpt before anything is written.
    let encoded = match request.audio {
        Some(settings) => {
            let source = audio.ok_or("load a track first")?;
            let clip = settings.render(&source)?;
            let lufs = process::measure(&clip).map_err(text)?.lufs;
            let file = At9CodecEncoder.encode(&clip, settings.kbps).map_err(text)?;
            Some((file, lufs))
        }
        None => None,
    };

    if let Some(settings) = &request.icon {
        let source = icon.ok_or("load an icon image first")?;
        image_conv::write_icon(
            &source,
            settings.fit()?,
            settings.crop(),
            settings.keep_alpha,
            settings.colour,
            &dir.join("icon0.png"),
        )
        .map_err(text)?;
        result.files.push("icon0.png".into());
    }
    if let Some(settings) = &request.background {
        let source = background.ok_or("load a background image first")?;
        image_conv::write_background(
            &source,
            settings.fit()?,
            settings.crop(),
            settings.colour,
            dir,
        )
        .map_err(text)?;
        result
            .files
            .extend(["pic0.dds", "pic1.dds", "pic0.png"].map(String::from));
    }
    if let Some((file, lufs)) = encoded {
        std::fs::write(dir.join("snd0.at9"), file).map_err(text)?;
        result.files.push("snd0.at9".into());
        // Silence has no finite loudness to record.
        if lufs.is_finite() {
            result.lufs = Some(lufs);
            if let Some(path) = &request.param_json {
                param::set_loudness(path, lufs).map_err(text)?;
                result
                    .files
                    .push(format!("{} (updated, .bak kept)", path.display()));
            }
        }
    }
    Ok(result)
}

#[tauri::command]
fn open_folder(path: PathBuf) -> Result<(), String> {
    if !path.is_dir() {
        return Err("that folder does not exist".into());
    }
    tauri_plugin_opener::open_path(path, None::<&str>).map_err(text)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Store::default())
        .invoke_handler(tauri::generate_handler![
            load_image,
            image_preview,
            load_audio,
            audio_limits,
            predicted_size,
            render_excerpt,
            export,
            open_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
