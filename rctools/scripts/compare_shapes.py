#!/usr/bin/env python3
"""Compares two pictures of a machine with a fixed palette when the emulators chose different colours for it: every colour of the first is
paired with the colour of the second it meets most, and what then differs is counted. The second picture may have a border (its best place is
found). Optionally the sounds too: the strongest frequencies of two WAV files.

    compare_shapes.py OURS.png REFERENCE.png [--wav OURS.wav REFERENCE.wav] [--start SECOND]
"""
import argparse
import array
import cmath
import collections
import math
import wave

from PIL import Image


def codes(path):
    im = Image.open(path).convert("RGB")
    data = list(im.getdata())
    return [data[y * im.width : (y + 1) * im.width] for y in range(im.height)]


def mismatch(ours, ref, x, y, step=1):
    pairs = collections.defaultdict(collections.Counter)
    for row in range(0, len(ours), step):
        line = ref[y + row][x : x + len(ours[0])]
        for o, r in zip(ours[row][::step], line[::step]):
            pairs[o][r] += 1
    table = {k: v.most_common(1)[0] for k, v in pairs.items()}
    return sum(sum(c.values()) for c in pairs.values()) - sum(n for _, n in table.values()), {k: v[0] for k, v in table.items()}


def fft(x):
    if len(x) == 1:
        return x
    even, odd = fft(x[::2]), fft(x[1::2])
    half = [cmath.exp(-2j * math.pi * k / len(x)) * o for k, o in enumerate(odd)]
    return [e + o for e, o in zip(even, half)] + [e - o for e, o in zip(even, half)]


def peaks(path, start):
    n = 1 << 16
    with wave.open(path) as w:
        rate, ch = w.getframerate(), w.getnchannels()
        w.setpos(int(start * rate))
        raw = array.array("h", w.readframes(n))
    x = [sum(raw[i * ch : (i + 1) * ch]) / ch for i in range(n)]
    mean = sum(x) / n
    x = [v - mean for v in x]
    level = math.sqrt(sum(v * v for v in x) / n)
    s = [abs(v) * 4 / n for v in fft([v * (0.5 - 0.5 * math.cos(2 * math.pi * i / n)) for i, v in enumerate(x)])[: n // 2]]
    out = []
    for _ in range(6):
        i = max(range(len(s)), key=s.__getitem__)
        out.append((round(i * rate / n, 1), round(s[i])))
        for k in range(max(0, i - 20), min(len(s), i + 20)):
            s[k] = 0
    return round(level), out


p = argparse.ArgumentParser()
p.add_argument("ours")
p.add_argument("reference")
p.add_argument("--wav", nargs=2)
p.add_argument("--start", type=float, default=8, help="the second of the sound to look at")
a = p.parse_args()
ours, ref = codes(a.ours), codes(a.reference)
h, w = len(ours), len(ours[0])
places = [(x, y) for y in range(len(ref) - h + 1) for x in range(len(ref[0]) - w + 1)]
x, y = min(places, key=lambda at: mismatch(ours, ref, *at, step=7)[0])
count, table = mismatch(ours, ref, x, y)
print(f"{count} of {w * h} pixels differ (reference at {x},{y}); {len(table)} colours, {len(set(table.values()))} in the reference")
for f in a.wav or []:
    print(f.replace("\\", "/").split("/")[-1], *peaks(f, a.start))
