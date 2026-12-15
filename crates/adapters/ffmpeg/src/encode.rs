use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use spatial360_domain::{
    Check, Error, InitialView, Inspection, Job, Layout, Progress, Report, Result, SAMPLE_RATE, StereoMode, check_media, inspect_from,
    plan_injection, verify_media,
};

use crate::probe::probe;
use crate::tools::tool;
use crate::{spawn_error, tool_error};

/// ffmpeg arguments that mux `job` into `target`, at ffmpeg's default log level.
pub fn ffmpeg_args(job: &Job, layout: Layout, target: &Path) -> Vec<OsString> {
    let output_pan = job.target.output_pan().map_or(String::new(), |pan| format!(",{pan}"));
    let chain = format!("aresample={SAMPLE_RATE},{}{output_pan}", layout.foa_pan());
    let has_video = job.target.has_video();
    let spatial = usize::from(has_video);
    // amerge refuses to negotiate formats unless the resampled head-locked layout is pinned.
    let filter = match job.head_locked {
        Some(_) => format!(
            "[{spatial}:a]{chain}[s];[{}:a]aresample={SAMPLE_RATE},aformat=channel_layouts=stereo[h];[s][h]amerge=inputs=2,pan=6c|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4|c5=c5[a]",
            spatial + 1
        ),
        None => format!("[{spatial}:a]{chain}[a]"),
    };
    let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y"].map(OsString::from).into();
    for input in job.video.iter().chain([&job.spatial]).chain(&job.head_locked) {
        args.extend(["-i".into(), input.into()]);
    }
    args.extend(["-filter_complex".into(), filter.into()]);
    if has_video {
        args.extend(["-map", "0:v:0", "-c:v", "copy"].map(OsString::from));
    }
    args.extend(
        ["-map", "[a]", "-c:a", "pcm_s24le", "-map_metadata", "-1", "-map_chapters", "-1", "-fflags", "+bitexact", "-f"]
            .map(OsString::from),
    );
    args.push(job.target.extension().into());
    if !has_video {
        args.extend(["-rf64", "auto"].map(OsString::from));
    }
    args.push(target.into());
    args
}
fn ffmpeg(job: &Job, layout: Layout, target: &Path) -> Command {
    let mut cmd = tool("ffmpeg");
    cmd.args(["-loglevel", "error", "-nostats", "-progress", "pipe:1"]).args(ffmpeg_args(job, layout, target));
    cmd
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
        Some(_) => format!(
            "[0:a]{chain}[s];[1:a]aresample={rate},aformat=channel_layouts=stereo[h];[s][h]amerge=inputs=2,pan=6c|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4|c5=c5[a]"
        ),
        None => format!("[0:a]{chain},pan=6c|c0=c0|c1=c1|c2=c2|c3=c3[a]"),
    };
    let mut cmd = tool("ffmpeg");
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"]).arg(spatial);
    if let Some(head_locked) = head_locked {
        cmd.arg("-i").arg(head_locked);
    }
    cmd.args(["-filter_complex", &filter, "-map", "[a]", "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd.spawn().map_err(|e| spawn_error("ffmpeg", e))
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
    let output = job.output.canonicalize().ok();
    let overwrites_input = output.is_some_and(|output| job.inputs().any(|input| input.canonicalize().is_ok_and(|i| i == output)));
    Ok(check_media(job, &spatial, head_locked.as_ref(), video.as_ref(), overwrites_input))
}

/// Setting `cancel` stops ffmpeg and returns `Error::Cancelled`.
pub fn encode(job: &Job, cancel: &AtomicBool, mut on_progress: impl FnMut(Progress)) -> Result<Report> {
    on_progress(Progress::Probe);
    let check = check(job)?;
    let (Some(layout), true) = (check.layout, check.is_valid()) else {
        return Err(Error::Invalid(check.issues));
    };

    let partial = job.output.with_extension(format!("partial.{}", job.target.extension()));
    let result = mux(ffmpeg(job, layout, &partial), check.duration, cancel, &mut on_progress).and_then(|()| {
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
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|source| spawn_error("ffmpeg", source))?;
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

fn report_progress(stdout: ChildStdout, duration: Option<f64>, cancel: &AtomicBool, on_progress: &mut impl FnMut(Progress)) -> Result<()> {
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

pub fn inject(path: &Path, stereo: StereoMode, view: InitialView, head_locked: bool) -> Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let rewrite = plan_injection(&mut file, stereo, view, head_locked)?;
    if let Some(at) = rewrite.free_at {
        file.seek(SeekFrom::Start(at))?;
        file.write_all(b"free")?;
    }
    file.set_len(rewrite.keep)?;
    file.seek(SeekFrom::Start(rewrite.keep))?;
    file.write_all(&rewrite.moov)?;
    Ok(())
}

pub fn inspect(path: &Path) -> Result<Inspection> {
    inspect_from(&mut File::open(path)?)
}
