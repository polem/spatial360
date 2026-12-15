use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use spatial360_domain::{Media, Result, summary};

use crate::tools::tool;
use crate::{spawn_error, tool_error};

type Version = (PathBuf, u64, SystemTime);

/// The app re-validates on every setting change; files rarely change, so each version is probed once.
static PROBED: LazyLock<Mutex<HashMap<Version, Media>>> = LazyLock::new(Default::default);

/// Another ffprobe may read files differently, so a new tool folder starts from scratch.
pub(crate) fn forget_probes() {
    PROBED.lock().expect("probe cache poisoned").clear();
}

pub fn probe(path: &Path) -> Result<Media> {
    let version = std::fs::metadata(path).ok().and_then(|m| Some((path.to_path_buf(), m.len(), m.modified().ok()?)));
    if let Some(media) = version.as_ref().and_then(|v| PROBED.lock().expect("probe cache poisoned").get(v).cloned()) {
        return Ok(media);
    }
    let media = run_ffprobe(path)?;
    if let Some(version) = version {
        PROBED.lock().expect("probe cache poisoned").insert(version, media.clone());
    }
    Ok(media)
}

/// ffprobe arguments before the file name; `Media::from_json` reads their output.
pub const FFPROBE_ARGS: [&str; 6] =
    ["-v", "error", "-of", "json", "-show_entries", "stream=codec_type,channels,sample_rate,width,height,r_frame_rate,duration"];

fn run_ffprobe(path: &Path) -> Result<Media> {
    let out = tool("ffprobe").args(FFPROBE_ARGS).arg(path).output().map_err(|source| spawn_error("ffprobe", source))?;
    if !out.status.success() {
        return Err(tool_error("ffprobe", &out.stderr));
    }
    Media::from_json(&out.stdout)
}

pub fn describe(path: &Path) -> Result<String> {
    Ok(summary(&probe(path)?))
}
