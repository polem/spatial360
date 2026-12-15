//! Signal checks shared by the tests that encode through a real sink.

use std::path::Path;
use std::process::Command;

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
