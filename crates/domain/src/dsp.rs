//! Streaming conversion of spatial audio to first-order ambiX at one rate, with head-locked stereo after it.

use std::ops::Range;

use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType, WindowFunction};

use crate::encode::{Job, SAMPLE_RATE};
use crate::ports::AudioIn;
use crate::{Error, Layout, PREVIEW_CHANNELS, Result};

/// For each output channel, the input channel it copies and that channel's gain.
pub type ChannelMap = [(usize, f32); 4];

pub(crate) const IDENTITY: ChannelMap = [(0, 1.0), (1, 1.0), (2, 1.0), (3, 1.0)];

/// Frames read and converted per step.
const CHUNK: usize = 2048;

fn compose(first: ChannelMap, then: ChannelMap) -> ChannelMap {
    then.map(|(channel, gain)| (first[channel].0, first[channel].1 * gain))
}

/// Appends `samples`, floats in −1…1, as clipped 24-bit little-endian PCM.
pub fn pack_s24(samples: &[f32], out: &mut Vec<u8>) {
    for sample in samples {
        let value = (sample * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
        out.extend_from_slice(&value.to_le_bytes()[..3]);
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn resample_error(e: impl std::fmt::Display) -> Error {
    Error::Unsupported(format!("cannot resample: {e}"))
}

struct Resample {
    sinc: Async<f32>,
    channels: usize,
    from: u64,
    to: u64,
    pending: Vec<f32>,
    scratch: Vec<f32>,
    /// Output frames of the resampler's delay still to drop.
    delay: usize,
    consumed: u64,
    produced: u64,
}

impl Resample {
    fn new(from: u32, to: u32, channels: usize) -> Result<Self> {
        // A fixed ratio needs one filter phase per output sample of its period: exact, with no interpolation.
        let phases = (to / gcd(from, to)) as usize;
        let (oversampling_factor, interpolation) =
            if phases <= 512 { (phases, SincInterpolationType::Nearest) } else { (256, SincInterpolationType::Cubic) };
        // 64 taps cut at 0.98 with a Hann window keep 20 kHz flatter than swresample's default and
        // its images 20 dB lower, for about the same CPU.
        let params =
            SincInterpolationParameters { sinc_len: 64, f_cutoff: Some(0.98), oversampling_factor, interpolation, window: WindowFunction::Hann2 };
        let sinc = Async::new_sinc(f64::from(to) / f64::from(from), 1.0, &params, CHUNK, channels, FixedAsync::Input).map_err(resample_error)?;
        Ok(Self {
            scratch: vec![0.0; sinc.output_frames_max() * channels],
            delay: sinc.output_delay(),
            sinc,
            channels,
            from: from.into(),
            to: to.into(),
            pending: Vec::new(),
            consumed: 0,
            produced: 0,
        })
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<()> {
        self.consumed += (input.len() / self.channels) as u64;
        self.pending.extend_from_slice(input);
        let mut start = 0;
        while (self.pending.len() - start) / self.channels >= self.sinc.input_frames_next() {
            start += self.process(start, out)? * self.channels;
        }
        self.pending.drain(..start);
        Ok(())
    }

    /// Resamples what is left, padded with silence, until the output is as long as the input.
    fn flush(&mut self, out: &mut Vec<f32>) -> Result<()> {
        let total = (self.consumed * self.to + self.from / 2) / self.from;
        while self.produced < total {
            self.pending.resize(self.sinc.input_frames_next() * self.channels, 0.0);
            self.process(0, out)?;
            self.pending.clear();
        }
        out.truncate(out.len() - (self.produced - total) as usize * self.channels);
        self.produced = total;
        Ok(())
    }

    /// Resamples one chunk of `pending` from sample `start`; returns the input frames used.
    fn process(&mut self, start: usize, out: &mut Vec<f32>) -> Result<usize> {
        let (channels, frames) = (self.channels, self.sinc.input_frames_next());
        let input = InterleavedSlice::new(&self.pending[start..start + frames * channels], channels, frames).map_err(resample_error)?;
        let room = self.scratch.len() / channels;
        let mut output = InterleavedSlice::new_mut(&mut self.scratch, channels, room).map_err(resample_error)?;
        let (used, made) = self.sinc.process_into_buffer(&input, &mut output, None).map_err(resample_error)?;
        let skip = self.delay.min(made);
        self.delay -= skip;
        out.extend_from_slice(&self.scratch[skip * channels..made * channels]);
        self.produced += (made - skip) as u64;
        Ok(used)
    }
}

/// One input stream, remapped and resampled into `ready`.
struct Lane {
    input: Box<dyn AudioIn>,
    map: Option<Vec<(usize, f32)>>,
    resample: Option<Resample>,
    read: Vec<f32>,
    mapped: Vec<f32>,
    ready: Vec<f32>,
    channels: usize,
    ended: bool,
}

impl Lane {
    fn new(input: Box<dyn AudioIn>, map: Option<Vec<(usize, f32)>>, rate: u32) -> Result<Self> {
        let channels = map.as_ref().map_or(input.channels(), Vec::len);
        let resample = (input.rate() != rate).then(|| Resample::new(input.rate(), rate, channels)).transpose()?;
        Ok(Self { input, map, resample, read: Vec::new(), mapped: Vec::new(), ready: Vec::new(), channels, ended: false })
    }

    fn frames(&self) -> usize {
        self.ready.len() / self.channels
    }

    /// Reads until `frames` are ready or the input has ended.
    fn fill(&mut self, frames: usize) -> Result<()> {
        while !self.ended && self.frames() < frames {
            let Self { input, map, resample, read, mapped, ready, ended, .. } = self;
            read.clear();
            let more = input.read(read)?;
            let converted: &[f32] = match map {
                Some(map) => {
                    mapped.clear();
                    for frame in read.chunks_exact(input.channels()) {
                        mapped.extend(map.iter().map(|&(channel, gain)| frame[channel] * gain));
                    }
                    mapped
                }
                None => read,
            };
            match resample {
                Some(resample) => resample.push(converted, ready)?,
                None => ready.extend_from_slice(converted),
            }
            if !more {
                *ended = true;
                if let Some(resample) = resample {
                    resample.flush(ready)?;
                }
            }
        }
        Ok(())
    }
}

/// Spatial audio as first-order ambiX in an output's channel order, then the head-locked pair, at one
/// rate. Ends with the shorter input.
pub struct Converter {
    spatial: Lane,
    head_locked: Option<Lane>,
    /// Silent channels written after the spatial ones when there is no head-locked audio.
    padding: usize,
}

impl Converter {
    fn new(map: &[(usize, f32)], spatial: Box<dyn AudioIn>, head_locked: Option<Box<dyn AudioIn>>, rate: u32, padding: usize) -> Result<Self> {
        let needed = map.iter().map(|(channel, _)| channel + 1).max().unwrap_or_default();
        if spatial.channels() < needed {
            return Err(Error::Unsupported(format!("spatial audio has {} channels, needs at least {needed}", spatial.channels())));
        }
        if head_locked.as_ref().is_some_and(|h| h.channels() != 2) {
            return Err(Error::Unsupported("head-locked audio must be stereo".into()));
        }
        let head_locked = head_locked.map(|h| Lane::new(h, None, rate)).transpose()?;
        Ok(Self { spatial: Lane::new(spatial, Some(map.to_vec()), rate)?, head_locked, padding })
    }

    /// The audio `job` writes: 48 kHz, 4 channels in the target's order, plus 2 head-locked.
    pub fn for_job(job: &Job, layout: Layout, spatial: Box<dyn AudioIn>, head_locked: Option<Box<dyn AudioIn>>) -> Result<Self> {
        Self::for_job_part(job, layout, 0..4, SAMPLE_RATE, spatial, head_locked)
    }

    /// The `spatial` channels of what `for_job` writes at `rate`, then the head-locked pair when given. Each
    /// output channel depends on one input channel only, so parts converted apart interleave into the same samples.
    pub fn for_job_part(
        job: &Job,
        layout: Layout,
        spatial: Range<usize>,
        rate: u32,
        input: Box<dyn AudioIn>,
        head_locked: Option<Box<dyn AudioIn>>,
    ) -> Result<Self> {
        Self::new(&compose(layout.foa_map(), job.target.output_map())[spatial], input, head_locked, rate, 0)
    }

    /// `PREVIEW_CHANNELS` at `rate`: ambiX, then the head-locked pair or silence.
    pub fn preview(layout: Layout, spatial: Box<dyn AudioIn>, head_locked: Option<Box<dyn AudioIn>>, rate: u32) -> Result<Self> {
        let padding = if head_locked.is_some() { 0 } else { PREVIEW_CHANNELS - 4 };
        Self::new(&layout.foa_map(), spatial, head_locked, rate, padding)
    }

    /// Appends the next interleaved frames to `out`; `false` once everything has been converted.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool> {
        self.spatial.fill(CHUNK)?;
        let mut frames = self.spatial.frames();
        if let Some(head_locked) = &mut self.head_locked {
            head_locked.fill(CHUNK)?;
            frames = frames.min(head_locked.frames());
        }
        if frames == 0 {
            return Ok(false);
        }
        let width = self.spatial.channels;
        let spatial = &self.spatial.ready[..frames * width];
        match &self.head_locked {
            None if self.padding == 0 => out.extend_from_slice(spatial),
            None => spatial.chunks_exact(width).for_each(|frame| {
                out.extend_from_slice(frame);
                out.extend(std::iter::repeat_n(0.0, self.padding));
            }),
            Some(h) => spatial.chunks_exact(width).zip(h.ready.as_chunks::<2>().0).for_each(|(frame, pair)| {
                out.extend_from_slice(frame);
                out.extend_from_slice(pair);
            }),
        }
        self.spatial.ready.drain(..frames * width);
        if let Some(h) = &mut self.head_locked {
            h.ready.drain(..frames * 2);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decoded audio held in memory, read a chunk at a time.
    struct InMemory {
        channels: usize,
        rate: u32,
        samples: Vec<f32>,
        at: usize,
    }

    impl InMemory {
        fn new(channels: usize, rate: u32, samples: Vec<f32>) -> Self {
            Self { channels, rate, samples, at: 0 }
        }
    }

    impl AudioIn for InMemory {
        fn channels(&self) -> usize {
            self.channels
        }

        fn rate(&self) -> u32 {
            self.rate
        }

        fn read(&mut self, out: &mut Vec<f32>) -> Result<bool> {
            let end = self.samples.len().min(self.at + 4096 * self.channels);
            out.extend_from_slice(&self.samples[self.at..end]);
            self.at = end;
            Ok(!out.is_empty())
        }
    }

    fn convert(mut converter: Converter) -> Vec<f32> {
        let mut out = Vec::new();
        while converter.next(&mut out).unwrap() {}
        out
    }

    #[test]
    fn fuma_is_reordered_to_acn_with_w_raised_3_db() {
        let spatial = InMemory::new(4, 48_000, vec![0.5, 0.1, 0.2, 0.3]); // W X Y Z
        let converter = Converter::preview(Layout::FuMa1, Box::new(spatial), None, 48_000).unwrap();

        let out = convert(converter);

        let expected = [0.5 * std::f32::consts::SQRT_2, 0.2, 0.3, 0.1, 0.0, 0.0]; // W Y Z X, then silence
        assert!(out.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6), "{out:?}");
    }

    #[test]
    fn third_order_keeps_its_first_four_channels_then_the_head_locked_pair() {
        let spatial = InMemory::new(16, 48_000, (0..16).map(|c| c as f32 / 100.0).collect());
        let head_locked = InMemory::new(2, 48_000, vec![0.5, 0.6]);
        let converter = Converter::preview(Layout::AmbiX3, Box::new(spatial), Some(Box::new(head_locked)), 48_000).unwrap();

        assert_eq!(convert(converter), [0.0, 0.01, 0.02, 0.03, 0.5, 0.6]);
    }

    #[test]
    fn resampling_keeps_the_length_in_time() {
        let spatial = InMemory::new(4, 44_100, vec![0.1; 44_100 * 4]);
        let converter = Converter::preview(Layout::AmbiX1, Box::new(spatial), None, 48_000).unwrap();

        assert_eq!(convert(converter).len(), 48_000 * PREVIEW_CHANNELS);
    }

    #[test]
    fn samples_are_rounded_to_24_bits_little_endian_and_clipped() {
        let mut pcm = Vec::new();

        pack_s24(&[0.5, -1.0, 2.0], &mut pcm);

        assert_eq!(pcm, [0x00, 0x00, 0x40, 0x00, 0x00, 0x80, 0xff, 0xff, 0x7f]);
    }
}
