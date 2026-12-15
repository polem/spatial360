//! Minimal ISO-BMFF / QuickTime box tree: enough to add spherical metadata to `moov`.

use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

use crate::spherical::{self, InitialView, StereoMode};
use crate::{Error, Result};

type Kind = [u8; 4];

enum Node {
    Leaf { kind: Kind, body: Vec<u8> },
    Container { kind: Kind, prefix: Vec<u8>, children: Vec<Node> },
}

const STSD_PATH: [&Kind; 4] = [b"mdia", b"minf", b"stbl", b"stsd"];

fn container_prefix(kind: &Kind) -> Option<usize> {
    match kind {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"sv3d" | b"proj" => Some(0),
        b"stsd" => Some(8),
        _ => None,
    }
}

fn malformed(kind: &Kind) -> Error {
    Error::MalformedBox(String::from_utf8_lossy(kind).into_owned())
}

/// Decodes a box header from `bytes`, given how many bytes remain in the enclosing space.
fn decode_header(bytes: &[u8], available: u64) -> Result<(Kind, u64, u64)> {
    let kind: Kind = bytes.get(4..8).ok_or_else(|| Error::MalformedBox("truncated".into()))?.try_into().unwrap();
    let (size, header) = match u32::from_be_bytes(bytes[..4].try_into().unwrap()) {
        0 => (available, 8),
        1 => (u64::from_be_bytes(bytes.get(8..16).ok_or_else(|| malformed(&kind))?.try_into().unwrap()), 16),
        n => (n as u64, 8),
    };
    if size < header || size > available {
        return Err(malformed(&kind));
    }
    Ok((kind, size, header))
}

fn write_box(kind: &Kind, out: &mut Vec<u8>, body: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend_from_slice(&[0; 8]);
    body(out);
    let size = out.len() - start;
    match u32::try_from(size) {
        Ok(size) => {
            out[start..start + 4].copy_from_slice(&size.to_be_bytes());
            out[start + 4..start + 8].copy_from_slice(kind);
        }
        Err(_) => {
            let header = [&1u32.to_be_bytes()[..], kind, &(size as u64 + 8).to_be_bytes()].concat();
            out.splice(start..start + 8, header);
        }
    }
}

pub(crate) fn frame(kind: &Kind, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 8);
    write_box(kind, &mut out, |o| o.extend_from_slice(body));
    out
}

fn parse(buf: &[u8]) -> Result<Vec<Node>> {
    let mut nodes = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let rest = &buf[pos..];
        let (kind, size, header) = decode_header(rest, rest.len() as u64)?;
        let body = &rest[header as usize..size as usize];
        nodes.push(match container_prefix(&kind) {
            Some(p) if body.len() >= p => Node::Container { kind, prefix: body[..p].to_vec(), children: parse(&body[p..])? },
            _ => Node::Leaf { kind, body: body.to_vec() },
        });
        pos += size as usize;
    }
    Ok(nodes)
}

fn serialize(node: &Node, out: &mut Vec<u8>) {
    match node {
        Node::Leaf { kind, body } => write_box(kind, out, |o| o.extend_from_slice(body)),
        Node::Container { kind, prefix, children } => write_box(kind, out, |o| {
            o.extend_from_slice(prefix);
            children.iter().for_each(|c| serialize(c, o));
        }),
    }
}

impl Node {
    fn kind(&self) -> &Kind {
        match self {
            Node::Leaf { kind, .. } | Node::Container { kind, .. } => kind,
        }
    }

    fn children(&self) -> &[Node] {
        match self {
            Node::Container { children, .. } => children,
            Node::Leaf { .. } => &[],
        }
    }

    fn body(&self) -> Option<&[u8]> {
        match self {
            Node::Leaf { body, .. } => Some(body),
            Node::Container { .. } => None,
        }
    }

    fn descend(&self, path: &[&Kind]) -> Option<&Node> {
        path.iter().try_fold(self, |node, kind| node.children().iter().find(|c| c.kind() == *kind))
    }

    fn descend_mut(&mut self, path: &[&Kind]) -> Option<&mut Node> {
        path.iter().try_fold(self, |node, kind| match node {
            Node::Container { children, .. } => children.iter_mut().find(|c| c.kind() == *kind),
            Node::Leaf { .. } => None,
        })
    }

    fn handler(&self) -> Option<Kind> {
        self.descend(&[b"mdia", b"hdlr"])?.body()?.get(8..12)?.try_into().ok()
    }

    fn sample_entry(&self) -> Option<&[u8]> {
        self.descend(&STSD_PATH)?.children().first()?.body()
    }

