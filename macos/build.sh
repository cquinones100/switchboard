#!/bin/sh
# Builds the macOS app into macos/build/Switchboard.app, for Apple silicon
# and Intel both, at the version Cargo.toml gives the workspace. It is signed
# for this Mac alone (ad hoc): the release workflow signs it again with the
# Developer ID certificate and has Apple notarize it.
#
# Its Info.plist names the build, by which the app and the server bring each
# other to the same one (src/update/app.rs): the commit (SWITCHBOARD_COMMIT's
# when given, as build.rs takes it, or "unknown" with changes to the app no
# commit holds), and whether it is a release's (SWITCHBOARD_RELEASE).
#
# It needs Xcode, whose build system makes a binary for both.

set -eu

cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' ../Cargo.toml | head -n 1)
[ -n "$version" ] || { echo "build.sh: Cargo.toml names no version" >&2; exit 1; }

swift build -c release --arch arm64 --arch x86_64
products=$(swift build -c release --arch arm64 --arch x86_64 --show-bin-path)

app=build/Switchboard.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$products/Switchboard" "$app/Contents/MacOS/Switchboard"
# The font it draws in first (Info.plist's ATSApplicationFontsPath), with its
# license.
mkdir -p "$app/Contents/Resources"
cp -R Fonts "$app/Contents/Resources/Fonts"

# The icon (Info.plist's CFBundleIconFile), at each size macOS asks for, from
# AppIcon.png. That is AppIcon.svg at 1024 pixels, committed since nothing
# here renders SVG; after changing the SVG, render it again:
# rsvg-convert -w 1024 -h 1024 AppIcon.svg -o AppIcon.png
iconset=build/AppIcon.iconset
rm -rf "$iconset"
mkdir -p "$iconset" "$app/Contents/Resources"
for size in 16 32 128 256 512; do
  double=$((size * 2))
  sips -z "$size" "$size" AppIcon.png --out "$iconset/icon_${size}x${size}.png" > /dev/null
  sips -z "$double" "$double" AppIcon.png --out "$iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns -o "$app/Contents/Resources/AppIcon.icns" "$iconset"

commit=${SWITCHBOARD_COMMIT:-}
if [ -z "$commit" ]; then
  commit=$(git rev-parse --short=12 HEAD 2> /dev/null) || commit=unknown
  [ -z "$(git status --porcelain -- . 2> /dev/null)" ] || commit=unknown
fi
case ${SWITCHBOARD_RELEASE:-0} in 0) release=no ;; *) release=yes ;; esac
sed -e "s/@VERSION@/$version/" -e "s/@COMMIT@/$commit/" -e "s/@RELEASE@/$release/" \
  Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app"
echo "Built macos/$app, version $version."
