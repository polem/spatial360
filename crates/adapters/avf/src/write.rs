use std::ptr::{NonNull, null, null_mut};
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderTrackOutput, AVAssetWriter, AVAssetWriterInput, AVAssetWriterStatus, AVFileTypeQuickTimeMovie,
    AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_core_audio_types::{
    AudioChannelLayout, AudioChannelLayoutTag, AudioStreamBasicDescription, kAudioChannelLayoutTag_DiscreteInOrder,
    kAudioChannelLayoutTag_HOA_ACN_SN3D, kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger, kAudioFormatLinearPCM,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMAudioSampleBufferCreateReadyWithPacketDescriptions, CMBlockBuffer, CMFormatDescription,
    CMSampleBuffer, CMTime, kCMBlockBufferAssureMemoryNowFlag, kCMTimeZero,
};
use spatial360_domain::{AudioOut, Error, Mux, Result, SAMPLE_RATE};

use crate::read::{asset, first_track, format, reader, reader_error};
use crate::{ns_error, objc, os_status, url};

struct Video {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    input: Retained<AVAssetWriterInput>,
}

/// A MOV being written: the PCM appended as it comes, interleaved with the video packets copied from the source.
pub struct Writer {
    writer: Retained<AVAssetWriter>,
    audio: Retained<AVAssetWriterInput>,
    format: CFRetained<CMFormatDescription>,
    /// `None` once every packet is copied.
    video: Option<Video>,
    channels: usize,
    frames: i64,
    bytes: Vec<u8>,
}

impl Writer {
    pub fn open(mux: &Mux) -> Result<Self> {
        let tag = match mux.channels {
            4 => kAudioChannelLayoutTag_HOA_ACN_SN3D | 4,
            _ => kAudioChannelLayoutTag_DiscreteInOrder | 6,
        };
        let video = mux.video.expect("AvFoundation::supports requires a video");
        let pcm = pcm_format(mux.channels, tag)?;
        let video_asset = asset(video)?;
        let track = first_track(&video_asset, unsafe { AVMediaTypeVideo }).ok_or_else(|| Error::Unsupported("no video stream".into()))?;
        let (reader, output) = reader(&video_asset, &track, None)?;
        let output_url = url(mux.output)?;
        // AVAssetWriter refuses to replace a file, which ffmpeg's -y does.
        match std::fs::remove_file(mux.output) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        objc(|| unsafe {
            let file_type = AVFileTypeQuickTimeMovie.expect("AVFoundation defines the QuickTime file type");
            let writer = AVAssetWriter::assetWriterWithURL_fileType_error(&output_url, file_type).map_err(|e| ns_error(Some(e)))?;
            let input = |kind: Option<&_>, hint: Option<&CMFormatDescription>| {
                let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings_sourceFormatHint(
                    kind.expect("AVFoundation defines its media types"),
                    None,
                    hint,
                );
                writer.addInput(&input);
                input
            };
            let video_input = input(AVMediaTypeVideo, format(&track).as_deref());
            let audio = input(AVMediaTypeAudio, Some(&pcm));
            if !writer.startWriting() {
                return Err(ns_error(writer.error()));
            }
            writer.startSessionAtSourceTime(kCMTimeZero);
            let video = Some(Video { reader, output, input: video_input });
            Ok(Self { writer, audio, format: pcm, video, channels: mux.channels, frames: 0, bytes: Vec::new() })
        })
    }

    fn append(&self, input: &AVAssetWriterInput, buffer: &CMSampleBuffer) -> Result<()> {
        match objc(|| Ok(unsafe { input.appendSampleBuffer(buffer) }))? {
            true => Ok(()),
            false => Err(ns_error(unsafe { self.writer.error() })),
        }
    }

