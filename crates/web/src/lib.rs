//! The domain's checks, audio conversion and metadata writing for the browser, where ffmpeg.wasm
//! decodes and muxes. Probes cross as ffprobe's JSON text, jobs and results as JSON.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use js_sys::Uint8Array;
use serde::Deserialize;
use serde_json::{Value, json};
use spatial360_domain::{
    AudioIn, Converter, InitialView, Job, LAYOUTS, Layout, Media, Mux, STEREO_MODES, TARGETS, Target, check_media, inspect_from,
    plan_injection, sort_probed, to_s24, verify_media,
};
use spatial360_ffmpeg::{FFPROBE_ARGS, decode_args, media_from_json, mux_args};
use wasm_bindgen::prelude::*;

type JsResult<T> = Result<T, JsError>;

fn js_error(message: String) -> JsError {
    JsError::new(&message)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobSpec {
    target: String,
    spatial: String,
    layout: Option<String>,
    head_locked: Option<String>,
    video: Option<String>,
    stereo: String,
    yaw: f64,
    pitch: f64,
    roll: f64,
    /// Not needed to name the output.
    #[serde(default)]
    output: String,
}

fn job(spec: &str) -> JsResult<Job> {
    let spec: JobSpec = serde_json::from_str(spec)?;
    let stereo = STEREO_MODES.into_iter().find(|m| m.name() == spec.stereo).ok_or_else(|| js_error(format!("unknown stereo mode {}", spec.stereo)))?;
    Ok(Job {
        target: spec.target.parse::<Target>().map_err(js_error)?,
        spatial: spec.spatial.into(),
        layout: spec.layout.map(|id| id.parse::<Layout>()).transpose().map_err(js_error)?,
        head_locked: spec.head_locked.map(PathBuf::from),
        video: spec.video.map(PathBuf::from),
        stereo,
        initial_view: InitialView { yaw: spec.yaw, pitch: spec.pitch, roll: spec.roll },
        output: spec.output.into(),
    })
}

fn media(probe: &str) -> JsResult<Media> {
    Ok(media_from_json(probe.as_bytes())?)
}

fn layout_json(layout: Layout) -> Value {
    json!({ "id": layout.id(), "name": layout.short_name() })
}

#[wasm_bindgen]
pub fn options() -> String {
    json!({
        "targets": TARGETS.map(|t| json!({ "id": t.id(), "name": t.name(), "video": t.has_video() })),
        "layouts": LAYOUTS.map(layout_json),
        "stereoModes": STEREO_MODES.map(|m| json!({ "id": m.name(), "label": m.label() })),
    })
    .to_string()
}

#[wasm_bindgen(js_name = ffprobeArgs)]
pub fn ffprobe_args() -> Vec<String> {
    FFPROBE_ARGS.map(String::from).into()
}

/// Whether ffprobe's output describes an audio or video file.
#[wasm_bindgen(js_name = isMedia)]
pub fn is_media(probe: &str) -> bool {
    media_from_json(probe.as_bytes()).is_ok()
}

#[wasm_bindgen]
pub fn summary(probe: &str) -> JsResult<String> {
    Ok(spatial360_domain::summary(&media(probe)?))
}

#[wasm_bindgen(js_name = viewSummary)]
pub fn view_summary(yaw: f64, pitch: f64, roll: f64) -> String {
    InitialView { yaw, pitch, roll }.summary()
}

#[wasm_bindgen(js_name = formatSize)]
pub fn format_size(bytes: f64) -> String {
    spatial360_domain::format_size(bytes as u64)
}

/// `files` is `[{ name, probe }]`, with `probe` null for a file ffprobe could not read.
#[wasm_bindgen]
pub fn sort(files: &str) -> JsResult<String> {
    #[derive(Deserialize)]
    struct File {
        name: String,
        probe: Option<String>,
    }
    let files: Vec<File> = serde_json::from_str(files)?;
    let sorted = sort_probed(files.into_iter().map(|f| (PathBuf::from(f.name), f.probe.and_then(|p| media(&p).ok()))));
    let name = |path: &Path| path.to_string_lossy().into_owned();
    Ok(json!({
        "placed": sorted.placed.iter().map(|(role, path)| json!({ "role": format!("{role:?}"), "name": name(path) })).collect::<Vec<_>>(),
        "unused": sorted.unused.iter().map(|(path, reason)| json!({ "name": name(path), "reason": reason })).collect::<Vec<_>>(),
    })
    .to_string())
}

#[wasm_bindgen]
pub fn check(job_spec: &str, spatial: &str, head_locked: Option<String>, video: Option<String>) -> JsResult<String> {
    let job = job(job_spec)?;
    let (head_locked, video) = (head_locked.as_deref().map(media).transpose()?, video.as_deref().map(media).transpose()?);
    let check = check_media(&job, &media(spatial)?, head_locked.as_ref(), video.as_ref(), job.inputs().any(|input| *input == job.output));
    let resampled = if check.resampled { ", resampled to 48 kHz" } else { "" };
    Ok(json!({
        "layout": check.layout.map(layout_json),
        "valid": check.is_valid(),
        "channels": format!("{}{resampled}", job.target.channel_summary(job.head_locked.is_some())),
        "issues": check.issues.iter().map(|i| json!({
            "severity": format!("{:?}", i.severity).to_lowercase(),
            "field": format!("{:?}", i.field).to_lowercase(),
            "message": i.message,
        })).collect::<Vec<_>>(),
    })
    .to_string())
}

/// The output file name: the one `typed`, with the target's extension, or one made from the inputs.
#[wasm_bindgen(js_name = outputName)]
pub fn output_name(job_spec: &str, typed: Option<String>) -> JsResult<Option<String>> {
    let job = job(job_spec)?;
    let path = match typed {
        Some(typed) => Some(job.target.output_for(Path::new(&typed))),
        None => job.target.default_output(&job.spatial, job.video.as_deref()),
    };
    Ok(path.and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())))
}

