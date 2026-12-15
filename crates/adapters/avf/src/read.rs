use std::path::Path;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaType, AVMediaTypeAudio, AVMediaTypeVideo,
    AVURLAsset,
};
use objc2_avf_audio::{AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsBigEndianKey, AVLinearPCMIsFloatKey, AVLinearPCMIsNonInterleaved};
use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsBigEndian, kAudioFormatFlagIsFloat, kAudioFormatFlagIsSignedInteger,
    kAudioFormatLinearPCM,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{CMAudioFormatDescriptionGetStreamBasicDescription, CMFormatDescription, CMVideoFormatDescriptionGetDimensions};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use spatial360_domain::{AudioIn, Error, Media, Result, Stream};

use crate::{ns_error, objc, os_status, url};

const AUDIO_CODECS: [(&[u8; 4], &str); 7] =
    [(b"aac ", "aac"), (b"alac", "alac"), (b"opus", "opus"), (b"flac", "flac"), (b".mp3", "mp3"), (b"ac-3", "ac3"), (b"ec-3", "eac3")];

const VIDEO_CODECS: [(&[u8; 4], &str); 14] = [
    (b"avc1", "h264"),
    (b"avc3", "h264"),
    (b"hvc1", "hevc"),
    (b"hev1", "hevc"),
    (b"apco", "prores"),
    (b"apcs", "prores"),
    (b"apcn", "prores"),
    (b"apch", "prores"),
    (b"ap4h", "prores"),
    (b"ap4x", "prores"),
    (b"AVdn", "dnxhd"),
    (b"AVdh", "dnxhd"),
    (b"vp09", "vp9"),
    (b"av01", "av1"),
];

pub fn probe(path: &Path) -> Result<Media> {
    let asset = asset(path)?;
    let audio = first_track(&asset, unsafe { AVMediaTypeAudio }).map(|track| audio_stream(&track));
    let video = first_track(&asset, unsafe { AVMediaTypeVideo }).map(|track| video_stream(&track));
    match (&audio, &video) {
        (None, None) => Err(Error::Unsupported("not an audio or video file".into())),
        _ => Ok(Media { audio, video }),
    }
}

pub(crate) fn asset(path: &Path) -> Result<Retained<AVURLAsset>> {
    std::fs::metadata(path)?;
    let url = url(path)?;
    Ok(unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) })
}

// The synchronous accessor: probing and decoding already run off the main thread.
#[allow(deprecated)]
pub(crate) fn first_track(asset: &AVURLAsset, kind: Option<&AVMediaType>) -> Option<Retained<AVAssetTrack>> {
    unsafe { asset.tracksWithMediaType(kind?) }.firstObject()
}

pub(crate) fn format(track: &AVAssetTrack) -> Option<CFRetained<CMFormatDescription>> {
    let first = unsafe { track.formatDescriptions() }.firstObject()?;
    // SAFETY: an AVAssetTrack's formatDescriptions are CMFormatDescriptions.
    Some(unsafe { CFRetained::retain(NonNull::from(&*first).cast()) })
}

/// A started reader of `track`, decoded to `settings` or copied as is without.
pub(crate) fn reader(
    asset: &AVURLAsset,
    track: &AVAssetTrack,
    settings: Option<&NSDictionary<NSString, AnyObject>>,
) -> Result<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>)> {
    objc(|| unsafe {
        let reader = AVAssetReader::assetReaderWithAsset_error(asset).map_err(|e| ns_error(Some(e)))?;
        let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(track, settings);
        reader.addOutput(&output);
        match reader.startReading() {
            true => Ok((reader, output)),
            false => Err(ns_error(reader.error())),
        }
    })
}

pub(crate) fn reader_error(reader: &AVAssetReader) -> Result<()> {
    match unsafe { reader.status() } {
        AVAssetReaderStatus::Failed => Err(ns_error(unsafe { reader.error() })),
        _ => Ok(()),
    }
}

fn codec(fourcc: u32, table: &[(&[u8; 4], &str)]) -> Option<String> {
    table.iter().find(|(code, _)| u32::from_be_bytes(**code) == fourcc).map(|(_, name)| (*name).to_owned())
}

