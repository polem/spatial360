use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use spatial360_core::{Error, InitialView, Job, Layout, Severity, Stage, StereoMode, encode, inspect, probe};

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
        /// fuma, ambix1, ambix2, ambix3 (detected from the channel count when omitted)
        #[arg(long)]
        layout: Option<Layout>,
        #[arg(long)]
        head_locked: Option<PathBuf>,
        #[arg(long)]
        video: PathBuf,
        /// mono, top-bottom, left-right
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
            let layout = match layout {
                Some(l) => l,
                None => {
                    let channels = probe(&spatial)?.audio().and_then(|a| a.channels).unwrap_or(0);
                    Layout::detect(channels).with_context(|| format!("cannot guess a layout for {channels} channels, pass --layout"))?
                }
            };
            let job = Job { spatial, layout, head_locked, video, stereo, initial_view: InitialView { yaw, pitch, roll }, output };
            let report = match encode(&job, |p| {
                let label = match p.stage {
                    Stage::Probe => "probe",
                    Stage::Mux => "mux",
                    Stage::Inject => "inject",
                    Stage::Verify => "verify",
                };
                eprint!("\r{label:<7} {:>3.0} %", p.fraction * 100.0);
                let _ = std::io::stderr().flush();
            }) {
                Ok(r) => r,
                Err(Error::Invalid(issues)) => {
                    for i in issues {
                        eprintln!("{} {}", if i.severity == Severity::Error { "error:" } else { "warning:" }, i.message);
                    }
                    bail!("job is invalid");
                }
                Err(e) => return Err(e.into()),
            };
            eprintln!();
            for w in report.warnings {
                eprintln!("warning: {}", w.message);
            }
            println!("{} ({} → ambiX 1st order) {:?}", job.output.display(), layout.name(), report.inspection);
        }
        Command::Inspect { file } => println!("{:?}", inspect(&file)?),
    }
    Ok(())
}
