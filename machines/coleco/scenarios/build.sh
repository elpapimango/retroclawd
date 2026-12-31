#!/usr/bin/env bash
# Builds the test cartridges of the ColecoVision and the MSX from one source, check.asm, into software/scenarios/ of each (not committed).
#   build.sh [folder with rcasm]   default ../../../target/release
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
tools="${1:-$here/../../../target/release}"
for m in coleco msx; do
  out="$here/../../$m/software/scenarios"; mkdir -p "$out"
  [[ $m == coleco ]] && { file=check.col; define=1; } || { file=check.rom; define=0; }
  "$tools/rcasm" --cpu z80 -D COLECO=$define -o "$out/$file" --force "$here/check.asm"
  truncate -s 16384 "$out/$file"
done
# a cassette: a BASIC program saved as text, the way SAVE"CAS:HELLO" writes it
py=python3; "$py" -c '' 2>/dev/null || py=python
"$py" "$here/hello_cas.py" "$here/../../msx/software/scenarios/hello.cas"
