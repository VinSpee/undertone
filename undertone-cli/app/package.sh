#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Packs the Undertone app for Windows or Linux (bundle.sh does the Mac's): a folder Undertone/ with the window and the
# undertone program it starts as an administrator, which the app finds beside itself as `undertone-helper` (on
# Windows' case-insensitive disks `undertone` could not sit beside `Undertone`).
#   package.sh windows|linux OUT_DIR WINDOW_TARGET PROGRAM_TARGET
# Both targets must be built already, release: target/WINDOW_TARGET/release/Undertone and
# ../target/PROGRAM_TARGET/release/undertone. Linux's program is musl, static; its window is glibc. Makes
# OUT_DIR/Undertone-windows-x86_64.zip or OUT_DIR/Undertone-linux-x86_64.tar.gz.
set -euo pipefail
cd "$(dirname "$0")"
system=${1:?usage: package.sh windows|linux OUT_DIR WINDOW_TARGET PROGRAM_TARGET}
out=${2:?usage: package.sh windows|linux OUT_DIR WINDOW_TARGET PROGRAM_TARGET}
window_target=${3:?usage: package.sh windows|linux OUT_DIR WINDOW_TARGET PROGRAM_TARGET}
program_target=${4:?usage: package.sh windows|linux OUT_DIR WINDOW_TARGET PROGRAM_TARGET}
case "$system" in
  windows) exe=.exe ;;
  linux) exe= ;;
  *) echo "package.sh: windows or linux, not $system" >&2; exit 2 ;;
esac
case "$window_target" in *x86_64*) arch=x86_64 ;; *) echo "package.sh: only x86_64 is packed" >&2; exit 2 ;; esac
folder="$out/Undertone"
rm -rf "$folder"
mkdir -p "$folder"
cp "target/$window_target/release/Undertone$exe" "$folder/Undertone$exe"
cp "../target/$program_target/release/undertone$exe" "$folder/undertone-helper$exe"
chmod 755 "$folder/Undertone$exe" "$folder/undertone-helper$exe"
if [ "$system" = windows ]; then
  file="$out/Undertone-windows-$arch.zip"
  rm -f "$file"
  (cd "$out" && python -m zipfile -c "Undertone-windows-$arch.zip" Undertone)
else
  file="$out/Undertone-linux-$arch.tar.gz"
  tar -czf "$file" -C "$out" Undertone
fi
echo "$file: $(du -k "$file" | cut -f1) KiB"
