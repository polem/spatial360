# Install

Download the file for your system from the
[latest release](https://github.com/polem/spatial360/releases/latest).

| System | File |
|---|---|
| macOS 12 or later, Apple Silicon | `Spatial360-macos-arm64.dmg` |
| Windows 10 or 11, 64-bit | `Spatial360-windows-x86_64-setup.exe` |
| Debian, Ubuntu | `spatial360_<version>_amd64.deb` |
| Other Linux, x86_64 | `Spatial360-linux-x86_64.tar.gz` |

## macOS

1. Open the DMG and drag **Spatial360** to **Applications**.
2. Open it. macOS blocks it the first time, because the app is not notarized.
3. Open **System Settings → Privacy & Security**, scroll down and click
   **Open Anyway**.

## Windows

Run the setup. It installs for your user only, with no administrator rights,
and adds Spatial360 to the Start menu. If SmartScreen warns about it, click
**More info → Run anyway**.

The `.zip` is the portable version: extract it anywhere and run
`Spatial360.exe`.

## Linux

On Debian or Ubuntu:

```bash
sudo apt install ./spatial360_0.7.0_amd64.deb
```

ffmpeg 4.4 or later is installed from your distribution with it.

On other distributions, extract the `.tar.gz` and run `./Spatial360`. It needs
Vulkan, and Wayland or X11.

## ffmpeg

Spatial360 uses ffmpeg to read and write files. The downloads above include it.

The `-no-ffmpeg` downloads are smaller and use the ffmpeg already on your
computer. On macOS, the `-avfoundation` DMG needs no ffmpeg for WAV, AIFF,
CAF and MOV/MP4 files with H.264, HEVC or ProRes video: it uses Apple's
frameworks, which are slower than ffmpeg for some MOV encodes, and still picks
up an ffmpeg you install. The app looks for it in your `PATH`, then in the usual install
folders such as Homebrew's. If it finds none, a banner asks you to locate the
folder that holds `ffmpeg` and `ffprobe`. You can change that folder at any
time with **File → Locate ffmpeg…**.

## Updates

When it opens, and once a day while it stays open, the app asks GitHub for the
latest release and shows a banner when a newer one is out; **Download** opens
the release page. The request sends nothing but your computer's IP address,
which GitHub sees. On macOS, **Spatial360 → Check for Updates…** checks right
away. The `.deb` package does not check: your package manager updates it.
