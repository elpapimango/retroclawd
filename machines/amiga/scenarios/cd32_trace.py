#!/usr/bin/env python3
"""What the CD32's ROM driver (`cd.device`) and the drive say to each other, frame by frame, in the PUAE reference core.

    cd32_trace.py DISC FRAMES [--input script.txt] [--out-dir DIR] [--frame-at N]... [--ram-at N]... [--audio F.wav] [--hashes F]
                  [--opt KEY=VALUE]... [--device ID] [--quiet]

The core is a black box: this script runs it frame by frame through its libretro interface and reads the chip RAM, where the ROM driver keeps
the rings Akiko reads and writes (facts AK1-AK9). One line per frame in which something changed:

    FRAME tx <hex packet>    a command the driver queued
    FRAME rx <hex packet>    a reply or report of the drive
    FRAME sec <slot> <first long> <header>    a sector that arrived in a slot of the data buffer

`--probe FRAME:FILE` runs a program of ours inside the machine without a disc: after that frame the file (a flat 68000 binary assembled for
$1C0000) is written to chip RAM and the vertical blank vector ($6C) is pointed at it, so it starts in supervisor mode with interrupts
masked at the next vertical blank. By convention it leaves its results from $1D0000 (`--dump FROM:LEN` prints them after the last frame).

`--hashes` writes one line per frame: frame number and the SHA-256 of the picture (for comparing a boot sequence).
Needs RC_CD32_ROMS (a folder with kick40060.CD32 and kick40060.CD32.ext) and RC_RETROARCH. Standard library only."""
import argparse
import ctypes
import hashlib
import os
import shutil
import struct
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "rctools" / "scripts"))
import libretro_run as lr  # noqa: E402

