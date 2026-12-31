"""Builds a probe of how long a CIA's serial register takes to shift bytes out and runs it in VICE's x64sc (a black box).

    sdr_probe.py DIR [--rcasm PATH] [--x64sc PATH]

DIR gets sdr.prg and sdr.bin, the memory $4000-$40FF it leaves in VICE; `crates/machines/c64/tests/sdr_probe.rs` compares.
For three timer values and nine starting cycles: how many turns of a nine-cycle loop pass until the ICR shows the serial
flag after one byte, and after each of two bytes written together."""

import argparse, pathlib, re, subprocess

from vic_timing import pad

LATCHES = (3, 7, 24)


def source():
    out = ["* = $1000", " sei\n lda #$7f\n sta $dc0d\n sta $dd0d\n lda #0\n sta $d011\n ldx #0\nw: dey\n bne w\n dex\n bne w"]
    n = at = 0

    def poll():
        nonlocal n, at
        n += 1
        at += 1
        return f" ldx #0\np{n}: inx\n lda $dd0d\n and #8\n beq p{n}\n stx ${0x4000 + at - 1:04x}"

    for latch in LATCHES:
        for count in (1, 2):
            for delay in range(9):
                out.append(f" lda #0\n sta $dd0e\n lda $dd0d\n lda #{latch}\n sta $dd04\n lda #0\n sta $dd05\n lda #$51\n sta $dd0e")
                out += [" lda #$a5\n sta $dd0c"] * count
                out.append(pad(delay + 2))
                out += [poll() for _ in range(count)]
    out.append("end: jmp end")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir", type=pathlib.Path)
    ap.add_argument("--rcasm", default="rcasm")
    ap.add_argument("--x64sc", default="x64sc")
    args = ap.parse_args()
    args.dir.mkdir(parents=True, exist_ok=True)
    (args.dir / "sdr.asm").write_text(source())
    subprocess.run([args.rcasm, "sdr.asm", "--cpu", "6502", "-f", "prg", "-o", "sdr.prg", "--symbols", "sdr.sym", "--force"],
                   cwd=args.dir, check=True)
    end = re.search(r"^end = \$(\w+)", (args.dir / "sdr.sym").read_text(), re.M)[1]
    (args.dir / "sdr.mon").write_text('bsave "sdr.bin" 0 4000 40ff\nquit\n')
    (args.dir / "start.mon").write_text("")
    (args.dir / "sdr.bin").unlink(missing_ok=True)
    subprocess.run(
        [args.x64sc, "-default", "-warp", "-sounddev", "dummy", "-raminitstartvalue", "0", "-raminitvalueinvert", "0",
         "-raminitpatterninvert", "0", "-initbreak", f"0x{end}", "-moncommands", "sdr.mon", "-limitcycles", "60000000",
         "-autostartprgmode", "1", "-keybuf", "sys4096\\x0d", "-autostart", "sdr.prg"],
        cwd=args.dir, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=110)
    assert (args.dir / "sdr.bin").stat().st_size == 0x100


if __name__ == "__main__":
    main()