    /// Copies one video packet if the writer takes it, else waits a moment.
    fn step(&mut self) -> Result<()> {
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Failed {
            return Err(ns_error(unsafe { self.writer.error() }));
        }
        match &self.video {
            Some(video) if unsafe { video.input.isReadyForMoreMediaData() } => match unsafe { video.output.copyNextSampleBuffer() } {
                Some(packet) => self.append(&video.input, &packet)?,
                None => {
                    reader_error(&video.reader)?;
                    unsafe { video.input.markAsFinished() };
                    self.video = None;
                }
            },
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
        Ok(())
    }

    fn sample_buffer(&self, frames: usize) -> Result<CFRetained<CMSampleBuffer>> {
        let len = self.bytes.len();
        let mut block = null_mut();
        os_status(
            unsafe {
                CMBlockBuffer::create_with_memory_block(
                    None,
                    null_mut(),
                    len,
                    None,
                    null(),
                    0,
                    len,
                    kCMBlockBufferAssureMemoryNowFlag,
                    NonNull::from(&mut block),
                )
            },
            "CMBlockBufferCreateWithMemoryBlock",
        )?;
        let block = unsafe { CFRetained::from_raw(NonNull::new(block).expect("created on success")) };
        os_status(
            unsafe { CMBlockBuffer::replace_data_bytes(NonNull::from(&self.bytes[..]).cast(), &block, 0, len) },
            "CMBlockBufferReplaceDataBytes",
        )?;
        let mut buffer = null_mut();
        let at = unsafe { CMTime::new(self.frames, SAMPLE_RATE as i32) };
        os_status(
            unsafe {
                CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                    None,
                    &block,
                    &self.format,
                    frames as isize,
                    at,
                    null(),
                    NonNull::from(&mut buffer),
                )
            },
            "CMAudioSampleBufferCreateReadyWithPacketDescriptions",
        )?;
        Ok(unsafe { CFRetained::from_raw(NonNull::new(buffer).expect("created on success")) })
    }
}

fn pcm_format(channels: usize, tag: AudioChannelLayoutTag) -> Result<CFRetained<CMFormatDescription>> {
    let bytes = 3 * channels as u32;
    let asbd = AudioStreamBasicDescription {
        mSampleRate: SAMPLE_RATE.into(),
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
        mBytesPerPacket: bytes,
        mFramesPerPacket: 1,
        mBytesPerFrame: bytes,
        mChannelsPerFrame: channels as u32,
        mBitsPerChannel: 24,
        mReserved: 0,
    };
    // SAFETY: all-zero is a valid AudioChannelLayout.
    let mut layout: AudioChannelLayout = unsafe { std::mem::zeroed() };
    layout.mChannelLayoutTag = tag;
    let mut format = null();
    os_status(
        unsafe {
            CMAudioFormatDescriptionCreate(
                None,
                NonNull::from(&asbd),
                size_of::<AudioChannelLayout>(),
                &layout,
                0,
                null(),
                None,
                NonNull::from(&mut format),
            )
        },
        "CMAudioFormatDescriptionCreate",
    )?;
    Ok(unsafe { CFRetained::from_raw(NonNull::new(format.cast_mut()).expect("created on success")) })
}

impl AudioOut for Writer {
    fn write(&mut self, samples: &[i32]) -> Result<()> {
        // CMBlockBuffer refuses an empty block.
        if samples.is_empty() {
            return Ok(());
        }
        self.bytes.clear();
        self.bytes.extend(samples.iter().flat_map(|s| s.to_le_bytes().into_iter().take(3)));
        let frames = samples.len() / self.channels;
        let buffer = self.sample_buffer(frames)?;
        while !unsafe { self.audio.isReadyForMoreMediaData() } {
            self.step()?;
        }
        self.append(&self.audio, &buffer)?;
        self.frames += frames as i64;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        unsafe { self.audio.markAsFinished() };
        while self.video.is_some() {
            self.step()?;
        }
        let (done, finished) = mpsc::channel();
        let handler = RcBlock::new(move || {
            let _ = done.send(());
        });
        unsafe { self.writer.finishWritingWithCompletionHandler(&handler) };
        finished.recv().expect("AVAssetWriter calls its completion handler");
        match unsafe { self.writer.status() } {
            AVAssetWriterStatus::Completed => Ok(()),
            _ => Err(ns_error(unsafe { self.writer.error() })),
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Abandoned before the end, e.g. on cancel: nothing more is wanted from it.
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Writing {
            unsafe { self.writer.cancelWriting() };
        }
    }
}
