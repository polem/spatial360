# Spatial360 — Specification

A native desktop encoder that packages spatial audio and 360° video into files
that 360 players accept (YouTube, VLC, generic MOV/MP4/MKV players).
Functional clone of the FB360 Spatial Workstation Encoder, in Rust with a GPUI
front-end. Own name and look; no third-party branding.

## 1. Goals

- Same job as the reference encoder: pick inputs, convert the audio layout to
  what the target needs, mux, tag, verify.
- Native app on macOS (Apple Silicon), Windows 11 and Linux, plus a web demo
  that carries what ffmpeg.wasm can do.
- Deterministic output: same inputs, settings, build and OS → byte-identical
  file. Native encoders may change bytes across OS versions.

Non-goals: meters and loudness, video re-encoding.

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

Hexagonal: a pure domain, two ports, and adapters picked per job.

```
crates/
  domain/            layouts, audio DSP, validation, job planning, metadata boxes;
                     no files, processes or threads (clippy's disallowed lists)
  engine/            the encode use case over a Source and a Sink: probe, validate,
                     convert, write, inject, verify
  adapters/wav/      Source and Sink for WAV, BWF and RF64, in process
  adapters/ffmpeg/   Source and Sink over the ffmpeg and ffprobe processes
  adapters/avf/      Source and Sink over AVFoundation (macOS), built as a dylib
  adapters/avf-loader/  opens that dylib the first time AVFoundation is needed
  cli/ app/ web/     wire the adapters to the domain
```

- **Ports:** `Source` probes an input and decodes its audio to f32 (a video
  frame for the preview comes with M4). `Sink` takes 48 kHz 24-bit PCM and
  writes the codec and container, with the video copied as is. Audio streams
  through both in chunks, so long HOA recordings never sit in memory.
