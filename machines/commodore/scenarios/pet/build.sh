#!/usr/bin/env bash
# Builds the PET's test media into machines/commodore/software/scenarios/ (not committed): a BASIC program as a .prg, on a tape and on a disk.
#   build.sh [folder with rcdisk]   default ../../../../target/release
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../../../.."
tools="${1:-$root/target/release}"
out="$here/../../software/scenarios"; mkdir -p "$out"
py=python3; "$py" -c '' 2>/dev/null || py=python
"$py" "$here/hello.py" "$out/pet-hello.prg"
(cd "$root" && cargo run --quiet --release -p pet --example make_tape -- "$out/pet-hello.prg" "$out/pet-hello.tap" HELLO)
"$tools/rcdisk" create "$out/pet-hello.d64" --name PET --id 2A --force
"$tools/rcdisk" add "$out/pet-hello.d64" "$out/pet-hello.prg" --name HELLO
