use crate::encode::Job;
use crate::probe::Media;
use crate::spherical::StereoMode;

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

fn error(message: impl Into<String>) -> Issue {
    Issue { severity: Severity::Error, message: message.into() }
}

fn warning(message: impl Into<String>) -> Issue {
    Issue { severity: Severity::Warning, message: message.into() }
}

pub fn validate(job: &Job, spatial: &Media, head_locked: Option<&Media>, video: &Media) -> Vec<Issue> {
    let mut issues = Vec::new();

    if job.output.extension().and_then(|e| e.to_str()) != Some("mov") {
        issues.push(error("output must be a .mov file"));
    }
    if let Err(e) = job.layout.foa_pan() {
        issues.push(error(e.to_string()));
    }

    let Some(audio) = spatial.audio() else {
        issues.push(error("spatial audio file has no audio stream"));
        return issues;
    };
    if audio.channels != Some(job.layout.channels()) {
        issues.push(error(format!(
            "spatial audio has {} channels, {} expects {}",
            audio.channels.unwrap_or(0),
            job.layout.name(),
            job.layout.channels()
        )));
    }
    if audio.sample_rate() != Some(48_000) {
        issues.push(error("spatial audio must be 48 kHz"));
    }

    if let Some(hl) = head_locked {
        match hl.audio() {
            Some(s) if s.channels == Some(2) && s.sample_rate() == Some(48_000) => {}
            _ => issues.push(error("head-locked audio must be stereo at 48 kHz")),
        }
    }

    let Some(v) = video.video() else {
        issues.push(error("video file has no video stream"));
        return issues;
    };
    if let (Some(w), Some(h)) = (v.width, v.height) {
        let expected = match job.stereo {
            StereoMode::Mono => 2.0,
            StereoMode::TopBottom => 1.0,
            StereoMode::LeftRight => 4.0,
        };
        if (w as f64 / h as f64 - expected).abs() > 0.01 {
            issues.push(warning(format!(
                "{w}×{h} is unusual for {} equirectangular (expected {expected}:1)",
                job.stereo.name()
            )));
        }
    }
    if let (Some(a), Some(d), Some(fps)) = (audio.duration(), v.duration(), v.frame_rate()) {
        let gap = (a - d).abs();
        if gap > 1.0 {
            issues.push(error(format!("audio and video durations differ by {gap:.3} s")));
        } else if gap > 1.0 / fps {
            issues.push(warning(format!("audio and video durations differ by {:.0} ms", gap * 1000.0)));
        }
    }

    let view = job.initial_view;
    if !(-180.0..=180.0).contains(&view.yaw) || !(-90.0..=90.0).contains(&view.pitch) || !(-180.0..=180.0).contains(&view.roll) {
        issues.push(error("initial view out of range (yaw ±180, pitch ±90, roll ±180)"));
    }

    issues
}
