# Spatial360 — Specification

A native desktop encoder that packages spatial audio and 360° video into files
that 360 players accept (YouTube, VLC, generic MOV/MP4/MKV players).
Functional clone of the FB360 Spatial Workstation Encoder, in Rust with a GPUI
front-end. Own name and look; no third-party branding.

## 1. Goals

- Same job as the reference encoder: pick inputs, convert the audio layout to
  what the target needs, mux, tag, verify.
- Native single app on macOS (Apple Silicon) first, Linux second.
- Deterministic output: same inputs and settings → byte-identical file.

Non-goals (v1): rendering or monitoring spatial audio (binaural, meters,
loudness), video re-encoding, batch queue, Windows.

## 2. Inputs

| Slot | Required | Accepted |
|---|---|---|
| Spatial audio | yes | WAV / BWF / RF64, any rate (resampled to 48 kHz), 16/24-bit or 32f |
| Head-locked audio | no (video targets only) | Stereo WAV, any rate (resampled to 48 kHz) |
| Video | no (audio-only targets) | MOV / MP4: H.264, H.265, ProRes, DNxHR; equirectangular, mono / top-bottom / left-right |

### Spatial audio layouts and conversion

The layout is detected from the channel count (ambiX wins over FuMa) and can be
overridden. Names and CLI ids follow the FB360 Encoder (`ambix-first`,
`fuma-second`…).

| Input layout | Ch | To ambiX 1st order (FOA) |
|---|---|---|
| FuMa 1st order | 4 | reorder WXYZ → WYZX, W × √2 |
| ambiX 1st order (ACN/SN3D) | 4 | as is |
| ambiX 2nd order | 9 | keep ACN 0–3 |
| FuMa 2nd order | 9 | as FuMa 1st order on channels 0–3 |
| ambiX 3rd order | 16 | keep ACN 0–3 |
| Hybrid 8 ch (TBE) | 8 | matrix — pending M0 |

Validation:
- channel count matches layout; other rates are resampled, never rejected;
- audio vs video duration: warning above one video frame, error above 1 s;
- video codec vs container (see §3), stereo mode vs frame aspect.

## 3. Output targets (v1)

| Target | Container | Video | Audio | Metadata |
|---|---|---|---|---|
| YouTube — FOA | MOV or MP4 | copy | 4 ch PCM (default) or AAC | `st3d`, `sv3d`, `SA3D` |
| YouTube — FOA + head-locked | MOV | copy | 6 ch PCM | as above, `SA3D` head-locked |
| Spatial Matroska | MKV | copy | Opus, mapping family 2 (+ non-diegetic stereo) | `Projection`, `StereoMode` |
| Audio only | MKV | — | Opus, mapping family 2 | — |
| B-format ambiX / FuMa 1st order | WAV | — | 4 ch PCM | — |

Container rules:
- ProRes and DNxHR force MOV; MP4 is offered only for H.264/H.265.
- AAC only for 4 channels, and only after a channel-order round-trip test
  passes. A 6-channel AAC stream is read as 5.1, and the LFE channel gets
  band-limited.
- Video is never re-encoded.

Deferred until the M0 spike: the Meta 360 (hybrid 8+2) target, and Oculus
video plus its `.tbe` sidecar. `.tbe` is a proprietary format, `SA3D` cannot
describe it, and Meta ingest support is unverified.

## 4. Metadata

MP4 and MOV:
- **Video sample entry:** `st3d` (stereo mode) and
  `sv3d { svhd, proj { prhd, equi } }`. The initial view goes in `prhd` as
  yaw, pitch and roll in 16.16 degrees.
- **Audio sample entry:** `SA3D`: version 0, `ambisonic_type` 0 (periodic),
  order 1, ACN channel ordering, SN3D normalisation, channel map.
- **Head-locked:** `ambisonic_type | 0x80`, `num_channels` 6, the stereo
  pair last.
- **Legacy V1:** also write the `uuid` spherical XML box, for older players.

Matroska:
- Video: `Projection` (type 1, equirectangular; pose yaw, pitch, roll) and
  `StereoMode`.
- Audio: Opus channel mapping family 2 (RFC 8486).

Sign convention for yaw follows the Google spherical-video V2 RFC; the preview
reticle must move the same way. Verify against a YouTube upload.

## 5. User interface (GPUI)

One window, 600 wide, 720 tall on macOS and 800 on Windows and GNOME, whose rows
are taller (minimum 520×600, the form scrolls below that): a grouped form above a
fixed bottom bar. The flow follows the FB360 Encoder: the output format comes
first and decides what is shown; sections a target does not use collapse to one
line, their files kept.

- **Empty window:** the output format, then one line and Choose Files…; the
  form appears once a file is added.
- **Adding files:** the whole window is the drop target. Files are placed by
  content (`sort_inputs`): a video stream makes the video, 2 channels the
  head-locked stereo, 4, 9 or 16 the spatial audio; the last file per role wins.
  A dismissable notice names each file left out and why.
