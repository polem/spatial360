//! Minimal ISO-BMFF / QuickTime box tree: enough to add spherical metadata to `moov`.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::spherical::{self, InitialView, StereoMode};
use crate::{Error, Result};

enum Node {
    Leaf { kind: [u8; 4], body: Vec<u8> },
    Container { kind: [u8; 4], prefix: Vec<u8>, children: Vec<Node> },
    Raw(Vec<u8>),
}

fn container_prefix(kind: &[u8; 4]) -> Option<usize> {
    match kind {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"sv3d" | b"proj" => Some(0),
        b"stsd" => Some(8),
        _ => None,
    }
}

fn fourcc(kind: &[u8; 4]) -> String {
    String::from_utf8_lossy(kind).into_owned()
}

fn parse(buf: &[u8]) -> Result<Vec<Node>> {
    let mut nodes = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let rest = &buf[pos..];
        if rest.len() < 8 {
            return Err(Error::MalformedBox("truncated".into()));
        }
        let kind: [u8; 4] = rest[4..8].try_into().unwrap();
        let (size, header) = match u32::from_be_bytes(rest[..4].try_into().unwrap()) {
            0 => (rest.len(), 8),
            1 if rest.len() >= 16 => (u64::from_be_bytes(rest[8..16].try_into().unwrap()) as usize, 16),
            1 => return Err(Error::MalformedBox(fourcc(&kind))),
            n => (n as usize, 8),
        };
        if size < header || size > rest.len() {
            return Err(Error::MalformedBox(fourcc(&kind)));
        }
        let body = &rest[header..size];
        nodes.push(match container_prefix(&kind) {
            Some(p) if body.len() >= p => Node::Container {
                kind,
                prefix: body[..p].to_vec(),
                children: parse(&body[p..])?,
            },
            _ => Node::Leaf { kind, body: body.to_vec() },
        });
        pos += size;
    }
    Ok(nodes)
}

fn serialize(node: &Node, out: &mut Vec<u8>) {
    let (kind, body) = match node {
        Node::Raw(bytes) => return out.extend_from_slice(bytes),
        Node::Leaf { kind, body } => (kind, body.clone()),
        Node::Container { kind, prefix, children } => {
            let mut body = prefix.clone();
            children.iter().for_each(|c| serialize(c, &mut body));
            (kind, body)
        }
    };
    if body.len() + 8 > u32::MAX as usize {
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(&(body.len() as u64 + 16).to_be_bytes());
    } else {
        out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
        out.extend_from_slice(kind);
    }
    out.extend_from_slice(&body);
}

impl Node {
    fn kind(&self) -> Option<&[u8; 4]> {
        match self {
            Node::Leaf { kind, .. } | Node::Container { kind, .. } => Some(kind),
            Node::Raw(_) => None,
        }
    }

    fn child(&self, kind: &[u8; 4]) -> Option<&Node> {
        match self {
            Node::Container { children, .. } => children.iter().find(|c| c.kind() == Some(kind)),
            _ => None,
        }
    }

    fn child_mut(&mut self, kind: &[u8; 4]) -> Option<&mut Node> {
        match self {
            Node::Container { children, .. } => children.iter_mut().find(|c| c.kind() == Some(kind)),
            _ => None,
        }
    }

    fn body(&self) -> Option<&[u8]> {
        match self {
            Node::Leaf { body, .. } => Some(body),
            _ => None,
        }
    }

    fn handler(&self) -> Option<[u8; 4]> {
        let hdlr = self.child(b"mdia")?.child(b"hdlr")?.body()?;
        hdlr.get(8..12)?.try_into().ok()
    }

    fn first_sample_entry(&self) -> Option<&Node> {
        match self.child(b"mdia")?.child(b"minf")?.child(b"stbl")?.child(b"stsd")? {
            Node::Container { children, .. } => children.first(),
            _ => None,
        }
    }

    fn first_sample_entry_body_mut(&mut self) -> Option<&mut Vec<u8>> {
        let stsd = self.child_mut(b"mdia")?.child_mut(b"minf")?.child_mut(b"stbl")?.child_mut(b"stsd")?;
        match stsd {
            Node::Container { children, .. } => match children.first_mut()? {
                Node::Leaf { body, .. } => Some(body),
                _ => None,
            },
            _ => None,
        }
    }

    fn push(&mut self, node: Node) {
        if let Node::Container { children, .. } = self {
            children.push(node);
        }
    }
}

/// Bytes of a sample entry before its child boxes.
fn sample_entry_prefix(handler: &[u8; 4], body: &[u8]) -> Result<usize> {
    match handler {
        b"vide" => Ok(78),
        b"soun" => match body.get(8..10).map(|v| u16::from_be_bytes([v[0], v[1]])) {
            Some(0) => Ok(28),
            Some(1) => Ok(44),
            Some(2) => Ok(64),
            _ => Err(Error::MalformedBox("sound sample entry".into())),
        },
        _ => Err(Error::Unsupported(format!("track handler {}", fourcc(handler)))),
    }
}

struct TopBox {
    kind: [u8; 4],
    offset: u64,
    header: u64,
    size: u64,
}

