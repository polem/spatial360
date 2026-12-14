use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use serde::Deserialize;

use crate::tools::tool;
use crate::{Error, Result, spawn_error, tool_error};

#[derive(Debug, Clone, Deserialize)]
pub struct Media {
    streams: Vec<Stream>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Stream {
    codec_type: String,
    pub channels: Option<u32>,
    sample_rate: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
}

impl Media {
    pub fn audio(&self) -> Option<&Stream> {
        self.streams.iter().find(|s| s.codec_type == "audio")
    }

    pub fn video(&self) -> Option<&Stream> {
        self.streams.iter().find(|s| s.codec_type == "video")
    }
}

impl Stream {
    pub fn sample_rate(&self) -> Option<u32> {
        self.sample_rate.as_deref()?.parse().ok()
    }

    pub fn duration(&self) -> Option<f64> {
        self.duration.as_deref()?.parse().ok()
    }

    pub fn frame_rate(&self) -> Option<f64> {
        let (num, den) = self.r_frame_rate.as_deref()?.split_once('/')?;
        let (num, den): (f64, f64) = (num.parse().ok()?, den.parse().ok()?);
        (den != 0.0).then_some(num / den)
    }
}

type Version = (PathBuf, u64, SystemTime);

/// The app re-validates on every setting change; files rarely change, so each version is probed once.
static PROBED: LazyLock<Mutex<HashMap<Version, Media>>> = LazyLock::new(Default::default);

/// Another ffprobe may read files differently, so a new tool folder starts from scratch.
pub(crate) fn forget_probes() {
    PROBED.lock().expect("probe cache poisoned").clear();
}

pub fn probe(path: &Path) -> Result<Media> {
    let version = std::fs::metadata(path).ok().and_then(|m| Some((path.to_path_buf(), m.len(), m.modified().ok()?)));
    if let Some(media) = version.as_ref().and_then(|v| PROBED.lock().expect("probe cache poisoned").get(v).cloned()) {
        return Ok(media);
    }
    let media = run_ffprobe(path)?;
    if let Some(version) = version {
        PROBED.lock().expect("probe cache poisoned").insert(version, media.clone());
    }
    Ok(media)
}

/// ffprobe arguments before the file name; `Media::from_json` reads their output.
pub const FFPROBE_ARGS: [&str; 6] =
    ["-v", "error", "-of", "json", "-show_entries", "stream=codec_type,channels,sample_rate,width,height,r_frame_rate,duration"];

impl Media {
    /// ffprobe's JSON; a file with no stream is not media.
    pub fn from_json(json: &[u8]) -> Result<Media> {
        let media: Media = serde_json::from_slice(json)?;
        match media.streams.is_empty() {
            true => Err(Error::Unsupported("not an audio or video file".into())),
            false => Ok(media),
        }
    }
}

fn run_ffprobe(path: &Path) -> Result<Media> {
    let out = tool("ffprobe")
        .args(FFPROBE_ARGS)
        .arg(path)
        .output()
        .map_err(|source| spawn_error("ffprobe", source))?;
    if !out.status.success() {
        return Err(tool_error("ffprobe", &out.stderr));
    }
    Media::from_json(&out.stdout)
}

fn clock(seconds: f64) -> String {
    format!("{:02}:{:06.3}", (seconds / 60.0) as u32, seconds % 60.0)
}

pub fn describe(path: &Path) -> Result<String> {
    Ok(summary(&probe(path)?))
}

/// One-line summary of a media file, e.g. `4 ch · 48 kHz · 03:12.480`.
pub fn summary(media: &Media) -> String {
    let mut parts = Vec::new();
    if let Some(v) = media.video() {
        parts.extend(v.width.zip(v.height).map(|(w, h)| format!("{w}×{h}")));
        parts.extend(v.frame_rate().map(|r| format!("{r:.2} fps")));
        parts.extend(v.duration().map(clock));
    } else if let Some(a) = media.audio() {
        parts.extend(a.channels.map(|c| format!("{c} ch")));
        parts.extend(a.sample_rate().map(|r| format!("{} kHz", r as f64 / 1000.0)));
        parts.extend(a.duration().map(clock));
    }
    parts.join(" · ")
}
