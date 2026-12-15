use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use spatial360_domain::{InitialView, Job, Layout, StereoMode, Target};
use spatial360_engine::{encode, inspect};
use spatial360_ffmpeg::{Ffmpeg, set_tool_dir};

#[derive(Parser)]
#[command(version, about = "Package spatial audio for 360° video")]
struct Cli {
    /// Folder holding ffmpeg and ffprobe; searched before the bundled copy and PATH
    #[arg(long, global = true)]
    ffmpeg_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Convert spatial audio to first-order ambisonics, muxed and tagged with the video for video targets
    Encode {
        /// yt360-ambix-first, ambix-first or fuma-first
        #[arg(long, default_value = "yt360-ambix-first")]
        output_format: Target,
        #[arg(long)]
        spatial: PathBuf,
        /// ambix-first, fuma-first, ambix-second, fuma-second or ambix-third; detected from the channel count when omitted
        #[arg(long)]
        spatial_format: Option<Layout>,
        #[arg(long)]
        headlocked: Option<PathBuf>,
        #[arg(long)]
        video: Option<PathBuf>,
        /// mono, top-bottom or left-right
        #[arg(long, default_value = "mono")]
        video_layout: StereoMode,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        yaw: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        pitch: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        roll: f64,
        /// Named after the inputs when omitted (<video>_360.mov, <spatial>_ambix.wav…)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Print the spherical metadata found in a MOV/MP4
    Inspect { file: PathBuf },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    set_tool_dir(cli.ffmpeg_dir);
    match cli.command {
        Command::Encode { output_format, spatial, spatial_format, headlocked, video, video_layout, yaw, pitch, roll, output } => {
            let output = output
                .or_else(|| output_format.default_output(&spatial, video.as_deref()))
                .context("--output is required without --video")?;
            let job = Job {
                target: output_format,
                spatial,
                layout: spatial_format,
                head_locked: headlocked,
                video,
                stereo: video_layout,
                initial_view: InitialView { yaw, pitch, roll },
                output,
            };
            let result = encode(&job, &Ffmpeg, &Ffmpeg, &AtomicBool::new(false), |p| eprint!("\r{p:<12}"));
            eprintln!();
            let report = result?;
            report.warnings.iter().for_each(|w| eprintln!("{w}"));
            println!("{} ({} → {})", job.output.display(), report.layout.name(), job.target.name());
            if let Some(inspection) = report.inspection {
                println!("{inspection:?}");
            }
        }
        Command::Inspect { file } => println!("{:?}", inspect(&file)?),
    }
    Ok(())
}
