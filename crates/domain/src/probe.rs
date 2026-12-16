use crate::{Error, Layout, Result};

/// What a source reads from a file before anything is decoded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Media {
    pub audio: Option<Stream>,
    pub video: Option<Stream>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stream {
    pub channels: Option<u32>,
    pub sample_rate: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub frame_rate: Option<f64>,
    pub duration: Option<f64>,
    /// In ffprobe's `codec_name` vocabulary: `h264`, `hevc`, `prores`, `pcm_s24le`…
    pub codec: Option<String>,
}

impl Stream {
    pub fn channels_and_rate(&self) -> Result<(usize, u32)> {
        match (self.channels, self.sample_rate) {
            (Some(channels), Some(rate)) => Ok((channels as usize, rate)),
            _ => Err(Error::Unsupported("audio stream without channel count or sample rate".into())),
        }
    }
}

impl Media {
    /// Detected from the audio's channel count.
    pub fn layout(&self) -> Option<Layout> {
        Layout::detect(self.audio.as_ref()?.channels?)
    }
}

fn clock(seconds: f64) -> String {
    format!("{:02}:{:06.3}", (seconds / 60.0) as u32, seconds % 60.0)
}

/// One-line summary of a media file, e.g. `4 ch · 48 kHz · 03:12.480`.
pub fn summary(media: &Media) -> String {
    let mut parts = Vec::new();
    if let Some(v) = &media.video {
        parts.extend(v.width.zip(v.height).map(|(w, h)| format!("{w}×{h}")));
        parts.extend(v.frame_rate.map(|r| format!("{r:.2} fps")));
        parts.extend(v.duration.map(clock));
    } else if let Some(a) = &media.audio {
        parts.extend(a.channels.map(|c| format!("{c} ch")));
        parts.extend(a.sample_rate.map(|r| format!("{} kHz", r as f64 / 1000.0)));
        parts.extend(a.duration.map(clock));
    }
    parts.join(" · ")
}
