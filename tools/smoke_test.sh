#!/usr/bin/env bash
# Cross-repository smoke test: boot every machine headless with the real ROMs from the
# git-ignored machines/<family>/roms folders (your own dumps; a case whose ROM is missing is
# skipped) and compare the screenshot hashes with tools/smoke/baseline.sha256.
# tools/fetch_roms.sh fills those folders from your RomM server.
#
#   tools/smoke_test.sh [--dev] [--no-build] [--update] [--families a,b]
#
#   --dev         use the debug-profile build (default: release)
#   --no-build    do not run tools/build_all.sh first (use target/<profile>/rcd)
#   --update      write the current hashes to the baseline instead of comparing
#                 (do this on purpose after a change that is meant to alter a picture)
#   --families    only build/check these families (smoke cases of other families are skipped)
#
# It proves: every machine is linked into rcd, each machine's ROM loads, and the emulated machine still draws the same boot screen. Screenshots go to
# target/smoke/<case>.png. Exit status 1 on a mismatch or a failed boot.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
# Git Bash on Windows: hand native programs (cargo, the app) C:/... style paths.
command -v cygpath >/dev/null 2>&1 && ROOT="$(cygpath -m "$PWD")"

PROFILE=release; BUILD=1; UPDATE=0; FAMILIES="sinclair,amstrad,commodore,nintendo,atari,amiga,sharp,msx,coleco,sega,snk,nec,arcade"; BUILD_FLAGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --dev) PROFILE=debug; BUILD_FLAGS+=(--dev); shift ;;
    --no-build) BUILD=0; shift ;;
    --update) UPDATE=1; shift ;;
    --families) FAMILIES="$2"; shift 2 ;;
    *) echo "usage: $0 [--dev] [--no-build] [--update] [--families a,b]" >&2; exit 2 ;;
  esac
done

if [[ $BUILD -eq 1 ]]; then
  tools/build_all.sh --only rcd ${BUILD_FLAGS[@]+"${BUILD_FLAGS[@]}"} >/dev/null
fi

APP="$ROOT/target/$PROFILE/rcd"
[[ -x "$APP" || -x "$APP.exe" ]] || { echo "no app at $APP (run without --no-build)" >&2; exit 1; }
OUT="$ROOT/target/smoke"; rm -rf "$OUT"; mkdir -p "$OUT"
BASELINE="$ROOT/tools/smoke/baseline.sha256"

sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# the results must not depend on the config in your user folder
export RETROCLAWD_CONFIG_DIR="${RETROCLAWD_CONFIG_DIR:-$ROOT/target/no-config}"

S=machines/sinclair/roms; A=machines/amstrad/roms; C=machines/commodore/roms
# The C128 wants BASIC low and high as one 32K file.
if [[ -f $C/c128/basiclo-318018-04.bin ]]; then
  cat $C/c128/basiclo-318018-04.bin $C/c128/basichi-318019-04.bin > "$OUT/c128-basic.bin"
fi

# The Nintendo cases boot commercial cartridges you fetch yourself (`tools/fetch_romm.py software/roms/nes <id>`; never
# committed). They are copied to short names here because the case arguments are split on spaces.
NES_ROM="software/roms/nes/Super Mario Bros. (World).nes"; SNES_ROM="software/roms/snes/Super Mario World (USA).sfc"
[[ -f $NES_ROM ]] && cp "$NES_ROM" "$OUT/smb.nes"
[[ -f $SNES_ROM ]] && cp "$SNES_ROM" "$OUT/smw.sfc"
SG_ROM="software/roms/sms/Choplifter (SG-1000) [!].sg"; [[ -f $SG_ROM ]] && cp "$SG_ROM" "$OUT/choplifter.sg"

