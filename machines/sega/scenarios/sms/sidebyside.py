#!/usr/bin/env python3
"""sidebyside.py OUT.png REF.ppm OURS.png [...]: reference, ours and the difference (red where they differ), left to right."""
import sys
from PIL import Image, ImageChops
out, ref, ours = sys.argv[1:4]
a = Image.open(ref).convert("RGB"); b = Image.open(ours).convert("RGB")
d = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > 6 else 0).convert("RGB")
w, h = a.size
img = Image.new("RGB", (w * 3 + 8, h), (40, 40, 40))
img.paste(a, (0, 0)); img.paste(b, (w + 4, 0)); img.paste(d, (2 * w + 8, 0))
img.save(out)
