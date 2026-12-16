//! Source and sink for WAV, BWF and RF64 files, read and written in process.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use spatial360_domain::{AudioIn, AudioOut, Container, Error, Media, Mux, Result, SAMPLE_RATE, Sink, Source, Stream};

const READS: [&str; 4] = ["wav", "wave", "bwf", "rf64"];

/// Frames decoded per read.
const FRAMES: usize = 4096;

/// Bytes per system call: large file reads and writes, while decoded chunks stay small.
const IO_BUFFER: usize = 192 * 1024;

/// Reads PCM and float WAV, BWF and RF64; writes 24-bit WAV that turns into RF64 past 4 GiB.
pub struct Wav;

impl Source for Wav {
    fn supports(&self, path: &Path) -> bool {
        path.extension().and_then(|e| e.to_str()).is_some_and(|e| READS.iter().any(|x| e.eq_ignore_ascii_case(x)))
    }

    fn probe(&self, path: &Path) -> Result<Media> {
        media(BufReader::new(File::open(path)?))
    }

    fn audio(&self, path: &Path) -> Result<Box<dyn AudioIn>> {
        decoder(BufReader::with_capacity(IO_BUFFER, File::open(path)?))
    }
}

impl Sink for Wav {
    fn supports(&self, mux: &Mux) -> bool {
        mux.container == Container::Wav && mux.audio.is_none() && mux.rate == SAMPLE_RATE
    }

    fn open(&self, mux: &Mux) -> Result<Box<dyn AudioOut>> {
        if mux.container != Container::Wav {
            return Err(Error::Unsupported("the WAV sink writes WAV files only".into()));
        }
        let mut file = BufWriter::with_capacity(IO_BUFFER, File::create(mux.output)?);
        file.write_all(&header(mux.channels, 0))?;
        Ok(Box::new(Writer { file, channels: mux.channels, data_len: 0 }))
    }
}

/// What the header of the WAV that `input` holds says.
pub fn media(mut input: impl Read + Seek) -> Result<Media> {
    let format = Format::read_seekable(&mut input)?;
    let audio = Stream {
        channels: Some(format.channels as u32),
        sample_rate: Some(format.rate),
        duration: Some(format.frames() as f64 / f64::from(format.rate)),
        codec: Some(format.codec().into()),
        ..Stream::default()
    };
    Ok(Media { audio: Some(audio), video: None })
}

/// Decodes the WAV that `input` holds, a chunk per read.
pub fn decoder<R: Read + Seek + Send + 'static>(mut input: R) -> Result<Box<dyn AudioIn>> {
    let format = Format::read_seekable(&mut input)?;
    Ok(Box::new(Reader { left: format.data_len, bytes: vec![0; FRAMES * format.frame_len()], format, input }))
}

