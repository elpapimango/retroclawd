#!/usr/bin/env bash
# Builds a small IDEDOS-formatted hard disk image with the +3e ROM's own commands, then reads it back in a
# fresh boot. Needs a debug or release `rcd` with the Spectrum linked in and a +3e 8-bit ROM (not in the repo).
#   RCD=target/debug/rcd.exe ROM=path/to/plus3e_sm8en3eE.rom scenarios/idedos_image.sh OUT.img
# Commands: https://worldofspectrum.org/zxplus3e/sharingdisks.html (FORMAT TO, NEW DATA, MOVE ... ASN).
# Each command runs in its own boot: keys typed while the ROM is busy are lost, and the image persists between boots.
# The result is checked by reading each screen (`--dump-screen`), see the last lines.
set -euo pipefail
RCD=${RCD:-target/release/rcd}
ROM=${ROM:?set ROM to a plus3e_sm8en ROM}
OUT=${1:?usage: idedos_image.sh OUT.img}
DIR=$(dirname "$OUT"); SHOTS="$DIR/idedos-shots"; mkdir -p "$SHOTS"
${PYTHON:-python3} -I -c "import sys; open(sys.argv[1],'wb').write(bytes(64*1024*1024))" "$OUT"   # 64 MiB of zeros

run() { # name frames text
  "$RCD" zx-spectrum-2a3 --headless --frames "$2" --rom "$ROM" --ide-image "$OUT" \
    --at 300:key_down=CapsShift --at 302:key_down=Digit6 --at 312:key_up=Digit6 --at 314:key_up=CapsShift \
    --at 330:key_down=Enter --at 336:key_up=Enter \
    --type-after 500 --type-delay 150 --type "$3" --dump-screen "$SHOTS/$1.png"
}
# The menu: Caps Shift+6 is cursor down, Enter picks "+3 BASIC".
run format 2500 $'FORMAT TO 0,7\nY'            # "Really format hard disk (Y/N)?"
run newdata 1500 $'NEW DATA "Games",8\n'
run move 1500 $'MOVE "C:" IN "Games" ASN\n'
run formatc 1500 $'FORMAT "C:"\n'
run save 1500 $'SAVE "C:hello" CODE 16384,6912\n'
run cat 1500 $'CAT "C:"\n'                      # expect: HELLO listed, "8168K free"
run load 1800 $'LOAD "C:hello" CODE 32768,6912\n'   # expect: "0 OK"
echo "screens in $SHOTS: cat.png must list HELLO, load.png must end with '0 OK'"
