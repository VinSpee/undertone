#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Makes Undertone.app: the window (this folder) and the undertone program (../undertone) it starts as an administrator.
#   bundle.sh OUT_DIR TARGET...      e.g. bundle.sh dist aarch64-apple-darwin x86_64-apple-darwin
# Each target must be built already, release: ../target/TARGET/release/undertone and target/TARGET/release/Undertone.
# With more than one target the two programs are joined with lipo, so that one app runs on both kinds of Mac. The app
# is signed ad hoc (no identity, no keychain): the same standing as the terminal program (../DESIGN.md, "Signing").
set -euo pipefail
cd "$(dirname "$0")"
out=${1:?usage: bundle.sh OUT_DIR TARGET...}; shift
[ "$#" -ge 1 ] || { echo "usage: bundle.sh OUT_DIR TARGET..." >&2; exit 2; }
version=$(tr -d '[:space:]' < ../../rescue/VERSION)
app="$out/Undertone.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
window=() helper=()
for t in "$@"; do
  window+=("target/$t/release/Undertone")
  helper+=("../target/$t/release/undertone")
done
lipo -create -output "$app/Contents/MacOS/Undertone" "${window[@]}"
lipo -create -output "$app/Contents/Resources/undertone" "${helper[@]}"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Undertone</string>
  <key>CFBundleDisplayName</key><string>Undertone</string>
  <key>CFBundleIdentifier</key><string>com.vinspee.undertone</string>
  <key>CFBundleExecutable</key><string>Undertone</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
# the helper is run as root: only its owner may change it (the app refuses one that others can write)
chmod 755 "$app/Contents/MacOS/Undertone" "$app/Contents/Resources/undertone"
codesign --force --sign - "$app/Contents/Resources/undertone"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app: $(lipo -archs "$app/Contents/MacOS/Undertone") window, $(lipo -archs "$app/Contents/Resources/undertone") program"
