use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    YouTube,
    AmbiX,
    FuMa,
}

pub const TARGETS: [Target; 3] = [Target::YouTube, Target::AmbiX, Target::FuMa];

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Target::YouTube => "YouTube Video (ambiX 1st order)",
            Target::AmbiX => "B-format ambiX 1st order (WAV)",
            Target::FuMa => "B-format FuMa 1st order (WAV)",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Target::YouTube => "yt360-ambix-first",
            Target::AmbiX => "ambix-first",
            Target::FuMa => "fuma-first",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Target::YouTube => "mov",
            Target::AmbiX | Target::FuMa => "wav",
        }
    }

    /// Video, head-locked audio, stereo mode and initial view only exist for video targets.
    pub fn has_video(self) -> bool {
        self == Target::YouTube
    }

    /// ffmpeg `pan` filter turning first-order ambiX into this target's channel layout.
    pub(crate) fn output_pan(self) -> Option<&'static str> {
        match self {
            Target::YouTube | Target::AmbiX => None,
            Target::FuMa => Some("pan=4c|c0=0.707107*c0|c1=c3|c2=c1|c3=c2"),
        }
    }
}

impl FromStr for Target {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        TARGETS.into_iter().find(|t| t.id() == s).ok_or_else(|| {
            let ids: Vec<_> = TARGETS.iter().map(|t| t.id()).collect();
            format!("unknown output format {s:?} ({})", ids.join(", "))
        })
    }
}