# case-name | family | max cycles (or Nf = N frames) | machine + arguments
CASES=(
  "zx81|sinclair|100f|zx81 --rom $S/zx81/zx81-550-original.rom"
  "zx-spectrum-48|sinclair|2000000|zx-spectrum --rom $S/zx-spectrum/spec48.rom"
  "zx-spectrum-128|sinclair|3000000|zx-spectrum-128 --rom $S/zx-spectrum/128.rom"
  "cpc464|amstrad|4000000|cpc464 --rom $A/cpc/cpc464.rom"
  "cpc6128|amstrad|4000000|cpc6128 --rom $A/cpc/cpc6128.rom"
  "c64|commodore|2000000|c64 --rom-kernal $C/c64/kernal-901227-03.bin --rom-basic $C/c64/basic-901226-01.bin --rom-char $C/c64/chargen-901225-01.bin"
  "pet-2001|commodore|300f|commodore-pet --model 2001 --rom-basic $C/pet/basic-1.901439-09-05-02-06.bin --rom-editor $C/pet/edit-1-n.901439-03.bin --rom-kernal $C/pet/kernal-1.901439-04-07.bin --rom-characters $C/pet/characters-1.901447-08.bin"
  "pet-3032|commodore|300f|commodore-pet --model 3032 --rom-basic $C/pet/basic-2.901465-01-02.bin --rom-editor $C/pet/edit-2-n.901447-24.bin --rom-kernal $C/pet/kernal-2.901465-03.bin --rom-characters $C/pet/characters-2.901447-10.bin"
  "pet-4032|commodore|300f|commodore-pet --model 4032 --rom-basic $C/pet/basic-4.901465-23-20-21.bin --rom-editor $C/pet/edit-4-40-n-60Hz.901499-01.bin --rom-kernal $C/pet/kernal-4.901465-22.bin --rom-characters $C/pet/characters-2.901447-10.bin"
  "cbm-8032|commodore|300f|commodore-cbm-8032 --rom-basic $C/pet/basic-4.901465-23-20-21.bin --rom-editor $C/pet/edit-4-80-b-60Hz.901474-03.bin --rom-kernal $C/pet/kernal-4.901465-22.bin --rom-characters $C/pet/characters-2.901447-10.bin"
  "msx|msx|500f|msx --rom-bios machines/msx/roms/MSX.ROM"
  "colecovision|coleco|600f|colecovision --rom-bios machines/coleco/roms/coleco.rom"
  "gameboy|nintendo|500f|nintendo-game-boy --sram none --rom machines/nintendo/software/scenarios/picture.gb"
  "gameboy-color|nintendo|500f|nintendo-game-boy-color --sram none --rom machines/nintendo/software/scenarios/picture.gbc"
  "nes-smb|nintendo|300f|nes --rom $OUT/smb.nes"
  "snes-smw|nintendo|600f|snes --rom $OUT/smw.sfc"
  "c128|commodore|6000000|c128 --rom-basic $OUT/c128-basic.bin --rom-kernal $C/c128/kernal-318020-05.bin --rom-char $C/c128/chargen-390059-01.bin --rom-c64-basic $C/c128/basic64-901226-01.bin --rom-c64-kernal $C/c128/kernal64-901227-03.bin"
  "zx-spectrum-2a3|sinclair|300f|zx-spectrum-2a3 --firmware auto"
  "cpc664|amstrad|200f|amstrad-cpc664 --rom $A/cpc/cpc664.rom"
  "cpc464plus|amstrad|400f|amstrad-cpc464plus --firmware auto"
  "cpc6128plus|amstrad|400f|amstrad-cpc6128plus --firmware auto"
  "gx4000|amstrad|400f|amstrad-gx4000 --rom machines/amstrad/software/diagnostics/AmstradDiag.cpr"
  "vic20|commodore|300f|commodore-vic20 --firmware auto"
  # Families whose firmware comes from firmware.toml (--firmware auto). These cases are skipped when that family has no roms
  # folder and there is no RomM server to ask, and they have no baseline hash until someone with the ROMs runs --update. The
  # lengths are measured on the first --update (2026-12-10, 2026-12-24), each from a picture looked at. Games named romm:<id> come
  # from the RomM server.
  "atari-800xl|atari|2000000|atari-800xl --rom-os machines/atari/roms/atarixl/altirraos_xl.rom --rom-basic machines/atari/roms/atarixl/altirra_basic.rom"
  "atari-800|atari|300f|atari-800 --rom-os machines/atari/roms/atari800/altirraos_800.rom --rom-basic machines/atari/roms/atari800/altirra_basic.rom"
  "atari-65xe|atari|300f|atari-65xe --rom-os machines/atari/roms/atarixl/altirraos_xl.rom --rom-basic machines/atari/roms/atarixl/altirra_basic.rom"
  "atari-130xe|atari|300f|atari-130xe --rom-os machines/atari/roms/atarixl/altirraos_xl.rom --rom-basic machines/atari/roms/atarixl/altirra_basic.rom"
  "atari-st|atari|4000000|atari-st --firmware auto"
  "atari-ste|atari|1500f|atari-ste --firmware auto"
  "atari-mega-st|atari|1500f|atari-mega-st --firmware auto"
  "amiga-500|amiga|4000000|amiga-500 --firmware auto"
  "amiga-500plus|amiga|400f|amiga-500plus --rom-kickstart romm:fw/281"
  "amiga-1200|amiga|400f|amiga-1200 --firmware auto"
  "amiga-cd32|amiga|800f|amiga-cd32 --firmware auto --disc romm:9903 --backup-ram none"
  "x68000|sharp|400f|sharp-x68000 --firmware auto --sram-file none"
  "x68030|sharp|400f|sharp-x68030 --firmware auto --sram-file none"
  "atari-2600|atari|300f|atari-2600 --rom romm:10142"
  "atari-5200|atari|900f|atari-5200 --firmware auto --rom romm:10911"
  "atari-7800|atari|600f|atari-7800 --rom romm:11093"
  "atari-lynx|atari|900f|atari-lynx --firmware auto --rom romm:11416"
  "genesis|sega|600f|sega-genesis --firmware auto --rom romm:6761"
  "segacd|sega|3000f|sega-cd --firmware auto"
  "sega-32x|sega|900f|sega-32x --firmware auto --rom romm:7579"
  "sms-alexkidd|sega|300f|sega-master-system --rom romm:9371"
  "gg-axbattler|sega|300f|sega-game-gear --rom romm:9656"
  "sg1000-choplifter|sega|300f|sega-sg-1000 --rom $OUT/choplifter.sg"
  "sc3000-choplifter|sega|300f|sega-sc-3000 --rom $OUT/choplifter.sg"
  "neogeo|snk|600f|snk-neo-geo --firmware auto --rom romm:7017"
  "neogeo-mvs|snk|600f|snk-neo-geo-mvs --firmware auto --rom romm:7017"
  "arcade-1942|arcade|600f|arcade --rom machines/arcade/software/1942.zip"
  "arcade-willow|arcade|600f|arcade --rom machines/arcade/software/willow.zip"
  "arcade-dino|arcade|600f|arcade --nvram none --rom machines/arcade/software/dino.zip"
  "arcade-19xx|arcade|600f|arcade --nvram none --rom machines/arcade/software/19xx.zip"
  "arcade-ddonpach|arcade|600f|arcade --nvram none --rom machines/arcade/software/ddonpach.zip"
  "arcade-agallet|arcade|600f|arcade --nvram none --rom machines/arcade/software/agallet.zip"
  "arcade-rtype|arcade|600f|arcade --rom machines/arcade/software/rtype.zip"
  "pcengine|nec|300f|nec-pc-engine --rom romm:7161"
  "pcengine-cd|nec|300f|pcengine-cd --firmware auto --disc machines/nec/software/cd/sfz.chd"
)

