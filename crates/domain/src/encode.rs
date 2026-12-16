use std::fmt;
use std::path::{Path, PathBuf};

use crate::isobmff::Inspection;
use crate::layout::Layout;
use crate::ports::Mux;
use crate::probe::Media;
use crate::spherical::{InitialView, StereoMode};
use crate::target::Target;
use crate::validate::{Issue, Severity, validate};
use crate::{Error, Result};

pub const SAMPLE_RATE: u32 = 48_000;

/// Spatial audio converted to first-order ambisonics at 48 kHz, 24-bit PCM.
/// Video targets copy the video and add head-locked stereo on channels 5–6.
#[derive(Debug, Clone)]
pub struct Job {
    pub target: Target,
    pub spatial: PathBuf,
    /// Detected from the channel count when `None`.
    pub layout: Option<Layout>,
    pub head_locked: Option<PathBuf>,
    pub video: Option<PathBuf>,
    pub stereo: StereoMode,
    pub initial_view: InitialView,
    pub output: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress {
    Probe,
    Mux(f64),
    Inject,
    Verify,
}

impl fmt::Display for Progress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Progress::Probe => f.pad("probe"),
            Progress::Mux(fraction) => f.pad(&format!("mux {:.0} %", fraction * 100.0)),
            Progress::Inject => f.pad("inject"),
            Progress::Verify => f.pad("verify"),
        }
    }
}

pub struct Report {
    pub layout: Layout,
    pub warnings: Vec<Issue>,
    /// Spherical metadata read back from a video target.
    pub inspection: Option<Inspection>,
}

pub struct Check {
    pub layout: Option<Layout>,
    /// An input is not at 48 kHz and will be resampled.
    pub resampled: bool,
    pub issues: Vec<Issue>,
    /// Of the video for video targets, else of the spatial audio.
    pub duration: Option<f64>,
    /// Of the video, in `Stream::codec`'s vocabulary.
    pub video_codec: Option<String>,
    /// The MOV's audio is the spatial file's as is, 4-channel ambiX with nothing added, at any rate.
    pub passthrough: bool,
}

impl Check {
    pub fn is_valid(&self) -> bool {
        self.valid_layout().is_some()
    }

    /// The layout to convert from, when nothing stops the encode.
    pub fn valid_layout(&self) -> Option<Layout> {
        self.layout.filter(|_| self.issues.iter().all(|i| i.severity != Severity::Error))
    }
}

impl Job {
    pub fn inputs(&self) -> impl Iterator<Item = &PathBuf> {
        [Some(&self.spatial), self.head_locked.as_ref(), self.video.as_ref()].into_iter().flatten()
    }

    /// Where the output is written before it is checked and renamed.
    pub fn partial_output(&self) -> PathBuf {
        self.output.with_extension(format!("partial.{}", self.target.extension()))
    }

    /// Written channels: first-order ambiX, then the head-locked pair.
    pub fn channels(&self) -> usize {
        if self.head_locked.is_some() { 6 } else { 4 }
    }

    /// What a sink writes for this job at `output`; `video_codec` is the probed video's.
    pub fn mux<'a>(&'a self, output: &'a Path, video_codec: Option<&'a str>) -> Mux<'a> {
        let video = self.video.as_deref().filter(|_| self.target.has_video());
        Mux { output, video, channels: self.channels(), rate: SAMPLE_RATE, container: self.target.container(), video_codec, audio: None }
    }
}

/// Validates a job from its probed inputs; `overwrites_input` says the output is one of `Job::inputs`.
pub fn check_media(job: &Job, spatial: &Media, head_locked: Option<&Media>, video: Option<&Media>, overwrites_input: bool) -> Check {
    let layout = job.layout.or_else(|| spatial.audio.as_ref()?.channels.and_then(Layout::detect));
    let issues = validate(job, layout, spatial, head_locked, video, overwrites_input);
    let resampled = [Some(spatial), head_locked.filter(|_| job.target.has_video())]
        .into_iter()
        .flatten()
        .any(|m| m.audio.as_ref().is_some_and(|a| a.sample_rate != Some(SAMPLE_RATE)));
    let duration = match video {
        Some(v) => v.video.as_ref().and_then(|s| s.duration),
        None => spatial.audio.as_ref().and_then(|s| s.duration),
    };
    let video_codec = video.and_then(|v| v.video.as_ref()?.codec.clone());
    let passthrough = job.target == Target::YouTube
        && job.head_locked.is_none()
        && layout == Some(Layout::AmbiX1)
        && spatial.audio.as_ref().is_some_and(|a| a.channels == Some(4));
    Check { layout, resampled, issues, duration, video_codec, passthrough }
}

/// Checks a written file from its probe, then for a video target the metadata `inspect` reads back.
pub fn verify_media(job: &Job, media: &Media, inspect: impl FnOnce() -> Result<Inspection>) -> Result<Option<Inspection>> {
    let head_locked = job.head_locked.is_some();
    let channels = job.channels() as u32;
    let audio = media.audio.as_ref();
    let (found_channels, found_rate) = (audio.and_then(|a| a.channels), audio.and_then(|a| a.sample_rate));
    if (found_channels, found_rate) != (Some(channels), Some(SAMPLE_RATE)) {
        return Err(Error::Verify(format!("{found_channels:?} audio channels at {found_rate:?} Hz")));
    }
    if !job.target.has_video() {
        return Ok(None);
    }
    let found = inspect()?;
    let want = job.initial_view;
    let written_as_asked =
        |v: &InitialView| [(v.yaw, want.yaw), (v.pitch, want.pitch), (v.roll, want.roll)].iter().all(|(a, b)| (a - b).abs() < 1e-3);
    let expected = Inspection {
        stereo: Some(job.stereo),
        initial_view: found.initial_view.filter(written_as_asked),
        v1_uuid: true,
        ambisonic_channels: Some(channels),
        head_locked,
    };
    if found != expected || found.initial_view.is_none() {
        return Err(Error::Verify(format!("{found:?}")));
    }
    Ok(Some(found))
}
