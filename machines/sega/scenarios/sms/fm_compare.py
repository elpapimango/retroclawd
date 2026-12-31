"""Compares two recordings of fm_probe.sms: the level of each sound and how alike their spectra are (1 = the same).

    python fm_compare.py ours.wav reference.wav
"""
import array, cmath, math, sys, wave

NAMES = ["violin", "guitar", "piano", "flute", "clarinet", "oboe", "trumpet", "organ", "horn", "synth", "harpsichord",
         "vibraphone", "synth bass", "acoustic bass", "electric guitar", "hi-hat", "cymbal", "tom-tom", "snare", "bass drum", "PSG"]
STEP = 68_000 * 26 / 3_579_545  # the probe's sounds, in seconds


def load(path):
    w = wave.open(path)
    data = array.array("h", w.readframes(w.getnframes()))[:: w.getnchannels()]
    mean = sum(data) / len(data)
    return [v - mean for v in data], w.getframerate()


def bands(data, rate):
    """Energy in twelfth-octave bands from 55 Hz to 14 kHz."""
    out = []
    for n in range(96):
        f = 55 * 2 ** (n / 12)
        c = cmath.exp(-2j * math.pi * f / rate)
        z, s = 1, 0
        for v in data:
            s += v * z
            z *= c
        out.append(abs(s) / len(data))
    return out


ours, theirs = load(sys.argv[1]), load(sys.argv[2])
starts = [next(i for i, v in enumerate(d) if abs(v) > 300) / r for d, r in (ours, theirs)]
print("starts at", *(f"{s:.3f}" for s in starts))
for n, name in enumerate(NAMES):
    parts = []
    for (data, rate), start in zip((ours, theirs), starts):
        at = start + n * STEP
        parts.append((data[int(at * rate): int((at + 0.25) * rate)], rate))
    rms = [math.sqrt(sum(v * v for v in d) / max(len(d), 1)) for d, _ in parts]
    a, b = (bands(*p) for p in parts)
    like = sum(x * y for x, y in zip(a, b)) / max(math.sqrt(sum(x * x for x in a) * sum(y * y for y in b)), 1e-9)
    print(f"{name:16} rms {rms[0]:7.0f} {rms[1]:7.0f}  ratio {rms[0] / max(rms[1], 1):.3f}  spectrum {like:.3f}")