fn unsupported(what: &str) -> Error {
    Error::Unsupported(format!("unsupported WAV file: {what}"))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sample {
    Int(u16),
    Float(u16),
}

#[derive(Debug, PartialEq)]
struct Format {
    channels: usize,
    rate: u32,
    sample: Sample,
    data_len: u64,
}

impl Format {
    /// Reads the header and leaves `input` at the start of the sample data, which ends with the input
    /// whatever the header claims.
    fn read_seekable(input: &mut (impl Read + Seek)) -> Result<Self> {
        let format = Self::read(input)?;
        let start = input.stream_position()?;
        let left = input.seek(SeekFrom::End(0))? - start;
        input.seek(SeekFrom::Start(start))?;
        Ok(Self { data_len: format.data_len.min(left), ..format })
    }

    /// Reads the header up to the start of the sample data.
    fn read(file: &mut impl Read) -> Result<Self> {
        let mut riff = [0u8; 12];
        file.read_exact(&mut riff)?;
        let rf64 = match (&riff[0..4], &riff[8..12]) {
            (b"RIFF", b"WAVE") => false,
            (b"RF64", b"WAVE") => true,
            _ => return Err(unsupported("no RIFF/RF64 WAVE header")),
        };
        let (mut format, mut ds64_data) = (None, None);
        loop {
            let mut head = [0u8; 8];
            file.read_exact(&mut head)?;
            let size = u64::from(u32::from_le_bytes(head[4..8].try_into().unwrap()));
            match &head[0..4] {
                b"data" => {
                    let format: Self = format.ok_or_else(|| unsupported("data before fmt"))?;
                    let data_len = match (rf64, size) {
                        (true, _) => ds64_data.ok_or_else(|| unsupported("RF64 without ds64"))?,
                        // Left by a recorder that streamed or stopped before writing the size.
                        (false, 0 | 0xffff_ffff) => u64::MAX,
                        (false, size) => size,
                    };
                    return Ok(Self { data_len, ..format });
                }
                kind @ (b"fmt " | b"ds64") if size <= 1024 => {
                    let mut body = vec![0u8; (size + size % 2) as usize];
                    file.read_exact(&mut body)?;
                    match kind {
                        b"fmt " => format = Some(Self::parse_fmt(&body)?),
                        _ if body.len() >= 16 => ds64_data = Some(u64::from_le_bytes(body[8..16].try_into().unwrap())),
                        _ => {}
                    }
                }
                _ => {
                    std::io::copy(&mut file.by_ref().take(size + size % 2), &mut std::io::sink())?;
                }
            }
        }
    }

    fn parse_fmt(body: &[u8]) -> Result<Self> {
        let field = |at: usize| body.get(at..at + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap()));
        let (Some(tag), Some(channels), Some(bits)) = (field(0), field(2), field(14)) else { return Err(unsupported("short fmt chunk")) };
        let rate = u32::from_le_bytes(body.get(4..8).ok_or_else(|| unsupported("short fmt chunk"))?.try_into().unwrap());
        // WAVE_FORMAT_EXTENSIBLE names the real format in the first two bytes of its sub-format GUID.
        let tag = if tag == 0xfffe { field(24).ok_or_else(|| unsupported("short extensible fmt chunk"))? } else { tag };
        let sample = match (tag, bits) {
            (1, 16 | 24 | 32) => Sample::Int(bits),
            (3, 32 | 64) => Sample::Float(bits),
            _ => return Err(unsupported(&format!("format {tag} with {bits}-bit samples"))),
        };
        if channels == 0 || rate == 0 {
            return Err(unsupported("no channels or no sample rate"));
        }
        Ok(Self { channels: usize::from(channels), rate, sample, data_len: 0 })
    }

    fn sample_len(&self) -> usize {
        let (Sample::Int(bits) | Sample::Float(bits)) = self.sample;
        usize::from(bits / 8)
    }

    fn frame_len(&self) -> usize {
        self.sample_len() * self.channels
    }

    fn frames(&self) -> u64 {
        self.data_len / self.frame_len() as u64
    }

    fn codec(&self) -> &'static str {
        match self.sample {
            Sample::Int(16) => "pcm_s16le",
            Sample::Int(24) => "pcm_s24le",
            Sample::Int(_) => "pcm_s32le",
            Sample::Float(32) => "pcm_f32le",
            Sample::Float(_) => "pcm_f64le",
        }
    }

    fn decode(&self, bytes: &[u8], out: &mut Vec<f32>) {
        match self.sample {
            Sample::Int(16) => out.extend(bytes.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0)),
            Sample::Int(24) => out.extend(bytes.as_chunks::<3>().0.iter().map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0)),
            Sample::Int(_) => out.extend(bytes.as_chunks::<4>().0.iter().map(|b| (f64::from(i32::from_le_bytes(*b)) / 2_147_483_648.0) as f32)),
            Sample::Float(32) => out.extend(bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b))),
            Sample::Float(_) => out.extend(bytes.as_chunks::<8>().0.iter().map(|b| f64::from_le_bytes(*b) as f32)),
        }
    }
}

struct Reader<R> {
    format: Format,
    input: R,
    left: u64,
    bytes: Vec<u8>,
}

impl<R: Read + Send> AudioIn for Reader<R> {
    fn channels(&self) -> usize {
        self.format.channels
    }

