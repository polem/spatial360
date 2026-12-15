//! ffmpeg processes that stream raw PCM through their stdout or stdin.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::thread::JoinHandle;

use spatial360_domain::{AudioIn, AudioOut, Result};

use crate::tools::tool;
use crate::{spawn_error, tool_error};

/// Frames per read from a decoder.
const CHUNK: usize = 4096;

/// A running ffmpeg whose stderr is collected on a thread, so a full pipe never blocks it.
struct Running {
    child: Child,
    stderr: Option<JoinHandle<std::io::Result<Vec<u8>>>>,
}

impl Running {
    fn spawn(args: &[OsString], stdin: Stdio, stdout: Stdio) -> Result<Self> {
        let mut child =
            tool("ffmpeg").args(args).stdin(stdin).stdout(stdout).stderr(Stdio::piped()).spawn().map_err(|e| spawn_error("ffmpeg", e))?;
        let mut stderr = child.stderr.take().expect("stderr is piped");
        let stderr = std::thread::spawn(move || {
            let mut buf = Vec::new();
            stderr.read_to_end(&mut buf).map(|_| buf)
        });
        Ok(Self { child, stderr: Some(stderr) })
    }

    /// Waits for ffmpeg to exit and turns a failure into its error message.
    fn wait(&mut self) -> Result<()> {
        let status = self.child.wait()?;
        let stderr = self.stderr.take().map_or(Ok(Vec::new()), |h| h.join().expect("stderr reader panicked"))?;
        match status.success() {
            true => Ok(()),
            false => Err(tool_error("ffmpeg", &stderr)),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.stderr.is_some() {
            // Abandoned before the end, e.g. on cancel: nothing more is wanted from it.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub struct Decoder {
    running: Running,
    stdout: ChildStdout,
    channels: usize,
    rate: u32,
    bytes: Vec<u8>,
    ended: bool,
}

impl Decoder {
    pub fn spawn(args: &[OsString], channels: usize, rate: u32) -> Result<Self> {
        let mut running = Running::spawn(args, Stdio::null(), Stdio::piped())?;
        let stdout = running.child.stdout.take().expect("stdout is piped");
        Ok(Self { running, stdout, channels, rate, bytes: vec![0; CHUNK * channels * 4], ended: false })
    }
}

impl AudioIn for Decoder {
    fn channels(&self) -> usize {
        self.channels
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool> {
        if self.ended {
            return Ok(false);
        }
        let mut filled = 0;
        while filled < self.bytes.len() {
            match self.stdout.read(&mut self.bytes[filled..])? {
                0 => break,
                n => filled += n,
            }
        }
        if filled < self.bytes.len() {
            self.ended = true;
            self.running.wait()?;
        }
        out.extend(self.bytes[..filled].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
        Ok(filled > 0)
    }
}

pub struct Muxer {
    running: Running,
    stdin: Option<ChildStdin>,
    bytes: Vec<u8>,
}

impl Muxer {
    pub fn spawn(args: &[OsString]) -> Result<Self> {
        let mut running = Running::spawn(args, Stdio::piped(), Stdio::null())?;
        let stdin = running.child.stdin.take();
        Ok(Self { running, stdin, bytes: Vec::new() })
    }
}

impl AudioOut for Muxer {
    fn write(&mut self, samples: &[i32]) -> Result<()> {
        self.bytes.clear();
        self.bytes.extend(samples.iter().flat_map(|s| s.to_le_bytes().into_iter().take(3)));
        let stdin = self.stdin.as_mut().expect("written after finish");
        if let Err(e) = stdin.write_all(&self.bytes) {
            // ffmpeg closed its input: its own message says why.
            self.stdin = None;
            self.running.wait()?;
            return Err(e.into());
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.stdin = None;
        self.running.wait()
    }
}
