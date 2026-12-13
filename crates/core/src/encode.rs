use std::fmt;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::isobmff::{Inspection, inject, inspect};
use crate::layout::Layout;
use crate::probe::probe;
use crate::spherical::{InitialView, StereoMode};
use crate::validate::{Issue, Severity, validate};
use crate::{Error, Result, tool_error};

/// YouTube first-order ambisonics: video copied, audio converted to 4 (or 4+2) ch PCM in MOV.
#[derive(Debug, Clone)]
pub struct Job {
    pub spatial: PathBuf,
    /// Detected from the channel count when `None`.
    pub layout: Option<Layout>,
    pub head_locked: Option<PathBuf>,
    pub video: PathBuf,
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
    pub inspection: Inspection,
}

impl Job {
    fn ffmpeg(&self, layout: Layout, target: &Path) -> Command {
        let pan = layout.foa_pan();
        let filter = match self.head_locked {
            Some(_) => format!("[1:a]{pan}[s];[s][2:a]amerge=inputs=2,pan=6c|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4|c5=c5[a]"),
            None => format!("[1:a]{pan}[a]"),
        };
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1"])
            .arg("-i")
            .arg(&self.video)
            .arg("-i")
            .arg(&self.spatial);
        if let Some(hl) = &self.head_locked {
            cmd.arg("-i").arg(hl);
        }
        cmd.args([
            "-filter_complex", &filter, "-map", "0:v:0", "-map", "[a]", "-c:v", "copy", "-c:a", "pcm_s24le",
            "-map_metadata", "-1", "-map_chapters", "-1", "-fflags", "+bitexact", "-f", "mov",
        ])
        .arg(target);
        cmd
    }
}

pub struct Check {
    pub layout: Option<Layout>,
    pub issues: Vec<Issue>,
    duration: Option<f64>,
}

impl Check {
    pub fn is_valid(&self) -> bool {
        self.layout.is_some() && self.issues.iter().all(|i| i.severity != Severity::Error)
    }
}

/// Probes and validates the job without writing anything.
pub fn check(job: &Job) -> Result<Check> {
    let spatial = probe(&job.spatial)?;
    let head_locked = job.head_locked.as_deref().map(probe).transpose()?;
    let video = probe(&job.video)?;
    let layout = job.layout.or_else(|| spatial.audio()?.channels.and_then(Layout::detect));
    let issues = validate(job, layout, &spatial, head_locked.as_ref(), &video);
    Ok(Check { layout, issues, duration: video.video().and_then(|v| v.duration()) })
}

/// Setting `cancel` stops ffmpeg and returns `Error::Cancelled`.
pub fn encode(job: &Job, cancel: &AtomicBool, mut on_progress: impl FnMut(Progress)) -> Result<Report> {
    on_progress(Progress::Probe);
    let check = check(job)?;
    let (Some(layout), true) = (check.layout, check.is_valid()) else {
        return Err(Error::Invalid(check.issues));
    };

    let partial = job.output.with_extension("partial.mov");
    let result = mux(job.ffmpeg(layout, &partial), check.duration, cancel, &mut on_progress).and_then(|()| {
        on_progress(Progress::Inject);
        inject(&partial, job.stereo, job.initial_view, job.head_locked.is_some())?;
        on_progress(Progress::Verify);
        verify(job, &partial)
    });
    match result {
        Ok(inspection) => {
            std::fs::rename(&partial, &job.output)?;
            Ok(Report { layout, warnings: check.issues, inspection })
        }
        Err(e) => {
            // Best-effort cleanup: the original error is the one worth reporting.
            let _ = std::fs::remove_file(&partial);
            Err(e)
        }
    }
}

fn mux(mut cmd: Command, duration: Option<f64>, cancel: &AtomicBool, on_progress: &mut impl FnMut(Progress)) -> Result<()> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| Error::Spawn { tool: "ffmpeg", source })?;
    let mut stderr = child.stderr.take().unwrap();
    let stderr = std::thread::spawn(move || {
        let mut buf = Vec::new();
        stderr.read_to_end(&mut buf).map(|_| buf)
    });

    let read = report_progress(child.stdout.take().unwrap(), duration, cancel, on_progress);
    if read.is_err() {
        child.kill()?;
    }
    let status = child.wait()?;
    let stderr = stderr.join().expect("stderr reader panicked")?;
    read?;
    if !status.success() {
        return Err(tool_error("ffmpeg", &stderr));
    }
    Ok(())
}

fn report_progress(
    stdout: ChildStdout,
    duration: Option<f64>,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(Progress),
) -> Result<()> {
    for line in BufReader::new(stdout).lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let line = line?;
        let elapsed = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok());
        if let (Some(us), Some(total)) = (elapsed, duration.filter(|d| *d > 0.0)) {
            on_progress(Progress::Mux((us / 1e6 / total).clamp(0.0, 1.0)));
        }
    }
    Ok(())
}

fn verify(job: &Job, path: &Path) -> Result<Inspection> {
    let head_locked = job.head_locked.is_some();
    let channels = if head_locked { 6 } else { 4 };
    let found = inspect(path)?;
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
    let audio_channels = probe(path)?.audio().and_then(|a| a.channels);
    if found != expected || found.initial_view.is_none() || audio_channels != Some(channels) {
        return Err(Error::Verify(format!("{found:?}, {audio_channels:?} audio channels")));
    }
    Ok(found)
}