fn top_level(file: &mut File) -> Result<Vec<TopBox>> {
    let len = file.metadata()?.len();
    let mut boxes = Vec::new();
    let mut pos = 0;
    while pos + 8 <= len {
        file.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 8];
        file.read_exact(&mut h)?;
        let kind: [u8; 4] = h[4..8].try_into().unwrap();
        let (size, header) = match u32::from_be_bytes(h[..4].try_into().unwrap()) {
            0 => (len - pos, 8),
            1 => {
                let mut large = [0u8; 8];
                file.read_exact(&mut large)?;
                (u64::from_be_bytes(large), 16)
            }
            n => (n as u64, 8),
        };
        if size < header || pos + size > len {
            return Err(Error::MalformedBox(fourcc(&kind)));
        }
        boxes.push(TopBox { kind, offset: pos, header, size });
        pos += size;
    }
    Ok(boxes)
}

fn read_moov(file: &mut File) -> Result<(TopBox, Vec<Node>)> {
    let moov = top_level(file)?
        .into_iter()
        .find(|b| &b.kind == b"moov")
        .ok_or_else(|| Error::MalformedBox("moov".into()))?;
    let mut body = vec![0u8; (moov.size - moov.header) as usize];
    file.seek(SeekFrom::Start(moov.offset + moov.header))?;
    file.read_exact(&mut body)?;
    let nodes = parse(&body)?;
    Ok((moov, nodes))
}

/// Adds st3d/sv3d and the V1 uuid to the video track and SA3D to the audio track.
///
/// The new `moov` replaces the old one in place when it ends the file, otherwise the old one
/// becomes `free` and the new one is appended. `mdat` never moves, so chunk offsets stay valid.
pub fn inject(path: &Path, stereo: StereoMode, view: InitialView, head_locked: bool) -> Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let (moov, mut tracks) = read_moov(&mut file)?;

    let (mut video, mut audio) = (false, false);
    for trak in tracks.iter_mut().filter(|n| n.kind() == Some(b"trak")) {
        match trak.handler().as_ref() {
            Some(b"vide") if !video => {
                let entry = trak
                    .first_sample_entry_body_mut()
                    .ok_or_else(|| Error::MalformedBox("video stsd".into()))?;
                entry.extend(spherical::st3d(stereo));
                entry.extend(spherical::sv3d(view));
                trak.push(Node::Raw(spherical::uuid_v1(stereo, view)));
                video = true;
            }
            Some(b"soun") if !audio => {
                trak.first_sample_entry_body_mut()
                    .ok_or_else(|| Error::MalformedBox("audio stsd".into()))?
                    .extend(spherical::sa3d(head_locked));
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

    if moov.offset + moov.size == file.metadata()?.len() {
        file.set_len(moov.offset)?;
        file.seek(SeekFrom::Start(moov.offset))?;
    } else {
        file.seek(SeekFrom::Start(moov.offset + 4))?;
        file.write_all(b"free")?;
        file.seek(SeekFrom::End(0))?;
    }
    file.write_all(&bytes)?;
    Ok(())
}

#[derive(Debug, Default, PartialEq)]
pub struct Inspection {
    pub stereo: Option<StereoMode>,
    pub initial_view: Option<InitialView>,
    pub v1_uuid: bool,
    pub ambisonic_channels: Option<u32>,
    pub head_locked: bool,
}

fn fixed(bytes: &[u8]) -> f64 {
    i32::from_be_bytes(bytes.try_into().unwrap()) as f64 / 65536.0
}

pub fn inspect(path: &Path) -> Result<Inspection> {
    let (_, tracks) = read_moov(&mut File::open(path)?)?;
    let mut found = Inspection::default();
    for trak in tracks.iter().filter(|n| n.kind() == Some(b"trak")) {
        let (Some(handler), Some(entry)) = (trak.handler(), trak.first_sample_entry().and_then(Node::body))
        else {
            continue;
        };
        let children = match sample_entry_prefix(&handler, entry) {
            Ok(prefix) if prefix <= entry.len() => parse(&entry[prefix..])?,
            _ => continue,
        };
        for child in &children {
            match (child.kind(), child.body()) {
                (Some(b"st3d"), Some(b)) => {
                    found.stereo = match b.get(4) {
                        Some(0) => Some(StereoMode::Mono),
                        Some(1) => Some(StereoMode::TopBottom),
                        Some(2) => Some(StereoMode::LeftRight),
                        _ => None,
                    }
                }
                (Some(b"SA3D"), Some(b)) if b.len() >= 12 => {
                    found.head_locked = b[1] & 0x80 != 0;
                    found.ambisonic_channels = Some(u32::from_be_bytes(b[8..12].try_into().unwrap()));
                }
                _ => {}
            }
        }
        let prhd = children
            .iter()
            .find(|c| c.kind() == Some(b"sv3d"))
            .and_then(|s| s.child(b"proj"))
            .and_then(|p| p.child(b"prhd"))
            .and_then(Node::body);
        if let Some(b) = prhd.filter(|b| b.len() >= 16) {
            found.initial_view = Some(InitialView { yaw: fixed(&b[4..8]), pitch: fixed(&b[8..12]), roll: fixed(&b[12..16]) });
        }
        found.v1_uuid |= trak
            .child(b"uuid")
            .and_then(Node::body)
            .is_some_and(|b| b.starts_with(&spherical::V1_UUID));
    }
    Ok(found)
}