RETROARCH = Path(os.environ.get("RC_RETROARCH", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64"))
# Bytes of a command without its checksum, and of a reply with it, by the low nibble of the first byte (the ROM driver's tables).
TX_LEN = [1, 2, 1, 1, 12, 2, 1, 1, 4, 1, 4]
RX_LEN = [1, 3, 3, 3, 3, 3, 16, 21, 3, 1, 3, 1, 1, 1, 1, 1]
OPTIONS = {
    "puae_model": "CD32",
    "puae_kickstart": "auto",
    "puae_video_standard": "PAL",
    "puae_cpu_compatibility": "exact",
    "puae_immediate_blits": "waiting",
    "puae_crop": "disabled",
    "puae_cd_speed": "100",
    "puae_sound_interpol": "none",
    "puae_sound_filter": "off",
    "puae_sound_stereo_separation": "100%",
    "puae_gfx_colors": "24bit",
    "puae_video_resolution": "hires",
    "puae_horizontal_pos": "0",  # no automatic centring
    "puae_vertical_pos": "0",
}


def find_driver(ram):
    """The driver's base, data buffer and ring page: three pointers in a row, the ring page, its +$200 and its +$100."""
    for i in range(0, 0x20000, 2):
        data, misc, tx, sub = struct.unpack_from(">4I", ram, i)
        if misc and misc % 1024 == 0 and tx == misc + 0x200 and sub == misc + 0x100 and data % 65536 == 0 and data < len(ram):
            return i - 0x24, data, misc
    return None


class Ring:
    """Follows one 256-byte ring through a table of packet lengths."""

    def __init__(self, base, lengths, extra):
        self.base, self.lengths, self.extra, self.at = base, lengths, extra, 0

    def take(self, ram, end):
        out = []
        while self.at != end:
            nib = ram[self.base + self.at] & 15
            n = (self.lengths[nib] if nib < len(self.lengths) else 1) + self.extra
            if (end - self.at) & 255 < n:
                break
            p = bytes(ram[self.base + ((self.at + k) & 255)] for k in range(n))
            out.append(p.hex() + ("" if sum(p) & 255 == 255 else " BAD CHECKSUM"))
            self.at = (self.at + n) & 255
        return out


PROBE_ORG = 0x1C0000


def poke(fe, at, data):
    """Writes chip RAM through the core's own memory interface."""
    base = fe.core.retro_get_memory_data(lr.MEMORY_SYSTEM_RAM)
    ctypes.memmove(base + at, data, len(data))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("disc")
    ap.add_argument("frames", type=int)
    ap.add_argument("--input")
    ap.add_argument("--out-dir", default=".")
    ap.add_argument("--frame-at", type=int, action="append", default=[])
    ap.add_argument("--ram-at", type=int, action="append", default=[])
    ap.add_argument("--audio")
    ap.add_argument("--hashes")
    ap.add_argument("--probe", metavar="FRAME:FILE")
    ap.add_argument("--dump", metavar="FROM:LEN", help="hexadecimal")
    ap.add_argument("--quiet", action="store_true", help="no packet log")
    ap.add_argument("--device", type=int, default=517, help="controller of port 0 (517 = the core's CD32 pad)")
    ap.add_argument("--opt", action="append", default=[])
    ap.add_argument("--core", default=str(RETROARCH / "cores" / "puae_libretro.dll"))
    a = ap.parse_args()
    roms = Path(os.environ.get("RC_CD32_ROMS", ""))
    opts = dict(OPTIONS)
    opts.update(kv.split("=", 1) for kv in a.opt)
    out = Path(a.out_dir)
    out.mkdir(parents=True, exist_ok=True)
    steps = lr.parse_input(a.input)
    probe_at, probe = (a.probe.split(":", 1) if a.probe else (0, None))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        for f in ("kick40060.CD32", "kick40060.CD32.ext"):
            shutil.copy(roms / f, tmp)
        fe = lr.Frontend(a.core, tmp, opts)
        fe.load(a.disc)
        fe.core.retro_set_controller_port_device(0, a.device)
        drv, tx, rx, slots = None, None, None, [None] * 16
        hashes = open(a.hashes, "w") if a.hashes else None
        for n in range(1, a.frames + 1):
            for frame, mask in steps:
                if frame <= n:
                    fe.pad = mask
            fe.run()
            if probe and n == int(probe_at):
                poke(fe, PROBE_ORG, Path(probe).read_bytes())
                poke(fe, 0x6C, struct.pack(">I", PROBE_ORG))
            if hashes and fe.frame:
                hashes.write(f"{n} {hashlib.sha256(bytes(fe.frame[2])).hexdigest()}\n")
            if n in a.frame_at:
                (out / f"f{n}.png").write_bytes(lr.png_bytes(*fe.frame[:2], fe.frame[2]))
            if n in a.ram_at:
                (out / f"r{n}.bin").write_bytes(fe.ram())
            if a.quiet:
                continue
            ram = fe.ram()
            if drv is None:
                drv = find_driver(ram)
                if drv is None:
                    continue
                tx, rx = Ring(drv[2] + 0x200, TX_LEN, 1), Ring(drv[2], RX_LEN, 0)
                print(f"{n} driver ${drv[0]:06X} data ${drv[1]:06X} rings ${drv[2]:06X}")
            base, data, _ = drv
            for p in tx.take(ram, ram[base + 0x12E]):
                print(n, "tx", p)
            for p in rx.take(ram, ram[base + 0x12D]):
                print(n, "rx", p)
            for s in range(16):
                at = data + s * 4096
                head = bytes(ram[at:at + 4]), bytes(ram[at + 12:at + 16])
                if head != slots[s]:
                    slots[s] = head
                    if not head[0][2] & 0x80:
                        print(n, "sec", s, head[0].hex(), head[1].hex())
        if a.audio:
            Path(a.audio).write_bytes(lr.wav_bytes(fe.audio, int(fe.av.timing.sample_rate)))
        if a.dump:
            at, size = (int(v, 16) for v in a.dump.split(":"))
            print("dump", bytes(fe.ram()[at:at + size]).hex())
    return 0


if __name__ == "__main__":
    sys.exit(main())
