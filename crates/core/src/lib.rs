mod encode;
mod isobmff;
mod layout;
mod probe;
mod spherical;
mod validate;

pub use encode::{Job, Progress, Stage, encode};
pub use isobmff::{Inspection, inspect};
pub use layout::Layout;
pub use probe::{Media, probe};
pub use spherical::{InitialView, StereoMode};
pub use validate::{Issue, Severity, validate};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("cannot run {tool}: {source}")]
    Spawn { tool: &'static str, source: std::io::Error },
    #[error("{tool} failed: {stderr}")]
    Tool { tool: &'static str, stderr: String },
    #[error("unreadable probe output: {0}")]
    Probe(#[from] serde_json::Error),
    #[error("malformed {0} box")]
    MalformedBox(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("job is invalid")]
    Invalid(Vec<Issue>),
}

pub type Result<T> = std::result::Result<T, Error>;
