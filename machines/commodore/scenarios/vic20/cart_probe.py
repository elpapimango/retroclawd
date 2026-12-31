"""Compares the VIC-20's cartridges with registers with VICE's xvic (a black box).

    cart_probe.py DIR [--xvic PATH] [--seeds N]

DIR gets, for every board and seed, BOARD-SEED.crt and BOARD-SEED.bin: what a program in the cartridge read while it
wrote and read the registers and the memory at random. `crates/machines/vic20/tests/cart_probe.rs` runs the same
cartridges and compares. The flash is programmed and its status read, but nothing waits for an erase."""

import argparse, pathlib, random, struct, subprocess

ROMS = pathlib.Path(__file__).resolve().parents[2] / "roms" / "vic20"
BOARDS = {"mega": (1, 256), "behr": (2, 256), "plugin": (3, 512), "ultimem": (4, 1024), "ultimem16": (4, 2048), "ultimem512": (4, 64),
          "expansion": (5, 64)}
ACCESSES = 512  # four bytes each at $1800, the results from $1200
RUNNER, RESULTS = 0x1100, 0x1200


def runner():
    """Walks the table: 1 LL HH .. reads, 2 LL HH VV writes, 0 ends."""
    asm = bytearray()
    asm += bytes.fromhex("a900 85fb a918 85fc a900 85fd a912 85fe")
    loop = RUNNER + len(asm)
    asm += bytes.fromhex("a000 b1fb f0") + b"\0"
    exit_at = len(asm) - 1
    asm += bytes.fromhex("aa c8 b1fb 8d") + b"\0\0" + bytes.fromhex("8d") + b"\0\0"
    low = (len(asm) - 5, len(asm) - 2)
    asm += bytes.fromhex("c8 b1fb 8d") + b"\0\0" + bytes.fromhex("8d") + b"\0\0"
    high = (len(asm) - 5, len(asm) - 2)
    asm += bytes.fromhex("c8 b1fb e001 d0") + b"\0"
    branch = len(asm) - 1
    read = RUNNER + len(asm) + 1
    asm += bytes.fromhex("ad0000 a000 91fd e6fd d002 e6fe 4c") + b"\0\0"
    skip = len(asm) - 2
    asm[branch] = len(asm) - branch - 1
    write = RUNNER + len(asm) + 1
    asm += bytes.fromhex("8d0000")
    following = RUNNER + len(asm)
    asm += bytes.fromhex("18 a5fb 6904 85fb d002 e6fc 4c") + struct.pack("<H", loop)
    asm[exit_at] = len(asm) - exit_at - 1
    end = RUNNER + len(asm)
    asm += b"\x4c" + struct.pack("<H", end)
    for places, add in ((low, 0), (high, 1)):
        for place, target in zip(places, (read, write)):
            asm[place:place + 2] = struct.pack("<H", target + add)
    asm[skip:skip + 2] = struct.pack("<H", following)
    return bytes(asm)


def accesses(board, rng):
    """(address, value or None) in turn. Addresses crowd at the blocks' ends, where the pattern and the RAM meet."""
    def memory(blocks):
        base, size = rng.choice(blocks)
        return base + rng.choice([rng.randrange(8), rng.randrange(size), size - 1 - rng.randrange(8)])

    big = [(0x2000, 0x2000), (0x4000, 0x2000), (0x6000, 0x2000), (0xA000, 0x2000)]
    unlock = {"plugin": (0x556, 0x2A9), "expansion": (0x555, 0x2AA), "ultimem512": (0x555, 0x2AA)}.get(board, (0xAAA, 0x555))
    out = []
    while len(out) < ACCESSES - 8:
        kind = rng.random()
        if kind < 0.35:
            if board == "mega":
                out.append((0x9C00 + rng.choice([0x80, 0x100, 0x180, 0]) + rng.randrange(8), rng.choice([0, 0x80, 0xC0, 0xFF, rng.randrange(256)])))
            elif board == "behr":
                out.append((0x9C00 + rng.randrange(0x400), rng.randrange(256)))
            elif board == "plugin":
                value = rng.randrange(256)
                out.append((0x9800 + rng.randrange(0x400), value & 0x7F if rng.random() < 0.99 else value))
            elif board == "expansion":
                if rng.random() < 0.5:
                    out.append((0xA000 + rng.randrange(0x2000), rng.randrange(256)))
                register = rng.choice([2, 2, 3])
                value = rng.randrange(256)
                if register == 3:
                    value &= rng.choice([0, 0x7F, 0x60, 0x1F])
                out.append((0x9C00 + register + 4 * rng.randrange(256), value))
            else:
                register = rng.choice([1, 2, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15])
                out.append((0x9FF0 + register, rng.randrange(256)))
        elif kind < 0.40 and board.startswith("ultimem"):
            out += [(0x9FF0, 0x80), (0x9FF2, None), (0x9F55, None), (0x9FAA, 0), (rng.choice([0x9F01, 0x9F01, 0x9F02]), None),
                    (0x9F55, 1), (0x9FAA, None), (0x9F01, None)]
        elif kind < 0.50 and board not in ("mega", "behr"):
            base = rng.choice([0x2000, 0xA000, 0x4000])
            command = rng.choice([0xA0, 0xA0, 0x90])
            out += [(base + unlock[0], 0xAA), (base + unlock[1], 0x55), (base + unlock[0], command)]
            if command == 0xA0:
                out.append((memory([(base, 0x2000)]), rng.randrange(256)))
            out += [(base, None), (base + 1, None), (base + 2, None), (base, 0xF0)]
        elif kind < 0.72:
            out.append((memory(big + [(0x9800, 0x1F0), (0x0400, 0xC00)]), rng.randrange(256)))
        elif kind < 0.78:
            out.append((rng.randrange(0x9C00, 0x9FF0) if board != "behr" else 0x9C00, None))
        else:
            out.append((memory(big + [(0x9800, 0x400), (0x0400, 0xC00)]), None))
    # A Mega-Cart's reset is at $9E00, a plugin's and an UltiMem's registers stay what the program made them.
    return [(a, v) for a, v in out if not (board == "mega" and v is not None and 0x9E00 <= a < 0xA000)][:ACCESSES - 1]


