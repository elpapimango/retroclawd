#!/usr/bin/env bash
# Types each national keyboard's characters into an Atari ST with that country's EmuTOS and compares what GEMDOS read
# with the text, in the Atari character set. Needs target/release/rcdd, rcasm and the EmuTOS images
# (`--firmware auto`). Run from the repository root; prints `se ok`, `de ok`, `fr ok`.
set -u
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-target/st-keyboard}
rcdd=${RCDD:-target/release/rcdd}
mkdir -p "$out"
${RCASM:-rcasm} --cpu 68000 -f gemdos "$here/echo.s" -o "$out/echo.prg" --force || exit 1
status=0
for pair in se:sv de:de fr:fr; do
    country=${pair%:*}
    keymap=${pair#*:}
    python "$here/check.py" "$rcdd" "$country" "$keymap" "$out" || status=1
done
exit $status
