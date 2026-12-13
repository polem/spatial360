use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clap::{Parser, Subcommand};
use spatial360_core::{InitialView, Job, Layout, StereoMode, encode, inspect};

#[derive(Parser)]
#[command(version, about = "Package spatial audio and 360° video for YouTube")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Mux, convert to first-order ambiX and tag a 360 MOV
    Encode {
        #[arg(long)]
        spatial: PathBuf,
        /// Detected from the channel count when omitted
        #[arg(long)]
        layout: Option<Layout>,
        #[arg(long)]
        head_locked: Option<PathBuf>,
        #[arg(long)]
        video: PathBuf,
        #[arg(long, default_value = "mono")]
        stereo: StereoMode,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        yaw: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        pitch: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        roll: f64,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Print the spherical metadata found in a MOV/MP4
    Inspect { file: PathBuf },
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Encode { spatial, layout, head_locked, video, stereo, yaw, pitch, roll, output } => {
            let job = Job { spatial, layout, head_locked, video, stereo, initial_view: InitialView { yaw, pitch, roll }, output };
            let result = encode(&job, &AtomicBool::new(false), |p| eprint!("\r{p:<12}"));
            eprintln!();
            let report = result?;
            report.warnings.iter().for_each(|w| eprintln!("{w}"));
            println!("{} ({} → ambiX 1st order) {:?}", job.output.display(), report.layout.name(), report.inspection);
        }
        Command::Inspect { file } => println!("{:?}", inspect(&file)?),
    }
    Ok(())
}
