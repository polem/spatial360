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

One window, one scrolling column, 640×900 (minimum 560×600), laid out like the
FB360 Encoder: stacked sections, each with an uppercase header band and an accent
rule, and rows with the label on the left and the control on the right. The
output format is chosen first and decides which sections are active; sections a
target does not use are dimmed and ignored, their files kept. No FB360 logo or
wordmark.

- **Output format:** format picker.
- **Spatial audio:** format picker, file row.
- **Head-locked stereo (optional):** file row, video targets only.
- **Video:** video layout picker (Monoscopic / Top-Bottom / Left-Right
  Stereoscopic), file row, initial yaw / pitch / roll sliders. M4 adds a static
  single-eye frame with an initial-view reticle.
- **Output:** save path, named after the inputs (`<video>_360.mov`,
  `<spatial>_ambix.wav`…) until Choose… sets one; conversion line (input layout
  → target, head-locked, resampling).

A file row is a drop field ("Drop or load wav file") with Load, and ✕ once set,
plus a format summary under it.

Departures from FB360: head-locked stereo stays available for YouTube (6 ch
`SA3D`, which FB360 greyed out); no Focus (it only applies to the Meta 360
target, deferred to M0); no "From Pro Tools" (its transform is undocumented).
- **Footer:** validation messages, then a full-width Encode button.
- **While encoding:** the window shows the encoding view. Stages are probe →
  convert audio → mux → inject metadata → verify, with a progress bar, ETA,
  a log, and Cancel.

Keyboard: ⌘O open, ⌘E encode, ⌘. cancel.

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
