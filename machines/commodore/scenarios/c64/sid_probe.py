#!/usr/bin/env python3
"""SID probes: small 6510 programs that sample voice 3's waveform (OSC3, $D41B) or envelope (ENV3, $D41C) every 16
cycles with the screen off, run in VICE's x64sc (a black box) and in retroclawd, and their memory dumps compared.

    sid_probe.py run  OUTDIR [--case NAME] [--x64sc PATH] [--rcdd PATH]
    sid_probe.py list

Each case writes OUTDIR/<case>.<model>.{vice,ours}.bin (32 KiB from $4000). Standard library only.

VICE clocks reSID only while a sound driver that consumes samples is open: with `+sound`, `-warp` or the `dummy` driver
$D41B and $D41C read values that have nothing to do with the chip, so the probe uses the (silent) `dump` driver.
"""
import argparse
import re
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BUFFER, SIZE = 0x4000, 0x8000


class Code:
    """Emits 6502 bytes from $0801 behind a `SYS 2061` line."""

    def __init__(self):
        self.b = bytearray(bytes.fromhex("0b080a009e32303631000000"))

    @property
    def pc(self):
        return 0x0801 + len(self.b)

    def op(self, *data):
        self.b += bytes(data)

    def poke(self, addr, value):
        self.op(0xA9, value, 0x8D, addr & 255, addr >> 8)

    def delay(self, cycles):
        """Waits exactly `cycles` (at least 40, or 0)."""
        if not cycles:
            return
        big = 0
        while cycles - 30 > 1290:  # ldx #0 / dex / bne = 1281 cycles when the branch stays in its page
            while (self.pc + 2) & 0xFF > 0xF8:
                self.op(0xEA)
                cycles -= 2
            self.op(0xA2, 0, 0xCA, 0xD0, 0xFD)
            cycles -= 1281
            big += 1
            if big > 200:
                raise ValueError("delay too long: use wait_frames")
        if cycles % 2:
            self.op(0x24, 0x02)
            cycles -= 3
        self.op(*([0xEA] * (cycles // 2)))

    def frames(self, count):
        """Waits for `count` passes of raster line $80 (a PAL frame each)."""
        while (self.pc + 2) & 0xFF > 0xE0:
            self.op(0xEA)
        self.op(0xA2, count, 0xAD, 0x12, 0xD0, 0xC9, 0x80, 0xD0, 0xF9, 0xAD, 0x12, 0xD0, 0xC9, 0x90, 0xD0, 0xF9,
                0xCA, 0xD0, 0xEF)

    def sample(self, reg, page, pages):
        for p in range(page, page + pages):
            while (self.pc + 2) & 0xFF > 0xF0:
                self.op(0xEA)
            self.op(0xA2, 0)
            top = self.pc
            self.op(0xAD, reg, 0xD4, 0x9D, 0, p, 0xEA, 0xE8, 0xD0, (top - (self.pc + 10)) & 255)


def program(steps):
    c = Code()
    c.op(0x78)
    c.poke(0xDC0D, 0x7F)
    c.poke(0xDD0D, 0x7F)
    c.op(0xAD, 0x0D, 0xDC, 0xAD, 0x0D, 0xDD)
    c.poke(0xD011, 0)
    c.op(0xA9, 0x35, 0x85, 0x01)
    c.frames(3)  # so the screen is off and the DMA has stopped
    for r in range(0x19):
        c.poke(0xD400 + r, 0)
    page = BUFFER >> 8
    for step in steps:
        if step[0] == "w":
            c.poke(0xD400 + step[1], step[2])
        elif step[0] == "d":
            c.delay(step[1])
        elif step[0] == "f":
            c.frames(step[1])
        else:
            c.sample(step[1], page, step[2])
            page += step[2]
    c.op(0xA9, page, 0x85, 0x02)  # where the samples end
    done = c.pc
    c.op(0x4C, done & 255, done >> 8)
    assert c.pc < BUFFER and page <= (BUFFER + SIZE) >> 8, hex(c.pc)
    return bytes([1, 8]) + bytes(c.b), done


def wave(control, pulse=0, freq=0x0100):
    """One whole waveform cycle: 4096 steps of 16 clocks, one sample each (16 pages), from an accumulator at zero."""
    return [("w", 18, 8), ("w", 14, freq & 255), ("w", 15, freq >> 8), ("w", 16, pulse & 255), ("w", 17, pulse >> 8),
            ("d", 5000), ("w", 18, control), ("s", 0x1B, 17)]


def env(ad, sr, on, off=0, before=()):
    return [*before, ("w", 19, ad), ("w", 20, sr), ("w", 18, 0x11), ("s", 0x1C, on), ("w", 18, 0x10), ("s", 0x1C, off)]


CASES = {
    "saw": wave(0x20), "tri": wave(0x10), "tri_saw": wave(0x30), "pulse_tri": wave(0x50), "pulse_saw": wave(0x60),
    "pulse_tri_saw": wave(0x70), "noise": wave(0x80, freq=0x4000), "pulse_half": wave(0x40, 0x800),
    # What the test bit does to the noise register: two short pulses, and one long enough to refill it.
    "noise_test_twice": [("w", 18, 8), ("d", 300), ("w", 18, 0), ("d", 100), *wave(0x80, freq=0x4000)],
    "noise_test_1": [("w", 18, 8), ("f", 1), *wave(0x80, freq=0x4000)],
    "noise_test_3": [("w", 18, 8), ("f", 3), *wave(0x80, freq=0x4000)],
    "noise_test_long": [("w", 18, 8), ("f", 60), *wave(0x80, freq=0x4000)],
    "env_fast": env(0x00, 0x80, 32, 32), "env_mid": env(0x22, 0x42, 64, 64),
    # The delay makes sure the release takes a few steps: an attack that starts at 255 wraps to zero instead.
    "env_sustain_down": [*env(0x00, 0xF0, 8, 0), ("d", 200), ("w", 18, 0x11), ("w", 20, 0x80), ("s", 0x1C, 8), ("w", 20, 0xF0),
                         ("s", 0x1C, 8)],
    # The rate counter is past the new period when the attack starts, so it has to run round first.
    "env_delay_bug": env(0x00, 0xF0, 128, 0, before=[("w", 20, 0x0F), ("d", 9001)]),
    "env_delay_decay": env(0x90, 0x00, 64, 64),
    # 510000 cycles of the slowest attacks: a period one off shows as steps that drift.
    **{f"env_rate_{r:x}": env(r << 4, 0xF0, 128) for r in (9, 10, 11, 12, 13, 14, 15)},
    "env_retrigger": [*env(0x02, 0xA5, 16, 7), ("w", 18, 0x11), ("s", 0x1C, 64)],
}


# Heard, not read back: a 100 Hz sawtooth held for STEP_FRAMES a setting, first past the filter, then through its low pass
# at each cutoff (resonance 0), then at each resonance (cutoff 1024). A click (volume 0 for two frames) marks the start.
STEP_FRAMES = 12
CUTOFFS = [*range(0, 2048, 128), 2047]
SETTINGS = [None, *((c, 0) for c in CUTOFFS), *((1024, r) for r in range(1, 16))]


def filter_steps(mode=0x10):
    steps = [("w", 5, 0), ("w", 6, 0xF0), ("w", 0, 0xA5), ("w", 1, 0x06), ("w", 4, 0x21), ("w", 24, 0), ("f", 10)]
    for setting in SETTINGS:
        if setting is None:
            steps += [("w", 23, 0), ("w", 24, 0x0F)]
        else:
            cutoff, res = setting
            steps += [("w", 21, cutoff & 7), ("w", 22, cutoff >> 3), ("w", 23, res << 4 | 1), ("w", 24, mode | 0x0F)]
        steps.append(("f", STEP_FRAMES))
    return steps + [("w", 24, 0), ("f", 5)]


SOUND_CASES = {"filter_lp": filter_steps()}


def run(case, model, args, out):
    prg, done = program({**CASES, **SOUND_CASES}[case])
    stem = f"{case}.{model}"
    path = (out / f"{stem}.prg").resolve()
    path.write_bytes(prg)
    if args.x64sc:
        dump = (out / f"{stem}.vice.bin").resolve()
        dump.unlink(missing_ok=True)
        mon = (out / f"{stem}.mon").resolve()
        mon.write_text(f'break exec ${done:04x}\ncommand 1 "bsave \\"{dump.as_posix()}\\" 0 ${BUFFER:04x} '
                       f'${BUFFER + SIZE - 1:04x}"\n')
        record = (out / f"{stem}.vice.wav").resolve()
        wav = ["-soundrecdev", "wav", "-soundrecarg", str(record)] if case in SOUND_CASES else []
        vice = subprocess.Popen([args.x64sc, "-default", "-sound", "-sounddev", "dump", "-soundarg",
                                 str(mon) + ".snd", *wav, "-pal", "-sidenginemodel",
                                 {"6581": "256", "8580": "257"}[model], "-limitcycles", "20000000", "-moncommands",
                                 str(mon), "-autostartprgmode", "1", "-autostart", str(path)],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, cwd=out)
        # The monitor stays open after the dump: end this VICE as soon as the file is whole.
        end = time.monotonic() + 60
        while time.monotonic() < end and vice.poll() is None:
            if dump.exists() and dump.stat().st_size == SIZE:
                break
            time.sleep(0.1)
        vice.kill()
        vice.wait()
        Path(str(mon) + ".snd").unlink(missing_ok=True)
    if args.rcdd:
        text = subprocess.run([args.rcdd, "c64", "--firmware", "auto", "--sid-model", model, "--headless", "--frames",
                               "700", "--program", str(path), "--run", "true", "--type-after", "150", "--type", "RUN\n",
                               "--dump-memory", f"0x{BUFFER:X}:{SIZE}"],
                              capture_output=True, text=True, timeout=120, check=False).stdout
        data = bytearray()
        for line in text.splitlines():
            found = re.match(r"\s*(?:0x)?([0-9A-Fa-f]{4,8}):?\s+((?:[0-9A-Fa-f]{2}\s+)+)", line + " ")
            if found:
                data += bytes.fromhex(found[2])
        (out / f"{stem}.ours.bin").write_bytes(data)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("what", choices=["run", "list"])
    p.add_argument("out", nargs="?", type=Path)
    p.add_argument("--case")
    p.add_argument("--x64sc")
    p.add_argument("--rcdd")
    args = p.parse_args()
    if args.what == "list":
        print("\n".join([*CASES, *SOUND_CASES]))
        return
    args.out.mkdir(parents=True, exist_ok=True)
    jobs = [(c, m) for c in [*CASES, *SOUND_CASES] if not args.case or c == args.case for m in ("6581", "8580")]
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(lambda j: run(*j, args, args.out), jobs))
    for c, m in jobs:
        files = [args.out / f"{c}.{m}.{w}.bin" for w in ("vice", "ours")]
        if not all(f.exists() for f in files):
            print(c, m, "one side only")
            continue
        vice, ours = (f.read_bytes() for f in files)
        wrong = sum(a != b for a, b in zip(vice, ours)) + abs(len(vice) - len(ours))
        bits = sum((a ^ b).bit_count() for a, b in zip(vice, ours))
        print(f"{c} {m}: {wrong} of {len(vice)} samples differ ({bits} bits)")


if __name__ == "__main__":
    main()