declare -A OLD
if [[ -f $BASELINE && $UPDATE -eq 0 ]]; then
  while read -r name hash; do hash="${hash%$'\r'}"; [[ -n ${name:-} ]] && OLD[$name]=$hash; done < "$BASELINE"
fi

fail=0; NEW=()
for entry in "${CASES[@]}"; do
  IFS='|' read -r name fam cycles args <<< "$entry"
  [[ ",$FAMILIES," == *",$fam,"* ]] || continue
  png="$OUT/$name.png"
  first_rom="$(grep -oE "(machines|target/smoke)/[^ ]+" <<< "$args" | head -1 || true)"
  if [[ -n $first_rom && ! -f $first_rom ]]; then echo "skip  $name: $first_rom not present"; continue; fi
  if [[ $args == *"romm:"* && ( -z ${ROMM_URL:-} || -z ${ROMM_TOKEN:-} ) ]]; then echo "skip  $name: needs a RomM server (ROMM_URL, ROMM_TOKEN)"; continue; fi
  if [[ -z $first_rom && $args == *"--firmware auto"* && ! -d machines/$fam/roms && -z ${ROMM_URL:-} ]]; then echo "skip  $name: machines/$fam/roms not present"; continue; fi
  # shellcheck disable=SC2086
  # "100f" = 100 whole frames (a ROM that HALTs for the next frame, like the ZX81's, needs them); a plain number
  # is --max-cycles.
  if [[ $cycles == *f ]]; then run_limit=(--frames "${cycles%f}"); else run_limit=(--max-cycles "$cycles"); fi
  if ! "$APP" $args --headless "${run_limit[@]}" --dump-screen "$png" >"$OUT/$name.log" 2>&1; then
    echo "FAIL  $name: the app did not boot the machine (see target/smoke/$name.log)"; fail=1; continue
  fi
  hash="$(sha "$png")"; NEW+=("$name $hash")
  if [[ $UPDATE -eq 1 ]]; then echo "set   $name $hash"
  elif [[ -z ${OLD[$name]:-} ]]; then echo "NEW   $name $hash (no baseline; run with --update)"; fail=1
  elif [[ ${OLD[$name]} != "$hash" ]]; then echo "DIFF  $name: picture changed (target/smoke/$name.png)"; fail=1
  else echo "ok    $name"; fi
done

if [[ $UPDATE -eq 1 ]]; then
  # keep baseline lines for cases that were not run
  { [[ -f $BASELINE ]] && while read -r n h; do
      keep=1; for l in "${NEW[@]}"; do [[ ${l%% *} == "$n" ]] && keep=0; done
      [[ $keep -eq 1 && -n ${n:-} ]] && echo "$n $h"
    done < "$BASELINE"
    printf '%s\n' "${NEW[@]}"; } | sort > "$BASELINE.tmp" && mv "$BASELINE.tmp" "$BASELINE"
  echo "baseline written: tools/smoke/baseline.sha256"
  exit $fail
fi
[[ $fail -eq 0 ]] && echo "smoke test passed" || { echo "smoke test FAILED" >&2; exit 1; }
