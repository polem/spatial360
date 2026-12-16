//! Fixtures and signal checks shared by the tests that encode through a real sink.
// Each test crate that includes this module uses a part of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use spatial360_domain::{InitialView, Job, Layout, StereoMode, Target};

pub fn ffmpeg(args: &[&str], output: &Path) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).arg(output).status().unwrap();
    assert!(status.success(), "ffmpeg {args:?}");
}

/// A 2 s, 48 kHz 24-bit WAV whose channel i is a sine at `freqs[i]`.
pub fn tones(dir: &Path, name: &str, freqs: &[u32]) -> PathBuf {
    tones_at(dir, name, freqs, 48_000)
}

pub fn tones_at(dir: &Path, name: &str, freqs: &[u32], rate: u32) -> PathBuf {
    let path = dir.join(name);
    let mut args = Vec::new();
    for f in freqs {
        args.extend(["-f".into(), "lavfi".into(), "-i".into(), format!("sine=f={f}:sample_rate={rate}:d=2")]);
    }
    let inputs: String = (0..freqs.len()).map(|i| format!("[{i}]")).collect();
    args.extend(["-filter_complex".into(), format!("{inputs}amerge=inputs={}", freqs.len()), "-c:a".into(), "pcm_s24le".into()]);
    ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>(), &path);
    path
}

/// A 2 s, 30 fps test pattern of `size` encoded with `codec`.
pub fn video(dir: &Path, name: &str, size: &str, codec: &[&str]) -> PathBuf {
    let path = dir.join(name);
    ffmpeg(&[&["-f", "lavfi", "-i", &format!("testsrc2=s={size}:r=30:d=2"), "-c:v"], codec].concat(), &path);
    path
}

pub fn h264(dir: &Path, size: &str) -> PathBuf {
    video(dir, "h264.mp4", size, &["libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
}

pub fn job(dir: &Path, spatial: PathBuf, layout: Layout, video: PathBuf) -> Job {
    Job {
        target: Target::YouTube,
        spatial,
        layout: Some(layout),
        head_locked: None,
        video: Some(video),
        stereo: StereoMode::Mono,
        initial_view: InitialView::default(),
        output: dir.join("out.mov"),
    }
}

pub fn channel_samples(path: &Path, channels: usize) -> Vec<Vec<f32>> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a", "-f", "f32le", "-c:a", "pcm_f32le", "-"])
        .output()
        .unwrap();
    let samples: Vec<f32> = out.stdout.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    (0..channels).map(|c| samples.iter().skip(c).step_by(channels).copied().collect()).collect()
}

/// Goertzel magnitude of `freq` in a 48 kHz signal.
pub fn magnitude(signal: &[f32], freq: u32) -> f64 {
    let coeff = 2.0 * (2.0 * std::f64::consts::PI * freq as f64 / 48_000.0).cos();
    let (mut s1, mut s2) = (0.0, 0.0);
    for &x in signal {
        (s1, s2) = (x as f64 + coeff * s1 - s2, s1);
    }
    (s1 * s1 + s2 * s2 - coeff * s1 * s2).sqrt()
}

/// For each channel, the candidate frequency with the most energy.
pub fn dominant(channels: &[Vec<f32>], candidates: &[u32]) -> Vec<u32> {
    channels
        .iter()
        .map(|ch| candidates.iter().map(|&f| (magnitude(ch, f), f)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1)
        .collect()
}