- **Cards:** Output format; Audio (spatial file, input layout, head-locked file
  for video targets); Video (file, layout, an "Initial view" row with a summary
  that opens the yaw / pitch / roll sliders); Save as (file name, folder and
  channel count, Change…/Browse…). "Automatic" layout shows what it detected and,
  when FuMa is possible, how to choose it.
- **ffmpeg missing:** a banner with Locate… above the form; File → Locate
  ffmpeg… changes the folder at any time.
- **Validation:** each issue carries the input it concerns (`Field`) and shows
  under that row; the bottom bar shows only a count.
- **Bottom bar:** status left, Encode right. While encoding: stage, progress and
  Cancel there, the form dimmed. When finished: the file, its size and "Show in
  Finder / File Explorer / Files"; a failure shows its message there.

Per-OS conventions (`Look`): one layout everywhere, native metrics and wording,
no imitated materials.

| | macOS | Windows 11 | GNOME |
|---|---|---|---|
| Chrome | transparent titlebar, traffic lights, centred title | OS titlebar | OS / compositor decorations |
| Text / caption | 13 / 11 px | 14 / 12 px | 15 / 13 px |
| Card radius, row height | 10, 40 | 6, 56 | 12, 56 |
| Accent (fixed; GPUI exposes no system accent) | #0068DA, dark #0A84FF | #005FB8 | #3584E4 |
| File button | Choose… | Browse… | Choose… |
| Shortcuts | ⌘O, ⌘⇧O, ⌘E, ⌘. and a File menu | Ctrl+O, Ctrl+Shift+O, Ctrl+E, Esc | same as Windows |

Light or dark follows the system. Not done: system accent colour, Dock /
taskbar progress, OS notifications, GNOME's Encode button in the headerbar
(needs client-side decorations).

Departures from FB360: head-locked stereo stays available for YouTube (6 ch
`SA3D`, which FB360 greyed out); no Focus (it only applies to the Meta 360
target, deferred to M0); no "From Pro Tools" (its transform is undocumented).

GPUI notes:
- Built in: external file drop (`ExternalPaths`), `prompt_for_paths` and
  `prompt_for_new_path`, keybindings, `canvas` painting, `img` with a
  `RenderImage` for the frame.
- Slider, text input and dropdown come from `gpui-component`.
- Pin the gpui revision.

## 6. Architecture

```
crates/
  core/   layouts, conversion, validation, job planning, MP4/MKV metadata writers
  cli/    thin binary over core (M1 deliverable, also used in tests)
  app/    GPUI views and state
```

- ffmpeg runs as a bundled sidecar process (`ffmpeg-sidecar`). Progress comes
  from `-progress pipe:1`.
- The audio conversion is an ffmpeg `pan` filter built by `core`.
- Injection: mux with `moov` at the end, then rewrite only `moov`. Chunk
  offsets do not move, so `stco`/`co64` need no patching.
- Determinism: `-fflags +bitexact`, `-map_metadata -1`, and a fixed creation
  time.
- No trait in front of ffmpeg yet: tests run the real binary on generated
  fixtures. Add one when a test needs a fake.
- Bundling ffmpeg means an LGPL build, licence notices in the app, and code
  signing and notarisation of the binary.

## 7. Verification

- Unit tests:
  - box writers against byte fixtures;
  - the conversion matrices on synthetic impulses, one per channel.
- Round-trip: encode, re-probe, then assert the boxes, the channel count and
  the channel order.
- CI: golden files parsed by Google's `spatialmedia`.
- Manual per release: upload to YouTube (unlisted) and check that the sound
  follows head rotation.

## 8. Milestones

0. **M0 — TBE spike (go/no-go):** obtain a reference encoder output and
   reverse its audio layout and boxes. The outcome decides M5.
1. **M1 — Core + CLI:** probe, validate, YouTube FOA (PCM in MOV), FuMa and
   HOA → FOA conversion, head-locked, metadata injection. Accepted when a
   YouTube upload plays spatially.
2. **M2 — GPUI shell:**
   - inputs, target picker, Encode with progress;
   - bundled, signed ffmpeg.
3. **M3 — All v1 targets:**
   - MP4 container for H.264/H.265;
   - done early: B-format ambiX/FuMa WAV outputs;
   - Matroska/Opus, audio-only;
   - AAC 4 ch.
4. **M4 — Preview:** single-eye frame, initial-view reticle, yaw/pitch/roll.
5. **M5 — Hybrid 8+2 targets:** only if M0 says go.

## 9. Open questions

- TBE decoding matrix and the Meta 360 MP4 audio layout (M0).
- Settled (ffmpeg 9.0): ffmpeg writes none of `st3d`, `sv3d`, `SA3D` from the
  CLI, and rejects ambisonic channel layouts in filters. We write all the
  boxes; ffprobe reads our `st3d`/`sv3d` back as side data.
- Linux external drag-and-drop in GPUI.
- V1 `InitialViewHeadingDegrees` sign vs V2 `pose_yaw` (counter-clockwise):
  the V1 RFC only shows a −180…180 diagram. We write V1 heading = V2 yaw
  until a player test says otherwise.
