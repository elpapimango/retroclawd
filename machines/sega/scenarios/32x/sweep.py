#!/usr/bin/env python3
"""sweep.py [--frames 1800] [--step 60] [--jobs 5] [--sheet OUT.png] ROM...: runs 32X games here (the crate's `probe` example named by
RC_32X_PROBE) and in PicoDrive (`rctools/scripts/libretro_run.py`), takes a picture every STEP frames, and says how many of ours the reference
shows too, at any of its frames, and how many of its are shown here (the two do not take the same time to boot, so the frame numbers differ,
and a moving scene is seldom caught at the same moment). Pictures of one colour do not count. BIOS and cores come from RC_SEGA_SOFTWARE and
RC_PICODRIVE; pictures go to the git-ignored `32x/work/sweep`. Needs Pillow."""
import argparse, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
SOFT = Path(os.environ["RC_SEGA_SOFTWARE"])
OUT = SOFT / "32x" / "work" / "sweep"
CORE = os.environ["RC_PICODRIVE"]


def picture(path):
    """The picture in 5 bits a colour, brought to 320 x 224."""
    im = Image.open(path).convert("RGB")
    if im.size != (320, 224):
        im = im.resize((320, 224), Image.NEAREST)
    return im.point(lambda v: v >> 3)


def difference(a, b):
    return sum(ImageStat.Stat(ImageChops.difference(a, b)).mean) / 3


def matches(some, others, near):
    """How many of `some` are among `others`, of how many, and the frame of the one furthest from all."""
    best = {f: min((difference(m, q) for q in others.values()), default=99.0) for f, m in some.items()}
    worst = max(best, key=best.get, default=0)
    return f"{sum(d < near for d in best.values())}/{len(best)} (worst {best.get(worst, 0):.1f} at {worst})"


def run(job):
    a, number, rom = job
    name = f"{number:02}" + re.sub(r"[^A-Za-z0-9]", "", rom.stem)[:12]
    at = list(range(a.step * 3, a.frames + 1, a.step))
    ours = subprocess.run([os.environ["RC_32X_PROBE"], str(rom), "--bios", str(SOFT / "32x" / "bios"), "--frames", str(a.frames),
                           "--png-at", ",".join(map(str, at)), "--out", str(OUT / f"o_{name}")], capture_output=True, text=True)
    cmd = [sys.executable, str(ROOT / "rctools" / "scripts" / "libretro_run.py"), CORE, str(rom), "--frames", str(a.frames),
           "--system-dir", str(SOFT / "32x" / "bios")]
    for f in at:
        cmd += ["--frame-at", f"{f}:{OUT / f'p_{name}-{f}.png'}"]
    theirs = subprocess.run(cmd, capture_output=True, text=True)
    text = " ".join(l for l in (ours.stdout + ours.stderr).splitlines() if "32X:" in l or "panicked" in l or "a second" in l)
    mine = {f: p for f in at for p in [OUT / f"o_{name}-{f}.ppm"] if p.exists()}
    refs = {f: p for f in at for p in [OUT / f"p_{name}-{f}.png"] if p.exists()}
    if not mine or not refs:
        return name, f"{len(mine)} pictures here, {len(refs)} there: {text} {theirs.stderr[-200:]}", {}, {}
    shown = lambda files: {f: m for f, p in files.items() for m in [picture(p)] if any(lo != hi for lo, hi in m.getextrema())}
    m, r = shown(mine), shown(refs)
    return name, f"ours there {matches(m, r, a.near)}; its here {matches(r, m, a.near)}; {text}", mine, refs


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("roms", nargs="+", type=Path)
    ap.add_argument("--frames", type=int, default=1800)
    ap.add_argument("--step", type=int, default=60)
    ap.add_argument("--jobs", type=int, default=5)
    ap.add_argument("--near", type=float, default=1.0, help="mean difference per colour (of 31) that counts as the same picture")
    ap.add_argument("--sheet")
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*-*.p?*"):
        old.unlink()
    with ThreadPoolExecutor(a.jobs) as pool:
        results = list(pool.map(run, [(a, i, r) for i, r in enumerate(a.roms)]))
    for name, text, _, _ in results:
        print(f"{name:15} {text}")
    if a.sheet:
        cols = [f for f in range(a.step * 3, a.frames + 1, a.step)][:: max(1, (a.frames // a.step) // 6)]
        sheet = Image.new("RGB", (162 * len(cols), 230 * len(results)))
        for y, (_, _, mine, refs) in enumerate(results):
            for x, f in enumerate(cols):
                for k, src in enumerate((mine, refs)):
                    if f in src:
                        sheet.paste(Image.open(src[f]).convert("RGB").resize((160, 112)), (162 * x, 230 * y + 114 * k))
        sheet.save(a.sheet)


if __name__ == "__main__":
    main()
