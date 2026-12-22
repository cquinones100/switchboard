#!/bin/sh
# Builds the macOS app into macos/build/Switchboard.app, for Apple silicon
# and Intel both, at the version Cargo.toml gives the workspace. It is signed
# for this Mac alone (ad hoc): the release workflow signs it again with the
# Developer ID certificate and has Apple notarize it.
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
sed "s/@VERSION@/$version/" Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app"
echo "Built macos/$app, version $version."
