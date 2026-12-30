#!/usr/bin/env python3
"""Reads the filter's cutoff, Q and gain out of a recording of sid_probe.py's `filter_lp` case.

    sid_filter.py FILE.wav [--end SAMPLE]

Every segment's harmonics are divided by the unfiltered segment's, and a two-pole low pass is fitted to the quotients.
"""
import math
import sys
import wave

from sid_probe import SETTINGS, STEP_FRAMES

TONE = 0x06A5 * 985248 / 2**24
HARMONICS = [1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 19, 24, 30, 37, 46, 57, 70, 86, 105, 128, 150]


def amplitudes(x, rate):
    n = len(x)
    out = []
    for k in HARMONICS:
        w = 2 * math.pi * k * TONE / rate
        c = 2 * math.cos(w)
        a = b = 0.0
        for i, v in enumerate(x):  # a Hann window keeps the neighbouring harmonics out
            a, b = v * (0.5 - 0.5 * math.cos(2 * math.pi * i / n)) + c * a - b, a
        out.append(math.sqrt(max(a * a + b * b - c * a * b, 0)) / n * 4)
    return out


def response(f, fc, q):
    r = f / fc
    return 1 / math.sqrt((1 - r * r) ** 2 + (r / q) ** 2)


def fit(gains):
    """The (error, fc, q, gain) of the best two-pole low pass, over log quotients down to -40 dB; None if fewer
    than four harmonics are left."""
    points = [(k * TONE, g) for k, g in zip(HARMONICS, gains) if g > 0.01]
    if len(points) < 4:
        return None
    best = (9e9, 0, 0, 0)
    fc_lo, fc_hi, q_lo, q_hi = 30.0, 30000.0, 0.3, 12.0
    for _ in range(5):
        for i in range(25):
            fc = fc_lo * (fc_hi / fc_lo) ** (i / 24)
            for j in range(17):
                q = q_lo * (q_hi / q_lo) ** (j / 16)
                d = [math.log(g / response(f, fc, q)) for f, g in points]
                m = sum(d) / len(d)
                e = math.sqrt(sum((v - m) ** 2 for v in d) / len(d))
                if e < best[0]:
                    best = (e, fc, q, math.exp(m))
        s = (fc_hi / fc_lo) ** 0.12
        t = (q_hi / q_lo) ** 0.12
        fc_lo, fc_hi, q_lo, q_hi = best[1] / s, best[1] * s, best[2] / t, best[2] * t
    return best


def main():
    with wave.open(sys.argv[1]) as f:
        rate, ch = f.getframerate(), f.getnchannels()
        raw = f.readframes(f.getnframes())
    x = memoryview(raw).cast("h")[::ch].tolist()
    step = STEP_FRAMES * 19656 / 985248 * rate
    # The sweep ends where the sound does; count back from there.
    end = max(i for i in range(0, len(x) - 64, 64) if max(x[i : i + 64]) - min(x[i : i + 64]) > 600)
    if "--end" in sys.argv:
        end = float(sys.argv[sys.argv.index("--end") + 1])
    start = end - step * len(SETTINGS)
    rows = []
    for i in range(len(SETTINGS)):
        a = int(start + step * (i + 0.3))
        rows.append(amplitudes(x[a : a + int(step * 0.6)], rate))
    ref = rows[0]
    print(f"rate {rate}, start {start:.0f}, reference {[round(v) for v in ref[:6]]}")
    for s, r in zip(SETTINGS[1:], rows[1:]):
        found = fit([v / w for v, w in zip(r, ref)])
        if found is None:
            print(f"cutoff {s[0]:4} res {s[1]:2}  too little comes through: {[round(v / w, 4) for v, w in zip(r[:4], ref)]}")
            continue
        e, fc, q, g = found
        print(f"cutoff {s[0]:4} res {s[1]:2}  fc {fc:7.0f}  q {q:5.2f}  gain {g:5.2f}  rms error {e * 8.686:4.1f} dB")


if __name__ == "__main__":
    main()