- **Domain:** converts the layout, reduces HOA to FOA, rotates the sound field
  and resamples to 48 kHz (`rubato`) on f32 buffers, so a `Sink` only gets
  ambiX PCM. A sink that resamples itself (ffmpeg's `aresample`) gets the
  input rate instead, and a 48 kHz ambiX input that needs no conversion goes
  to the sink as a file, copied when it is already 24-bit. Box injection stays
  in the domain and is the same for every `Sink`.
- **No extra process:** WAV inputs are read and WAV outputs written in
  process, so an encode never decodes in one process and muxes in another:
  a MOV runs one ffmpeg (none with AVFoundation), a WAV target none, or one
  ffmpeg that resamples it when the input is not at 48 kHz. Only a spatial or
  head-locked input that is not WAV is decoded by ffmpeg.
- **Choice:** each adapter declares the jobs it can do (`Source::supports` by
  path, `Sink::supports` by `Mux`), decided before running; the backend is
  `Prefer(Wav, Prefer(ffmpeg, native))`, ffmpeg first because it muxes and
  resamples in the one process it already runs: the first adapter that covers the job
  runs it, and a source that claims a file it then cannot open falls back to
  the next. The CLI's `--backend auto|ffmpeg|native` picks what follows `Wav`
  for debugging. The web app reads WAV bytes in wasm (ffmpeg.wasm converts
  other formats), converts a second at a time, writes a WAV target itself and
  runs ffmpeg.wasm once to mux a MOV; it holds each input whole, so very long
  HOA files can exhaust the tab's memory.
- **Per OS:** ffmpeg everywhere. On macOS, AVFoundation probes and decodes
  `.wav`, `.aif(f)`, `.caf`, `.mov`, `.mp4`, `.m4v`, `.m4a` (not `.wave`,
  `.bwf`, `.rf64`: AVURLAsset picks the format by extension and finds no track),
  and muxes 4 or 6 ch PCM into MOV over an H.264, HEVC or ProRes video from a
  `.mov`/`.mp4`/`.m4v` (§9); preview frames (not DNxHR) come with M4. ffmpeg keeps AAC
  (Apple's encoder only labels 4 channels as quad), MP4, Matroska and whatever
  AVFoundation cannot open. Three DMGs: with ffmpeg; `-no-ffmpeg`, which needs
  the system's ffmpeg; `-avfoundation`, which runs on AVFoundation without
  ffmpeg, slower for a MOV that ffmpeg would copy or resample while muxing. AVFoundation lives in
  `libspatial360_avf.dylib` (next to the binary, or in `Contents/Frameworks`),
  opened only when ffmpeg is missing or cannot read a file: linking the
  frameworks costs every launch about 0.6 MB even when ffmpeg does the work. Windows and Linux stay on ffmpeg only: Media Foundation has no
  4-channel AAC, no MOV sink and caps HEVC decoding at 4096×2304; Linux has no
  media API besides GStreamer, which adds nothing over ffmpeg.
- Progress counts the frames written; cancelling drops the sink, which stops
  its process.
- Injection: mux with `moov` at the end, then rewrite only `moov`. Chunk
  offsets do not move, so `stco`/`co64` need no patching.
- Determinism: `-fflags +bitexact`, `-map_metadata -1`, and `plan_injection`
  zeroes the `mvhd`/`tkhd`/`mdhd` dates for every sink.
- Tests run the real adapters on generated fixtures.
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

Next, in order, one release each:

1. **Yaw sign:** `scripts/yaw-test.sh` builds a labelled equirectangular clip
   with a click at ambiX +90°, encoded at yaw 0 and 90, for an unlisted
   YouTube upload. Not run yet: the sign stays unverified on a real player.
2. **macOS spike:** AVAssetWriter passthrough with HOA-tagged PCM (byte-exact
   channels, `moov` placement against `plan_injection`), 4-channel AAC, frames
   from ProRes, 8K HEVC and DNxHR, 16-channel and RF64 WAV. Decides the scope
   of `adapters/avf`.
3. **Hexagonal refactor** (§6).
4. **Preview (M4):** one frame from the middle of the video with two markers:
   the initial view, and the listening direction from the headphone preview.
5. **Microphone orientation:** a yaw that rotates the sound field in the
   output, heard in the headphone preview.
6. **AAC 4 ch:** "Audio codec: PCM / AAC" at a fixed 512 kb/s, disabled with
   head-locked audio; offered only once the channel-order round trip passes.
7. **Containers:** "Container: MOV / MP4" for YouTube with H.264/H.265; a
   Spatial Matroska (Opus) output format and its audio-only variant.
8. **Queue:** "Add to queue" freezes the current form; jobs run in order.
9. **Native touches:** Dock and taskbar progress; a notification when the
   window is not focused.

## 9. Open questions

- TBE decoding matrix and the Meta 360 MP4 audio layout (M0).
- Settled (ffmpeg 9.0): ffmpeg writes none of `st3d`, `sv3d`, `SA3D` from the
  CLI, and rejects ambisonic channel layouts in filters. We write all the
  boxes; ffprobe reads our `st3d`/`sv3d` back as side data.
- Linux external drag-and-drop in GPUI.
- V1 `InitialViewHeadingDegrees` sign vs V2 `pose_yaw` (counter-clockwise):
  the V1 RFC only shows a −180…180 diagram. We write V1 heading = V2 yaw
  until a player test says otherwise. The YouTube check reads V2 when both are
  present, so it settles the V2 sign only; V1 stays unverified.
- AVFoundation spike (macOS 26.7; builds against a macOS 12 target, runtime on
  12 untested):

  | Job | Result |
  |---|---|
  | AVAssetWriter MOV: 4/6 ch 24-bit LPCM (`HOA_ACN_SN3D\|4`, `DiscreteInOrder\|6`) with H.264, HEVC or ProRes passthrough | Works: PCM and video packets byte-identical to the ffmpeg sink; `moov` last by default. A video sample entry may end with a 32-bit zero terminator (seen with ffmpeg-made MP4 sources): `plan_injection` adds its boxes before it |
  | Dates | `mvhd`/`tkhd`/`mdhd` creation and modification times change each second; no API to set them. Once `plan_injection` zeroes them, two encodes are byte-identical; the container bytes differ from ffmpeg's |
  | 4 ch AAC (AudioToolbox) | Encoder offers no HOA or discrete layout, only quad; with a quad label order survives and 512 kb/s needs constant-bitrate mode |
  | Frame (AVAssetImageGenerator) | ProRes and 8K HEVC work, colour-managed; DNxHR fails |
  | 16 ch and RF64 WAV to f32 | Works, all channels exact |

  Never set `shouldOptimizeForNetworkUse`: it puts `moov` first and writes the
  movie twice. An invalid layout raises an `NSException`, which aborts a Rust
  caller unless caught.
- Apple spatial (APAC) target for Vision Pro and iPhone: to weigh after the
  macOS spike, once we know whether AVAssetWriter encodes it from FOA.
