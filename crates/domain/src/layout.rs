use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};
use std::str::FromStr;

use crate::dsp::{ChannelMap, IDENTITY};

use crate::parse_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    AmbiX1,
    FuMa1,
    AmbiX2,
    FuMa2,
    AmbiX3,
}

pub const LAYOUTS: [Layout; 5] = [Layout::AmbiX1, Layout::FuMa1, Layout::AmbiX2, Layout::FuMa2, Layout::AmbiX3];

impl Layout {
    pub fn channels(self) -> u32 {
        match self {
            Layout::FuMa1 | Layout::AmbiX1 => 4,
            Layout::FuMa2 | Layout::AmbiX2 => 9,
            Layout::AmbiX3 => 16,
        }
    }

    /// The channel count is ambiguous between FuMa and ambiX; ambiX wins as the modern default.
    pub fn detect(channels: u32) -> Option<Layout> {
        [Layout::AmbiX1, Layout::AmbiX2, Layout::AmbiX3].into_iter().find(|l| l.channels() == channels)
    }

    /// First-order ambiX (ACN/SN3D) from this layout.
    pub(crate) fn foa_map(self) -> ChannelMap {
        match self {
            Layout::AmbiX1 | Layout::AmbiX2 | Layout::AmbiX3 => IDENTITY,
            // FuMa starts W X Y Z with W at -3 dB at every order; ACN order is W Y Z X.
            Layout::FuMa1 | Layout::FuMa2 => [(0, SQRT_2), (2, 1.0), (3, 1.0), (1, 1.0)],
        }
    }

    /// Inverse of `foa_map`: first-order ambiX to this layout's first four channels.
    pub(crate) fn foa_to_self_map(self) -> ChannelMap {
        match self {
            Layout::AmbiX1 | Layout::AmbiX2 | Layout::AmbiX3 => IDENTITY,
            Layout::FuMa1 | Layout::FuMa2 => [(0, FRAC_1_SQRT_2), (3, 1.0), (1, 1.0), (2, 1.0)],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Layout::AmbiX1 => "B-format ambiX 1st order",
            Layout::FuMa1 => "B-format FuMa 1st order",
            Layout::AmbiX2 => "B-format ambiX 2nd order",
            Layout::FuMa2 => "B-format FuMa 2nd order",
            Layout::AmbiX3 => "B-format ambiX 3rd order",
        }
    }

    /// The name without its `B-format ` prefix, for lists that are all B-format.
    pub fn short_name(self) -> &'static str {
        self.name().trim_start_matches("B-format ")
    }

    pub fn id(self) -> &'static str {
        match self {
            Layout::AmbiX1 => "ambix-first",
            Layout::FuMa1 => "fuma-first",
            Layout::AmbiX2 => "ambix-second",
            Layout::FuMa2 => "fuma-second",
            Layout::AmbiX3 => "ambix-third",
        }
    }
}

impl FromStr for Layout {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_id(&LAYOUTS, Layout::id, "spatial format", s)
    }
}
