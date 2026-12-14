use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{OnceLock, RwLock};

static TOOL_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// GUI apps launched from the Finder or a desktop menu do not inherit the shell's PATH.
const USUAL_DIRS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// Folder holding ffmpeg and ffprobe, searched before every other location.
pub fn set_tool_dir(dir: Option<PathBuf>) {
    *TOOL_DIR.write().expect("tool dir lock poisoned") = dir;
    crate::probe::forget_probes();
}

fn file_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn exe_dir() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf())).clone()
}

/// Release builds that bundle ffmpeg ship it next to the executable.
pub fn tools_bundled() -> bool {
    exe_dir().is_some_and(|dir| dir.join(file_name("ffmpeg")).is_file())
}

/// The folder ffmpeg and ffprobe run from: the first of the configured folder, the executable's
/// folder, PATH and the usual install folders that holds both, so the pair always matches.
pub fn tool_dir() -> Option<PathBuf> {
    let configured = TOOL_DIR.read().expect("tool dir lock poisoned").clone();
    let path = std::env::var_os("PATH").unwrap_or_default();
    configured
        .into_iter()
        .chain(exe_dir())
        .chain(std::env::split_paths(&path))
        .chain(USUAL_DIRS.map(PathBuf::from))
        .find(|dir| ["ffmpeg", "ffprobe"].iter().all(|name| dir.join(file_name(name)).is_file()))
}

pub(crate) fn tool(name: &str) -> Command {
    let cmd = Command::new(tool_dir().map_or_else(|| Path::new(name).to_path_buf(), |dir| dir.join(file_name(name))));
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
