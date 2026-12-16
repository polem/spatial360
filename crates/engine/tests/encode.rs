use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use spatial360_domain::{Error, InitialView, Job, Layout, PREVIEW_CHANNELS, Report, Result, Role, StereoMode, Target};
use spatial360_engine::{inspect, sort_inputs};
use spatial360_ffmpeg::Ffmpeg;

mod common;
use common::{channel_samples, dominant, h264, job, magnitude, tones, tones_at};

fn encode(job: &Job) -> Result<Report> {
    spatial360_engine::encode(job, &Ffmpeg, &Ffmpeg, &AtomicBool::new(false), |_| {})
}

fn head_locked_top_bottom_job(dir: &Path) -> Job {
    let mut job = job(
        dir,
        tones(dir, "hoa2.wav", &[100, 200, 300, 400, 500, 600, 700, 800, 900]),
        Layout::AmbiX2,
        h264(dir, "32x32"),
    );
    job.head_locked = Some(tones(dir, "narration.wav", &[1000, 1100]));
    job.stereo = StereoMode::TopBottom;
    job.initial_view = InitialView { yaw: 90.0, pitch: 0.0, roll: 0.0 };
    job
}

#[test]
fn fuma_input_is_reordered_to_acn_with_w_raised_3_db() {
    let dir = tempfile::tempdir().unwrap();
    let fuma = tones(dir.path(), "fuma.wav", &[200, 400, 800, 1600]); // W X Y Z
    let job = job(dir.path(), fuma, Layout::FuMa1, h264(dir.path(), "64x32"));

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
fn fuma_second_order_input_keeps_w_x_y_z_reordered_to_acn() {
    let dir = tempfile::tempdir().unwrap();
    let fuma = tones(dir.path(), "fuma2.wav", &[100, 200, 300, 400, 500, 600, 700, 800, 900]); // W X Y Z R S T U V
    let job = job(dir.path(), fuma, Layout::FuMa2, h264(dir.path(), "64x32"));

    encode(&job).unwrap();

    assert_eq!(dominant(&channel_samples(&job.output, 4), &[100, 200, 300, 400]), [100, 300, 400, 200]); // W Y Z X
}

#[test]
fn inputs_at_other_rates_are_resampled_to_48_khz() {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job(dir.path(), tones_at(dir.path(), "foa.wav", &[200, 400, 800, 1600], 44_100), Layout::AmbiX1, h264(dir.path(), "64x32"));
    job.head_locked = Some(tones_at(dir.path(), "narration.wav", &[1000, 1100], 96_000));

    encode(&job).unwrap();

    assert_eq!(dominant(&channel_samples(&job.output, 6), &[200, 400, 800, 1600, 1000, 1100]), [200, 400, 800, 1600, 1000, 1100]);
}

#[test]
fn fuma_wav_target_writes_w_x_y_z_with_w_lowered_3_db() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]); // W Y Z X
    let job = Job {
        target: Target::BFormat(Layout::FuMa1),
        spatial: foa,
        layout: Some(Layout::AmbiX1),
        head_locked: None,
        video: None,
        stereo: StereoMode::Mono,
        initial_view: InitialView::default(),
        output: dir.path().join("out.wav"),
    };

    let report = encode(&job).unwrap();

    let out = channel_samples(&job.output, 4);
    assert_eq!(dominant(&out, &[200, 400, 800, 1600]), [200, 1600, 400, 800]); // W X Y Z
    let w_gain = magnitude(&out[0], 200) / magnitude(&out[1], 1600);
    assert!((w_gain - 0.5f64.sqrt()).abs() < 0.02, "W gain {w_gain}");
    assert!(report.inspection.is_none());
}

#[test]
fn audio_only_target_rejects_a_video() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let mut job = job(dir.path(), foa, Layout::AmbiX1, h264(dir.path(), "64x32"));
    job.target = Target::BFormat(Layout::AmbiX1);
    job.output = dir.path().join("out.wav");

    let Err(Error::Invalid(issues)) = encode(&job) else { panic!("expected an invalid job") };

    assert_eq!(issues[0].message, "B-format ambiX 1st order (WAV) takes no video or head-locked audio");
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
fn layout_that_does_not_match_the_channel_count_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let job = job(dir.path(), foa, Layout::AmbiX2, h264(dir.path(), "64x32"));

    let Err(Error::Invalid(issues)) = encode(&job) else { panic!("expected an invalid job") };

    assert_eq!(issues[0].message, "spatial audio has 4 channels, B-format ambiX 2nd order expects 9");
    assert!(!job.output.exists());
}

