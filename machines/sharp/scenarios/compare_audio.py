#!/usr/bin/env python3
"""Compares two recordings of one game: level by channel, then the pitches of the loudest stretch both have.

    compare_audio.py OURS.wav REFERENCE.wav [--at OURS_S REF_S] [--len S]

Without --at the two are lined up by their level curves (the machines load from disk at slightly different speeds). Standard library
only."""
import argparse
import array
import math
import wave

STEP = 0.05


def load(path):
    w = wave.open(path)
    x = array.array("h", w.readframes(w.getnframes()))
    n = w.getnchannels()
    return w.getframerate(), [x[c::n] for c in range(n)]


def rms(x):
    return math.sqrt(sum(v * v for v in x) / len(x)) if len(x) else 0.0


def mix(rate, chans):
    """Mono at a quarter of the rate."""
    whole = [sum(v) for v in zip(*chans)]
    n = len(whole) // 4
    return rate / 4, [(whole[4 * i] + whole[4 * i + 1] + whole[4 * i + 2] + whole[4 * i + 3]) / 8 for i in range(n)]


def curve(rate, x):
    n = int(rate * STEP)
    return [rms(x[i : i + n]) for i in range(0, len(x) - n, n)]


def correlation(a, b):
    ma, mb = sum(a) / len(a), sum(b) / len(b)
    ab = sum((x - ma) * (y - mb) for x, y in zip(a, b))
    return ab / math.sqrt(sum((x - ma) ** 2 for x in a) * sum((y - mb) ** 2 for y in b) or 1)


def lag_of(a, b):
    """How many steps `a` is behind `b`."""
    a, b = [math.log1p(v) for v in a], [math.log1p(v) for v in b]
    best = (-2, 0)
    for lag in range(-200, 201):
        x, y = a[max(0, lag) :], b[max(0, -lag) :]
        n = min(len(x), len(y))
        best = max(best, (correlation(x[:n], y[:n]), lag))
    return best


def notes(rate, x, count=72, low=65.406):
    """The amplitude at every semitone from C2, by Goertzel over blocks of a fifth of a second."""
    size = int(rate / 5)
    window = [0.5 - 0.5 * math.cos(2 * math.pi * i / size) for i in range(size)]
    blocks = [[v * w for v, w in zip(x[i : i + size], window)] for i in range(0, len(x) - size + 1, size)]
    out = []
    for k in range(count):
        c = 2 * math.cos(2 * math.pi * low * 2 ** (k / 12) / rate)
        power = 0.0
        for block in blocks:
            s1 = s2 = 0.0
            for v in block:
                s1, s2 = v + c * s1 - s2, s1
            power += s1 * s1 + s2 * s2 - c * s1 * s2
        out.append(math.sqrt(power))
    return out


NAMES = "C C# D D# E F F# G G# A A# B".split()
ap = argparse.ArgumentParser()
ap.add_argument("ours")
ap.add_argument("reference")
ap.add_argument("--at", nargs=2, type=float)
ap.add_argument("--len", type=float, default=5)
a = ap.parse_args()
(ra, xa), (rb, xb) = load(a.ours), load(a.reference)
print("rms by channel: ours", [round(rms(c)) for c in xa], "reference", [round(rms(c)) for c in xb])
(ra, ma), (rb, mb) = mix(ra, xa), mix(rb, xb)
if a.at:
    ta, tb = a.at
else:
    ca, cb = curve(ra, ma), curve(rb, mb)
    match, lag = lag_of(ca, cb)
    print(f"level curves: ours {lag * STEP:+.2f} s behind, correlation {match:.3f}")
    w = int(a.len / STEP)
    lo, hi = max(0, lag), min(len(ca), len(cb) + lag) - w
    s = max(range(lo, max(hi, lo + 1)), key=lambda i: min(sum(ca[i : i + w]), sum(cb[i - lag : i - lag + w])))
    ta, tb = s * STEP, (s - lag) * STEP
sa, sb = ma[int(ta * ra) : int((ta + a.len) * ra)], mb[int(tb * rb) : int((tb + a.len) * rb)]
na, nb = notes(ra, sa), notes(rb, sb)
print(f"ours at {ta:.2f} s rms {rms(sa):.0f}, reference at {tb:.2f} s rms {rms(sb):.0f}, ratio {rms(sa) / max(rms(sb), 1e-9):.3f}")
top = lambda n: " ".join(f"{NAMES[i % 12]}{i // 12 + 2}" for i in sorted(range(len(n)), key=lambda i: -n[i])[:8])
print(f"semitones: correlation {correlation(na, nb):.3f}; strongest ours {top(na)}, reference {top(nb)}")
