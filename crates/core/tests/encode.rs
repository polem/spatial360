use std::path::{Path, PathBuf};
use std::process::Command;

use spatial360_core::{Error, InitialView, Job, Layout, StereoMode, encode, inspect};

fn ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).status().unwrap();
    assert!(status.success(), "ffmpeg {args:?}");
}

/// A 2 s, 48 kHz WAV whose channel i is a sine at `freqs[i]`.
fn tones(dir: &Path, name: &str, freqs: &[u32]) -> PathBuf {
    let path = dir.join(name);
    let mut args: Vec<String> = Vec::new();
    for f in freqs {
        args.extend(["-f".into(), "lavfi".into(), "-i".into(), format!("sine=f={f}:sample_rate=48000:d=2")]);
    }
    let inputs: String = (0..freqs.len()).map(|i| format!("[{i}]")).collect();
    args.extend([
        "-filter_complex".into(),
        format!("{inputs}amerge=inputs={}", freqs.len()),
        "-c:a".into(),
        "pcm_s24le".into(),
        path.to_str().unwrap().into(),
    ]);
    ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>());
    path
}

fn video(dir: &Path, size: &str) -> PathBuf {
    let path = dir.join("video.mp4");
    ffmpeg(&["-f", "lavfi", "-i", &format!("testsrc2=s={size}:r=30:d=2"), "-c:v", "libx264", "-pix_fmt", "yuv420p", path.to_str().unwrap()]);
    path
}

fn channel_samples(path: &Path, channels: usize) -> Vec<Vec<f32>> {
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
fn magnitude(signal: &[f32], freq: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * freq / 48_000.0;
    let (mut s1, mut s2) = (0.0, 0.0);
    for &x in signal {
        let s = x as f64 + 2.0 * w.cos() * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).sqrt()
}

/// For each channel, the candidate frequency with the most energy.
fn dominant(channels: &[Vec<f32>], candidates: &[u32]) -> Vec<u32> {
    channels
        .iter()
        .map(|ch| *candidates.iter().max_by(|a, b| magnitude(ch, **a as f64).total_cmp(&magnitude(ch, **b as f64))).unwrap())
        .collect()
}

fn job(dir: &Path, spatial: PathBuf, layout: Layout, video: PathBuf) -> Job {
    Job {
        spatial,
        layout,
        head_locked: None,
        video,
        stereo: StereoMode::Mono,
        initial_view: InitialView::default(),
        output: dir.join("out.mov"),
    }
}

#[test]
fn fuma_input_is_reordered_to_acn_with_w_raised_3_db() {
    let dir = tempfile::tempdir().unwrap();
    let fuma = tones(dir.path(), "fuma.wav", &[200, 400, 800, 1600]); // W X Y Z
    let job = job(dir.path(), fuma, Layout::FuMa1, video(dir.path(), "1024x512"));

    encode(&job, |_| {}).unwrap();

    let out = channel_samples(&job.output, 4);
    assert_eq!(dominant(&out, &[200, 400, 800, 1600]), [200, 800, 1600, 400]); // W Y Z X
    let w_gain = magnitude(&out[0], 200.0) / magnitude(&out[1], 800.0);
    assert!((w_gain - 2f64.sqrt()).abs() < 0.02, "W gain {w_gain}");
}

#[test]
fn head_locked_top_bottom_job_keeps_channel_order_and_writes_metadata_ffprobe_understands() {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job(
        dir.path(),
        tones(dir.path(), "hoa2.wav", &[100, 200, 300, 400, 500, 600, 700, 800, 900]),
        Layout::AmbiX2,
        video(dir.path(), "512x512"),
    );
    job.head_locked = Some(tones(dir.path(), "narration.wav", &[1000, 1100]));
    job.stereo = StereoMode::TopBottom;
    job.initial_view = InitialView { yaw: 90.0, pitch: 0.0, roll: 0.0 };

    encode(&job, |_| {}).unwrap();

    let out = channel_samples(&job.output, 6);
    assert_eq!(dominant(&out, &[100, 200, 300, 400, 1000, 1100]), [100, 200, 300, 400, 1000, 1100]);
    let found = inspect(&job.output).unwrap();
    assert_eq!(found.stereo, Some(StereoMode::TopBottom));
    assert_eq!(found.initial_view, Some(InitialView { yaw: 90.0, pitch: 0.0, roll: 0.0 }));
    assert_eq!((found.ambisonic_channels, found.head_locked, found.v1_uuid), (Some(6), true, true));
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream_side_data=side_data_type", "-of", "csv=p=0"])
        .arg(&job.output)
        .output()
        .unwrap();
    let side_data = String::from_utf8_lossy(&probe.stdout);
    assert!(side_data.contains("Stereo 3D") && side_data.contains("Spherical Mapping"), "{side_data}");
}

#[test]
fn layout_that_does_not_match_the_channel_count_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let job = job(dir.path(), foa, Layout::AmbiX2, video(dir.path(), "1024x512"));

    let Err(Error::Invalid(issues)) = encode(&job, |_| {}) else { panic!("expected an invalid job") };

    assert_eq!(issues[0].message, "spatial audio has 4 channels, ambiX 2nd order expects 9");
    assert!(!job.output.exists());
}

#[test]
fn encoding_the_same_job_twice_gives_identical_files() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let mut job = job(dir.path(), foa, Layout::AmbiX1, video(dir.path(), "1024x512"));

    encode(&job, |_| {}).unwrap();
    let first = std::fs::read(&job.output).unwrap();
    job.output = dir.path().join("again.mov");
    encode(&job, |_| {}).unwrap();

    assert!(first == std::fs::read(&job.output).unwrap());
}
