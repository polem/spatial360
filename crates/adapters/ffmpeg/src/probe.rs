use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use serde::Deserialize;
use spatial360_domain::{Error, Media, Result, Stream, summary};

use crate::tools::tool;
use crate::{spawn_error, tool_error};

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

/// ffprobe arguments before the file name; `media_from_json` reads their output.
pub const FFPROBE_ARGS: [&str; 6] =
    ["-v", "error", "-of", "json", "-show_entries", "stream=codec_type,channels,sample_rate,width,height,r_frame_rate,duration"];

fn run_ffprobe(path: &Path) -> Result<Media> {
    let out = tool("ffprobe").args(FFPROBE_ARGS).arg(path).output().map_err(|source| spawn_error("ffprobe", source))?;
    if !out.status.success() {
        return Err(tool_error("ffprobe", &out.stderr));
    }
    media_from_json(&out.stdout)
}

#[derive(Deserialize)]
struct Probed {
    streams: Vec<ProbedStream>,
}

#[derive(Deserialize)]
struct ProbedStream {
    codec_type: String,
    channels: Option<u32>,
    sample_rate: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
}

impl ProbedStream {
    fn stream(&self) -> Stream {
        let frame_rate = self.r_frame_rate.as_deref().and_then(|r| {
            let (num, den) = r.split_once('/')?;
            let (num, den): (f64, f64) = (num.parse().ok()?, den.parse().ok()?);
            (den != 0.0).then_some(num / den)
        });
        Stream {
            channels: self.channels,
            sample_rate: self.sample_rate.as_deref().and_then(|r| r.parse().ok()),
            width: self.width,
            height: self.height,
            frame_rate,
            duration: self.duration.as_deref().and_then(|d| d.parse().ok()),
        }
    }
}

/// Reads the output of ffprobe run with `FFPROBE_ARGS`; a file with no stream is not media.
pub fn media_from_json(json: &[u8]) -> Result<Media> {
    let probed: Probed = serde_json::from_slice(json).map_err(|e| Error::Probe(e.to_string()))?;
    let first = |kind: &str| probed.streams.iter().find(|s| s.codec_type == kind).map(ProbedStream::stream);
    match probed.streams.is_empty() {
        true => Err(Error::Unsupported("not an audio or video file".into())),
        false => Ok(Media { audio: first("audio"), video: first("video") }),
    }
}

pub fn describe(path: &Path) -> Result<String> {
    Ok(summary(&probe(path)?))
}
