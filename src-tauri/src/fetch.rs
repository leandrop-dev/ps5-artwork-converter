//! Get source files from URLs: plain HTTP for files, `yt-dlp` for music sites.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_IMAGE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_AUDIO_BYTES: u64 = 200 * 1024 * 1024;
const AUDIO_EXTENSIONS: [&str; 7] = ["mp3", "flac", "wav", "m4a", "aac", "ogg", "mp4"];
/// Only formats the decoder reads, so ffmpeg is not needed.
const YTDLP_FORMATS: &str =
    "ba[ext=mp3]/ba[ext=m4a]/ba[acodec^=mp4a]/ba[ext=flac]/ba[ext=wav]/ba[acodec=vorbis]";

#[cfg(windows)]
const INSTALL_YTDLP: &str = "Install it with `winget install yt-dlp.yt-dlp`";
#[cfg(not(windows))]
const INSTALL_YTDLP: &str = "Install it with your package manager, or from github.com/yt-dlp/yt-dlp";

pub fn is_url(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

/// A temporary directory removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let path = std::env::temp_dir().join(format!("ps5conv-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: a leftover temp directory is harmless.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn get(url: &str) -> Result<reqwest::Response, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .user_agent("ps5-artwork-converter")
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("download failed: {e}"))
}

async fn body(mut response: reqwest::Response, limit: u64) -> Result<Vec<u8>, String> {
    let too_big = || format!("the file is larger than {} MB", limit / 1024 / 1024);
    if response.content_length().is_some_and(|n| n > limit) {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("download failed: {e}"))?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > limit {
            return Err(too_big());
        }
    }
    Ok(bytes)
}

fn content_type(response: &reqwest::Response) -> String {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub async fn image(url: &str) -> Result<Vec<u8>, String> {
    let response = get(url).await?;
    if content_type(&response).starts_with("text/") {
        return Err("that link is a web page, not an image. Copy the image address itself.".into());
    }
    body(response, MAX_IMAGE_BYTES).await
}

fn audio_extension(url: &str) -> Option<&'static str> {
    let path = url.split(['?', '#']).next()?;
    let extension = path.rsplit('.').next()?.to_ascii_lowercase();
    AUDIO_EXTENSIONS.into_iter().find(|e| *e == extension)
}

/// Download audio into `dir`. Returns `None` if the URL is not a direct file.
pub async fn direct_audio(url: &str, dir: &TempDir) -> Result<Option<PathBuf>, String> {
    // Site pages may refuse a plain request, which yt-dlp can still handle.
    let Ok(response) = get(url).await else {
        return Ok(None);
    };
    let kind = content_type(&response);
    if !kind.starts_with("audio/") && audio_extension(url).is_none() {
        return Ok(None);
    }
    if kind.starts_with("text/") {
        return Ok(None);
    }
    let path = dir
        .0
        .join(format!("audio.{}", audio_extension(url).unwrap_or("bin")));
    let bytes = body(response, MAX_AUDIO_BYTES).await?;
    std::fs::File::create(&path)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|e| e.to_string())?;
    Ok(Some(path))
}

/// Turn yt-dlp's last error into one the user can act on.
fn explain(reason: &str) -> String {
    if reason.to_ascii_lowercase().contains("drm") {
        return format!(
            "This track is DRM protected and cannot be downloaded. Use a copy from the artist or a \
             store, then drop the file on the window.\n{reason}"
        );
    }
    format!("yt-dlp failed: {reason}")
}

/// Download a track from a music or video site with the user's `yt-dlp`.
pub fn site_audio(url: &str, dir: &TempDir, progress: impl Fn(&str)) -> Result<PathBuf, String> {
    let mut command = Command::new("yt-dlp");
    command
        .args(["--ignore-config", "--no-playlist", "--newline", "--progress"])
        .args(["--max-filesize", "200M", "-f", YTDLP_FORMATS, "-o", "audio.%(ext)s"])
        .arg("-P")
        .arg(&dir.0)
        // Everything after `--` is a URL, never an option.
        .args(["--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!(
            "links to SoundCloud, YouTube and similar sites need yt-dlp. {INSTALL_YTDLP}, \
             then restart this app."
        ),
        _ => format!("could not start yt-dlp: {e}"),
    })?;
    // Drain stderr on its own thread so neither pipe can fill and stall.
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let stdout = child.stdout.take().expect("stdout is piped");
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(status) = line.strip_prefix("[download]") {
            progress(status.trim());
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if !status.success() {
        let reason = errors
            .lines()
            .rfind(|l| l.starts_with("ERROR"))
            .unwrap_or("unknown error");
        return Err(explain(reason));
    }
    downloaded_file(&dir.0)
        .ok_or_else(|| "yt-dlp downloaded nothing; the track may be too large".to_string())
}

fn downloaded_file(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| path.extension().is_some_and(|e| e != "part" && e != "ytdl"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_schemes_are_urls() {
        assert!(is_url("https://example.com/a.png"));
        assert!(!is_url("C:\\music\\a.mp3"));
        assert!(!is_url("--exec=calc"));
    }

    #[test]
    fn extension_ignores_the_query_string() {
        assert_eq!(audio_extension("https://x.test/a.MP3?token=1"), Some("mp3"));
        assert_eq!(audio_extension("https://soundcloud.com/artist/track"), None);
    }
}
