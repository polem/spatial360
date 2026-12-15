//! First-order ambiX to headphones, through Omnitone's spherical-harmonic filters (SADIE KU100, Apache-2.0).

/// One-ear filters per ACN channel, 16-bit PCM at 48 kHz after a 44-byte header.
const HRIR: &[u8] = include_bytes!("../hrir/sh_hrir_order_1.wav");
const TAPS: usize = 256;
/// Interleaved preview frames: ambiX W Y Z X (ACN/SN3D), then head-locked left and right.
pub const PREVIEW_CHANNELS: usize = 6;

pub struct Binaural {
    filters: [[f32; TAPS]; 4],
    history: [[f32; TAPS]; 4],
    at: usize,
}

impl Default for Binaural {
    fn default() -> Self {
        let mut filters = [[0.; TAPS]; 4];
        for (i, frame) in HRIR[44..].as_chunks::<8>().0.iter().enumerate() {
            for (k, sample) in frame.as_chunks::<2>().0.iter().enumerate() {
                filters[k][i] = f32::from(i16::from_le_bytes(*sample)) / 32768.;
            }
        }
        Self { filters, history: [[0.; TAPS]; 4], at: 0 }
    }
}

impl Binaural {
    /// Renders interleaved preview frames to interleaved stereo, for a listener turned `yaw` degrees to the left.
    pub fn render(&mut self, frames: &[f32], yaw: f32, out: &mut Vec<f32>) {
        // Turning the head left turns the sound field right.
        let (sin, cos) = (-yaw).to_radians().sin_cos();
        for frame in frames.as_chunks::<PREVIEW_CHANNELS>().0 {
            let (y, x) = (frame[1], frame[3]);
            let rotated = [frame[0], x * sin + y * cos, frame[2], x * cos - y * sin];
            self.at = (self.at + TAPS - 1) % TAPS;
            let mut ears = [0.; 4];
            for (k, ear) in ears.iter_mut().enumerate() {
                self.history[k][self.at] = rotated[k];
                let (wrapped, from_newest) = self.history[k].split_at(self.at);
                *ear = from_newest.iter().chain(wrapped).zip(&self.filters[k]).map(|(s, h)| s * h).sum();
            }
            // The head is symmetric: only Y (m < 0) changes sign between the ears.
            out.push(ears[0] + ears[1] + ears[2] + ears[3] + frame[4]);
            out.push(ears[0] - ears[1] + ears[2] + ears[3] + frame[5]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loudness of each ear for a 1 kHz tone encoded at `azimuth` degrees (positive to the left), heard at `yaw`.
    fn ears(azimuth: f32, yaw: f32) -> (f32, f32) {
        let (sin, cos) = azimuth.to_radians().sin_cos();
        let frames: Vec<f32> = (0..4800)
            .flat_map(|n| {
                let s = (n as f32 * 1000. * std::f32::consts::TAU / 48_000.).sin();
                [s, s * sin, 0., s * cos, 0., 0.]
            })
            .collect();
        let mut out = Vec::new();
        Binaural::default().render(&frames, yaw, &mut out);
        let rms = |ear: usize| (out.iter().skip(ear).step_by(2).map(|s| s * s).sum::<f32>() / 4800.).sqrt();
        (rms(0), rms(1))
    }

    #[test]
    fn a_source_on_the_left_is_louder_in_the_left_ear() {
        let (left, right) = ears(90., 0.);
        assert!(left > 2. * right, "{left} {right}");
    }

    #[test]
    fn turning_left_moves_a_source_ahead_to_the_right_ear() {
        let (left, right) = ears(0., 90.);
        assert!(right > 2. * left, "{left} {right}");
    }

    #[test]
    fn head_locked_stereo_passes_through_unchanged() {
        let mut out = Vec::new();
        Binaural::default().render(&[0., 0., 0., 0., 0.25, -0.5], 45., &mut out);
        assert_eq!(out, [0.25, -0.5]);
    }
}
