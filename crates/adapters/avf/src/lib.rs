//! Source and sink over AVFoundation: probes and decodes with AVAssetReader, writes MOV with AVAssetWriter.
#![cfg(target_os = "macos")]

mod read;
mod write;

use std::panic::AssertUnwindSafe;
use std::path::Path;

use objc2::rc::Retained;
use objc2_foundation::{NSError, NSURL};
use spatial360_domain::{AudioIn, AudioOut, Container, Error, Media, Mux, Result, SAMPLE_RATE, Sink, Source};

// AVURLAsset picks the format from the extension and opens no track in a .wave, .bwf or .rf64 file.
const READS: [&str; 8] = ["wav", "aif", "aiff", "caf", "mov", "mp4", "m4v", "m4a"];
const VIDEO_FILES: [&str; 3] = ["mov", "mp4", "m4v"];
const VIDEO_CODECS: [&str; 3] = ["h264", "hevc", "prores"];

/// Probes and decodes WAV, AIFF, CAF and QuickTime/MPEG-4 files; writes MOV with the video copied as is.
pub struct AvFoundation;

impl Source for AvFoundation {
    fn supports(&self, path: &Path) -> bool {
        has_extension(path, &READS)
    }

    fn probe(&self, path: &Path) -> Result<Media> {
        read::probe(path)
    }

    fn audio(&self, path: &Path) -> Result<Box<dyn AudioIn>> {
        Ok(Box::new(read::Decoder::open(path)?))
    }
}

impl Sink for AvFoundation {
    fn supports(&self, mux: &Mux) -> bool {
        mux.container == Container::Mov
            && mux.audio.is_none()
            && mux.rate == SAMPLE_RATE
            && matches!(mux.channels, 4 | 6)
            && mux.video.is_some_and(|video| has_extension(video, &VIDEO_FILES))
            && mux.video_codec.is_some_and(|codec| VIDEO_CODECS.contains(&codec))
    }

    fn open(&self, mux: &Mux) -> Result<Box<dyn AudioOut>> {
        if !Sink::supports(self, mux) {
            return Err(Error::Unsupported("AVFoundation writes 4 or 6 channels into a MOV over an H.264, HEVC or ProRes video".into()));
        }
        Ok(Box::new(write::Writer::open(mux)?))
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn url(path: &Path) -> Result<Retained<NSURL>> {
    NSURL::from_file_path(std::path::absolute(path)?).ok_or_else(|| Error::Unsupported(format!("not a file path: {}", path.display())))
}

fn failed(message: String) -> Error {
    Error::Tool { tool: "AVFoundation", stderr: message }
}

fn ns_error(error: Option<Retained<NSError>>) -> Error {
    failed(error.map_or_else(|| "unknown error".into(), |e| e.localizedDescription().to_string()))
}

fn os_status(status: i32, call: &str) -> Result<()> {
    match status {
        0 => Ok(()),
        status => Err(failed(format!("{call} returned {status}"))),
    }
}

/// Runs AVFoundation calls that may raise an `NSException`, which aborts a Rust caller unless caught.
fn objc<R>(f: impl FnOnce() -> Result<R>) -> Result<R> {
    objc2::exception::catch(AssertUnwindSafe(f)).unwrap_or_else(|e| Err(failed(e.map_or_else(|| "exception".into(), |e| e.to_string()))))
}
