//! Spherical Video V1/V2 and Spatial Audio box payloads (Google spatial-media RFCs).

use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StereoMode {
    Mono,
    TopBottom,
    LeftRight,
}

impl StereoMode {
    fn v2_code(self) -> u8 {
        match self {
            StereoMode::Mono => 0,
            StereoMode::TopBottom => 1,
            StereoMode::LeftRight => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            StereoMode::Mono => "mono",
            StereoMode::TopBottom => "top-bottom",
            StereoMode::LeftRight => "left-right",
        }
    }
}

impl FromStr for StereoMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "mono" => Ok(StereoMode::Mono),
            "top-bottom" => Ok(StereoMode::TopBottom),
            "left-right" => Ok(StereoMode::LeftRight),
            _ => Err(format!("unknown stereo mode {s:?} (mono, top-bottom, left-right)")),
        }
    }
}

/// Initial viewing direction in degrees.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InitialView {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

pub fn make_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&(8 + payload.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn full_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut body = vec![0u8; 4];
    body.extend_from_slice(payload);
    make_box(kind, &body)
}

fn fixed_16_16(degrees: f64) -> [u8; 4] {
    ((degrees * 65536.0).round() as i32).to_be_bytes()
}

pub fn st3d(mode: StereoMode) -> Vec<u8> {
    full_box(b"st3d", &[mode.v2_code()])
}

pub fn sv3d(view: InitialView) -> Vec<u8> {
    let svhd = full_box(b"svhd", b"Spatial360\0");
    let prhd = full_box(
        b"prhd",
        &[fixed_16_16(view.yaw), fixed_16_16(view.pitch), fixed_16_16(view.roll)].concat(),
    );
    let equi = full_box(b"equi", &[0u8; 16]);
    let proj = make_box(b"proj", &[prhd, equi].concat());
    make_box(b"sv3d", &[svhd, proj].concat())
}

/// First-order ambiX, ACN/SN3D; with head-locked stereo appended as channels 4 and 5.
pub fn sa3d(head_locked: bool) -> Vec<u8> {
    let channels: u32 = if head_locked { 6 } else { 4 };
    let mut p = vec![0u8, if head_locked { 0x80 } else { 0x00 }];
    p.extend_from_slice(&1u32.to_be_bytes());
    p.extend_from_slice(&[0, 0]);
    p.extend_from_slice(&channels.to_be_bytes());
    for c in 0..channels {
        p.extend_from_slice(&c.to_be_bytes());
    }
    make_box(b"SA3D", &p)
}

pub const V1_UUID: [u8; 16] = [
    0xff, 0xcc, 0x82, 0x63, 0xf8, 0x55, 0x4a, 0x93, 0x88, 0x14, 0x58, 0x7a, 0x02, 0x52, 0x1f, 0xdd,
];

pub fn uuid_v1(mode: StereoMode, view: InitialView) -> Vec<u8> {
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
    make_box(b"uuid", &[&V1_UUID[..], xml.as_bytes()].concat())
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
