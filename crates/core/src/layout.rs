use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    FuMa1,
    AmbiX1,
    AmbiX2,
    AmbiX3,
}

impl Layout {
    pub fn channels(self) -> u32 {
        match self {
            Layout::FuMa1 | Layout::AmbiX1 => 4,
            Layout::AmbiX2 => 9,
            Layout::AmbiX3 => 16,
        }
    }

    /// Four channels is ambiguous between FuMa and ambiX; ambiX wins as the modern default.
    pub fn detect(channels: u32) -> Option<Layout> {
        [Layout::AmbiX1, Layout::AmbiX2, Layout::AmbiX3].into_iter().find(|l| l.channels() == channels)
    }

    /// ffmpeg `pan` filter producing first-order ambiX (ACN/SN3D).
    pub(crate) fn foa_pan(self) -> &'static str {
        match self {
            Layout::AmbiX1 | Layout::AmbiX2 | Layout::AmbiX3 => "pan=4c|c0=c0|c1=c1|c2=c2|c3=c3",
            // FuMa is W X Y Z with W at -3 dB; ACN order is W Y Z X.
            Layout::FuMa1 => "pan=4c|c0=1.414214*c0|c1=c2|c2=c3|c3=c1",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Layout::FuMa1 => "FuMa 1st order",
            Layout::AmbiX1 => "ambiX 1st order",
            Layout::AmbiX2 => "ambiX 2nd order",
            Layout::AmbiX3 => "ambiX 3rd order",
        }
    }
}

impl FromStr for Layout {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "fuma" => Ok(Layout::FuMa1),
            "ambix1" => Ok(Layout::AmbiX1),
            "ambix2" => Ok(Layout::AmbiX2),
            "ambix3" => Ok(Layout::AmbiX3),
            _ => Err(format!("unknown layout {s:?} (fuma, ambix1, ambix2, ambix3)")),
        }
    }
}
