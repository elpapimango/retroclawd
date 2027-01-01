#!/usr/bin/env bash
# Drives a headless debug-pipe session on every machine `rcdd --list-machine` prints: run, registers, screenshot,
# register writes, dumps, disassembly, memory, step, breakpoint, save and load state, quit.
#
#   tools/pipe_check.sh [--no-build] [MACHINE...]
#
# Firmware is found by `--firmware auto`; games come from the local folders or RomM, as in the smoke test. A machine that
# does not start (no firmware or no game on hand) is reported as "not run", never as passed. Logs: target/pipe_check/.
set -uo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
command -v cygpath >/dev/null 2>&1 && ROOT="$(cygpath -m "$PWD")"

BUILD=1
[[ ${1:-} == --no-build ]] && { BUILD=0; shift; }
[[ $BUILD -eq 1 ]] && { tools/build_all.sh --only rcdd >/dev/null || exit 1; }
APP="$ROOT/target/release/rcdd"
OUT="$ROOT/target/pipe_check"
rm -rf "$OUT"; mkdir -p "$OUT"

nes="software/roms/nes/Super Mario Bros. (World).nes"
snes="software/roms/snes/Super Mario World (USA).sfc"
C=machines/commodore/roms
[[ -f $C/c128/basiclo-318018-04.bin ]] && cat $C/c128/basiclo-318018-04.bin $C/c128/basichi-318019-04.bin > "$OUT/c128-basic.bin"

# The arguments a machine starts with.
args_for() {
  case "$1" in
    nintendo-nes) ARGS=(--rom "$nes") ;;
    nintendo-snes) ARGS=(--rom "$snes") ;;
    atari-2600) ARGS=(--rom romm:10142) ;;
    atari-5200) ARGS=(--firmware auto --rom romm:10911) ;;
    atari-7800) ARGS=(--rom romm:11093) ;;
    atari-lynx) ARGS=(--firmware auto --rom romm:11416) ;;
    sega-genesis) ARGS=(--firmware auto --rom romm:6761) ;;
    sega-32x) ARGS=(--firmware auto --rom romm:7579) ;;
    sega-master-system) ARGS=(--rom romm:9371) ;;
    sega-game-gear) ARGS=(--rom romm:9656) ;;
    sega-sg-1000) ARGS=(--rom "$(ls software/roms/sms/*.sg 2>/dev/null | head -1)") ;;
    sega-sc-3000) ARGS=(--rom "$(ls software/roms/sms/*.sc 2>/dev/null | head -1)") ;;
    snk-neo-geo|snk-neo-geo-mvs) ARGS=(--firmware auto --rom romm:7017) ;;
    arcade) ARGS=(--rom machines/arcade/software/1942.zip) ;;
    nec-pc-engine) ARGS=(--rom romm:7161) ;;
    nec-pc-engine-cd) ARGS=(--firmware auto --disc machines/nec/software/cd/sfz.chd) ;;
    commodore-pet) ARGS=(--rom-basic $C/pet/basic-4.901465-23-20-21.bin --rom-editor $C/pet/edit-4-40-n-60Hz.901499-01.bin --rom-kernal $C/pet/kernal-4.901465-22.bin --rom-characters $C/pet/characters-2.901447-10.bin) ;;
    commodore-cbm-8032) ARGS=(--rom-basic $C/pet/basic-4.901465-23-20-21.bin --rom-editor $C/pet/edit-4-80-b-60Hz.901474-03.bin --rom-kernal $C/pet/kernal-4.901465-22.bin --rom-characters $C/pet/characters-2.901447-10.bin) ;;
    msx) ARGS=(--rom-bios machines/msx/roms/MSX.ROM) ;;
    colecovision) ARGS=(--rom-bios machines/coleco/roms/coleco.rom) ;;
    nintendo-game-boy) ARGS=(--sram none --rom machines/nintendo/software/scenarios/picture.gb) ;;
    nintendo-game-boy-color) ARGS=(--sram none --rom machines/nintendo/software/scenarios/picture.gbc) ;;
    commodore-c64) ARGS=(--rom-kernal $C/c64/kernal-901227-03.bin --rom-basic $C/c64/basic-901226-01.bin --rom-char $C/c64/chargen-901225-01.bin) ;;
    commodore-c128) ARGS=(--rom-basic "$OUT/c128-basic.bin" --rom-kernal $C/c128/kernal-318020-05.bin --rom-char $C/c128/chargen-390059-01.bin --rom-c64-basic $C/c128/basic64-901226-01.bin --rom-c64-kernal $C/c128/kernal64-901227-03.bin) ;;
    atari-800) ARGS=(--rom-os machines/atari/roms/atari800/altirraos_800.rom --rom-basic machines/atari/roms/atari800/altirra_basic.rom) ;;
    amstrad-cpc664) ARGS=(--rom machines/amstrad/roms/cpc/cpc664.rom) ;;
    atari-800xl|atari-65xe|atari-130xe) ARGS=(--rom-os machines/atari/roms/atarixl/altirraos_xl.rom --rom-basic machines/atari/roms/atarixl/altirra_basic.rom) ;;
    amstrad-gx4000) ARGS=(--rom machines/amstrad/software/diagnostics/AmstradDiag.cpr) ;;
    sharp-*) ARGS=(--firmware auto --sram-file none) ;;
    amiga-cd32) ARGS=(--firmware auto --backup-ram none) ;;
    amiga-500plus) ARGS=(--rom-kickstart romm:fw/281) ;;
    *) ARGS=(--firmware auto) ;;
  esac
}

