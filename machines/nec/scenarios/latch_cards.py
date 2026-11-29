"""Test cards for the video controller's own frames and vertical latching (fact V19): each sets registers at a chosen moment and counts status polls
(LDA $0000 / AND #$20 / BNE, the flag cleared by the read) to each of the next four vertical blanks. Results: words at $40..
(polls to blank 1..4 after the write; the first counts from the write).

    latch_cards.py OUTDIR [CASE ...]   writes NAME.asm/.toml per case into OUTDIR (not committed), builds them with rcld,
                                       runs the probe and both Beetle cores, prints the polls to each blank side by side

Paths: RCLD (retroclawd-tools' rcld), RC_ORACLE_CORES. Needs a release build of the probe.
"""
import os, struct, subprocess, sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
CARDS = REPO / "machines" / "nec" / "scenarios" / "cards"
RCLD = os.environ.get("RCLD", str(REPO.parent / "retroclawd-tools" / "target" / "release" / "rcld.exe"))
CORES = Path(os.environ.get("RC_ORACLE_CORES", str(REPO.parent / "Emulators" / "RetroArch-Win64" / "cores")))
OUT = Path(sys.argv[1])
OUT.mkdir(parents=True, exist_ok=True)
TOML = (CARDS / "timerpoll.toml").read_text(encoding="utf-8")


def regs(vpr, vdw, vcr):
    return (f"    vdc $0C,${vpr & 0xFF:02X},${vpr >> 8:02X}\n    vdc $0D,${vdw & 0xFF:02X},${vdw >> 8:02X}\n"
            f"    vdc $0E,${vcr & 0xFF:02X},$00\n")


def card(name, at_start=None, wait_blanks=0, delay=0, write=None, fine=0):
    """at_start: registers written at power-on; then wait `wait_blanks` blanks, `delay` x 256 delay-loop passes, write
    `write`, then measure."""
    src = '    .include "' + (CARDS / "common.inc").as_posix() + '"\n    .org $E000\nstart:\n    preamble\n'
    src += "    st0 #5\n    st1 #8\n    st2 #0\n"
    if at_start:
        src += regs(*at_start)
    for k in range(wait_blanks):
        src += f"@w{k}:\n    lda $0000\n    and #$20\n    beq @w{k}\n"
    if delay:
        src += f"    ldy #{delay}\n@d1:\n    ldx #0\n@d2:\n    dex\n    bne @d2\n    dey\n    bne @d1\n"
    for f in range(fine // 255):
        src += f"    ldx #255\n@f{f}:\n    dex\n    bne @f{f}\n"
    if fine % 255:
        src += f"    ldx #{fine % 255}\n@fr:\n    dex\n    bne @fr\n"
    if write:
        src += regs(*write)
    src += """    ldx #0
@count:
    stz $40,x
    stz $41,x
@poll:
    lda $0000
    and #$20
    bne @next
    inc $40,x
    bne @poll
    inc $41,x
    bra @poll
@next:
    inx
    inx
    cpx #12
    bne @count
spin:
    bra spin
    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
"""
    (OUT / f"{name}.asm").write_text(src, encoding="utf-8")
    (OUT / f"{name}.toml").write_text(TOML.replace("timerpoll.asm", f"{name}.asm").replace("timerpoll", name), encoding="utf-8")
    subprocess.run([RCLD, "build", f"{name}.toml", "-o", f"{name}.pce", "--force"], cwd=OUT, check=True, capture_output=True)


USUAL = (0x0F02, 0xEF, 3)
SHORT = (0x0F02, 0x7F, 3)       # 128 lines
LATE = (0x1F02, 0xEF, 3)        # display 16 lines later
CASES = {
    "a_none": {},
    "b_atonce": {"at_start": USUAL},
    "c_after1": {"wait_blanks": 1, "write": USUAL},
    "d_after1_d50": {"wait_blanks": 1, "delay": 50, "write": USUAL},
    "e_after1_d150": {"wait_blanks": 1, "delay": 150, "write": USUAL},
    "f_steady_short_now": {"at_start": USUAL, "wait_blanks": 3, "write": SHORT},
    "g_steady_short_d50": {"at_start": USUAL, "wait_blanks": 3, "delay": 50, "write": SHORT},
    "h_steady_short_d150": {"at_start": USUAL, "wait_blanks": 3, "delay": 150, "write": SHORT},
    "i_steady_late_now": {"at_start": USUAL, "wait_blanks": 3, "write": LATE},
    "j_steady_late_d150": {"at_start": USUAL, "wait_blanks": 3, "delay": 150, "write": LATE},
}

for vpr in (0x0002, 0x0000, 0x0F00, 0x0F02, 0x0F05, 0x1302, 0x1702):
    for vdw in (0x00, 0x01, 0x02, 0x0A, 0x7F, 0xEF):
        CASES[f"s_{vpr:04X}_{vdw:02X}"] = {"at_start": USUAL, "wait_blanks": 3, "write": (vpr, vdw, 3)}

for vcr in (0, 1, 2, 3, 4, 10, 100, 200, 255):
    CASES[f"v_{vcr:03d}"] = {"at_start": USUAL, "wait_blanks": 3, "write": (0x0F02, 0x0A, vcr)}
for vsw, vds in ((0, 0), (1, 0), (0, 1), (5, 0), (0, 5), (31, 0), (0, 31)):
    CASES[f"p_{vsw:02d}_{vds:02d}"] = {"at_start": USUAL, "wait_blanks": 3, "write": (vds << 8 | vsw, 0x0A, 3)}

for vdw in (0x3F, 0x5F, 0x6F, 0x74, 0x77, 0x79, 0x7B, 0x7F, 0x9F):
    CASES[f"w_{vdw:02X}"] = {"at_start": USUAL, "wait_blanks": 3, "write": (0x0F02, vdw, 3)}

# from the blank on line 259: 3 lines to the sync, then k more, then VDW $7F (76 fine passes a line)
for k in range(0, 9):
    CASES[f"l_{k}"] = {"at_start": USUAL, "wait_blanks": 3, "fine": 76 * 3 + 76 * k, "write": (0x0F02, 0x7F, 3)}
for k in range(0, 9):
    CASES[f"q_{k}"] = {"at_start": USUAL, "wait_blanks": 3, "fine": 76 * 3 + 76 * k, "write": (0x1F02, 0xEF, 3)}

if __name__ == "__main__":
    only = sys.argv[2:] or list(CASES)
    for name in only:
        card(name, **CASES[name])
        pce = str(OUT / f"{name}.pce")
        res = {}
        env = dict(os.environ, ROM=pce, FRAMES="20", RAMOUT=str(OUT / f"{name}.ours"), OUT=str(OUT / "x.ppm"))
        subprocess.run([str(REPO / "target" / "release" / "examples" / "probe.exe")], env=env, capture_output=True)
        for core in ("mednafen_pce_fast", "mednafen_pce"):
            subprocess.run([sys.executable, "-I", str(REPO / "rctools" / "scripts" / "libretro_run.py"),
                            str(CORES / f"{core}_libretro.dll"), pce, "--frames", "20", "--out-ram",
                            str(OUT / f"{name}.{core}")], capture_output=True)
        for tag, path in (("ours", f"{name}.ours"), ("fast", f"{name}.mednafen_pce_fast"), ("acc", f"{name}.mednafen_pce")):
            p = OUT / path
            res[tag] = [struct.unpack_from("<H", p.read_bytes(), 0x40 + 2 * i)[0] for i in range(6)] if p.exists() else None
        print(f"{name:22} ours {res['ours']}  fast {res['fast']}  acc {res['acc']}", flush=True)
