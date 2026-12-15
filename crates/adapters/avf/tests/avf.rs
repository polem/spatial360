#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use spatial360_avf::AvFoundation;
use spatial360_domain::{InitialView, Job, Layout, Media, Report, Result, Sink, Source, StereoMode, Stream, Target};
use spatial360_engine::inspect;
use spatial360_ffmpeg::Ffmpeg;

fn ffmpeg(args: &[&str], output: &Path) {
    let status = Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).arg(output).status().unwrap();
    assert!(status.success(), "ffmpeg {args:?}");
}

/// A 2 s, 48 kHz 24-bit WAV whose channel i is a sine at `freqs[i]`.
fn tones(dir: &Path, name: &str, freqs: &[u32]) -> PathBuf {
    let path = dir.join(name);
    let mut args = Vec::new();
    for f in freqs {
        args.extend(["-f".into(), "lavfi".into(), "-i".into(), format!("sine=f={f}:sample_rate=48000:d=2")]);
    }
    let inputs: String = (0..freqs.len()).map(|i| format!("[{i}]")).collect();
    args.extend(["-filter_complex".into(), format!("{inputs}amerge=inputs={}", freqs.len()), "-c:a".into(), "pcm_s24le".into()]);
    ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>(), &path);
    path
}

/// A 2 s, 30 fps test pattern encoded with `codec`.
fn video(dir: &Path, name: &str, codec: &[&str]) -> PathBuf {
    let path = dir.join(name);
    ffmpeg(&[&["-f", "lavfi", "-i", "testsrc2=s=64x32:r=30:d=2", "-c:v"], codec].concat(), &path);
    path
}