    fn sample_entry_mut(&mut self) -> Result<&mut Vec<u8>> {
        match self.descend_mut(&STSD_PATH) {
            Some(Node::Container { children, .. }) => match children.first_mut() {
                Some(Node::Leaf { body, .. }) => Ok(body),
                _ => Err(Error::MalformedBox("stsd".into())),
            },
            _ => Err(Error::MalformedBox("stsd".into())),
        }
    }
}

/// Clears the creation and modification times of `mvhd`, `tkhd` and `mdhd` below `node`, so the same
/// inputs give the same bytes whichever sink wrote the file and when.
fn zero_dates(node: &mut Node) {
    match node {
        Node::Leaf { kind, body } if [b"mvhd", b"tkhd", b"mdhd"].contains(&&*kind) => {
            let dates = match body.first() {
                Some(1) => 4..20,
                _ => 4..12,
            };
            if let Some(dates) = body.get_mut(dates) {
                dates.fill(0);
            }
        }
        Node::Leaf { .. } => {}
        Node::Container { children, .. } => children.iter_mut().for_each(zero_dates),
    }
}

/// Bytes of a sample entry body before its child boxes.
fn sample_entry_prefix(handler: &Kind, body: &[u8]) -> Option<usize> {
    match handler {
        b"vide" => Some(78),
        b"soun" => match u16::from_be_bytes(body.get(8..10)?.try_into().unwrap()) {
            0 => Some(28),
            1 => Some(44),
            2 => Some(64),
            _ => None,
        },
        _ => None,
    }
}

/// The child boxes of a sample entry body, without the 32-bit zero that ends those AVAssetWriter writes.
fn sample_entry_children(handler: &Kind, body: &[u8]) -> Option<Range<usize>> {
    let start = sample_entry_prefix(handler, body)?;
    let mut end = start;
    while let Some(size) = body.get(end..end + 4).map(|s| u32::from_be_bytes(s.try_into().unwrap()) as usize).filter(|s| *s >= 8) {
        end += size;
    }
    match body.get(end..) {
        Some([0, 0, 0, 0]) => Some(start..end),
        _ => Some(start..body.len()),
    }
}

fn add_children(handler: &Kind, entry: &mut Vec<u8>, boxes: Vec<u8>) {
    let at = sample_entry_children(handler, entry).map_or(entry.len(), |c| c.end);
    entry.splice(at..at, boxes);
}

struct TopBox {
    offset: u64,
    header: u64,
    size: u64,
}

fn find_moov(file: &mut (impl Read + Seek)) -> Result<TopBox> {
    let len = file.seek(SeekFrom::End(0))?;
    let mut pos = 0;
    while pos + 8 <= len {
        let mut h = [0u8; 16];
        let n = (len - pos).min(16) as usize;
        file.seek(SeekFrom::Start(pos))?;
        file.read_exact(&mut h[..n])?;
        let (kind, size, header) = decode_header(&h[..n], len - pos)?;
        if &kind == b"moov" {
            return Ok(TopBox { offset: pos, header, size });
        }
        pos += size;
    }
    Err(Error::MalformedBox("moov".into()))
}

fn read_moov(file: &mut (impl Read + Seek)) -> Result<(TopBox, Vec<Node>)> {
    let moov = find_moov(file)?;
    let mut body = vec![0u8; (moov.size - moov.header) as usize];
    file.seek(SeekFrom::Start(moov.offset + moov.header))?;
    file.read_exact(&mut body)?;
    let nodes = parse(&body)?;
    Ok((moov, nodes))
}

/// How to give a file its spatial metadata: cut it to `keep` bytes, write `free` over the 4 bytes at
/// `free_at`, then append `moov`. The new `moov` replaces the old one when it ends the file, otherwise
/// the old one becomes `free`. `mdat` never moves, so chunk offsets stay valid.
#[derive(Debug)]
pub struct Rewrite {
    pub keep: u64,
    pub free_at: Option<u64>,
    pub moov: Vec<u8>,
}

