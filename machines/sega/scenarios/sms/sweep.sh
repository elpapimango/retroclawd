#!/usr/bin/env bash
# MODEL_ARGS="--model sega-game-gear" sweep.sh [ROMDIR] [FRAMES...]: compare every ROM of the folder against the reference at the given frames (default 120 400 900)
dir="${1:-software/roms/sms}"; shift
frames="${*:-120 400 900}"
for rom in "$dir"/*; do
  ext="$(echo "${rom##*.}" | tr A-Z a-z)"
  case "$ext" in sms|gg|bin) ;; *) continue ;; esac
  echo "== $(basename "$rom")"
  python "$(dirname "$0")/compare_frames.py" "$rom" $frames $MODEL_ARGS 2>&1 | tail -4
done
