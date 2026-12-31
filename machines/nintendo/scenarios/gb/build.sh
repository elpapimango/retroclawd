#!/usr/bin/env bash
# Builds the Game Boy test cartridges into machines/nintendo/software/scenarios/ (not committed).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$here/../../software/scenarios"; mkdir -p "$out"
py=python3; "$py" -c '' 2>/dev/null || py=python
"$py" "$here/check.py" cpu "$out/cpu.gb"
"$py" "$here/check.py" picture "$out/picture.gb"
"$py" "$here/check.py" picture "$out/picture.gbc" --color