fn duration(track: &AVAssetTrack) -> f64 {
    unsafe { track.timeRange().duration.seconds() }
}

fn audio_stream(track: &AVAssetTrack) -> Stream {
    let format = format(track);
    let asbd = format.as_deref().and_then(|f| unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(f).as_ref() });
    Stream {
        channels: asbd.map(|a| a.mChannelsPerFrame),
        sample_rate: asbd.map(|a| a.mSampleRate as u32),
        duration: Some(duration(track)),
        codec: asbd.and_then(audio_codec),
        ..Stream::default()
    }
}

fn audio_codec(asbd: &AudioStreamBasicDescription) -> Option<String> {
    if asbd.mFormatID != kAudioFormatLinearPCM {
        return codec(asbd.mFormatID, &AUDIO_CODECS);
    }
    let (flags, bits) = (asbd.mFormatFlags, asbd.mBitsPerChannel);
    let kind = match (flags & kAudioFormatFlagIsFloat != 0, flags & kAudioFormatFlagIsSignedInteger != 0) {
        (true, _) => 'f',
        (false, true) => 's',
        (false, false) => 'u',
    };
    let endian = match (bits, flags & kAudioFormatFlagIsBigEndian != 0) {
        (8, _) => "",
        (_, true) => "be",
        (_, false) => "le",
    };
    Some(format!("pcm_{kind}{bits}{endian}"))
}

fn video_stream(track: &AVAssetTrack) -> Stream {
    let format = format(track);
    let size = format.as_deref().map(|f| unsafe { CMVideoFormatDescriptionGetDimensions(f) });
    let rate = unsafe { track.nominalFrameRate() };
    Stream {
        width: size.map(|s| s.width as u32),
        height: size.map(|s| s.height as u32),
        frame_rate: (rate > 0.0).then_some(f64::from(rate)),
        duration: Some(duration(track)),
        codec: format.and_then(|f| codec(unsafe { f.media_sub_type() }, &VIDEO_CODECS)),
        ..Stream::default()
    }
}

fn f32_settings() -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys = unsafe { [AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsFloatKey, AVLinearPCMIsBigEndianKey, AVLinearPCMIsNonInterleaved] };
    let keys = keys.map(|key| key.expect("AVFoundation defines its settings keys"));
    let (yes, no) = (NSNumber::new_bool(true), NSNumber::new_bool(false));
    let values = [NSNumber::new_u32(kAudioFormatLinearPCM), NSNumber::new_u32(32), yes.clone(), no.clone(), no];
    NSDictionary::from_slices(&keys, &values.each_ref().map(|v| &***v as &AnyObject))
}

pub struct Decoder {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    channels: usize,
    rate: u32,
}

// SAFETY: an AVAssetReader may move between threads as long as one thread uses it at a time, which `&mut self` ensures.
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self> {
        let asset = asset(path)?;
        let track = first_track(&asset, unsafe { AVMediaTypeAudio }).ok_or_else(|| Error::Unsupported("no audio stream".into()))?;
        let Stream { channels: Some(channels), sample_rate: Some(rate), .. } = audio_stream(&track) else {
            return Err(Error::Unsupported("audio stream without channel count or sample rate".into()));
        };
        let (reader, output) = reader(&asset, &track, Some(&f32_settings()))?;
        Ok(Self { reader, output, channels: channels as usize, rate })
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
        let Some(buffer) = (unsafe { self.output.copyNextSampleBuffer() }) else {
            reader_error(&self.reader)?;
            return Ok(false);
        };
        let Some(data) = (unsafe { buffer.data_buffer() }) else { return Ok(true) };
        let len = unsafe { data.data_length() };
        let start = out.len();
        out.resize(start + len / 4, 0.0);
        os_status(unsafe { data.copy_data_bytes(0, len, NonNull::from(&mut out[start..]).cast()) }, "CMBlockBufferCopyDataBytes")?;
        Ok(true)
    }
}
