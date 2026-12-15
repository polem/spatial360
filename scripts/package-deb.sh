#!/usr/bin/env bash
# Builds target/dist/spatial360_<version>_amd64.deb; ffmpeg comes from the distribution.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name == "spatial360-app") | .version')

SPATIAL360_UPDATE_EXPLANATION="Spatial360 is updated by your package manager." \
  cargo build --profile ship -p spatial360-app -p spatial360

root=target/deb/spatial360
rm -rf target/deb
install -Dm755 target/ship/spatial360-app "$root/usr/bin/spatial360-app"
install -Dm755 target/ship/spatial360 "$root/usr/bin/spatial360"
install -Dm644 packaging/linux/spatial360.desktop "$root/usr/share/applications/spatial360.desktop"
install -Dm644 assets/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/spatial360.svg"
install -Dm644 assets/icon.png "$root/usr/share/icons/hicolor/256x256/apps/spatial360.png"
install -Dm644 LICENSE "$root/usr/share/doc/spatial360/copyright"

# dpkg-shlibdeps reads debian/control; Vulkan is loaded at runtime, so it is listed by hand.
# ffmpeg 4.4 (Ubuntu 22.04) runs the encode's filter graph as is.
mkdir -p target/deb/debian
echo "Source: spatial360" > target/deb/debian/control
libs=$(cd target/deb && dpkg-shlibdeps -O spatial360/usr/bin/spatial360-app | sed 's/^shlibs:Depends=//')

mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: spatial360
Version: $version
Architecture: amd64
Maintainer: Paul-Emile Miny <paulemile.miny@gmail.com>
Depends: ffmpeg (>= 7:4.4), libvulkan1${libs:+, $libs}
Section: video
Priority: optional
Homepage: https://github.com/polem/spatial360
Description: Package spatial audio for 360° video
 Converts ambisonic audio to first-order ambiX or FuMa and muxes it with a
 360° video into a YouTube-ready MOV with spatial metadata.
CONTROL

mkdir -p target/dist
dpkg-deb --root-owner-group --build "$root" "target/dist/spatial360_${version}_amd64.deb"
ls -lh target/dist
