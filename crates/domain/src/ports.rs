//! What the domain needs from the outside: reading media, decoding its audio and writing the result.

use std::path::Path;

use crate::{Media, Result};

/// Interleaved f32 frames from one audio stream.
pub trait AudioIn: Send {
    fn channels(&self) -> usize;
    fn rate(&self) -> u32;
    /// Appends the next frames to `out`; `false` once the stream has ended and nothing was added.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool>;
}

/// Interleaved 24-bit little-endian PCM, as `pack_s24` makes it.
pub trait AudioOut {
    fn write(&mut self, pcm: &[u8]) -> Result<()>;
    /// Completes the file; dropping an `AudioOut` without finishing abandons it.
    fn finish(self: Box<Self>) -> Result<()>;
}

pub trait Source: Sync {
    /// Whether this source reads `path`, decided before running.
    fn supports(&self, path: &Path) -> bool;
    fn probe(&self, path: &Path) -> Result<Media>;
    fn audio(&self, path: &Path) -> Result<Box<dyn AudioIn>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mov,
    Wav,
}

/// A file to write: 48 kHz audio with `channels` channels and, for a MOV, `video`'s first video stream copied as is.
/// The PCM arrives at `rate`; a sink that cannot resample to 48 kHz supports only `SAMPLE_RATE`.
#[derive(Debug, Clone, Copy)]
pub struct Mux<'a> {
    pub output: &'a Path,
    pub video: Option<&'a Path>,
    pub channels: usize,
    pub rate: u32,
    pub container: Container,
    /// Of `video`, in `Stream::codec`'s vocabulary.
    pub video_codec: Option<&'a str>,
    /// A file whose audio needs no channel conversion: the sink reads it itself, at `rate`, and `write` gets nothing.
    pub audio: Option<&'a Path>,
}

pub trait Sink: Sync {
    /// Whether this sink writes `mux`, decided before running.
    fn supports(&self, mux: &Mux) -> bool;
    fn open(&self, mux: &Mux) -> Result<Box<dyn AudioOut>>;
}

/// A source and sink in one, as a dynamically loaded adapter hands it over.
pub trait Backend: Source + Sink {}

impl<T: Source + Sink> Backend for T {}

/// `A` for what it supports, `B` for the rest. A source `A` claims but cannot open falls back to `B`.
pub struct Prefer<A, B>(pub A, pub B);

impl<A: Source, B: Source> Source for Prefer<A, B> {
    fn supports(&self, path: &Path) -> bool {
        self.0.supports(path) || self.1.supports(path)
    }

    fn probe(&self, path: &Path) -> Result<Media> {
        match self.0.supports(path) {
            true => self.0.probe(path).or_else(|_| self.1.probe(path)),
            false => self.1.probe(path),
        }
    }

    fn audio(&self, path: &Path) -> Result<Box<dyn AudioIn>> {
        match self.0.supports(path) {
            true => self.0.audio(path).or_else(|_| self.1.audio(path)),
            false => self.1.audio(path),
        }
    }
}

impl<A: Sink, B: Sink> Sink for Prefer<A, B> {
    fn supports(&self, mux: &Mux) -> bool {
        self.0.supports(mux) || self.1.supports(mux)
    }

    fn open(&self, mux: &Mux) -> Result<Box<dyn AudioOut>> {
        if self.0.supports(mux) { self.0.open(mux) } else { self.1.open(mux) }
    }
}
