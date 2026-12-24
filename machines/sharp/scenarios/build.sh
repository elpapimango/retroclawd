#!/usr/bin/env bash
# Builds the media the X68000 manifests load into machines/sharp/software/scenarios/ (git-ignored) with rcasm (RCASM names another).
#   scenarios/build.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$here/../software/scenarios"
mkdir -p "$out"
for name in keys tone layers blend sprites mouse; do
  "${RCASM:-rcasm}" --cpu 68000 --force -I "$here" "$here/$name.s" -o "$out/$name.bin"
  python "$here/boot_disk.py" "$out/$name.bin" "$out/$name.xdf"
done
