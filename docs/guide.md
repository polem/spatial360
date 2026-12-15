# Guide

## What you need

- **Spatial audio:** an ambisonic WAV, with 4, 9 or 16 channels (1st, 2nd or
  3rd order), in ambiX or FuMa.
- **A 360° video:** an equirectangular MOV or MP4, monoscopic or stereoscopic.
- **Optional, head-locked stereo:** a 2-channel WAV for narration or music that
  stays in place when the viewer turns their head.

Files can be at any sample rate: Spatial360 converts them to 48 kHz.

## 1. Choose the output format

The output format comes first, because it decides what the rest of the window
asks for.

- **YouTube Video (ambiX 1st order)** makes a MOV ready to upload.
- **B-format ambiX 1st order (WAV)** and **B-format FuMa 1st order (WAV)** make
  an audio file only. The video and head-locked sections fold away, and the
  files you added stay loaded for when you switch back.

See [Output formats](./formats.md) for what each file contains.

## 2. Add your files

<img src="/empty.png" width="380" alt="The empty window, asking for files">

Drop all your files on the window at once, or click **Choose Files…**
(**⌘O** on macOS, **Ctrl+O** elsewhere). Spatial360 reads each one and puts it
in its place:

| File | Becomes |
|---|---|
| Has a video stream | Video |
| WAV with 2 channels | Head-locked stereo |
| WAV with 4, 9 or 16 channels | Spatial audio |

If you drop two files for the same place, the last one wins. A notice above
the form names any file that was left out and why, for example
`music.wav not used: only one stereo file can be head-locked.`

To replace a single file, use **Choose…** (**Browse…** on Windows) on its row.
To remove one, click **✕**.

## 3. Check the settings

<img src="/macos.png" width="440" alt="The window with a spatial mix, a narration track and a video">

**Input layout.** With **Automatic**, the layout comes from the channel count,
and the button says what was picked, such as `Automatic (ambiX 1st order)`.
4 and 9 channels can be ambiX or FuMa, and ambiX is assumed. If your file is a
FuMa recording (channels in W-X-Y-Z order), choose the FuMa layout: with the
wrong one the sound field is rotated.

Higher orders are reduced to first order, which is what YouTube plays.

**Layout** of the video: **Monoscopic**, **Top-Bottom Stereoscopic** or
**Left-Right Stereoscopic**. The video is copied as it is, never re-encoded.

**Initial view** sets where the viewer looks when the video starts. Open the
row to set yaw (−180° to 180°), pitch (−90° to 90°) and roll (−180° to 180°).
The row shows `Straight ahead` when all three are at 0°.

**Save as** shows the file name, its folder and its channel count. The name
comes from your files, such as `forest_360.mov`; click **Change…** to pick
another.

### Listen before you encode

Put on headphones and click **▶** next to the spatial audio. Spatial360 plays
it as YouTube would, with your head-locked stereo on top. Drag **Facing** to
turn your head: a sound ahead of you should move to your right ear when you
face left. If the scene turns the wrong way or sounds inside out, change
**Input layout** and listen again. Turning only changes what you hear; it does
not change the file. Changing any setting stops the playback.

## 4. Fix what the window points out

Spatial360 checks your files as soon as you add them, and shows each problem
under the row it concerns. The bottom bar counts them.

- **Errors** stop the encode, for example a layout that does not match the
  channel count, or audio and video durations more than 1 second apart.
- **Warnings** let you encode, for example durations a few frames apart, or a
  frame size that is unusual for the chosen layout.

## 5. Encode

Click **Encode** (**⌘E** on macOS, **Ctrl+E** elsewhere). The bottom bar shows
each step and its progress. **Cancel** (**⌘.** or **Esc**) stops it and leaves
no partial file.

<img src="/finished.png" width="440" alt="An encode finished, in dark mode">

When it is done, the bar shows the file and its size. For a MOV it also says
the spatial metadata was checked: the file is read back to confirm its audio
channels and the metadata YouTube looks for. **Show in Finder** (**Show in File
Explorer**, **Show in Files**) opens its folder.

## Upload to YouTube

Upload the MOV as it is. YouTube can take a while after the upload to process
spatial audio; until then the video plays with plain stereo sound. Play it in
the YouTube app or in Chrome, and turn the view to check that the sound
follows.
