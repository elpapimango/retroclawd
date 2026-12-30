"""Compares the sound of the Atari 2600, 5200, 7800 and Lynx with Stella, a5200, ProSystem and Gearlynx (libretro cores, black boxes)
on tone cartridges it assembles: every distortion of the TIA and of the POKEY, some pitches and levels, voices together. The Lynx
starts only cartridges with an encrypted loader, so there the owner's games play, from their first sound on.

    sound.py --rcdd rcdd --rcasm rcasm --cores DIR --out DIR [--bios-5200 FILE] [--bios-lynx FILE --lynx-game FILE ...]
             [2600] [5200] [7800] [lynx]

Each part of a cartridge lasts 20 frames; the middle of it is compared by level (RMS without the mean, relative to the machine's
median ratio, as every emulator has its own output scale) and by crossings of the mean a second (the pitch, or the grain of a noise).
Standard library only."""
import argparse
import array
import math
import operator
import pathlib
import shutil
import statistics
import subprocess
import sys
import wave

RUNNER = pathlib.Path(__file__).resolve().parents[4] / "rctools/scripts/libretro_run.py"
FRAMES = 20
RATE = 59.92


def tia(base=0x15):
    parts = [[(c, 10, 15), (0, 0, 0)] for c in [4, *range(16)]]
    parts += [[(4, f, 15), (0, 0, 0)] for f in (0, 1, 5, 31)] + [[(12, f, 15), (0, 0, 0)] for f in (3, 31)]
    parts += [[(4, 10, v), (0, 0, 0)] for v in (1, 2, 3, 5, 7, 10, 13)] + [[(4, 10, v), (4, 10, v)] for v in (3, 8, 15)]
    parts += [[(0, 0, 0), (4, 20, 15)], [(4, 10, 8), (4, 20, 8)], [(4, 10, 15), (12, 9, 15)], [(8, 4, 15), (6, 3, 10)]]
    out = []
    for voices in parts:
        out.append([(base + reg * 2 + v, voices[v][reg]) for v in (0, 1) for reg in range(3)])
    return out


def pokey(base):
    def part(audctl, *voices):
        voices = list(voices) + [(0, 0)] * (4 - len(voices))
        return [(base + 8, audctl)] + [(base + 2 * i + j, x) for i, v in enumerate(voices) for j, x in enumerate(v)]

    parts = [part(0, (60, d << 4 | 10)) for d in [10, *range(0, 16, 2)]]
    parts += [part(0, (f, 0xAA)) for f in (10, 121, 255)] + [part(0, (60, 0xA0 | v)) for v in (2, 5, 15)]
    parts += [part(1, (60, 0xAA)), part(0x40, (200, 0xAA)), part(0x80, (30, 0x8A)), part(0x50, (0x40, 0xA0), (0x05, 0xAA))]
    parts += [part(0x04, (60, 0xAA), (0, 0), (90, 0xA0)), part(0, (0, 0), (0, 0), (0, 0), (80, 0xAA))]
    parts += [part(0, (60, 0xAA), (80, 0xAA)), part(0, (60, 0xA8), (80, 0xA8), (100, 0xA8), (120, 0xA8))]
    return parts


def writes(pairs):
    return "\n".join(f"        lda #${v:02X}\n        sta ${a:04X}" for a, v in pairs)


def player(parts):
    """`next`: called once a frame, starts the next part every FRAMES frames. Zero page $80: frames, $81: part."""
    out = [f"next:   dec $80\n        beq @go\n        rts\n@go:    lda #{FRAMES}\n        sta $80\n        lda $81\n        inc $81"]
    for n, part in enumerate(parts):
        out.append(f"        cmp #{n}\n        beq @do{n}\n        jmp @no{n}\n@do{n}:\n{writes(part)}\n        rts\n@no{n}:")
    return "\n".join(out) + "\n        rts\n"


START = "reset:  sei\n        cld\n        ldx #$FF\n        txs\n        lda #1\n        sta $80\n        lda #0\n        sta $81\n"


def cart_2600():
    parts = tia()
    text = f"""        .cpu 6502
        .org $F000
{START}        ldx #$2C
@clr:   sta $00,x
        dex
        bne @clr
frame:  lda #2
        sta $02
        sta $00
        sta $02
        sta $02
        sta $02
        lda #0
        sta $00
        jsr next
        ldx #252
@line:  sta $02
        dex
        bne @line
        sta $02
        sta $02
        sta $02
        sta $02
        sta $02
        sta $02
        jmp frame
{player(parts)}
        .org $FFFA
        .word reset, reset, reset
"""
    return text, 0x1000, b"", parts


