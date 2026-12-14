# Output formats

| Output format | File | Audio |
|---|---|---|
| YouTube Video (ambiX 1st order) | MOV | 4 channels of ambiX, plus 2 channels of head-locked stereo if you added one, as 24-bit PCM at 48 kHz |
| B-format ambiX 1st order (WAV) | WAV | 4 channels, ACN order, SN3D normalisation |
| B-format FuMa 1st order (WAV) | WAV | 4 channels, Furse-Malham order and weighting |

## YouTube MOV

- **Video:** copied from your file, never re-encoded.
- **Audio channels:** 1–4 are the first-order ambiX mix (W, Y, Z, X). 5–6 are
  the head-locked stereo, when you add one.
- **Metadata:** the file carries Google's spatial media metadata, which tells
  YouTube it is a 360° video with spatial audio: projection, stereo layout,
  initial view and audio channel layout.
- **Repeatable:** with the desktop app, the same files and settings always give
  the same file, byte for byte. The web app writes the same audio, video and
  metadata, packed slightly differently by its older ffmpeg.

## B-format WAV

Use these to bring a mix into another tool, or to convert between ambiX and
FuMa. Files larger than 4 GB are written as RF64.

## Input layouts

| Layout | Channels |
|---|---|
| ambiX 1st order | 4 |
| FuMa 1st order | 4 |
| ambiX 2nd order | 9 |
| FuMa 2nd order | 9 |
| ambiX 3rd order | 16 |