def cartridge(board, rng):
    kind, banks = BOARDS[board]
    table = b"".join(struct.pack("<BHB", 1 if value is None else 2, address, value or 0) for address, value in accesses(board, rng))
    table = table.ljust(ACCESSES * 4, b"\0")
    program = runner()
    # Some boards choose a bank by a reset of their own; the program notices by $02F0 that it has been there.
    reset = {"mega": bytes.fromhex("a900 8d809d 8d009e"), "behr": bytes.fromhex("a905 8d009c")}.get(board, b"")
    start = bytearray(bytes.fromhex("78 d8 a2ff 9a"))
    if reset:
        start += bytes.fromhex("adf002 c95a f0") + bytes([len(reset) + 8]) + bytes.fromhex("a95a 8df002") + reset + bytes.fromhex("4c0000")
        here = 0xA009 + len(start) - 3
        start[-2:] = struct.pack("<H", here)
    # Copies the program and the table (8 pages) to RAM, which no bank change takes away, and fills the results.
    start += bytes.fromhex("a200 bd00a1 9d0011 a900 9d0012 9d0013 9d0014")
    for page in range(8):
        start += bytes([0xBD, 0, 0xA8 + page, 0x9D, 0, 0x18 + page])
    start += b"\xe8\xd0" + bytes([256 - (len(start) + 2 - start.index(b"\xbd\x00\xa1") + 1)]) + b"\x4c" + struct.pack("<H", RUNNER)
    head = bytes.fromhex("09a0 09a0 4130c3c2cd") + bytes(start)
    assert len(head) <= 256 and len(program) <= 256
    out = b"VIC20 CARTRIDGE " + struct.pack(">IHHBB6x32s", 0x40, 0x0200, kind, 0, 0, board.encode())
    for bank in range(banks):
        data = bytearray((bank * 7 + (at >> 4) * 13 + at) & 255 for at in range(0x2000))
        data[:len(head)] = head
        data[0x100:0x100 + len(program)] = program
        data[0x800:0x1000] = table
        data[0x1FF8:] = struct.pack("<HHHH", bank, bank ^ 0xFFFF, bank, bank)
        out += b"CHIP" + struct.pack(">IHHHH", 0x2010, 2, 0, 0xA000, 0x2000) + data
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("dir", type=pathlib.Path)
    ap.add_argument("--xvic", default="xvic")
    ap.add_argument("--seeds", type=int, default=6)
    args = ap.parse_args()
    args.dir.mkdir(parents=True, exist_ok=True)
    names = [(board, seed) for board in BOARDS for seed in range(args.seeds)]
    for at in range(0, len(names), 6):
        runs = []
        for board, seed in names[at:at + 6]:
            stem = f"{board}-{seed}"
            (args.dir / f"{stem}.crt").write_bytes(cartridge(board, random.Random(f"{board}{seed}")))
            (args.dir / f"{stem}.bin").unlink(missing_ok=True)
            cmd = [args.xvic, "-default", "-console", "-pal", "-memory", "none", "-basic", str(ROMS / "basic-901486-01.bin"),
                   "-kernal", str(ROMS / "kernal-901486-07.bin"), "-chargen", str(ROMS / "chargen-901460-03.bin"),
                   "+sound", "-warp", "-drive8type", "0", "-raminitstartvalue", "0", "-raminitvalueinvert", "0", "-raminitpatterninvert", "0",
                   "-raminitrandomchance", "0", "-limitcycles", "6000000", "-moncommands", f"{stem}.mon", "-cartcrt", f"{stem}.crt",
                   "-initbreak", f"0x{RUNNER + len(runner()) - 3:04x}"]
            (args.dir / f"{stem}.mon").write_text(f'bsave "{stem}.bin" 0 {RESULTS:04x} {RESULTS + ACCESSES - 1:04x}\nquit\n')
            runs.append((stem, subprocess.Popen(cmd, cwd=args.dir, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)))
        for stem, run in runs:
            try:
                run.wait(30)
            except subprocess.TimeoutExpired:
                run.kill()
            print(stem, "ok" if (args.dir / f"{stem}.bin").exists() else "NO RESULT")


if __name__ == "__main__":
    main()
