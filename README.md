<img src="assets/icon.png" width="96" alt="Spatial360 icon">

# Spatial360

Package spatial audio for 360° video. A desktop app and a CLI in Rust, with a
GPUI interface that follows the flow of the discontinued Facebook 360 Spatial
Workstation Encoder and the conventions of each OS (macOS, Windows 11, GNOME).

User guide: <https://polem.github.io/spatial360/> · Web app, nothing to install:
<https://polem.github.io/spatial360/app/>

<p>
  <img src="docs/public/macos.png" width="400" alt="macOS, light: spatial mix, narration and video ready to encode">
  <img src="docs/public/finished.png" width="400" alt="macOS, dark: encode finished, with Show in Finder">
</p>
<p>
  <img src="docs/public/windows.png" width="400" alt="Windows 11: B-format FuMa WAV output, video section folded away">
  <img src="docs/public/gnome.png" width="400" alt="GNOME, dark: YouTube output">
</p>

## What it does

Pick an output format first; the sections it does not use collapse to one line.

| Output format | Result |
|---|---|
| YouTube Video (ambiX 1st order) | MOV: video copied, 4-channel ambiX (+ head-locked stereo on 5–6) as 24-bit PCM, with Google spatial-media metadata (`st3d`, `sv3d`, `SA3D`, V1 `uuid`) |
| B-format ambiX 1st order (WAV) | 4-channel ACN/SN3D WAV |
| B-format FuMa 1st order (WAV) | 4-channel Furse-Malham WAV |

- **One drop for every file:** drop the ambisonic WAV, the video and a stereo
  WAV together; each goes to its place by content, and files left out are
  named with the reason.
- **Spatial audio in:** ambiX 1st–3rd order and FuMa 1st–2nd order, detected from
  the channel count or set by hand; higher orders are reduced to first order.
- **Any sample rate:** inputs are resampled to 48 kHz.
- **Video:** monoscopic, top-bottom or left-right equirectangular. It is never
  re-encoded.
- **Initial view:** yaw, pitch and roll.
- **Listen first:** play the spatial audio on headphones and turn your head with
  a slider, to catch a wrong input layout before encoding.
- **Live validation:** the app checks channel count against the layout,
  audio/video durations and frame aspect before encoding, and shows each problem
  under the input it concerns.
- **Native conventions:** light or dark following the system, the platform's
  accent, metrics and wording ("Browse…" on Windows, "Show in Finder" on macOS),
  and ⌘ or Ctrl shortcuts.
- **Verified output:** every file is re-read after writing to check its
  channels, sample rate and metadata.
- **Deterministic:** the same inputs give a byte-identical file with the same
  build on the same OS.

## Install

Download the archive for your system from
[Releases](https://github.com/polem/spatial360/releases). The plain downloads
bundle static `ffmpeg` and `ffprobe` builds. The macOS `-avfoundation` DMG needs
no ffmpeg for WAV, AIFF, CAF and H.264/HEVC/ProRes MOV or MP4. The `-no-ffmpeg` downloads use your
own ffmpeg: the app looks in your `PATH` and the usual install folders (Homebrew),
or in the folder you pick with **File → Locate ffmpeg…**; the CLI takes
`--ffmpeg-dir`.

- **macOS 12+ (Apple Silicon):** open the DMG and drag `Spatial360.app` to
  Applications. The app is not notarized, so macOS blocks it the first time.
  Open **System Settings → Privacy & Security** and click **Open Anyway**.
- **Windows:** run `Spatial360-windows-x86_64-setup.exe`. It installs for your
  user only, with no admin rights, and adds a Start menu entry. A portable
  `.zip` is also available. If SmartScreen warns about it, click
  **More info → Run anyway**.
- **Debian / Ubuntu:** `sudo apt install ./spatial360_<version>_amd64.deb`.
  ffmpeg (4.4 or later) comes from the distribution.
- **Other Linux (x86_64):** extract the `.tar.gz` and run `./Spatial360`. It
  needs Vulkan and either Wayland or X11.

## CLI

The CLI uses the FB360 Encoder option names. Release archives ship it as
`spatial360-cli` next to the app; built from source it is `spatial360`.

```bash
spatial360 encode --spatial mix_ambix.wav --video forest.mp4 --headlocked narration.wav \
  --video-layout top-bottom --yaw 90
spatial360 encode --output-format fuma-first --spatial field_recording.wav
spatial360 inspect forest_360.mov
```

| Option | Values |
|---|---|
| `--output-format` | `yt360-ambix-first` (default), `ambix-first`, `fuma-first` |
| `--spatial-format` | `ambix-first`, `fuma-first`, `ambix-second`, `fuma-second`, `ambix-third` |
| `--video-layout` | `mono` (default), `top-bottom`, `left-right` |
| `--ffmpeg-dir` | Folder holding `ffmpeg` and `ffprobe`, searched first |
| `-o` | Optional. Named after the inputs by default (`<video>_360.mov`, `<spatial>_fuma.wav`…) |

## Build from source

You need Rust (the version is pinned in `rust-toolchain.toml`), and `ffmpeg` and
`ffprobe` on your `PATH`.

```bash
cargo run -p spatial360-app          # desktop app
cargo run -p spatial360 -- --help    # CLI
cargo test -p spatial360-domain -p spatial360-engine -p spatial360-wav -p spatial360-ffmpeg  # engine tests run ffmpeg
```

- **macOS without ffmpeg:** `cargo build -p spatial360-avf` (same profile)
  puts `libspatial360_avf.dylib` next to the binaries; the AVFoundation backend
  is not found without it.
- **Linux build dependencies:** see the apt list in
  `.github/workflows/release.yml`.
- **Profiles:** `--release` builds fast for day-to-day work; the packaging
  scripts and CI use the `ship` profile (fat LTO, stripped, size-optimised).
- **Packages:** `scripts/bundle-macos.sh [--no-avfoundation] [dir with ffmpeg and ffprobe]` builds
  `Spatial360.app` and a DMG, with or without ffmpeg; `scripts/package-deb.sh`
  builds the `.deb`; `packaging/windows/spatial360.iss` is the Inno Setup
  installer.
- **Releases:** pushing a `v*` tag builds the DMGs, the Windows installers and
  zips, the `.deb` and the Linux archives, and publishes them on GitHub.
- **Screenshots:** `cargo run -p spatial360-app --example screenshot` renders
  the window offscreen to a PNG, in any OS look and appearance.

- **Web app:** `web/` is a Svelte and Tailwind app that runs the core compiled
  to WebAssembly (`crates/web`) next to ffmpeg.wasm. `bun install && bun run dev`
  there needs the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` 0.2.130.
  It is published with the guide.
- **User guide:** a VuePress site in `docs/`, built with Bun
  (`bun install && bun run dev` there) and published to GitHub Pages on every
  push to `main` that touches it.

The design notes and roadmap are in [SPEC.md](SPEC.md).

## Licence

MIT. The bundled ffmpeg builds, and ffmpeg.wasm in the web app, are distributed
under the GPL; their source is at <https://ffmpeg.org> and
<https://github.com/ffmpegwasm/ffmpeg.wasm>. The headphone filters in
`crates/domain/hrir` come from [Omnitone](https://github.com/GoogleChrome/omnitone)
and are derived from the SADIE binaural measurements, Copyright (c) 2017
University of York, under the Apache License 2.0 (`crates/domain/hrir/LICENSE`).
