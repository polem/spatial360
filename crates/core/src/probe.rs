use std::path::Path;
use std::process::Command;

use serde::Deserialize;

use crate::{Error, Result, tool_error};

#[derive(Debug, Deserialize)]
pub struct Media {
    streams: Vec<Stream>,
}

#[derive(Debug, Deserialize)]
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

pub fn probe(path: &Path) -> Result<Media> {
    let out = Command::new("ffprobe")
        .args([
            "-v", "error", "-of", "json", "-show_entries",
            "stream=codec_type,channels,sample_rate,width,height,r_frame_rate,duration",
        ])
        .arg(path)
        .output()
        .map_err(|source| Error::Spawn { tool: "ffprobe", source })?;
    if !out.status.success() {
        return Err(tool_error("ffprobe", &out.stderr));
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}
