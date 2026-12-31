"""Builds probes of the VIC-I's display and bus and runs them in VICE's xvic (a black box).

    vic_probe.py DIR [--rcasm PATH] [--xvic PATH]

DIR gets, for every case and standard, NAME-REGION.prg and what it leaves in VICE: NAME-REGION.rgb, the picture (its
first four bytes: width and height), or NAME-REGION.bin, the results at $1800-$1BFF. `crates/machines/vic20/tests/
vic_probe.rs` compares ours with them. A picture case writes registers at chosen cycles of every frame (CASES)."""

import argparse, pathlib, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[3] / "rctools" / "scripts"))
from capture_vice_screen import decode_png  # noqa: E402

ROMS = HERE.parents[1] / "roms" / "vic20"
# region: (cycles a line, cycles a frame, $9000, $9001)
REGIONS = {"pal": (71, 22152, 12, 38), "ntsc": (65, 16965, 5, 25)}


def spread(register, values, first, step, count):
    """Writes `values` in turn in `count` lines from line `first`, each time `step` cycles later in the line."""
    return [(first + i * 2, 3 + i * step, register, values[i % len(values)]) for i in range(count)]


def cases(left, top):
    """name: writes as (line of the frame, cycle, register, value); lines count from two above the window."""
    window = [(2 + 8 * row, 60, 0x900F, 0x1B) for row in range(3)]
    return {
        "still": [],
        "border": spread(0x900F, [0x1A, 0x4C, 0x7F, 0x18], 4, 1, 60),
        "reverse": spread(0x900F, [0x13, 0x1B], 4, 1, 60),
        "auxiliary": spread(0x900E, [0x20, 0x70, 0x50], 4, 1, 60),
        "columns": spread(0x9002, [0x96, 0x8A, 0x9A, 0x80, 0xA8], 4, 1, 60),
        "left": spread(0x9000, [left, left + 6, left + 1, left + 12], 4, 1, 60) + window,
        "bases": spread(0x9005, [0xF0, 0xF2, 0xE1, 0xF0], 4, 1, 60),
        "height": spread(0x9003, [0x2E, 0x2F], 4, 1, 60),
        "top": spread(0x9001, [top + 20, top, 0], 2, 1, 40),
        "rows": [(20, 30, 0x9003, 0x08), (100, 30, 0x9003, 0x0A)],
        "blank": [(12, 60, 0x9002, 0x80), (40, 60, 0x9002, 0x96), (60, 30, 0x9000, 0x7F), (90, 60, 0x9000, left)],
    }


