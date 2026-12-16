//! Source and sink over the ffmpeg and ffprobe processes.

mod pipe;
mod probe;
mod tools;

use std::ffi::OsString;
use std::path::Path;

use spatial360_domain::{AudioIn, AudioOut, Container, Error, Media, Mux, Result, SAMPLE_RATE, Sink, Source};

pub use probe::{FFPROBE_ARGS, media_from_json};
pub use tools::{set_tool_dir, tool_dir, tools_bundled};

/// Reads with ffprobe, decodes and writes with ffmpeg.
pub struct Ffmpeg;

impl Source for Ffmpeg {
    fn supports(&self, _: &Path) -> bool {
        tool_dir().is_some()
    }

    fn probe(&self, path: &Path) -> Result<Media> {
        probe::probe(path)
    }

    fn audio(&self, path: &Path) -> Result<Box<dyn AudioIn>> {
        let audio = probe::probe(path)?.audio.ok_or_else(|| Error::Unsupported("no audio stream".into()))?;
        let (Some(channels), Some(rate)) = (audio.channels, audio.sample_rate) else {
            return Err(Error::Unsupported("audio stream without channel count or sample rate".into()));
        };
        Ok(Box::new(pipe::Decoder::spawn(&decode_args(path, Path::new("pipe:1")), channels as usize, rate)?))
    }
}

impl Sink for Ffmpeg {
    fn supports(&self, _: &Mux) -> bool {
        tool_dir().is_some()
    }

    fn open(&self, mux: &Mux) -> Result<Box<dyn AudioOut>> {
        Ok(Box::new(pipe::Muxer::spawn(&mux_args(mux, Path::new("pipe:0")))?))
    }
}

/// ffmpeg arguments that decode the first audio stream of `input` to raw interleaved f32 at `output`.
fn decode_args(input: &Path, output: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-loglevel", "error", "-i"].map(OsString::from).into();
    args.push(input.into());
    args.extend(["-map", "0:a:0", "-f", "f32le", "-c:a", "pcm_f32le", "-y"].map(OsString::from));
    args.push(output.into());
    args
}

/// ffmpeg arguments that turn `input`'s first audio stream into a float WAV at `output`.
pub fn to_wav_args(input: &Path, output: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-i"].map(OsString::from).into();
    args.push(input.into());
    args.extend(["-map", "0:a:0", "-c:a", "pcm_f32le", "-f", "wav"].map(OsString::from));
    args.push(output.into());
    args
}

/// ffmpeg arguments that write `mux` from raw 24-bit little-endian PCM read at `audio`.
pub fn mux_args(mux: &Mux, audio: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-loglevel", "error", "-y"].map(OsString::from).into();
    if let Some(video) = mux.video {
        args.extend(["-i".into(), video.into()]);
    }
    let rate = SAMPLE_RATE.to_string();
    let layout = format!("{}c", mux.channels);
    args.extend(["-f", "s24le", "-ar", &rate, "-ch_layout", &layout, "-i"].map(OsString::from));
    args.push(audio.into());
    let audio_input = usize::from(mux.video.is_some());
    if mux.video.is_some() {
        args.extend(["-map", "0:v:0", "-c:v", "copy"].map(OsString::from));
    }
    args.extend(["-map".into(), format!("{audio_input}:a:0").into()]);
    args.extend(["-c:a", "pcm_s24le", "-map_metadata", "-1", "-map_chapters", "-1", "-fflags", "+bitexact", "-f"].map(OsString::from));
    args.push(match mux.container {
        Container::Mov => "mov".into(),
        Container::Wav => "wav".into(),
    });
    if mux.container == Container::Wav {
        args.extend(["-rf64", "auto"].map(OsString::from));
    }
    args.push(mux.output.into());
    args
}

fn spawn_error(tool: &'static str, source: std::io::Error) -> Error {
    match source.kind() {
        std::io::ErrorKind::NotFound => Error::ToolNotFound(tool),
        _ => Error::Spawn { tool, source },
    }
}

fn tool_error(tool: &'static str, stderr: &[u8]) -> Error {
    Error::Tool { tool, stderr: String::from_utf8_lossy(stderr).trim().to_owned() }
}
