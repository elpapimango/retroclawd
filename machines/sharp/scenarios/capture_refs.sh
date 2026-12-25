#!/usr/bin/env bash
# The reference emulators' pictures.
#
#   capture_refs.sh goldens MAME.EXE RETROARCH_DIR GOLDENS
#       the reference pictures the manifests compare with, into GOLDENS/sharp-x68000 and GOLDENS/sharp-x68030 (3 minutes; build the disks with
#       build.sh first). S2, S2J and S2M are not made here: they are this program's own pictures, looked at.
#
#   Otherwise: MAME's pictures and memory for the comparison set, all cases at once (each is one MAME process, about twice real speed).
#   capture_refs.sh MAME.EXE OUT [case ...]      cases: boot chour drac fz boot030 (default all)
# A case whose log ends with "done" is kept and not run again.
set -u
cd "$(dirname "$0")/../../.."
if [ "${1:-}" = goldens ]; then
  MAME="$2"; RA="$3"; G="$4"; S=machines/sharp/software/scenarios; W=target/x68k/goldens; mkdir -p "$W" "$G/sharp-x68000" "$G/sharp-x68030"
  px() { local disk="$1"; shift; python rctools/scripts/libretro_run.py "$RA/cores/px68k_libretro.dll" "$S/$disk" --system-dir "$RA/system" "$@" > "$W/$disk.log" 2>&1; }
  at() { printf -- '--frame-at %s:%s ' "$1" "$W/$2-px68k.png"; }
  python machines/sharp/scenarios/run_mame.py --mame "$MAME" --roms machines/sharp/roms --timeout 280 --out "$W/boot" --frames 400 --shot 400 > "$W/boot.log" 2>&1 &
  px sprites.xdf --frames 421 $(at 420 V7-sprite-order) &
  px layers.xdf --frames 1201 $(at 400 V6-graphics-in-front) $(at 500 V1-sprites-text-graphics) $(at 600 V2-page1-first) \
    $(at 1000 V3-special-priority) $(at 1100 V4-256-colours) $(at 1200 V5-65536-colours) &
  wait
  cp "$W"/V?-*-px68k.png "$G/sharp-x68000/"
  for m in sharp-x68000 sharp-x68030; do cp "$W/boot/frame_400.png" "$G/$m/S1-boot-mame.png"; done
  sha256sum "$G"/sharp-x68000/*px68k.png "$G"/sharp-x680?0/S1-boot-mame.png
  exit
fi
MAME="$1"; OUT="$2"; shift 2; [ $# -gt 0 ] || set -- boot chour drac fz boot030
D=machines/sharp/software/disks; mkdir -p "$OUT"
shots() { for n in "$@"; do printf -- '--shot %s ' "$n"; done; }
one() {
  local name="$1"; shift
  tail -n 1 "$OUT/$name.log" 2>/dev/null | grep -q '^done' && return
  python machines/sharp/scenarios/run_mame.py --mame "$MAME" --roms machines/sharp/roms --timeout 280 --out "$OUT/$name" "$@" > "$OUT/$name.log" 2>&1 \
    && echo "done $name" >> "$OUT/$name.log"
}
for c in "$@"; do
  case "$c" in
    boot) one boot --frames 700 $(shots 30 60 90 120 150 200 250 300 400 500 600 700) --hashes "$OUT/boot.txt" --mem "700:0xED0000:0x4000:$OUT/boot_sram.bin" --mem "700:0:0x2000:$OUT/boot_low.bin" --mem "700:0xE80000:0x30:$OUT/boot_crtc.bin" --mem "700:0xE82000:0x700:$OUT/boot_vc.bin" & ;;
    chour) one chour --frames 3600 $(shots 600 900 1200 1500 1800 2100 2400 2700 3000 3600) --disk0 $D/8815.dim & ;;
    drac) one drac --frames 3600 $(shots 600 900 1200 1500 1800 2100 2400 2700 3000 3600) --disk0 $D/8783.dim --disk1 $D/8784.dim & ;;
    fz) one fz --frames 3600 $(shots 600 900 1200 1500 1800 2100 2400 2700 3000 3600) --disk0 $D/8871.dim & ;;
    boot030) one boot030 --machine x68030 --bios ipl13 --ram 4M --frames 900 $(shots 300 600 900) & ;;
  esac
done
wait
tail -q -n 1 "$OUT"/*.log
