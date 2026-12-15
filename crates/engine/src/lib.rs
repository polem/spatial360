//! The encode use case over any source and sink: probe, validate, convert, write, tag and verify.

use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use spatial360_domain::{
    Check, Converter, Error, InitialView, Inspection, Job, Layout, Mux, Progress, Report, Result, SAMPLE_RATE, Sink, Sorted, Source,
    StereoMode, check_media, inspect_from, plan_injection, sort_probed, summary, to_s24, verify_media,
};

/// One-line summary of a media file, e.g. `4 ch · 48 kHz · 03:12.480`.
pub fn describe(source: &dyn Source, path: &Path) -> Result<String> {
    Ok(summary(&source.probe(path)?))
}

/// Places dropped files by content; see `sort_probed`.
pub fn sort_inputs(source: &dyn Source, paths: &[PathBuf]) -> Sorted {
    sort_probed(paths.iter().map(|path| (path.clone(), source.probe(path).ok())))
}

/// Probes and validates the job without writing anything.
pub fn check(job: &Job, source: &dyn Source) -> Result<Check> {
    let (spatial, head_locked, video) = std::thread::scope(|scope| {
        let head_locked = job.head_locked.as_deref().map(|path| scope.spawn(move || source.probe(path)));
        let video = job.video.as_deref().map(|path| scope.spawn(move || source.probe(path)));
        let spatial = source.probe(&job.spatial);
        let head_locked = head_locked.map(|h| h.join().expect("probe thread panicked"));
        (spatial, head_locked, video.map(|h| h.join().expect("probe thread panicked")))
    });
    let (spatial, head_locked, video) = (spatial?, head_locked.transpose()?, video.transpose()?);
    let output = job.output.canonicalize().ok();
    let overwrites_input = output.is_some_and(|output| job.inputs().any(|input| input.canonicalize().is_ok_and(|i| i == output)));
    Ok(check_media(job, &spatial, head_locked.as_ref(), video.as_ref(), overwrites_input))
}

/// The spatial audio as `PREVIEW_CHANNELS` at `rate`; `layout` is detected from the channel count when `None`.
pub fn preview(source: &dyn Source, spatial: &Path, layout: Option<Layout>, head_locked: Option<&Path>, rate: u32) -> Result<Converter> {
    let layout = match layout {
        Some(layout) => layout,
        None => source
            .probe(spatial)?
            .audio
            .and_then(|audio| Layout::detect(audio.channels?))
            .ok_or_else(|| Error::Unsupported("spatial audio needs 4, 9 or 16 channels".into()))?,
    };
    Converter::preview(layout, source.audio(spatial)?, head_locked.map(|h| source.audio(h)).transpose()?, rate)
}

/// Setting `cancel` stops the encode and returns `Error::Cancelled`.
pub fn encode(job: &Job, source: &dyn Source, sink: &dyn Sink, cancel: &AtomicBool, mut on_progress: impl FnMut(Progress)) -> Result<Report> {
    on_progress(Progress::Probe);
    let check = check(job, source)?;
    let (Some(layout), true) = (check.layout, check.is_valid()) else {
        return Err(Error::Invalid(check.issues));
    };

    let partial = job.output.with_extension(format!("partial.{}", job.target.extension()));
    let result = write(job, layout, &check, source, sink, &partial, cancel, &mut on_progress).and_then(|()| {
        if job.target.has_video() {
            on_progress(Progress::Inject);
            inject(&partial, job.stereo, job.initial_view, job.head_locked.is_some())?;
        }
        on_progress(Progress::Verify);
        verify_media(job, &source.probe(&partial)?, || inspect(&partial))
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

#[allow(clippy::too_many_arguments)]
fn write(
    job: &Job,
    layout: Layout,
    check: &Check,
    source: &dyn Source,
    sink: &dyn Sink,
    output: &Path,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(Progress),
) -> Result<()> {
    let head_locked = job.head_locked.as_deref().map(|path| source.audio(path)).transpose()?;
    let mut converter = Converter::for_job(job, layout, source.audio(&job.spatial)?, head_locked)?;
    let channels = converter.channels();
    let video = job.video.as_deref().filter(|_| job.target.has_video());
    let video_codec = check.video_codec.as_deref();
    let mut out = sink.open(&Mux { output, video, channels, container: job.target.container(), video_codec })?;
    let total = check.duration.map(|d| d * f64::from(SAMPLE_RATE)).filter(|t| *t > 0.0);
    let (mut frames, mut samples, mut written) = (Vec::new(), Vec::new(), 0usize);
    while converter.next(&mut frames)? {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        samples.clear();
        samples.extend(frames.iter().map(|&s| to_s24(s)));
        out.write(&samples)?;
        written += frames.len() / channels;
        frames.clear();
        if let Some(total) = total {
            on_progress(Progress::Mux((written as f64 / total).min(1.0)));
        }
    }
    out.finish()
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
