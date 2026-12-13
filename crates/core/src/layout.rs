use std::str::FromStr;

use crate::{Error, Result};

/// Channel layout of the spatial audio input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    FuMa1,
    AmbiX1,
    AmbiX2,
    AmbiX3,
    Tbe,
}

impl Layout {
    pub fn channels(self) -> u32 {
        match self {
            Layout::FuMa1 | Layout::AmbiX1 => 4,
            Layout::AmbiX2 => 9,
            Layout::AmbiX3 => 16,
            Layout::Tbe => 8,
        }
    }

    /// Four channels is ambiguous between FuMa and ambiX; ambiX wins as it is the modern default.
    pub fn detect(channels: u32) -> Option<Layout> {
        match channels {
            4 => Some(Layout::AmbiX1),
            9 => Some(Layout::AmbiX2),
            16 => Some(Layout::AmbiX3),
            8 => Some(Layout::Tbe),
            _ => None,
        }
    }

    /// ffmpeg `pan` filter turning this layout into first-order ambiX (ACN/SN3D).
    pub fn foa_pan(self) -> Result<&'static str> {
        match self {
            Layout::AmbiX1 | Layout::AmbiX2 | Layout::AmbiX3 => {
                Ok("pan=4c|c0=c0|c1=c1|c2=c2|c3=c3")
            }
            // FuMa is W X Y Z with W at -3 dB; ACN order is W Y Z X.
            Layout::FuMa1 => Ok("pan=4c|c0=1.414214*c0|c1=c2|c2=c3|c3=c1"),
            Layout::Tbe => Err(Error::Unsupported(
                "hybrid TBE input needs the M0 decoding matrix".into(),
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Layout::FuMa1 => "FuMa 1st order",
            Layout::AmbiX1 => "ambiX 1st order",
            Layout::AmbiX2 => "ambiX 2nd order",
            Layout::AmbiX3 => "ambiX 3rd order",
            Layout::Tbe => "hybrid TBE",
        }
    }
}

impl FromStr for Layout {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "fuma" => Ok(Layout::FuMa1),
            "ambix1" => Ok(Layout::AmbiX1),
            "ambix2" => Ok(Layout::AmbiX2),
            "ambix3" => Ok(Layout::AmbiX3),
            "tbe" => Ok(Layout::Tbe),
            _ => Err(format!("unknown layout {s:?} (fuma, ambix1, ambix2, ambix3, tbe)")),
        }
    }
}