def cart_5200():
    parts = pokey(0xE800)
    text = f"""        .cpu 6502
        .org $4000
{START}        sta $D40E
        sta $D400
        sta $E80E
        lda #3
        sta $E80F
@low:   lda $D40B           ; one pass a frame: the beam's line counter
        bmi @low
@high:  lda $D40B
        bpl @high
        jsr next
        jmp @low
{player(parts)}
        .org $BFFC
        .byte $00, $FF
        .word reset
"""
    return text, 0x8000, b"", parts


def cart_7800():
    parts = [p + [(0x4000 + r, 0) for r in range(9)] for p in tia()]
    parts += [[(r, 0) for r in range(0x15, 0x1B)] + p for p in pokey(0x4000)]
    text = f"""        .cpu 6502
        .org $8000
{START}        lda #7
        sta $01
        lda #$60
        sta $3C
        lda #0
        sta $20
        lda #3
        sta $400F
@low:   bit $28             ; one pass a frame: MARIA's vertical blank
        bmi @low
@high:  bit $28
        bpl @high
        jsr next
        jmp @low
nmi:    rti
{player(parts)}
        .org $FFF8
        .byte $FF, $87
        .word nmi, reset, nmi
"""
    header = bytearray(128)
    header[0:10] = b"\x01ATARI7800"
    header[17:22] = b"SOUND"
    header[49:53] = (0x8000).to_bytes(4, "big")
    header[54] = 1  # a POKEY at $4000
    header[55] = header[56] = 1
    header[100:128] = b"ACTUAL CART DATA STARTS HERE"
    return text, 0x8000, bytes(header), parts


MACHINES = {
    "2600": ("atari-2600", cart_2600, "stella_libretro.dll", "a26"),
    "5200": ("atari-5200", cart_5200, "a5200_libretro.dll", "a52"),
    "7800": ("atari-7800", cart_7800, "prosystem_libretro.dll", "a78"),
    "lynx": ("atari-lynx", None, "gearlynx_libretro.dll", "lyx"),
}


def load(path):
    with wave.open(str(path)) as w:
        data, n = array.array("h", w.readframes(w.getnframes())), w.getnchannels()
        return [sum(data[i:i + n]) / n for i in range(0, len(data), n)], w.getframerate()


def low_pass(data, rate, cutoff):
    keep, level, out = math.exp(-2 * math.pi * cutoff / rate), 0.0, []
    for v in data:
        level = v + (level - v) * keep
        out.append(level)
    return out


def begin(data, rate):
    """The first sound (a tone): where the first part starts, whatever each emulator does before the program runs."""
    size = int(rate / 100)
    for i in range(0, len(data) - size, size):
        piece = data[i:i + size]
        if max(piece) - min(piece) > 200:
            return i
    return 0


