#!/usr/bin/env bash
# Builds the YouTube initial-view check: one equirectangular clip with a labelled panel per direction and
# a click from ambiX azimuth +90° (left), encoded with yaw 0 and yaw 90. Needs ffmpeg and ImageMagick.
# Usage: scripts/yaw-test.sh [output dir]
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-target/yaw-test}
mkdir -p "$out"

width=3840 height=1920 panel_w=640 panel_h=360
# Equirectangular: azimuth 0 at the centre, positive azimuth (counter-clockwise seen from above, ambiX +Y) to the left.
x_of() { echo $(( width / 2 - $1 * width / 360 )); }
args=()
panel() {
  local x=$1 colour=$2 label=$3
  args+=(-fill "$colour" -draw "rectangle $(( x - panel_w / 2 )),$(( height / 2 - panel_h / 2 )) $(( x + panel_w / 2 )),$(( height / 2 + panel_h / 2 ))" \
    -fill white -annotate "+$(( x - panel_w / 2 + 30 ))+$(( height / 2 + 20 ))" "$label")
}

panel "$(x_of 0)" '#1f7a1f' 'FRONT 0'
panel "$(x_of 90)" '#b01c1c' 'LEFT +90 CLICK'
panel "$(x_of -90)" '#1c3fb0' 'RIGHT -90'
panel 0 '#707070' 'BACK'
panel "$width" '#707070' 'BACK'
magick -size "${width}x${height}" xc:'#202020' -font "/System/Library/Fonts/Supplemental/Arial Bold.ttf" -pointsize 64 \
  -fill '#606060' -draw "rectangle 0,$(( height / 2 - 2 )) $width,$(( height / 2 + 2 ))" \
  "${args[@]}" "$out/equirect.png"

ffmpeg -hide_banner -loglevel error -y -loop 1 -framerate 30 -i "$out/equirect.png" -t 20 \
  -c:v libx264 -pix_fmt yuv420p -preset veryfast "$out/video.mp4"

# ACN/SN3D at azimuth +90°, elevation 0: W = 1, Y = sin(90°) = 1, Z = 0, X = cos(90°) = 0.
click='if(lt(mod(t,1),0.03),0.5*sin(2*PI*1500*t),0)'
ffmpeg -hide_banner -loglevel error -y -f lavfi -i "aevalsrc='${click}|${click}|0|0':s=48000:d=20" \
  -c:a pcm_s24le "$out/click_left_ambix.wav"

cargo build -q -p spatial360
for yaw in 0 90; do
  target/debug/spatial360 encode --spatial "$out/click_left_ambix.wav" --video "$out/video.mp4" \
    --yaw "$yaw" -o "$out/yaw-test_yaw$yaw.mov"
  target/debug/spatial360 inspect "$out/yaw-test_yaw$yaw.mov"
done
