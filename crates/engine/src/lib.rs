//! The encode use case over any source and sink: probe, validate, convert, write, tag and verify.

use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};

use spatial360_domain::{
    AudioIn, Check, Converter, Error, InitialView, Inspection, Job, Layout, Mux, Progress, Report, Result, SAMPLE_RATE, Sink, Sorted, Source,
    StereoMode, check_media, inspect_from, plan_injection, sort_probed, summary, pack_s24, verify_media,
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
    let written: Vec<PathBuf> = [job.output.clone(), job.partial_output()].iter().filter_map(|p| p.canonicalize().ok()).collect();
    let overwrites_input = job.inputs().any(|input| input.canonicalize().is_ok_and(|i| written.contains(&i)));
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
    let Some(layout) = check.valid_layout() else {
        return Err(Error::Invalid(check.issues));
    };

    let partial = job.partial_output();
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
    // A sink that reads the spatial file itself skips decoding it here, as the single ffmpeg did before.
    if check.passthrough {
        let rate = source.probe(&job.spatial)?.audio.and_then(|a| a.sample_rate).unwrap_or(SAMPLE_RATE);
        let passthrough = Mux { audio: Some(&job.spatial), rate, ..job.mux(output, check.video_codec.as_deref()) };
        if sink.supports(&passthrough) {
            remove_stale(output)?;
            return sink.open(&passthrough)?.finish();
        }
    }
    let (spatial, head_locked) = (source.audio(&job.spatial)?, job.head_locked.as_deref().map(|path| source.audio(path)).transpose()?);
    // A sink that resamples while it muxes (ffmpeg) gets the inputs' own rate, as the single ffmpeg did before.
    let input_rate = spatial.rate();
    let at_input_rate = Mux { rate: input_rate, ..job.mux(output, check.video_codec.as_deref()) };
    let same_rate = head_locked.as_ref().is_none_or(|h| h.rate() == input_rate);
    let mux = if same_rate && sink.supports(&at_input_rate) { at_input_rate } else { job.mux(output, check.video_codec.as_deref()) };
    // Resampling here dominates: two threads share the spatial channels then.
    let bounds: &[usize] = if mux.rate != input_rate { &[0, 2, 4] } else { &[0, 4] };
    let parts: Vec<Range<usize>> = bounds.windows(2).map(|w| w[0]..w[1]).collect();
    // A single part reads its inputs on its own thread already; several share one decoded spatial stream.
    let mut spatial = if parts.len() == 1 { vec![spatial] } else { fan_out(spatial, parts.len()) }.into_iter();
    let mut head_locked = head_locked;
    let last = parts.len() - 1;
    let converters = parts
        .iter()
        .enumerate()
        .map(|(i, range)| {
            let head_locked = if i == last { head_locked.take() } else { None };
            Converter::for_job_part(job, layout, range.clone(), mux.rate, spatial.next().expect("one input per part"), head_locked)
        })
        .collect::<Result<Vec<_>>>()?;
    let widths: Vec<usize> = parts.iter().enumerate().map(|(i, r)| r.len() + if i == last && job.head_locked.is_some() { 2 } else { 0 }).collect();
    remove_stale(output)?;
    let mut out = sink.open(&mux)?;
    let total = check.duration.map(|d| d * f64::from(mux.rate)).filter(|t| *t > 0.0);
    // Conversion runs on its own threads so that it overlaps reading and writing, as ffmpeg's threads did.
    std::thread::scope(|scope| {
        let parts: Vec<Receiver<Result<Vec<f32>>>> = converters
            .into_iter()
            .map(|mut converter| {
                let (send, frames) = sync_channel(DEPTH);
                scope.spawn(move || {
                    loop {
                        let mut chunk = Vec::new();
                        match converter.next(&mut chunk) {
                            Ok(true) => {
                                if send.send(Ok(chunk)).is_err() {
                                    return;
                                }
                            }
                            Ok(false) => return,
                            Err(e) => return drop(send.send(Err(e))),
                        }
                    }
                });
                frames
            })
            .collect();
        let (mut pending, mut frames, mut pcm, mut written) = (vec![Vec::new(); parts.len()], Vec::new(), Vec::new(), 0);
        loop {
            for (part, frames) in pending.iter_mut().zip(&parts) {
                if part.is_empty()
                    && let Ok(chunk) = frames.recv()
                {
                    part.extend(chunk?);
                }
            }
            let ready = pending.iter().zip(&widths).map(|(p, w)| p.len() / w).min().unwrap_or_default();
            if ready == 0 {
                return Ok(());
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            pcm.clear();
            if let [part] = &mut pending[..] {
                pack_s24(part, &mut pcm);
                part.clear();
            } else {
                frames.clear();
                let [a, b] = &pending[..] else { unreachable!("one or two parts") };
                for (a, b) in a.chunks_exact(widths[0]).zip(b.chunks_exact(widths[1])).take(ready) {
                    frames.extend_from_slice(a);
                    frames.extend_from_slice(b);
                }
                pack_s24(&frames, &mut pcm);
                for (part, w) in pending.iter_mut().zip(&widths) {
                    part.drain(..ready * w);
                }
            }
            out.write(&pcm)?;
            written += ready;
            if let Some(total) = total {
                on_progress(Progress::Mux((written as f64 / total).min(1.0)));
            }
        }
    })?;
    out.finish()
}

/// A sink writes a new file: a partial left by an earlier run would stop AVAssetWriter.
fn remove_stale(output: &Path) -> Result<()> {
    match std::fs::remove_file(output) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Chunks queued between pipeline threads: enough to ride out a slow read or write, little memory.
const DEPTH: usize = 1;

type Shared = std::result::Result<Arc<Vec<f32>>, Arc<Error>>;

/// Decodes `input` ahead on its own thread and hands every chunk to each of `readers`, so several
/// converters share one input.
fn fan_out(mut input: Box<dyn AudioIn>, readers: usize) -> Vec<Box<dyn AudioIn>> {
    let (channels, rate) = (input.channels(), input.rate());
    let (sends, receivers): (Vec<_>, Vec<_>) = (0..readers).map(|_| sync_channel::<Shared>(DEPTH)).unzip();
    std::thread::spawn(move || {
        loop {
            let mut chunk = Vec::new();
            let shared = match input.read(&mut chunk) {
                Ok(true) => Ok(Arc::new(chunk)),
                Ok(false) => return,
                Err(e) => Err(Arc::new(e)),
            };
            let failed = shared.is_err();
            if sends.iter().map(|s| s.send(shared.clone())).any(|sent| sent.is_err()) || failed {
                return;
            }
        }
    });
    receivers.into_iter().map(|chunks| Box::new(Prefetched { chunks, channels, rate }) as Box<dyn AudioIn>).collect()
}

struct Prefetched {
    chunks: Receiver<Shared>,
    channels: usize,
    rate: u32,
}

impl AudioIn for Prefetched {
    fn channels(&self) -> usize {
        self.channels
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool> {
        match self.chunks.recv() {
            Ok(Ok(chunk)) => {
                out.extend_from_slice(&chunk);
                Ok(true)
            }
            Ok(Err(e)) => Err(Arc::try_unwrap(e).unwrap_or_else(|e| Error::Unsupported(e.to_string()))),
            Err(_) => Ok(false),
        }
    }
}

fn inject(path: &Path, stereo: StereoMode, view: InitialView, head_locked: bool) -> Result<()> {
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
