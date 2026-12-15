use serde::Deserialize;

use crate::{Error, Result};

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

fn clock(seconds: f64) -> String {
    format!("{:02}:{:06.3}", (seconds / 60.0) as u32, seconds % 60.0)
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
