#!/usr/bin/env bash
# Builds a universal (Apple Silicon + Intel) "Strange attractors.app" and zips it into
# target/dist. Ad-hoc signed only: without a Developer ID and notarization, Gatekeeper
# blocks the first launch of a downloaded copy.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
dist="$root/target/dist"
app="$dist/Strange attractors.app"
iconset="$dist/AppIcon.iconset"

# Matches LSMinimumSystemVersion in packaging/macos/Info.plist.
export MACOSX_DEPLOYMENT_TARGET=11.0
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --target "$target"
done

rm -rf "$app" "$iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$iconset"
lipo -create -output "$app/Contents/MacOS/strange-attractors" \
  "$root/target/aarch64-apple-darwin/release/strange-attractors" \
  "$root/target/x86_64-apple-darwin/release/strange-attractors"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
# The About panel shows Credits.html (the repo link) under the copyright line.
cp LICENSE packaging/macos/Credits.html "$app/Contents/Resources/"

for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
rm -rf "$iconset"

codesign --force --sign - "$app"
zip="$dist/strange-attractors-$version-macos-universal.zip"
rm -f "$zip"
ditto -c -k --norsrc --noextattr --keepParent "$app" "$zip"
echo "$zip"
