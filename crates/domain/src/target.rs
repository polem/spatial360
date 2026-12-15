use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::dsp::{ChannelMap, IDENTITY};
use crate::layout::Layout;
use crate::ports::Container;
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

    /// A name the user typed, with this target's extension: it replaces a target extension and
    /// is appended to anything else, so `take.2` stays `take.2.mov`.
    pub fn output_for(self, chosen: &Path) -> PathBuf {
        let has_target_extension = chosen.extension().is_some_and(|e| TARGETS.iter().any(|t| e.eq_ignore_ascii_case(t.extension())));
        if has_target_extension {
            return chosen.with_extension(self.extension());
        }
        let mut path = chosen.as_os_str().to_owned();
        path.push(format!(".{}", self.extension()));
        path.into()
    }

    /// The written channels, e.g. `6 channels: 4 spatial + 2 head-locked`.
    pub fn channel_summary(self, head_locked: bool) -> String {
        match self {
            Target::BFormat(layout) => format!("{} channels", layout.channels()),
            Target::YouTube if head_locked => "6 channels: 4 spatial + 2 head-locked".into(),
            Target::YouTube => "4 channels".into(),
        }
    }

    /// This target's channels from first-order ambiX.
    pub(crate) fn output_map(self) -> ChannelMap {
        match self {
            Target::YouTube => IDENTITY,
            Target::BFormat(layout) => layout.foa_to_self_map(),
        }
    }

    pub fn container(self) -> Container {
        match self {
            Target::YouTube => Container::Mov,
            Target::BFormat(_) => Container::Wav,
        }
    }
}

impl FromStr for Target {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_id(&TARGETS, Target::id, "output format", s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_gets_the_target_extension_unless_it_has_its_own() {
        assert_eq!(Target::YouTube.output_for(Path::new("clip.wav")), Path::new("clip.mov"));
        assert_eq!(Target::YouTube.output_for(Path::new("take.2")), Path::new("take.2.mov"));
    }
}
