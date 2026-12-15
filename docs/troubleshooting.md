# Troubleshooting

## macOS says the app cannot be opened

The app is not notarized. Open **System Settings → Privacy & Security** and
click **Open Anyway** under the message about Spatial360.

## "ffmpeg not found"

You installed a `-no-ffmpeg` download and Spatial360 found no ffmpeg. Install
it (on macOS: `brew install ffmpeg`), or click **Locate…** and pick the folder
that holds both `ffmpeg` and `ffprobe`.

## The sound turns the wrong way on YouTube

The input layout is probably wrong. A 4-channel FuMa file read as ambiX swaps
its directions. Set **Input layout** to the FuMa layout, check it by listening
(see [Listen before you encode](guide.md#listen-before-you-encode)) and encode again.

## YouTube plays plain stereo

YouTube processes spatial audio some time after the upload, and only some
players support it: try the YouTube app or Chrome on a computer. If it still
plays stereo, check the file with `spatial360-cli inspect`.

## "durations differ"

The audio and the video should be the same length. A gap of a few frames is a
warning; more than 1 second is an error. Trim or pad the audio in your audio
editor so it matches the video.

## Something else

[Open an issue](https://github.com/polem/spatial360/issues) with the message
shown and your system.