if [[ $# -gt 0 ]]; then MACHINES=("$@"); else
  mapfile -t MACHINES < <("$APP" --list-machine | tr -d '\r' |
    awk '/^arcade:/ { print "arcade"; games = 1; next } /^[a-z]/ { games = 0 } !games && /^- / { print $2 }')
fi
[[ ${#MACHINES[@]} -gt 0 ]] || { echo "no machines listed" >&2; exit 1; }

passed=0; failed=0; skipped=0
for m in "${MACHINES[@]}"; do
  args_for "$m"
  pipe="pipecheck-$$-$m"
  log="$OUT/$m.log"
  "$APP" "$m" "${ARGS[@]}" --headless --debugger "debug-pipe:name=$pipe" >"$log" 2>&1 &
  pid=$!
  up=0
  for _ in $(seq 1 300); do
    grep -q 'debug-pipe: listening' "$log" 2>/dev/null && { up=1; break; }
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  if [[ $up -eq 0 ]]; then
    echo "not run  $m: $(grep -v '^firmware:' "$log" | tail -1 | cut -c1-150)"
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; skipped=$((skipped + 1)); continue
  fi
  errors=()
  ask() { # prints the answer; a refusal is recorded
    local answer
    if ! answer=$(timeout 60 "$APP" ctl --pipe "$pipe" "$@" 2>&1); then
      errors+=("$*: $(head -1 <<< "$answer" | cut -c1-120)")
    fi
    REPLY="$answer"; printf '> %s\n%s\n' "$*" "$answer" >>"$log"
  }
  # every machine has all its dumps and a log of its register writes
  ask LOG_WRITES all "$OUT/$m.writes"
  ask RUN 120;                          [[ $REPLY == *frame=120* ]] || errors+=("RUN 120 ended at: $REPLY")
  ask LAYERS
  if [[ -n $REPLY ]]; then
    ask LAYERS next;                    [[ $(grep -c 'on$' <<< "$REPLY") -eq 1 ]] || errors+=("LAYERS next: $REPLY")
    ask LAYERS all;                     [[ $REPLY != *off* ]] || errors+=("LAYERS all: $REPLY")
  fi
  ask LOG_WRITES OFF
  grep -q '^# frame line cycle' "$OUT/$m.writes" 2>/dev/null || errors+=("no write log")
  ask DUMP list;                        [[ -n $REPLY ]] || errors+=("DUMP list is empty")
  ask DUMP registers;                   [[ -n $REPLY ]] || errors+=("DUMP registers is empty")
  ask REGS;                             [[ -n $REPLY ]] || errors+=("REGS is empty")
  ask SCREENSHOT "$OUT/$m.png";         [[ -s $OUT/$m.png ]] || errors+=("no screenshot file")
  ask DISASM;                           [[ -n $REPLY ]] || errors+=("DISASM is empty")
  ask READ 0 16
  ask STEP;                             [[ $REPLY == *stepped* ]] || errors+=("STEP said: $REPLY")
  pc=$(grep -o 'pc=0x[0-9A-F]*' <<< "$REPLY" | cut -d= -f2)
  ask BREAK "${pc:-0}"
  ask RUN 30
  ask UNBREAK ALL
  ask DO "save_state=$OUT/$m.state";    [[ -s $OUT/$m.state ]] || errors+=("no state file")
  ask DO "load_state=$OUT/$m.state"
  ask QUIT
  for _ in $(seq 1 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
  if kill -0 "$pid" 2>/dev/null; then errors+=("still running after QUIT"); kill "$pid"; fi
  wait "$pid" 2>/dev/null
  if [[ ${#errors[@]} -eq 0 ]]; then echo "ok       $m"; passed=$((passed + 1))
  else echo "FAIL     $m"; printf '           %s\n' "${errors[@]}"; failed=$((failed + 1)); fi
done
echo "$passed ok, $failed failed, $skipped not run"
[[ $failed -eq 0 ]]
