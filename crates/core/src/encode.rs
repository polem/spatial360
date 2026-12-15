use std::ffi::OsString;
use std::fmt;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::isobmff::{Inspection, inject, inspect};
use crate::layout::Layout;
use crate::probe::{Media, probe};
use crate::spherical::{InitialView, StereoMode};
use crate::target::Target;
use crate::validate::{Issue, Severity, validate};
use crate::tools::tool;
use crate::{Error, Result, spawn_error, tool_error};

const SAMPLE_RATE: u32 = 48_000;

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

impl Job {
    /// ffmpeg arguments that mux this job into `target`, at ffmpeg's default log level.
    pub fn ffmpeg_args(&self, layout: Layout, target: &Path) -> Vec<OsString> {
        let output_pan = self.target.output_pan().map_or(String::new(), |pan| format!(",{pan}"));
        let chain = format!("aresample={SAMPLE_RATE},{}{output_pan}", layout.foa_pan());
        let has_video = self.target.has_video();
        let spatial = usize::from(has_video);
        // amerge refuses to negotiate formats unless the resampled head-locked layout is pinned.
        let filter = match self.head_locked {
            Some(_) => format!(
                "[{spatial}:a]{chain}[s];[{}:a]aresample={SAMPLE_RATE},aformat=channel_layouts=stereo[h];[s][h]amerge=inputs=2,pan=6c|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4|c5=c5[a]",
                spatial + 1
            ),
            None => format!("[{spatial}:a]{chain}[a]"),
        };
        let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y"].map(OsString::from).into();
        for input in self.video.iter().chain([&self.spatial]).chain(&self.head_locked) {
            args.extend(["-i".into(), input.into()]);
        }
        args.extend(["-filter_complex".into(), filter.into()]);
        if has_video {
            args.extend(["-map", "0:v:0", "-c:v", "copy"].map(OsString::from));
        }
        args.extend(["-map", "[a]", "-c:a", "pcm_s24le", "-map_metadata", "-1", "-map_chapters", "-1", "-fflags", "+bitexact", "-f"].map(OsString::from));
        args.push(self.target.extension().into());
        if !has_video {
            args.extend(["-rf64", "auto"].map(OsString::from));
        }
        args.push(target.into());
        args
    }

    fn ffmpeg(&self, layout: Layout, target: &Path) -> Command {
        let mut cmd = tool("ffmpeg");
        cmd.args(["-loglevel", "error", "-nostats", "-progress", "pipe:1"]).args(self.ffmpeg_args(layout, target));
        cmd
    }
}

/// Streams `spatial` as preview frames (see `PREVIEW_CHANNELS`): interleaved f32 at `rate` on the child's stdout.
/// `layout` is detected from the channel count when `None`.
pub fn preview(spatial: &Path, layout: Option<Layout>, head_locked: Option<&Path>, rate: u32) -> Result<std::process::Child> {
    let layout = match layout {
        Some(layout) => layout,
        None => probe(spatial)?
            .audio()
            .and_then(|audio| Layout::detect(audio.channels?))
            .ok_or_else(|| Error::Unsupported("spatial audio needs 4, 9 or 16 channels".into()))?,
    };
    let chain = format!("aresample={rate},{}", layout.foa_pan());
    let filter = match head_locked {
        Some(_) => format!("[0:a]{chain}[s];[1:a]aresample={rate},aformat=channel_layouts=stereo[h];[s][h]amerge=inputs=2,pan=6c|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4|c5=c5[a]"),
        None => format!("[0:a]{chain},pan=6c|c0=c0|c1=c1|c2=c2|c3=c3[a]"),
    };
    let mut cmd = tool("ffmpeg");
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"]).arg(spatial);
    if let Some(head_locked) = head_locked {
        cmd.arg("-i").arg(head_locked);
    }
    cmd.args(["-filter_complex", &filter, "-map", "[a]", "-f", "f32le", "-"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    cmd.spawn().map_err(|e| spawn_error("ffmpeg", e))
}

pub struct Check {
    pub layout: Option<Layout>,
    /// An input is not at 48 kHz and will be resampled.
    pub resampled: bool,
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
    let (spatial, head_locked, video) = std::thread::scope(|scope| {
        let head_locked = job.head_locked.as_deref().map(|path| scope.spawn(move || probe(path)));
        let video = job.video.as_deref().map(|path| scope.spawn(move || probe(path)));
        let spatial = probe(&job.spatial);
        let head_locked = head_locked.map(|h| h.join().expect("probe thread panicked"));
        (spatial, head_locked, video.map(|h| h.join().expect("probe thread panicked")))
    });
    let (spatial, head_locked, video) = (spatial?, head_locked.transpose()?, video.transpose()?);
    Ok(check_media(job, &spatial, head_locked.as_ref(), video.as_ref()))
}

/// `check` for inputs already probed.
pub fn check_media(job: &Job, spatial: &Media, head_locked: Option<&Media>, video: Option<&Media>) -> Check {
    let layout = job.layout.or_else(|| spatial.audio()?.channels.and_then(Layout::detect));
    let issues = validate(job, layout, spatial, head_locked, video);
    let resampled = [Some(spatial), head_locked.filter(|_| job.target.has_video())]
        .into_iter()
        .flatten()
        .any(|m| m.audio().is_some_and(|a| a.sample_rate() != Some(SAMPLE_RATE)));
    let duration = match video {
        Some(v) => v.video().and_then(|s| s.duration()),
        None => spatial.audio().and_then(|s| s.duration()),
    };
    Check { layout, resampled, issues, duration }
}

/// Setting `cancel` stops ffmpeg and returns `Error::Cancelled`.
pub fn encode(job: &Job, cancel: &AtomicBool, mut on_progress: impl FnMut(Progress)) -> Result<Report> {
    on_progress(Progress::Probe);
    let check = check(job)?;
    let (Some(layout), true) = (check.layout, check.is_valid()) else {
        return Err(Error::Invalid(check.issues));
    };

    let partial = job.output.with_extension(format!("partial.{}", job.target.extension()));
    let result = mux(job.ffmpeg(layout, &partial), check.duration, cancel, &mut on_progress).and_then(|()| {
        if job.target.has_video() {
            on_progress(Progress::Inject);
            inject(&partial, job.stereo, job.initial_view, job.head_locked.is_some())?;
        }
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
        .map_err(|source| spawn_error("ffmpeg", source))?;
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

fn verify(job: &Job, path: &Path) -> Result<Option<Inspection>> {
    verify_media(job, &probe(path)?, || inspect(path))
}

/// Checks a written file from its probe, then for a video target the metadata `inspect` reads back.
pub fn verify_media(job: &Job, media: &Media, inspect: impl FnOnce() -> Result<Inspection>) -> Result<Option<Inspection>> {
    let head_locked = job.head_locked.is_some();
    let channels = if head_locked { 6 } else { 4 };
    let audio = media.audio();
    let (found_channels, found_rate) = (audio.and_then(|a| a.channels), audio.and_then(|a| a.sample_rate()));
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
