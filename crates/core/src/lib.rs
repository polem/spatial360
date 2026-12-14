mod encode;
mod isobmff;
mod layout;
mod probe;
mod spherical;
mod target;
mod validate;

pub use encode::{Check, Job, Progress, Report, check, encode};
pub use probe::describe;
pub use isobmff::{Inspection, inspect};
pub use layout::{LAYOUTS, Layout};
pub use spherical::{InitialView, STEREO_MODES, StereoMode};
pub use target::{TARGETS, Target};
pub use validate::{Issue, Severity};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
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
    #[error("job is invalid:\n{}", .0.iter().map(|i| format!("  {i}")).collect::<Vec<_>>().join("\n"))]
    Invalid(Vec<Issue>),
    #[error("cancelled")]
    Cancelled,
    #[error("output does not carry the expected metadata: {0}")]
    Verify(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Release builds ship ffmpeg and ffprobe next to the executable; otherwise they come from PATH.
fn tool(name: &str) -> std::process::Command {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let bundled = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(file)));
    let cmd = std::process::Command::new(bundled.filter(|path| path.is_file()).unwrap_or_else(|| name.into()));
    #[cfg(windows)]
    let cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = cmd;
        // CREATE_NO_WINDOW: the GUI app has no console, so each child would otherwise flash one.
        cmd.creation_flags(0x0800_0000);
        cmd
    };
    cmd
}

fn parse_id<T: Copy>(all: &[T], id: fn(T) -> &'static str, what: &str, s: &str) -> std::result::Result<T, String> {
    all.iter().copied().find(|v| id(*v) == s).ok_or_else(|| {
        let ids: Vec<_> = all.iter().map(|v| id(*v)).collect();
        format!("unknown {what} {s:?} ({})", ids.join(", "))
    })
}

fn tool_error(tool: &'static str, stderr: &[u8]) -> Error {
    Error::Tool { tool, stderr: String::from_utf8_lossy(stderr).trim().to_owned() }
}
