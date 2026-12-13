use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::isobmff::{Inspection, inject, inspect};
use crate::layout::Layout;
use crate::probe::probe;
use crate::spherical::{InitialView, StereoMode};
use crate::validate::{Issue, Severity, validate};
use crate::{Error, Result};

/// One YouTube first-order ambisonics job: video copied, audio converted to 4 (or 4+2) ch PCM in MOV.
#[derive(Debug, Clone)]
pub struct Job {
    pub spatial: PathBuf,
    pub layout: Layout,
    pub head_locked: Option<PathBuf>,
    pub video: PathBuf,
    pub stereo: StereoMode,
    pub initial_view: InitialView,
    pub output: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Probe,
    Mux,
    Inject,
    Verify,
}

#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub stage: Stage,
    pub fraction: f64,
}

impl Job {
    fn output_channels(&self) -> u32 {
        if self.head_locked.is_some() { 6 } else { 4 }
    }

    fn ffmpeg_args(&self, target: &Path) -> Result<Vec<OsString>> {
        let pan = self.layout.foa_pan()?;
        let filter = match self.head_locked {
            Some(_) => format!(
                "[1:a]{pan}[s];[s][2:a]amerge=inputs=2,pan=6c|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4|c5=c5[a]"
            ),
            None => format!("[1:a]{pan}[a]"),
        };
        let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1"]
            .map(OsString::from)
            .to_vec();
        args.extend(["-i".into(), self.video.clone().into(), "-i".into(), self.spatial.clone().into()]);
        if let Some(hl) = &self.head_locked {
            args.extend(["-i".into(), hl.clone().into()]);
        }
        args.extend(
            [
                "-filter_complex", &filter, "-map", "0:v:0", "-map", "[a]", "-c:v", "copy", "-c:a", "pcm_s24le",
                "-map_metadata", "-1", "-map_chapters", "-1", "-fflags", "+bitexact", "-f", "mov",
            ]
            .map(OsString::from),
        );
        args.push(target.into());
        Ok(args)
    }
}

pub struct Report {
    pub warnings: Vec<Issue>,
    pub inspection: Inspection,
}

pub fn encode(job: &Job, mut on_progress: impl FnMut(Progress)) -> Result<Report> {
    on_progress(Progress { stage: Stage::Probe, fraction: 0.0 });
    let spatial = probe(&job.spatial)?;
    let head_locked = job.head_locked.as_deref().map(probe).transpose()?;
    let video = probe(&job.video)?;
    let issues = validate(job, &spatial, head_locked.as_ref(), &video);
    if issues.iter().any(|i| i.severity == Severity::Error) {
        return Err(Error::Invalid(issues));
    }
    let duration = video.video().and_then(|v| v.duration()).unwrap_or(0.0);

    let partial = job.output.with_extension("partial.mov");
    let result = mux(job, &partial, duration, &mut on_progress).and_then(|()| {
        on_progress(Progress { stage: Stage::Inject, fraction: 0.0 });
        inject(&partial, job.stereo, job.initial_view, job.head_locked.is_some())?;
        on_progress(Progress { stage: Stage::Verify, fraction: 0.0 });
        verify(job, &partial)
    });
    match result {
        Ok(inspection) => {
            std::fs::rename(&partial, &job.output)?;
            Ok(Report { warnings: issues, inspection })
        }
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(e)
        }
    }
}

fn mux(job: &Job, target: &Path, duration: f64, on_progress: &mut impl FnMut(Progress)) -> Result<()> {
    let mut child = Command::new("ffmpeg")
        .args(job.ffmpeg_args(target)?)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| Error::Spawn { tool: "ffmpeg", source })?;

    let mut stderr = child.stderr.take().unwrap();
    let stderr = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let Some(us) = line?.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) else {
            continue;
        };
        if duration > 0.0 {
            on_progress(Progress { stage: Stage::Mux, fraction: (us / 1e6 / duration).clamp(0.0, 1.0) });
        }
    }
    let status = child.wait()?;
    let stderr = stderr.join().unwrap_or_default();
    if !status.success() {
        return Err(Error::Tool { tool: "ffmpeg", stderr: stderr.trim().to_owned() });
    }
    Ok(())
}

fn verify(job: &Job, path: &Path) -> Result<Inspection> {
    let found = inspect(path)?;
    let channels = probe(path)?.audio().and_then(|a| a.channels);
    let expected = job.output_channels();
    let ok = found.stereo == Some(job.stereo)
        && found.initial_view.is_some()
        && found.v1_uuid
        && found.ambisonic_channels == Some(expected)
        && found.head_locked == job.head_locked.is_some()
        && channels == Some(expected);
    if !ok {
        return Err(Error::Tool {
            tool: "verify",
            stderr: format!("metadata or channel count missing after injection: {found:?}, {channels:?} channels"),
        });
    }
    Ok(found)
}
