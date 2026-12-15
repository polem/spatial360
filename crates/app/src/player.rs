//! Plays the spatial audio on headphones, turned toward the listening direction.

use std::io::Read;
use std::path::Path;
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use spatial360_domain::{Binaural, Layout, PREVIEW_CHANNELS};
use spatial360_ffmpeg::preview;

/// Frames per block handed to the device; four blocks queued keep direction changes under 100 ms.
const BLOCK: usize = 1024;

pub struct Player {
    yaw: Arc<AtomicU32>,
    finished: Arc<AtomicBool>,
    ffmpeg: Child,
    _stream: Stream,
}

impl Player {
    pub fn start(spatial: &Path, layout: Option<Layout>, head_locked: Option<&Path>, yaw: f32) -> Result<Self, String> {
        let device = cpal::default_host().default_output_device().ok_or("No audio output device")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let config: StreamConfig = supported.config();
        let mut ffmpeg = preview(spatial, layout, head_locked, config.sample_rate).map_err(|e| e.to_string())?;
        let mut stdout = ffmpeg.stdout.take().expect("preview pipes stdout");
        let yaw = Arc::new(AtomicU32::new(yaw.to_bits()));
        let (blocks, queue) = sync_channel(4);
        let direction = yaw.clone();
        std::thread::spawn(move || {
            let mut binaural = Binaural::default();
            let mut bytes = vec![0; BLOCK * PREVIEW_CHANNELS * 4];
            while stdout.read_exact(&mut bytes).is_ok() {
                let frames: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                let mut stereo = Vec::with_capacity(BLOCK * 2);
                binaural.render(&frames, f32::from_bits(direction.load(Ordering::Relaxed)), &mut stereo);
                if blocks.send(stereo).is_err() {
                    break;
                }
            }
        });
        let finished = Arc::new(AtomicBool::new(false));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => output::<f32>(&device, &config, queue, finished.clone()),
            SampleFormat::I16 => output::<i16>(&device, &config, queue, finished.clone()),
            SampleFormat::I32 => output::<i32>(&device, &config, queue, finished.clone()),
            SampleFormat::U16 => output::<u16>(&device, &config, queue, finished.clone()),
            other => Err(format!("Unsupported audio output format {other}")),
        };
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                ffmpeg.kill().ok();
                return Err(e);
            }
        };
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { yaw, finished, ffmpeg, _stream: stream })
    }

    /// Degrees to the left of straight ahead.
    pub fn turn(&self, yaw: f32) {
        self.yaw.store(yaw.to_bits(), Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.ffmpeg.kill().ok();
        self.ffmpeg.wait().ok();
    }
}

fn output<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: &StreamConfig, queue: Receiver<Vec<f32>>, finished: Arc<AtomicBool>) -> Result<Stream, String> {
    let channels = usize::from(config.channels);
    let (mut block, mut at) = (Vec::new(), 0);
    let failed = finished.clone();
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], _| {
                for frame in data.chunks_mut(channels) {
                    if at == block.len() {
                        match queue.try_recv() {
                            Ok(next) => (block, at) = (next, 0),
                            Err(empty) => {
                                finished.store(empty == TryRecvError::Disconnected, Ordering::Relaxed);
                                frame.fill(T::EQUILIBRIUM);
                                continue;
                            }
                        }
                    }
                    let (left, right) = (block[at], block[at + 1]);
                    at += 2;
                    for (channel, sample) in frame.iter_mut().enumerate() {
                        *sample = T::from_sample(match channel {
                            0 => left,
                            1 => right,
                            _ => 0.,
                        });
                    }
                }
            },
            move |_| failed.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|e| e.to_string())
}
