# Command line

The command-line tool uses the same option names as the Facebook 360 Encoder.
The downloads include it as `spatial360-cli`, next to the app.

```bash
spatial360-cli encode --spatial mix_ambix.wav --video forest.mp4 \
  --headlocked narration.wav --video-layout top-bottom --yaw 90
spatial360-cli encode --output-format fuma-first --spatial field_recording.wav
spatial360-cli inspect forest_360.mov
```

`encode` checks the job like the app does and stops on errors. `inspect` prints
the spatial metadata of a MOV.

| Option | Values |
|---|---|
| `--output-format` | `yt360-ambix-first` (default), `ambix-first`, `fuma-first` |
| `--spatial` | The ambisonic WAV |
| `--spatial-format` | `ambix-first`, `fuma-first`, `ambix-second`, `fuma-second`, `ambix-third`. Detected from the channel count when left out |
| `--headlocked` | A stereo WAV |
| `--video` | The 360° video |
| `--video-layout` | `mono` (default), `top-bottom`, `left-right` |
| `--yaw`, `--pitch`, `--roll` | Initial view, in degrees |
| `-o` | Output file. Named after the inputs when left out: `<video>_360.mov`, `<spatial>_fuma.wav`… |
| `--backend` | WAV is read in process, and written in process unless ffmpeg resamples it from another rate. For video and other formats: `auto` (default: ffmpeg when installed, else AVFoundation on macOS), `ffmpeg`, `native` (never runs ffmpeg; macOS only) |
| `--ffmpeg-dir` | Folder holding `ffmpeg` and `ffprobe`, searched first |

Run `spatial360-cli --help` or `spatial360-cli encode --help` for the full list.