fn strings(args: Vec<std::ffi::OsString>) -> Vec<String> {
    args.into_iter().map(|a| a.to_string_lossy().into_owned()).collect()
}

/// ffmpeg arguments that decode `input`'s audio to raw f32 at `output`.
#[wasm_bindgen(js_name = decodeArgs)]
pub fn decode(input: &str, output: &str) -> Vec<String> {
    strings(decode_args(Path::new(input), Path::new(output)))
}

/// Decoded audio held in memory, handed out in one read.
struct Decoded {
    channels: usize,
    rate: u32,
    samples: Vec<f32>,
}

impl Decoded {
    fn new(samples: Vec<f32>, probe: &str) -> JsResult<Self> {
        let audio = media(probe)?.audio.ok_or_else(|| JsError::new("no audio stream"))?;
        let (Some(channels), Some(rate)) = (audio.channels, audio.sample_rate) else { return Err(JsError::new("unknown channels or rate")) };
        Ok(Self { channels: channels as usize, rate, samples })
    }
}

impl AudioIn for Decoded {
    fn channels(&self) -> usize {
        self.channels
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> spatial360_domain::Result<bool> {
        out.append(&mut self.samples);
        Ok(!out.is_empty())
    }
}

/// The job's audio as raw 24-bit little-endian PCM, from the decoded spatial and head-locked audio.
#[wasm_bindgen]
pub fn render(job_spec: &str, layout: &str, spatial: Vec<f32>, spatial_probe: &str, head_locked: Option<Vec<f32>>, head_locked_probe: Option<String>) -> JsResult<Vec<u8>> {
    let (job, layout) = (job(job_spec)?, layout.parse::<Layout>().map_err(js_error)?);
    let head_locked: Option<Box<dyn AudioIn>> = match (head_locked, head_locked_probe) {
        (Some(samples), Some(probe)) => Some(Box::new(Decoded::new(samples, &probe)?)),
        _ => None,
    };
    let mut converter = Converter::for_job(&job, layout, Box::new(Decoded::new(spatial, spatial_probe)?), head_locked)?;
    let (mut frames, mut bytes) = (Vec::new(), Vec::new());
    while converter.next(&mut frames)? {
        bytes.extend(frames.drain(..).flat_map(|s| to_s24(s).to_le_bytes().into_iter().take(3)));
    }
    Ok(bytes)
}

/// ffmpeg arguments that write the job's output from the raw PCM at `audio`.
#[wasm_bindgen(js_name = muxArgs)]
pub fn mux(job_spec: &str, audio: &str) -> JsResult<Vec<String>> {
    let job = job(job_spec)?;
    let video = job.video.as_deref().filter(|_| job.target.has_video());
    let channels = if job.head_locked.is_some() { 6 } else { 4 };
    Ok(strings(mux_args(&Mux { output: &job.output, video, channels, container: job.target.container(), video_codec: None }, Path::new(audio))))
}

/// Cut the file to `keep` bytes, write `free` over the 4 bytes at `freeAt`, then append `moov`.
#[wasm_bindgen(getter_with_clone)]
pub struct Rewrite {
    pub keep: f64,
    #[wasm_bindgen(js_name = freeAt)]
    pub free_at: Option<f64>,
    pub moov: Vec<u8>,
}

/// Reads the muxed file in place, so only its `moov` is copied into wasm memory.
struct JsFile {
    bytes: Uint8Array,
    pos: u64,
}

impl Read for JsFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let len = u64::from(self.bytes.length());
        let n = len.saturating_sub(self.pos).min(buf.len() as u64) as u32;
        self.bytes.subarray(self.pos as u32, self.pos as u32 + n).copy_to(&mut buf[..n as usize]);
        self.pos += u64::from(n);
        Ok(n as usize)
    }
}

impl Seek for JsFile {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let len = i64::from(self.bytes.length());
        let pos = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => len + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        self.pos = u64::try_from(pos).map_err(|_| std::io::Error::other("seek before the start"))?;
        Ok(self.pos)
    }
}

/// Verifies the muxed file from its probe and, for a video target, returns how to give it its
/// spatial metadata; a WAV is complete as written.
#[wasm_bindgen]
pub fn finish(muxed: Uint8Array, job_spec: &str, probe: &str) -> JsResult<Option<Rewrite>> {
    let job = job(job_spec)?;
    let rewrite = match job.target.has_video() {
        true => Some(plan_injection(&mut JsFile { bytes: muxed, pos: 0 }, job.stereo, job.initial_view, job.head_locked.is_some())?),
        false => None,
    };
    verify_media(&job, &media(probe)?, || inspect_from(&mut Cursor::new(&rewrite.as_ref().expect("video targets are rewritten").moov)))?;
    Ok(rewrite.map(|r| Rewrite { keep: r.keep as f64, free_at: r.free_at.map(|p| p as f64), moov: r.moov }))
}