    fn rate(&self) -> u32 {
        self.format.rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool> {
        let len = (self.bytes.len() as u64).min(self.left) as usize;
        let len = len - len % self.format.frame_len();
        if len == 0 {
            return Ok(false);
        }
        self.input.read_exact(&mut self.bytes[..len])?;
        self.left -= len as u64;
        self.format.decode(&self.bytes[..len], out);
        Ok(true)
    }
}

/// `RIFF` and `WAVE` headers of a 48 kHz 24-bit extensible WAV holding `data_len` bytes. The `JUNK` chunk
/// keeps room for a `ds64` chunk, so the file can become RF64 in place once its size is known.
pub fn header(channels: usize, data_len: u64) -> Vec<u8> {
    let riff_len = 96 + data_len + data_len % 2;
    let rf64 = riff_len > u64::from(u32::MAX);
    let mut h = Vec::with_capacity(104);
    h.extend_from_slice(if rf64 { b"RF64" } else { b"RIFF" });
    h.extend_from_slice(&if rf64 { u32::MAX } else { riff_len as u32 }.to_le_bytes());
    h.extend_from_slice(b"WAVE");
    h.extend_from_slice(if rf64 { b"ds64" } else { b"JUNK" });
    h.extend_from_slice(&28u32.to_le_bytes());
    let mut ds64 = [0u8; 28];
    if rf64 {
        ds64[0..8].copy_from_slice(&riff_len.to_le_bytes());
        ds64[8..16].copy_from_slice(&data_len.to_le_bytes());
    }
    h.extend_from_slice(&ds64);
    let (channels, frame) = (channels as u16, 3 * channels as u16);
    h.extend_from_slice(b"fmt ");
    h.extend_from_slice(&40u32.to_le_bytes());
    h.extend_from_slice(&0xfffeu16.to_le_bytes());
    h.extend_from_slice(&channels.to_le_bytes());
    h.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    h.extend_from_slice(&(SAMPLE_RATE * u32::from(frame)).to_le_bytes());
    h.extend_from_slice(&frame.to_le_bytes());
    h.extend_from_slice(&24u16.to_le_bytes());
    h.extend_from_slice(&22u16.to_le_bytes());
    h.extend_from_slice(&24u16.to_le_bytes());
    // No speaker positions: the channels are ambisonic components.
    h.extend_from_slice(&0u32.to_le_bytes());
    h.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
    h.extend_from_slice(b"data");
    h.extend_from_slice(&if rf64 { u32::MAX } else { data_len as u32 }.to_le_bytes());
    h
}

struct Writer {
    file: BufWriter<File>,
    channels: usize,
    data_len: u64,
}

impl AudioOut for Writer {
    fn write(&mut self, pcm: &[u8]) -> Result<()> {
        self.file.write_all(pcm)?;
        self.data_len += pcm.len() as u64;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        if self.data_len % 2 == 1 {
            self.file.write_all(&[0])?;
        }
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header(self.channels, self.data_len))?;
        self.file.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_for_more_than_4_gib_is_rf64_with_the_sizes_in_ds64() {
        let data_len = 5_000_000_000u64;

        let h = header(4, data_len);

        assert_eq!((&h[0..4], &h[12..16]), (&b"RF64"[..], &b"ds64"[..]));
        assert_eq!(Format::read(&mut &h[..]).unwrap(), Format { channels: 4, rate: 48_000, sample: Sample::Int(24), data_len });
    }

    #[test]
    fn a_data_size_left_unwritten_means_the_rest_of_the_file() {
        let mut file = header(4, 0);
        file[100..104].copy_from_slice(&u32::MAX.to_le_bytes());
        file.extend_from_slice(&[0; 2 * 12]);

        let audio = media(std::io::Cursor::new(file)).unwrap().audio.unwrap();

        assert_eq!(audio.duration, Some(2.0 / 48_000.0));
    }

    #[test]
    fn a_small_header_is_riff_with_a_junk_chunk_kept_for_ds64() {
        let h = header(6, 288);

        assert_eq!((&h[0..4], &h[12..16], h.len()), (&b"RIFF"[..], &b"JUNK"[..], 104));
        assert_eq!(Format::read(&mut &h[..]).unwrap(), Format { channels: 6, rate: 48_000, sample: Sample::Int(24), data_len: 288 });
    }
}
