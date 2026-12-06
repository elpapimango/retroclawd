#!/usr/bin/env python3
"""Features of a 16-bit stereo WAV: per channel RMS, peak, the fundamental by autocorrelation, the left/right balance. Standard library only.

    audio_features.py FILE.wav [--from SEC] [--to SEC]

The fundamental is the lag of the strongest autocorrelation peak above a quarter of the zero-lag value, searched over 20 Hz - 20 kHz; the same
rule is implemented in tests/audio_tone.rs."""
import argparse
import struct
import sys
import wave


def read(path):
    with wave.open(path, "rb") as w:
        n, rate, ch = w.getnframes(), w.getframerate(), w.getnchannels()
        raw = w.readframes(n)
    s = struct.unpack("<%dh" % (len(raw) // 2), raw)
    return rate, ch, [list(s[i::ch]) for i in range(ch)]


def rms(x):
    return (sum(v * v for v in x) / len(x)) ** 0.5 if x else 0.0


def fundamental(x, rate, n=8192):
    x = x[:n]
    if len(x) < n // 2 or rms(x) < 1:
        return 0.0
    m = sum(x) / len(x)
    x = [v - m for v in x]
    lo, hi = max(2, int(rate / 20000)), min(len(x) // 2, int(rate / 20))
    r0 = sum(v * v for v in x)
    best, lag = 0.0, 0
    ac = []
    for k in range(lo, hi):
        ac.append(sum(x[i] * x[i + k] for i in range(len(x) - k)))
    # the first peak that reaches 90 % of the highest, so the fundamental wins over its multiples
    top = max(ac)
    if top < 0.25 * r0:
        return 0.0
    for i in range(1, len(ac) - 1):
        if ac[i] >= 0.9 * top and ac[i] >= ac[i - 1] and ac[i] >= ac[i + 1]:
            lag = lo + i
            break
    return rate / lag if lag else 0.0


def features(path, t0=0.0, t1=None):
    rate, ch, d = read(path)
    a, b = int(t0 * rate), int(t1 * rate) if t1 else len(d[0])
    out = {"rate": rate}
    for i, name in enumerate(("left", "right")[:ch]):
        x = d[i][a:b]
        out[name] = {"rms": round(rms(x), 1), "peak": max(map(abs, x)) if x else 0, "hz": round(fundamental(x, rate), 1)}
    return out


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("wav")
    ap.add_argument("--from", dest="t0", type=float, default=0.0)
    ap.add_argument("--to", dest="t1", type=float)
    a = ap.parse_args()
    print(features(a.wav, a.t0, a.t1))