#[test]
fn output_that_points_at_an_input_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let mut job = job(dir.path(), foa, Layout::AmbiX1, h264(dir.path(), "64x32"));
    job.output = job.spatial.with_extension("MOV");
    std::fs::copy(job.video.as_ref().unwrap(), &job.output).unwrap();
    job.video = Some(job.output.clone());

    let Err(Error::Invalid(issues)) = encode(&job) else { panic!("expected an invalid job") };

    assert_eq!(issues[0].message, "output would overwrite an input");
}

#[test]
fn output_whose_partial_file_is_an_input_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let mut job = job(dir.path(), foa, Layout::AmbiX1, h264(dir.path(), "64x32"));
    let take = dir.path().join("take.partial.mov");
    std::fs::rename(job.video.as_ref().unwrap(), &take).unwrap();
    job.video = Some(take.clone());
    job.output = dir.path().join("take.mov");

    let Err(Error::Invalid(issues)) = encode(&job) else { panic!("expected an invalid job") };

    assert_eq!(issues[0].message, "output would overwrite an input");
    assert!(take.exists());
}

#[test]
fn a_48_khz_ambix_input_reaches_the_mov_bit_for_bit() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let job = job(dir.path(), foa.clone(), Layout::AmbiX1, h264(dir.path(), "64x32"));

    encode(&job).unwrap();

    let s24 = |path: &Path| Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(path).args(["-map", "0:a", "-f", "s24le", "-"]).output().unwrap().stdout;
    assert!(s24(&job.output) == s24(&foa));
}

#[test]
fn cancelling_an_encode_that_ffmpeg_reads_from_the_file_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let job = job(dir.path(), foa, Layout::AmbiX1, h264(dir.path(), "64x32"));

    let result = spatial360_engine::encode(&job, &Ffmpeg, &Ffmpeg, &AtomicBool::new(true), |_| {});

    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(!job.output.exists() && !job.partial_output().exists());
}

#[test]
fn encoding_the_same_job_twice_gives_identical_files() {
    let dir = tempfile::tempdir().unwrap();
    let foa = tones(dir.path(), "foa.wav", &[200, 400, 800, 1600]);
    let mut job = job(dir.path(), foa, Layout::AmbiX1, h264(dir.path(), "64x32"));

    encode(&job).unwrap();
    let first = std::fs::read(&job.output).unwrap();
    job.output = dir.path().join("again.mov");
    encode(&job).unwrap();

    assert!(first == std::fs::read(&job.output).unwrap());
}

#[test]
fn dropped_files_are_placed_by_content_and_extras_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let spatial = tones(dir.path(), "forest.wav", &[100, 200, 300, 400]);
    let first_stereo = tones(dir.path(), "music.wav", &[500, 600]);
    let second_stereo = tones(dir.path(), "narration.wav", &[500, 600]);
    let five = tones(dir.path(), "mix.wav", &[100, 200, 300, 400, 500]);
    let notes = dir.path().join("notes.txt");
    std::fs::write(&notes, "take 3").unwrap();
    let video = h264(dir.path(), "64x32");

    let sorted = sort_inputs(&Ffmpeg, &[first_stereo.clone(), video.clone(), spatial.clone(), five.clone(), second_stereo.clone(), notes.clone()]);

    assert_eq!(sorted.placed, vec![(Role::Video, video), (Role::Spatial, spatial), (Role::HeadLocked, second_stereo)]);
    assert_eq!(
        sorted.unused,
        vec![
            (five, "5 channels (need 4, 9 or 16)".to_string()),
            (first_stereo, "only one stereo file can be head-locked".to_string()),
            (notes, "not an audio or video file".to_string()),
        ]
    );
}

#[test]
fn the_preview_streams_fuma_as_acn_with_head_locked_stereo_last() {
    let dir = tempfile::tempdir().unwrap();
    let spatial = tones(dir.path(), "fuma.wav", &[200, 300, 400, 500]);
    let head_locked = tones(dir.path(), "voice.wav", &[600, 700]);
    let mut converter = spatial360_engine::preview(&Ffmpeg, &spatial, Some(Layout::FuMa1), Some(&head_locked), 48_000).unwrap();
    let mut samples = Vec::new();
    while converter.next(&mut samples).unwrap() {}
    let channels: Vec<Vec<f32>> = (0..PREVIEW_CHANNELS).map(|c| samples.iter().skip(c).step_by(PREVIEW_CHANNELS).copied().collect()).collect();
    assert_eq!(dominant(&channels, &[200, 300, 400, 500, 600, 700]), [200, 400, 500, 300, 600, 700]);
}
