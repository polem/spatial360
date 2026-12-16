use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use spatial360_domain::{InitialView, Job, Layout, Sink, Source, StereoMode, Target};
use spatial360_ffmpeg::Ffmpeg;
use spatial360_wav::Wav;

fn wav(dir: &Path, name: &str, channels: usize, args: &[&str]) -> PathBuf {
    let path = dir.join(name);
    let pan: Vec<String> = (0..channels).map(|c| format!("c{c}=0.{}*c0", c + 1)).collect();
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "anoisesrc=r=44100:d=1:seed=7:a=0.5", "-af"])
        .arg(format!("pan={channels}c|{}", pan.join("|")))
        .args(args)
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    path
}

fn decode(source: &dyn Source, path: &Path) -> Vec<f32> {
    let mut audio = source.audio(path).unwrap();
    let mut samples = Vec::new();
    while audio.read(&mut samples).unwrap() {}
    samples
}

#[test]
fn decodes_every_sample_format_like_ffmpeg() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        wav(dir.path(), "s16.wav", 4, &["-c:a", "pcm_s16le"]),
        wav(dir.path(), "s24_hoa.wav", 16, &["-c:a", "pcm_s24le"]),
        wav(dir.path(), "s32.wav", 4, &["-c:a", "pcm_s32le"]),
        wav(dir.path(), "f32.wav", 4, &["-c:a", "pcm_f32le"]),
        wav(dir.path(), "rf64.wav", 4, &["-c:a", "pcm_s24le", "-rf64", "always"]),
    ];

    for file in &files {
        let (ours, theirs) = (Wav.probe(file).unwrap().audio.unwrap(), Ffmpeg.probe(file).unwrap().audio.unwrap());
        assert_eq!((ours.channels, ours.sample_rate, ours.codec), (theirs.channels, theirs.sample_rate, theirs.codec), "{file:?}");
        assert!((ours.duration.unwrap() - theirs.duration.unwrap()).abs() < 1e-3, "{file:?}");
        assert!(decode(&Wav, file) == decode(&Ffmpeg, file), "{file:?}");
    }
}

#[test]
fn b_format_target_written_in_process_matches_the_ffmpeg_sink() {
    let dir = tempfile::tempdir().unwrap();
    let spatial = wav(dir.path(), "hoa.wav", 16, &["-c:a", "pcm_s24le", "-ar", "48000"]);
    let job = |output: &str| Job {
        target: Target::BFormat(Layout::FuMa1),
        spatial: spatial.clone(),
        layout: Some(Layout::AmbiX3),
        head_locked: None,
        video: None,
        stereo: StereoMode::Mono,
        initial_view: InitialView::default(),
        output: dir.path().join(output),
    };
    let (ours, theirs) = (job("ours.wav"), job("theirs.wav"));
    let sinks: [(&Job, &dyn Sink); 2] = [(&ours, &Wav), (&theirs, &Ffmpeg)];
    for (job, sink) in sinks {
        spatial360_engine::encode(job, &Wav, sink, &AtomicBool::new(false), |_| {}).unwrap();
    }

    let probed = Ffmpeg.probe(&ours.output).unwrap().audio.unwrap();
    assert_eq!((probed.channels, probed.sample_rate, probed.codec.as_deref()), (Some(4), Some(48_000), Some("pcm_s24le")));
    assert!(decode(&Ffmpeg, &ours.output) == decode(&Ffmpeg, &theirs.output));
}
