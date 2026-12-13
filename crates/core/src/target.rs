use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::layout::Layout;
use crate::parse_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    YouTube,
    /// Audio-only first-order B-format WAV.
    BFormat(Layout),
}

pub const TARGETS: [Target; 3] = [Target::YouTube, Target::BFormat(Layout::AmbiX1), Target::BFormat(Layout::FuMa1)];

impl Target {
    pub fn name(self) -> String {
        match self {
            Target::YouTube => "YouTube Video (ambiX 1st order)".into(),
            Target::BFormat(layout) => format!("{} (WAV)", layout.name()),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Target::YouTube => "yt360-ambix-first",
            Target::BFormat(layout) => layout.id(),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Target::YouTube => "mov",
            Target::BFormat(_) => "wav",
        }
    }

    /// Video, head-locked audio, stereo mode and initial view only exist for video targets.
    pub fn has_video(self) -> bool {
        self == Target::YouTube
    }

    /// `<video>_360.mov`, `<spatial>_ambix.wav`, `<spatial>_fuma.wav`.
    pub fn default_output(self, spatial: &Path, video: Option<&Path>) -> Option<PathBuf> {
        let (source, suffix) = match self {
            Target::YouTube => (video?, "360"),
            Target::BFormat(layout) => (spatial, layout.id().split('-').next()?),
        };
        let stem = source.file_stem()?.to_string_lossy();
        Some(source.with_file_name(format!("{stem}_{suffix}.{}", self.extension())))
    }

    /// ffmpeg `pan` filter turning first-order ambiX into this target's channel layout.
    pub(crate) fn output_pan(self) -> Option<&'static str> {
        match self {
            Target::YouTube => None,
            Target::BFormat(layout) => layout.foa_to_self_pan(),
        }
    }
}

impl FromStr for Target {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_id(&TARGETS, Target::id, "output format", s)
    }
}
