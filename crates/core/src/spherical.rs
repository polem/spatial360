//! Spherical Video V1/V2 and Spatial Audio payloads (Google spatial-media RFCs).

use std::str::FromStr;

use crate::isobmff::frame;
use crate::parse_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StereoMode {
    Mono = 0,
    TopBottom = 1,
    LeftRight = 2,
}

pub const STEREO_MODES: [StereoMode; 3] = [StereoMode::Mono, StereoMode::TopBottom, StereoMode::LeftRight];

impl StereoMode {
    fn from_code(code: u8) -> Option<Self> {
        STEREO_MODES.into_iter().find(|m| *m as u8 == code)
    }

    pub fn name(self) -> &'static str {
        match self {
            StereoMode::Mono => "mono",
            StereoMode::TopBottom => "top-bottom",
            StereoMode::LeftRight => "left-right",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StereoMode::Mono => "Monoscopic",
            StereoMode::TopBottom => "Top-Bottom Stereoscopic",
            StereoMode::LeftRight => "Left-Right Stereoscopic",
        }
    }

    /// Width over height of a full equirectangular frame.
    pub(crate) fn aspect(self) -> f64 {
        match self {
            StereoMode::Mono => 2.0,
            StereoMode::TopBottom => 1.0,
            StereoMode::LeftRight => 4.0,
        }
    }
}

impl FromStr for StereoMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_id(&STEREO_MODES, StereoMode::name, "video layout", s)
    }
}

/// Degrees.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InitialView {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

impl InitialView {
    /// `Straight ahead`, or the angles that are not 0, e.g. `Yaw 30°, roll -5°`.
    pub fn summary(self) -> String {
        let parts: Vec<String> = [("yaw", self.yaw), ("pitch", self.pitch), ("roll", self.roll)]
            .into_iter()
            .filter(|(_, angle)| angle.round() != 0.0)
            .map(|(name, angle)| format!("{name} {angle:.0}°"))
            .collect();
        let text = parts.join(", ");
        let mut chars = text.chars();
        chars.next().map_or_else(|| "Straight ahead".into(), |first| first.to_uppercase().chain(chars).collect())
    }
}

fn full_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    frame(kind, &[&[0u8; 4][..], payload].concat())
}

fn to_fixed(degrees: f64) -> [u8; 4] {
    ((degrees * 65536.0).round() as i32).to_be_bytes()
}

fn from_fixed(bytes: &[u8]) -> f64 {
    i32::from_be_bytes(bytes.try_into().unwrap()) as f64 / 65536.0
}

pub fn st3d(mode: StereoMode) -> Vec<u8> {
    full_box(b"st3d", &[mode as u8])
}

pub fn sv3d(view: InitialView) -> Vec<u8> {
    let svhd = full_box(b"svhd", b"Spatial360\0");
    let prhd = full_box(b"prhd", &[to_fixed(view.yaw), to_fixed(view.pitch), to_fixed(view.roll)].concat());
    let equi = full_box(b"equi", &[0u8; 16]);
    let proj = frame(b"proj", &[prhd, equi].concat());
    frame(b"sv3d", &[svhd, proj].concat())
}

/// First-order ambiX, ACN/SN3D; head-locked stereo, when present, is channels 4 and 5.
pub fn sa3d(head_locked: bool) -> Vec<u8> {
    let channels: u32 = if head_locked { 6 } else { 4 };
    let mut p = vec![0u8, if head_locked { 0x80 } else { 0x00 }];
    p.extend_from_slice(&1u32.to_be_bytes());
    p.extend_from_slice(&[0, 0]);
    p.extend_from_slice(&channels.to_be_bytes());
    (0..channels).for_each(|c| p.extend_from_slice(&c.to_be_bytes()));
    frame(b"SA3D", &p)
}

pub const V1_UUID: [u8; 16] = [
    0xff, 0xcc, 0x82, 0x63, 0xf8, 0x55, 0x4a, 0x93, 0x88, 0x14, 0x58, 0x7a, 0x02, 0x52, 0x1f, 0xdd,
];

/// Body of the V1 `uuid` box: the UUID followed by the RDF/XML.
pub fn uuid_v1_body(mode: StereoMode, view: InitialView) -> Vec<u8> {
    let xml = format!(
        "<?xml version=\"1.0\"?><rdf:SphericalVideo \
xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" \
xmlns:GSpherical=\"http://ns.google.com/videos/1.0/spherical/\">\
<GSpherical:Spherical>true</GSpherical:Spherical>\
<GSpherical:Stitched>true</GSpherical:Stitched>\
<GSpherical:StitchingSoftware>Spatial360</GSpherical:StitchingSoftware>\
<GSpherical:ProjectionType>equirectangular</GSpherical:ProjectionType>\
<GSpherical:StereoMode>{}</GSpherical:StereoMode>\
<GSpherical:InitialViewHeadingDegrees>{}</GSpherical:InitialViewHeadingDegrees>\
<GSpherical:InitialViewPitchDegrees>{}</GSpherical:InitialViewPitchDegrees>\
<GSpherical:InitialViewRollDegrees>{}</GSpherical:InitialViewRollDegrees>\
</rdf:SphericalVideo>",
        mode.name(),
        view.yaw.round() as i32,
        view.pitch.round() as i32,
        view.roll.round() as i32,
    );
    [&V1_UUID[..], xml.as_bytes()].concat()
}

pub fn parse_st3d(body: &[u8]) -> Option<StereoMode> {
    StereoMode::from_code(*body.get(4)?)
}

pub fn parse_prhd(body: &[u8]) -> Option<InitialView> {
    let b = body.get(4..16)?;
    Some(InitialView { yaw: from_fixed(&b[0..4]), pitch: from_fixed(&b[4..8]), roll: from_fixed(&b[8..12]) })
}

/// Channel count and head-locked flag.
pub fn parse_sa3d(body: &[u8]) -> Option<(u32, bool)> {
    let channels = u32::from_be_bytes(body.get(8..12)?.try_into().unwrap());
    Some((channels, body[1] & 0x80 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sa3d_with_head_locked_flags_the_type_and_maps_six_channels() {
        let expected: Vec<u8> = [
            &[0, 0, 0, 44][..],
            b"SA3D",
            &[0, 0x80],
            &[0, 0, 0, 1],
            &[0, 0],
            &[0, 0, 0, 6],
            &[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 5],
        ]
        .concat();

        assert_eq!(sa3d(true), expected);
    }

    #[test]
    fn initial_view_is_written_as_16_16_fixed_point_degrees() {
        let boxed = sv3d(InitialView { yaw: 90.0, pitch: -10.5, roll: 0.0 });

        let prhd = boxed.windows(4).position(|w| w == b"prhd").unwrap() + 8;
        assert_eq!(&boxed[prhd..prhd + 12], &[0, 0x5a, 0, 0, 0xff, 0xf5, 0x80, 0, 0, 0, 0, 0]);
    }
}