pub fn plan_injection(file: &mut (impl Read + Seek), stereo: StereoMode, view: InitialView, head_locked: bool) -> Result<Rewrite> {
    let (moov, mut tracks) = read_moov(file)?;
    tracks.iter_mut().for_each(zero_dates);

    let (mut video, mut audio) = (false, false);
    for trak in tracks.iter_mut().filter(|n| n.kind() == b"trak") {
        match trak.handler().as_ref() {
            Some(b"vide") if !video => {
                add_children(b"vide", trak.sample_entry_mut()?, [spherical::st3d(stereo), spherical::sv3d(view)].concat());
                if let Node::Container { children, .. } = trak {
                    children.push(Node::Leaf { kind: *b"uuid", body: spherical::uuid_v1_body(stereo, view) });
                }
                video = true;
            }
            Some(b"soun") if !audio => {
                add_children(b"soun", trak.sample_entry_mut()?, spherical::sa3d(head_locked));
                audio = true;
            }
            _ => {}
        }
    }
    if !(video && audio) {
        return Err(Error::Unsupported("file needs one video and one audio track".into()));
    }

    let mut bytes = Vec::new();
    serialize(&Node::Container { kind: *b"moov", prefix: Vec::new(), children: tracks }, &mut bytes);
    let len = file.seek(SeekFrom::End(0))?;
    Ok(match moov.offset + moov.size == len {
        true => Rewrite { keep: moov.offset, free_at: None, moov: bytes },
        false => Rewrite { keep: len, free_at: Some(moov.offset + 4), moov: bytes },
    })
}

#[derive(Debug, Default, PartialEq)]
pub struct Inspection {
    pub stereo: Option<StereoMode>,
    pub initial_view: Option<InitialView>,
    pub v1_uuid: bool,
    pub ambisonic_channels: Option<u32>,
    pub head_locked: bool,
}

pub fn inspect_from(file: &mut (impl Read + Seek)) -> Result<Inspection> {
    let (_, tracks) = read_moov(file)?;
    let mut found = Inspection::default();
    for trak in tracks.iter().filter(|n| n.kind() == b"trak") {
        let (Some(handler), Some(entry)) = (trak.handler(), trak.sample_entry()) else { continue };
        let Some(children) = sample_entry_children(&handler, entry).and_then(|c| entry.get(c)) else { continue };
        for child in parse(children)? {
            match (child.kind(), child.body()) {
                (b"st3d", Some(b)) => found.stereo = spherical::parse_st3d(b),
                (b"SA3D", Some(b)) => {
                    if let Some((channels, head_locked)) = spherical::parse_sa3d(b) {
                        found.ambisonic_channels = Some(channels);
                        found.head_locked = head_locked;
                    }
                }
                (b"sv3d", None) => {
                    found.initial_view = child.descend(&[b"proj", b"prhd"]).and_then(Node::body).and_then(spherical::parse_prhd)
                }
                _ => {}
            }
        }
        found.v1_uuid |= trak.descend(&[b"uuid"]).and_then(Node::body).is_some_and(|b| b.starts_with(&spherical::V1_UUID));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_zeroed_in_version_0_and_version_1_headers() {
        let mvhd_v1 = Node::Leaf { kind: *b"mvhd", body: [&[1, 0, 0, 0][..], &[0xaa; 16], &[0xbb; 4]].concat() };
        let tkhd_v0 = Node::Leaf { kind: *b"tkhd", body: [&[0, 0, 0, 3][..], &[0xaa; 8], &[0xbb; 4]].concat() };
        let mut moov = Node::Container { kind: *b"moov", prefix: Vec::new(), children: vec![mvhd_v1, tkhd_v0] };

        zero_dates(&mut moov);

        let bodies: Vec<_> = moov.children().iter().filter_map(Node::body).collect();
        assert_eq!(bodies[0], [&[1, 0, 0, 0][..], &[0; 16], &[0xbb; 4]].concat());
        assert_eq!(bodies[1], [&[0, 0, 0, 3][..], &[0; 8], &[0xbb; 4]].concat());
    }

    #[test]
    fn boxes_are_added_before_the_zero_that_ends_a_quicktime_sample_entry() {
        let pasp = frame(b"pasp", &[0, 0, 0, 1, 0, 0, 0, 1]);
        let mut entry = [&[7; 78][..], &pasp, &[0; 4]].concat();

        add_children(b"vide", &mut entry, frame(b"st3d", &[0; 5]));

        assert_eq!(entry, [&[7; 78][..], &pasp, &frame(b"st3d", &[0; 5]), &[0; 4]].concat());
    }

    #[test]
    fn a_last_box_ending_in_zeros_is_not_taken_for_the_terminator() {
        let btrt = frame(b"btrt", &[0; 12]);
        let mut entry = [&[7; 78][..], &btrt].concat();

        add_children(b"vide", &mut entry, frame(b"st3d", &[0; 5]));

        assert_eq!(entry, [&[7; 78][..], &btrt, &frame(b"st3d", &[0; 5])].concat());
    }
}