def delay(cycles):
    """Exactly so many cycles; changes X, Y and the flags."""
    if cycles == 0:
        return ""
    if cycles < 26:
        assert cycles != 1
        return " nop\n" * ((cycles - cycles % 2 * 3) // 2) + " bit $fe\n" * (cycles % 2)
    outer, rest = divmod(cycles - 24, 1284)
    inner, rest = divmod(rest, 5)
    if inner == 256:
        inner, rest = 255, rest + 5
    if rest == 1:
        inner, rest = (inner - 1, 6) if inner else (0, 1)
        if rest == 1:
            return delay(cycles - 2) + " nop\n"
    return f" ldx #{(inner + 1) & 255}\n ldy #{outer + 1}\n jsr pause\n" + delay(rest)


def setup(left, top):
    registers = [left, top, 0x96, 0x2E, None, 0xF0, None, None, None, None, 0, 0, 0, 0, 0xA0, 0x1B]
    return " sei\n lda #$7f\n sta $911e\n sta $912e\n" + "".join(
        f" lda #{v}\n sta ${0x9000 + i:04x}\n" for i, v in enumerate(registers) if v is not None) + """
 ldx #0
fill: txa
 sta $9600,x
 sta $9700,x
 asl a
 asl a
 asl a
 stx $fd
 clc
 adc $fd
 sta $1e00,x
 eor #$55
 sta $1f00,x
 sta $1a00,x
 eor #$0f
 sta $1b00,x
 inx
 bne fill
"""


def sync(cycles, line):
    """Falls out in the cycle in which the raster register has just reached `line`: the loop reads it one cycle earlier
    in every frame."""
    return f"""
wait0: lda $9004
 cmp #{line // 2 - 1}
 bne wait0
wait1: lda $9004
 cmp #{line // 2}
 bne wait1
 bit $fe
again:
{delay(cycles - 1 - 9)} lda $9004
 cmp #{line // 2}
 beq again
"""


PAUSE = """
 .org $1100
pause: dex
 bne pause
 dey
 bne pause
 rts
"""


def picture(writes, cycles, frame, left, top):
    first = top * 2 - 2
    code, now = "", 0
    events = sorted((line * cycles + cycle, register, value) for line, cycle, register, value in writes)
    # At the end of the frame everything is put back.
    reset = [(0x9000, left), (0x9001, top), (0x9002, 0x96), (0x9003, 0x2E), (0x9005, 0xF0), (0x900E, 0xA0), (0x900F, 0x1B)]
    at = 190 * cycles
    events += [(at + 10 * i, r, v) for i, (r, v) in enumerate(reset)]
    for when, register, value in events:
        gap = when - now - 6
        if gap < 0 or gap == 1:
            gap = 0 if gap < 0 else 2
        code += delay(gap) + f" lda #{value}\n sta ${register:04x}\n"
        now += gap + 6
    return (" .org $1200\n jmp start\n" + PAUSE + " .org $1203\nstart:\n" + setup(left, top) + sync(frame, first)
            + "frame:\n" + code + delay(frame - now - 3) + " jmp frame\n")


def results(cycles, frame, left, top):
    """What a CPU sees: the raster registers, the light pen latched by each cycle, and the bus where nothing answers."""
    stub = " .org $1001\n .word $100c\n .word 10\n .byte $9e,\"4608\",0,0,0\n"  # 10 SYS4608
    out = stub + " .org $1200\n jmp start\n" + PAUSE + " .org $1203\nstart:\n" + setup(left, top)
    out += " lda #0\n sta $fb\n" + sync(frame, top * 2 + 20) + "next:\n"
    # An iteration is one frame and one cycle, so everything happens a cycle later in each.
    # The first read is a line late: $9004 changes every other line.
    body, used = delay(cycles), cycles
    reads = [(0x9004, 0x1800), (0x9003, 0x1880), (0x9400, 0x1900), (0x9800, 0x1980)]
    for source, target in reads:
        body += f" ldx $fb\n lda ${source:04x}\n sta ${target:04x},x\n" + delay(2 * cycles - 12)
        used += 2 * cycles
    # The pen: PA5 low, a moment later the latch, then high again.
    body += " lda #$20\n sta $9113\n lda #0\n sta $9111\n" + delay(20)
    body += " ldx $fb\n lda $9006\n sta $1a00,x\n lda $9007\n sta $1a80,x\n lda #$20\n sta $9111\n"
    used += 12 + 20 + 3 + 9 + 9 + 6
    body += " inc $fb\n lda $fb\n cmp #128\n beq done\n"
    used += 5 + 3 + 2 + 2
    return out + body + delay(frame + 1 - used - 3) + " jmp next\ndone: jmp done\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir", type=pathlib.Path)
    ap.add_argument("--rcasm", default="rcasm")
    ap.add_argument("--xvic", default="xvic")
    ap.add_argument("--only", default="")
    args = ap.parse_args()
    args.dir.mkdir(parents=True, exist_ok=True)
    jobs = []
    for region, (cycles, frame, left, top) in REGIONS.items():
        programs = {name: picture(writes, cycles, frame, left, top) for name, writes in cases(left, top).items()}
        programs["registers"] = results(cycles, frame, left, top)
        for name, text in programs.items():
            if args.only and name != args.only:
                continue
            stem = f"{name}-{region}"
            (args.dir / f"{stem}.asm").write_text(text)
            subprocess.run([args.rcasm, f"{stem}.asm", "--cpu", "6502", "-f", "prg", "-o", f"{stem}.prg", "--force"], cwd=args.dir, check=True)
            script = f'load "{stem}.prg" 0\n' + "g 1200\n"
            (args.dir / f"{stem}.mon").write_text(script)
            jobs.append((name, region, stem))
    kernals = {"pal": "kernal-901486-07.bin", "ntsc": "kernal-901486-06.bin"}
    while jobs:
        batch, jobs = jobs[:8], jobs[8:]
        runs = []
        for name, region, stem in batch:
            for old in ("png", "rgb", "bin"):
                (args.dir / f"{stem}.{old}").unlink(missing_ok=True)
            cmd = [args.xvic, "-default", "-console", f"-{region}", "-memory", "none", "-basic", str(ROMS / "basic-901486-01.bin"),
                   "-chargen", str(ROMS / "chargen-901460-03.bin"), "-kernal", str(ROMS / kernals[region]), "+sound", "-warp",
                   "-drive8type", "0", "-moncommands", f"{stem}.mon"]
            if name == "registers":
                program = (args.dir / f"{stem}.prg").read_bytes()
                end = int.from_bytes(program[:2], "little") + len(program) - 2 - 3
                (args.dir / f"{stem}.mon").write_text(f'bsave "{stem}.bin" 0 1800 1bff\nquit\n')
                cmd += ["-initbreak", f"0x{end:04x}", "-autostartprgmode", "1", "-autostart", f"{stem}.prg"]
            else:
                cmd += ["-initbreak", "ready", "-exitscreenshot", f"{stem}.png"]
            cmd += ["-limitcycles", "12000000"]
            runs.append(subprocess.Popen(cmd, cwd=args.dir, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
        for run in runs:
            run.wait(timeout=100)
        for name, region, stem in batch:
            if name == "registers":
                assert (args.dir / f"{stem}.bin").is_file(), f"no dump from {stem}"
                continue
            width, height, rows = decode_png((args.dir / f"{stem}.png").read_bytes())
            half = [b"".join(row[x : x + 3] for x in range(0, len(row), 6)) for row in rows]
            (args.dir / f"{stem}.rgb").write_bytes(
                (width // 2).to_bytes(2, "little") + height.to_bytes(2, "little") + b"".join(half))


if __name__ == "__main__":
    main()
