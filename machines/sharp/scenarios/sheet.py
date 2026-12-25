#!/usr/bin/env python3
"""sheet.py OUT.png COLUMNS PICTURE...: a contact sheet, each picture 384 pixels wide with its file name."""
import sys
from pathlib import Path
from PIL import Image, ImageDraw
out, cols, files = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
w, h = 384, 256
s = Image.new("RGB", (cols * w, ((len(files) + cols - 1) // cols) * (h + 12)), (60, 0, 60))
d = ImageDraw.Draw(s)
for k, f in enumerate(files):
    x, y = (k % cols) * w, (k // cols) * (h + 12)
    d.text((x + 2, y), "/".join(Path(f).parts[-2:]), fill=(255, 255, 0))
    if Path(f).exists():
        s.paste(Image.open(f).convert("RGB").resize((w, h)), (x, y + 12))
s.save(out)
