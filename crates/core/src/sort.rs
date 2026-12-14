use std::path::PathBuf;

use crate::Layout;
use crate::probe::{Media, probe};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Spatial,
    HeadLocked,
    Video,
}

impl Role {
    fn noun(self) -> &'static str {
        match self {
            Role::Spatial => "spatial audio file",
            Role::HeadLocked => "stereo file can be head-locked",
            Role::Video => "video",
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Sorted {
    pub placed: Vec<(Role, PathBuf)>,
    /// Each file left out, with the reason in a few words.
    pub unused: Vec<(PathBuf, String)>,
}

/// Places dropped files by content: a video stream makes a video, 2 channels head-locked stereo,
/// 4, 9 or 16 channels spatial audio. The last file for a role wins.
pub fn sort_inputs(paths: &[PathBuf]) -> Sorted {
    sort_probed(paths.iter().map(|path| (path.clone(), probe(path).ok())))
}

/// `sort_inputs` for files already probed; `None` stands for a file ffprobe could not read.
pub fn sort_probed(files: impl IntoIterator<Item = (PathBuf, Option<Media>)>) -> Sorted {
    let mut sorted = Sorted::default();
    for (path, media) in files {
        let role = match media {
            None => Err("not an audio or video file".to_string()),
            Some(media) if media.video().is_some() => Ok(Role::Video),
            Some(media) => match media.audio().and_then(|a| a.channels) {
                Some(2) => Ok(Role::HeadLocked),
                Some(n) if Layout::detect(n).is_some() => Ok(Role::Spatial),
                Some(n) => Err(format!("{n} channels (need 4, 9 or 16)")),
                None => Err("no audio or video".to_string()),
            },
        };
        match role {
            Ok(role) => {
                if let Some(i) = sorted.placed.iter().position(|(r, _)| *r == role) {
                    let (_, earlier) = sorted.placed.remove(i);
                    sorted.unused.push((earlier, format!("only one {}", role.noun())));
                }
                sorted.placed.push((role, path));
            }
            Err(reason) => sorted.unused.push((path, reason)),
        }
    }
    sorted
}
