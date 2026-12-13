use std::fmt;
use std::path::Path;

use crate::encode::Job;
use crate::layout::Layout;
use crate::probe::Media;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(f, "{label}: {}", self.message)
    }
}

fn error(message: impl Into<String>) -> Issue {
    Issue { severity: Severity::Error, message: message.into() }
}

fn warning(message: impl Into<String>) -> Issue {
    Issue { severity: Severity::Warning, message: message.into() }
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

pub fn validate(job: &Job, layout: Option<Layout>, spatial: &Media, head_locked: Option<&Media>, video: Option<&Media>) -> Vec<Issue> {
    let mut issues = Vec::new();

    let extension = job.target.extension();
    if !job.output.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
        issues.push(error(format!("output must be a .{extension} file")));
    }
    let inputs = [Some(&job.spatial), job.head_locked.as_ref(), job.video.as_ref()];
    if inputs.into_iter().flatten().any(|input| same_file(input, &job.output)) {
        issues.push(error("output would overwrite an input"));
    }

    let Some(audio) = spatial.audio() else {
        issues.push(error("spatial audio file has no audio stream"));
        return issues;
    };
    let channels = audio.channels.unwrap_or_default();
    match layout {
        Some(l) if l.channels() != channels => issues.push(error(format!(
            "spatial audio has {channels} channels, {} expects {}",
            l.name(),
            l.channels()
        ))),
        Some(_) => {}
        None => issues.push(error(format!("cannot guess a layout for {channels} channels, set one"))),
    }

    if !job.target.has_video() {
        if job.video.is_some() || job.head_locked.is_some() {
            issues.push(error(format!("{} takes no video or head-locked audio", job.target.name())));
        }
        return issues;
    }

    let head_locked = head_locked.map(|m| m.audio());
    if head_locked.is_some_and(|s| s.and_then(|s| s.channels) != Some(2)) {
        issues.push(error("head-locked audio must be stereo"));
    }

    let Some(v) = video.and_then(|m| m.video()) else {
        issues.push(error(if job.video.is_none() { "a video file is required" } else { "video file has no video stream" }));
        return issues;
    };
    if let (Some(w), Some(h)) = (v.width, v.height) {
        let expected = job.stereo.aspect();
        if (w as f64 / h as f64 - expected).abs() > 0.01 {
            issues.push(warning(format!(
                "{w}×{h} is unusual for {} equirectangular (expected {expected}:1)",
                job.stereo.name()
            )));
        }
    }
    if let (Some(d), Some(fps)) = (v.duration(), v.frame_rate()) {
        let streams = [("spatial audio", Some(audio)), ("head-locked audio", head_locked.flatten())];
        for (name, stream) in streams {
            let Some(gap) = stream.and_then(|s| s.duration()).map(|a| (a - d).abs()) else { continue };
            if gap > 1.0 {
                issues.push(error(format!("{name} and video durations differ by {gap:.3} s")));
            } else if gap > 1.0 / fps {
                issues.push(warning(format!("{name} and video durations differ by {:.0} ms", gap * 1000.0)));
            }
        }
    }

    let view = job.initial_view;
    if !(-180.0..=180.0).contains(&view.yaw) || !(-90.0..=90.0).contains(&view.pitch) || !(-180.0..=180.0).contains(&view.roll) {
        issues.push(error("initial view out of range (yaw ±180, pitch ±90, roll ±180)"));
    }

    issues
}
