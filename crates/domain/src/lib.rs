mod binaural;
mod dsp;
mod encode;
mod isobmff;
mod layout;
mod ports;
mod probe;
mod sort;
mod spherical;
mod target;
mod validate;

pub use binaural::{Binaural, PREVIEW_CHANNELS};
pub use dsp::{Converter, pack_s24};
pub use ports::{AudioIn, AudioOut, BUILD, Backend, Container, Mux, Prefer, Sink, Source, has_extension};
pub use encode::{Check, Job, Progress, Report, SAMPLE_RATE, check_media, verify_media};
pub use isobmff::{Inspection, inspect_from, plan_injection};
pub use layout::{LAYOUTS, Layout};
pub use probe::{Media, Stream, summary};
pub use sort::{Role, Sorted, sort_probed};
pub use spherical::{InitialView, STEREO_MODES, StereoMode};
pub use target::{TARGETS, Target};
pub use validate::{Field, Issue, Severity};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0} not found: install ffmpeg or set the folder that holds ffmpeg and ffprobe")]
    ToolNotFound(&'static str),
    #[error("cannot run {tool}: {source}")]
    Spawn { tool: &'static str, source: std::io::Error },
    #[error("{tool} failed: {stderr}")]
    Tool { tool: &'static str, stderr: String },
    #[error("unreadable probe output: {0}")]
    Probe(String),
    #[error("malformed {0} box")]
    MalformedBox(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("job is invalid:\n{}", .0.iter().map(|i| format!("  {i}")).collect::<Vec<_>>().join("\n"))]
    Invalid(Vec<Issue>),
    #[error("cancelled")]
    Cancelled,
    #[error("output does not carry the expected metadata: {0}")]
    Verify(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A file size the way file managers show it: `25 MB`, `1.4 GB`.
pub fn format_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.0} MB", b as f64 / (1u64 << 20) as f64),
        b => format!("{} KB", b.div_ceil(1 << 10)),
    }
}

fn parse_id<T: Copy>(all: &[T], id: fn(T) -> &'static str, what: &str, s: &str) -> std::result::Result<T, String> {
    all.iter().copied().find(|v| id(*v) == s).ok_or_else(|| {
        let ids: Vec<_> = all.iter().map(|v| id(*v)).collect();
        format!("unknown {what} {s:?} ({})", ids.join(", "))
    })
}
