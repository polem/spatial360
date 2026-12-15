//! Source and sink over the ffmpeg and ffprobe processes.

mod encode;
mod probe;
mod tools;

use std::path::PathBuf;

use spatial360_domain::{Error, Sorted, sort_probed};

pub use encode::{check, encode, ffmpeg_args, inject, inspect, preview};
pub use probe::{FFPROBE_ARGS, describe, media_from_json, probe};
pub use tools::{set_tool_dir, tool_dir, tools_bundled};

/// Places dropped files by content; see `sort_probed`.
pub fn sort_inputs(paths: &[PathBuf]) -> Sorted {
    sort_probed(paths.iter().map(|path| (path.clone(), probe(path).ok())))
}

fn spawn_error(tool: &'static str, source: std::io::Error) -> Error {
    match source.kind() {
        std::io::ErrorKind::NotFound => Error::ToolNotFound(tool),
        _ => Error::Spawn { tool, source },
    }
}

fn tool_error(tool: &'static str, stderr: &[u8]) -> Error {
    Error::Tool { tool, stderr: String::from_utf8_lossy(stderr).trim().to_owned() }
}