def measure(data, rate, start, part):
    a, b = (int(start + (part + x) * FRAMES / RATE * rate) for x in (0.25, 0.85))
    piece = data[a:b]
    if not piece:
        return 0.0, 0.0
    mean = sum(piece) / len(piece)
    piece = [v - mean for v in piece]
    level = math.sqrt(sum(v * v for v in piece) / len(piece))
    edge, high, crossings = level * 0.3, piece[0] > 0, 0  # with some play, so that ringing does not count
    for v in piece:
        if (v < -edge) if high else (v > edge):
            high, crossings = not high, crossings + 1
    return level, crossings * rate / len(piece) if level > 20 else 0.0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--rcdd", required=True)
    ap.add_argument("--rcasm", required=True)
    ap.add_argument("--cores", type=pathlib.Path, required=True)
    ap.add_argument("--out", type=pathlib.Path, required=True)
    ap.add_argument("--bios-5200", type=pathlib.Path)
    ap.add_argument("--bios-lynx", type=pathlib.Path)
    ap.add_argument("--lynx-game", type=pathlib.Path, action="append", default=[], help="may be repeated")
    ap.add_argument("--lynx-frames", type=int, default=1500)
    ap.add_argument("machines", nargs="*", default=["2600", "5200", "7800"])
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    system = args.out / "system"
    system.mkdir(exist_ok=True)
    if args.bios_5200:
        shutil.copy(args.bios_5200, system / "5200.rom")
    if args.bios_lynx:
        shutil.copy(args.bios_lynx, system / "lynxboot.img")
    for key in args.machines:
        machine, make, core, ext = MACHINES[key]
        if key == "lynx":
            for game in args.lynx_game:
                compare(args, system, key, game, game.stem, [[]] * (args.lynx_frames // FRAMES))
            continue
        text, size, header, parts = make()
        source, prg, cart = (args.out / f"tone{key}.{e}" for e in ("s", "bin", ext))
        source.write_text(text)
        subprocess.run([args.rcasm, str(source), "-o", str(prg), "--force"], check=True, stdout=subprocess.DEVNULL)
        body = prg.read_bytes()
        assert len(body) == size, f"{len(body):#x}"
        cart.write_bytes(header + body)
        compare(args, system, key, cart, f"tone{key}", parts)


def follow(sides, starts, step=8, windows=20, length=0.12, reach=1.5):
    """The two run at slightly different speeds (the video's bus cycles are not taken from the CPU here), so every window of the
    reference is looked for near its place in ours, by the correlation of the waves."""
    rate = sides[0][1] // step
    ours, theirs = ([sum(data[i:i + step]) / step for i in range(start, len(data) - step, step)]
                    for (data, _), start in zip(sides, starts))
    size, lag, found = int(length * rate), 0, []
    for n in range(windows):
        at = int(n * 0.5 * rate)
        want = theirs[at:at + size]
        if len(want) < size:
            break
        mean = sum(want) / size
        want = [v - mean for v in want]
        power = math.sqrt(sum(v * v for v in want))
        if power / math.sqrt(size) < 100:
            continue
        best = (0.0, 0, 0.0)
        for place in range(max(0, at + lag - int(reach * rate)), min(at + lag + int(reach * rate), len(ours) - size)):
            have = ours[place:place + size]
            level = math.sqrt(max(sum(map(operator.mul, have, have)) - sum(have) ** 2 / size, 0.0))
            if level > 0:
                best = max(best, (sum(map(operator.mul, have, want)) / level / power, place - at, level / power))
        found.append(best)
        if best[0] > 0.95:
            lag = best[1]
    for value, place, level in found:
        print(f"    wave {value:.3f}  {place / rate:+.2f} s  level {level:.3f}")
    print(f"  {len(found)} windows, {sum(v[0] > 0.95 for v in found)} above 0.95, median {statistics.median(v[0] for v in found):.3f}")


def compare(args, system, key, cart, name, parts):
    machine, _, core, _ = MACHINES[key]
    frames = str(len(parts) * FRAMES + 60)
    ours, theirs = args.out / f"{name}-ours.wav", args.out / f"{name}-ref.wav"
    cmd = [args.rcdd, machine, "--headless", "--rom", str(cart), "--frames", frames, "--dump-audio", str(ours)]
    if key == "5200":
        cmd += ["--rom-os", str(args.bios_5200)]
    if key == "lynx":
        cmd += ["--rom-bios", str(args.bios_lynx)]
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
    subprocess.run([sys.executable, "-I", str(RUNNER), str(args.cores / core), str(cart), "--system-dir", str(system), "--frames", frames,
                    "--option", "gearlynx_lowpass_filter=5000", "--out-audio", str(theirs)], timeout=100, stdout=subprocess.DEVNULL)
    sides = [load(p) for p in (ours, theirs)]
    if key == "lynx":
        sides[0] = (low_pass(*sides[0], 5000), sides[0][1])  # Gearlynx always has one, 5 kHz at the most
    starts = [begin(*side) for side in sides]
    print(f"{machine} {name}: first sound {starts[0] / sides[0][1]:.2f} s here, {starts[1] / sides[1][1]:.2f} s there")
    if key == "lynx":
        follow(sides, starts)
        return
    rows = [[measure(*side, start, n) for side, start in zip(sides, starts)] for n in range(len(parts))]
    ratios = [a[0] / b[0] for a, b in rows if a[0] > 20 and b[0] > 20]
    if not ratios:
        print("  no sound to compare")
        return
    scale = statistics.median(ratios)
    print(f"  our output is {scale:.3f} times the reference's; {len(parts)} parts")
    for n, (a, b) in enumerate(rows):
        if max(a[0], b[0]) <= 20:
            continue
        level = a[0] / scale / b[0] if b[0] > 20 else 0.0
        pitch = a[1] / b[1] if b[1] else (0.0 if a[1] else 1.0)
        mark = "" if abs(level - 1) < 0.1 and abs(pitch - 1) < 0.02 else "   <--"
        shown = " ".join(f"{r:X}={v:02X}" for r, v in parts[n] if v)
        print(f"  {n:2} level {level:6.3f}  crossings {a[1]:7.0f} / {b[1]:7.0f}{mark}  {shown}")


if __name__ == "__main__":
    main()
