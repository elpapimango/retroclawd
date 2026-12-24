#!/usr/bin/env bash
# Captures MAME's pictures and memory for the comparison set, all cases at once (each is one MAME process, about twice real speed).
#   capture_refs.sh MAME.EXE OUT [case ...]      cases: boot chour drac fz boot030 (default all)
# A case whose log ends with "done" is kept and not run again.
set -u
cd "$(dirname "$0")/../../.."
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