fn h264(dir: &Path) -> PathBuf {
    video(dir, "h264.mp4", &["libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
}

/// What ffmpeg writes to stdout for the first stream of `kind` with `args`.
fn ffmpeg_out(path: &Path, kind: &str, args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", &format!("0:{kind}")])
        .args(args)
        .arg("-")
        .output()
        .unwrap();
    out.stdout
}

fn channel_samples(path: &Path, channels: usize) -> Vec<Vec<f32>> {
    let samples: Vec<f32> = ffmpeg_out(path, "a", &["-f", "f32le"]).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    (0..channels).map(|c| samples.iter().skip(c).step_by(channels).copied().collect()).collect()
}

/// Goertzel magnitude of `freq` in a 48 kHz signal.
fn magnitude(signal: &[f32], freq: u32) -> f64 {
    let coeff = 2.0 * (2.0 * std::f64::consts::PI * freq as f64 / 48_000.0).cos();
    let (mut s1, mut s2) = (0.0, 0.0);
    for &x in signal {
        (s1, s2) = (x as f64 + coeff * s1 - s2, s1);
    }
    (s1 * s1 + s2 * s2 - coeff * s1 * s2).sqrt()
}

/// For each channel, the candidate frequency with the most energy.
fn dominant(channels: &[Vec<f32>], candidates: &[u32]) -> Vec<u32> {
    channels
        .iter()
        .map(|ch| candidates.iter().map(|&f| (magnitude(ch, f), f)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1)
        .collect()
}

fn encode_with(job: &Job, sink: &dyn Sink) -> Result<Report> {
    spatial360_engine::encode(job, &AvFoundation, sink, &AtomicBool::new(false), |_| {})
}

fn encode(job: &Job) -> Result<Report> {
    encode_with(job, &AvFoundation)
}

fn job(dir: &Path, spatial: PathBuf, layout: Layout, video: PathBuf) -> Job {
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

fn head_locked_top_bottom_job(dir: &Path) -> Job {
    let hevc = video(dir, "hevc.mp4", &["libx265", "-preset", "ultrafast", "-x265-params", "log-level=error", "-pix_fmt", "yuv420p"]);
    let mut job = job(dir, tones(dir, "hoa2.wav", &[100, 200, 300, 400, 500, 600, 700, 800, 900]), Layout::AmbiX2, hevc);
    job.head_locked = Some(tones(dir, "narration.wav", &[1000, 1100]));
    job.stereo = StereoMode::TopBottom;
    job.initial_view = InitialView { yaw: 90.0, pitch: 0.0, roll: 0.0 };
    job
}

/// Durations and frame rates to 0.1, as both probes round them differently.
fn rounded(media: Media) -> Media {
    let round = |v: Option<f64>| v.map(|v| (v * 10.0).round() / 10.0);
    let [audio, video] = [media.audio, media.video].map(|s| s.map(|s| Stream { duration: round(s.duration), frame_rate: round(s.frame_rate), ..s }));
    Media { audio, video }
}

#[test]
fn probes_every_supported_extension_as_ffprobe_does() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let wav = tones(d, "a.wav", &[100, 200, 300, 400]);
    tones(d, "hoa3.wav", &[100; 16]);
    let i = ["-i", wav.to_str().unwrap()];
    ffmpeg(&[&i[..], &["-c:a", "pcm_s24le", "-write_bext", "1", "-rf64", "always"]].concat(), &d.join("rf64.wav"));
    ffmpeg(&[&i[..], &["-c:a", "pcm_s24be", "-f", "aiff"]].concat(), &d.join("a.aif"));
    ffmpeg(&[&i[..], &["-c:a", "pcm_s16be"]].concat(), &d.join("a.aiff"));
    ffmpeg(&[&i[..], &["-c:a", "pcm_f32le"]].concat(), &d.join("a.caf"));
    ffmpeg(&[&i[..], &["-c:a", "aac"]].concat(), &d.join("a.m4a"));
    let h264 = h264(d);
    let with_video = ["-i", h264.to_str().unwrap(), "-i", wav.to_str().unwrap(), "-c:v", "copy"];
    ffmpeg(&[&with_video[..], &["-c:a", "pcm_s24le"]].concat(), &d.join("a.mov"));
    ffmpeg(&[&with_video[..], &["-c:a", "aac", "-f", "mp4"]].concat(), &d.join("a.m4v"));
    let files = ["a.wav", "hoa3.wav", "rf64.wav", "a.aif", "a.aiff", "a.caf", "a.m4a", "h264.mp4", "a.mov", "a.m4v"].map(|f| d.join(f));

    assert!(files.iter().all(|f| Source::supports(&AvFoundation, f)));
    assert_eq!(files.clone().map(|f| rounded(AvFoundation.probe(&f).unwrap())), files.map(|f| rounded(Ffmpeg.probe(&f).unwrap())));
}

fn drain(source: &dyn Source, path: &Path) -> Vec<f32> {
    let (mut audio, mut samples) = (source.audio(path).unwrap(), Vec::new());
    while audio.read(&mut samples).unwrap() {}
    samples
}

#[test]
fn decodes_pcm_from_aiff_caf_and_mov_as_ffmpeg_does() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let wav = tones(d, "a.wav", &[100, 200, 300, 400]);
    let i = ["-i", wav.to_str().unwrap()];
    ffmpeg(&[&i[..], &["-c:a", "pcm_s24be"]].concat(), &d.join("a.aiff"));
    ffmpeg(&[&i[..], &["-c:a", "pcm_f32le"]].concat(), &d.join("a.caf"));
    let h264 = h264(d);
    ffmpeg(&["-i", h264.to_str().unwrap(), "-i", wav.to_str().unwrap(), "-c:v", "copy", "-c:a", "pcm_s24le"], &d.join("a.mov"));
    let files = ["a.aiff", "a.caf", "a.mov"].map(|f| d.join(f));

    let native = files.clone().map(|f| drain(&AvFoundation, &f));

    assert_eq!(native[0].len(), 2 * 48_000 * 4);
    assert!(native == files.map(|f| drain(&Ffmpeg, &f)));
}

#[test]
fn fuma_input_is_reordered_to_acn_with_w_raised_3_db() {
    let dir = tempfile::tempdir().unwrap();
    let fuma = tones(dir.path(), "fuma.wav", &[200, 400, 800, 1600]); // W X Y Z
    let job = job(dir.path(), fuma, Layout::FuMa1, h264(dir.path()));

    encode(&job).unwrap();

    let out = channel_samples(&job.output, 4);
    assert_eq!(dominant(&out, &[200, 400, 800, 1600]), [200, 800, 1600, 400]); // W Y Z X
    let w_gain = magnitude(&out[0], 200) / magnitude(&out[1], 800);
    assert!((w_gain - 2f64.sqrt()).abs() < 0.02, "W gain {w_gain}");
}

#[test]
fn second_order_input_keeps_its_first_four_channels_then_the_head_locked_pair() {
    let dir = tempfile::tempdir().unwrap();
    let job = head_locked_top_bottom_job(dir.path());

    encode(&job).unwrap();

    let out = channel_samples(&job.output, 6);
    assert_eq!(dominant(&out, &[100, 200, 300, 400, 1000, 1100]), [100, 200, 300, 400, 1000, 1100]);
}

#[test]
fn head_locked_top_bottom_job_writes_metadata_ffprobe_understands() {
    let dir = tempfile::tempdir().unwrap();
    let job = head_locked_top_bottom_job(dir.path());

    encode(&job).unwrap();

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
fn encoding_the_same_job_twice_gives_identical_files() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let mut job = job(dir.path(), foa, Layout::AmbiX1, h264(dir.path()));

    encode(&job).unwrap();
    let first = std::fs::read(&job.output).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100)); // AVAssetWriter dates the movie to the second
    job.output = dir.path().join("again.mov");
    encode(&job).unwrap();

    assert!(first == std::fs::read(&job.output).unwrap());
}

#[test]
fn writes_the_same_pcm_and_video_packets_as_the_ffmpeg_sink() {
    let dir = tempfile::tempdir().unwrap();
    let prores = video(dir.path(), "prores.mov", &["prores_ks", "-profile:v", "2"]);
    let mut job = job(dir.path(), tones(dir.path(), "fuma.wav", &[200, 400, 800, 1600]), Layout::FuMa1, prores);

    encode(&job).unwrap();
    let native = job.output.clone();
    job.output = dir.path().join("ffmpeg.mov");
    encode_with(&job, &Ffmpeg).unwrap();

    let pcm = ffmpeg_out(&native, "a", &["-f", "s24le"]);
    assert_eq!(pcm.len(), 2 * 48_000 * 4 * 3);
    assert!(pcm == ffmpeg_out(&job.output, "a", &["-f", "s24le"]));
    let video_md5 = |path: &Path| ffmpeg_out(path, "v", &["-c", "copy", "-f", "md5"]);
    assert_eq!(video_md5(&native), video_md5(&job.output));
}
