#!/usr/bin/env bash
# Builds target/dist/Spatial360.app and Spatial360.dmg, bundling static ffmpeg/ffprobe when given their folder,
# and the AVFoundation library unless told not to.
# Usage: scripts/bundle-macos.sh [--no-avfoundation] [dir holding static ffmpeg and ffprobe]
set -euo pipefail
avfoundation=1
if [ "${1:-}" = --no-avfoundation ]; then
  avfoundation=
  shift
fi
ffmpeg_dir=${1:-}
cd "$(dirname "$0")/.."
version=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name == "spatial360-app") | .version')

cargo build --profile ship -p spatial360-app -p spatial360-avf

app=target/dist/Spatial360.app
rm -rf target/dist
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"
cp assets/AppIcon.icns "$app/Contents/Resources/"
cp target/ship/spatial360-app "$app/Contents/MacOS/Spatial360"
if [ -n "$avfoundation" ]; then
  cp target/ship/libspatial360_avf.dylib "$app/Contents/Frameworks/"
fi
if [ -n "$ffmpeg_dir" ]; then
  cp "$ffmpeg_dir/ffmpeg" "$ffmpeg_dir/ffprobe" "$app/Contents/MacOS/"
fi
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Spatial360</string>
  <key>CFBundleDisplayName</key><string>Spatial360</string>
  <key>CFBundleIdentifier</key><string>org.spatial360.Spatial360</string>
  <key>CFBundleExecutable</key><string>Spatial360</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Ad-hoc signature: without a Developer ID the recipient approves the app once in Privacy & Security.
# Bundled ffmpeg/ffprobe keep their own signatures.
[ -z "$avfoundation" ] || codesign --force --sign - "$app/Contents/Frameworks/libspatial360_avf.dylib"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
mkdir target/dist/dmg
cp -R "$app" target/dist/dmg/
ln -s /Applications target/dist/dmg/Applications
# hdiutil fails now and then with "Resource busy" on CI runners; a retry gets through.
for attempt in 1 2 3 4 5; do
  hdiutil create -volname Spatial360 -srcfolder target/dist/dmg -fs HFS+ -format ULMO -ov target/dist/Spatial360.dmg && break
  [ "$attempt" = 5 ] && exit 1
  sleep $((attempt * 5))
done
rm -rf target/dist/dmg
ls -lh target/dist
