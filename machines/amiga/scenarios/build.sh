#!/usr/bin/env bash
# Builds the media the Amiga scenario manifest loads into software/scenarios/ (git-ignored): boot_bars.adf, a boot disk that shows colour bars, and tones.cue, an audio CD.
#   scenarios/build.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$here/../software/scenarios"
mkdir -p "$out"
python "$here/make_test_adf.py" "$out/boot_bars.adf"
python "$here/make_test_disc.py" "$out/tones.cue"
