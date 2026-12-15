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

/// Interleaved 24-bit samples, one `i32` each.
pub trait AudioOut {
    fn write(&mut self, samples: &[i32]) -> Result<()>;
    /// Completes the file; dropping an `AudioOut` without finishing abandons it.
    fn finish(self: Box<Self>) -> Result<()>;
}

pub trait Source: Sync {
    fn probe(&self, path: &Path) -> Result<Media>;
    fn audio(&self, path: &Path) -> Result<Box<dyn AudioIn>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mov,
    Wav,
}

/// A file to write: 48 kHz audio with `channels` channels and, for a MOV, `video`'s first video stream copied as is.
#[derive(Debug, Clone, Copy)]
pub struct Mux<'a> {
    pub output: &'a Path,
    pub video: Option<&'a Path>,
    pub channels: usize,
    pub container: Container,
}

pub trait Sink: Sync {
    fn open(&self, mux: &Mux) -> Result<Box<dyn AudioOut>>;
}
