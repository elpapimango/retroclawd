#!/usr/bin/env python3
"""Boot sweep of the Amiga disks on RomM: runs each ADF in the probe example (our machine, Kickstart 1.3) for N frames and reports per disk
whether it ran without a stop or a panic, whether the picture is black, still or changing, and the time per frame. With --reference it also runs
the first K disks (or --ids) in PUAE (`rctools/scripts/capture_amiga_puae.py`) and compares the pictures on a 64x48 luminance grid.

    sweep.py [--frames 1500] [--limit 0] [--ids 9045,9021] [--reference K] [--out docs/sweep-a500.md] [--jobs 4]

Needs the built probe (`cargo build --release -p amiga --example amiga-probe`), a built `rcd` with the Amiga linked (RCD_BIN, default
target/release/rcd.exe) and ROMM_URL/ROMM_TOKEN in the environment (the disks are platform `amiga`; they are fetched into retroclawd's cache by
running `rcd` once on each), Pillow. The Kickstart 1.3 image is found by its SHA-1 in the firmware cache (KS to override). Games are never copied
out of the cache and nothing is committed but the table of results."""
import argparse
import concurrent.futures
import hashlib
import os
import subprocess
import sys
import tempfile
import time

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
PROBE = os.environ.get("PROBE_BIN", os.path.join(REPO, "target", "release", "examples", "amiga-probe.exe"))
RCD = os.environ.get("RCD_BIN", os.path.join(REPO, "target", "release", "rcd.exe"))
CACHE = os.path.join(os.environ.get("LOCALAPPDATA", ""), "retroclawd", "cache")
KS13 = os.environ.get("KS") or os.path.join(CACHE, "firmware", "891e9a547772fe0c6c19b610baf8bc4ea7fcb785.bin")
KS31 = os.environ.get("KS1200") or os.path.join(CACHE, "romm", "fw-286", "kick40068.A1200")
# --model a1200: the A1200 (AGA, Kickstart 3.1) instead of the A500 with Kickstart 1.3; set by main()
MODEL = {"name": "A500", "ks": KS13, "puae": ("A500", "kick34005.A500"), "title": "Kickstart 1.3"}
PUAE = os.path.join(REPO, "rctools", "scripts", "capture_amiga_puae.py")


def listing():
    out = subprocess.run([RCD, "romm", "games", "amiga"], capture_output=True, text=True).stdout.splitlines()[2:]
    rows = []
    for line in out:
        p = line.split()
        if len(p) >= 4 and p[0].isdigit():
            rows.append((p[0], " ".join(p[1:-2])))
    return rows


def fetch(game_id):
    """The ADF path in the cache (filled by running rcd once on the game)."""
    folder = os.path.join(CACHE, "romm", f"rom-{game_id}")
    if not os.path.isdir(folder):
        subprocess.run([RCD, "amiga-500", "--firmware", "auto", "--disk", f"romm:{game_id}", "--headless", "--frames", "1"], capture_output=True)
    for f in os.listdir(folder) if os.path.isdir(folder) else []:
        if f.lower().endswith(".adf"):
            return os.path.join(folder, f)
    return None


def grid(path):
    im = Image.open(path).convert("L").resize((64, 48))
    return list(im.tobytes())


def run_ours(game_id, name, frames):
    adf = fetch(game_id)
    if not adf:
        return dict(id=game_id, name=name, result="no disk")
    size = os.path.getsize(adf)
    if size != 901_120:
        # the machine reads standard ADFs (80 cylinders); an image of another size is refused by name (not a panic)
        return dict(id=game_id, name=name, result="refused", detail=f"image is {size} bytes, not 901120")
    with tempfile.TemporaryDirectory() as t:
        ppm_a = os.path.join(t, "a.ppm")
        env = dict(os.environ, KS=MODEL["ks"], FRAMES=str(frames), ADF=adf, FRAMEOUT=ppm_a)
        if MODEL["name"] == "A1200":
            env["MODEL"] = "a1200"
        t0 = time.time()
        r = subprocess.run([PROBE], env=env, capture_output=True, text=True)
        dt = time.time() - t0
        out = r.stdout
        if r.returncode != 0 or "panicked" in r.stderr:
            return dict(id=game_id, name=name, result="PANIC", detail=r.stderr.strip().splitlines()[-1][:80] if r.stderr.strip() else "")
        stopped = "stopped true" in out or "STOP" in out.upper().split("\n")[0]
        g = grid(ppm_a)
        # a second look 40 frames later says whether the picture moves
        ppm_b = os.path.join(t, "b.ppm")
        env["FRAMES"] = str(frames + 40)
        env["FRAMEOUT"] = ppm_b
        subprocess.run([PROBE], env=env, capture_output=True, text=True)
        g2 = grid(ppm_b)
        black = max(g) < 8
        moving = sum(abs(a - b) for a, b in zip(g, g2)) / len(g)
        state = "black" if black else ("changing" if moving > 1.5 else "still")
        first = out.splitlines()[0] if out else ""
        if first and not first.startswith("ran"):
            return dict(id=game_id, name=name, result="stopped", detail=first[:100], ms=dt / frames * 1000, grid=g, ppm=None)
        return dict(id=game_id, name=name, result=state, ms=dt / frames * 1000, grid=g)


def run_puae(game_id, frames, workdir):
    adf = fetch(game_id)
    png = os.path.join(workdir, f"{game_id}.png")
    subprocess.run([sys.executable, PUAE, MODEL["puae"][0], MODEL["puae"][1], "--frames", str(frames), "--adf", adf, "--out-frame", png] + (["--chip", "2", "--slow", "0", "--fast", "2"] if MODEL["name"] == "A1200" else []), capture_output=True)
    return grid(png) if os.path.exists(png) else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--frames", type=int, default=1500)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--ids")
    ap.add_argument("--reference", type=int, default=0, help="compare the first K disks with PUAE")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--out")
    ap.add_argument("--model", choices=["a500", "a1200"], default="a500")
    a = ap.parse_args()
    if a.model == "a1200":
        MODEL.update(name="A1200", ks=KS31, puae=("A1200", "kick40068.A1200"), title="Kickstart 3.1, A1200")
    rows = listing()
    if a.ids:
        want = set(a.ids.split(","))
        rows = [r for r in rows if r[0] in want]
    if a.limit:
        rows = rows[: a.limit]
    results = []
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
        for r in ex.map(lambda r: run_ours(r[0], r[1], a.frames), rows):
            results.append(r)
            print(f"{r['id']} {r['name'][:40]:40} {r['result']:9} {r.get('ms', 0):6.1f} ms/frame {r.get('detail', '')}", flush=True)
    if a.reference:
        with tempfile.TemporaryDirectory() as w:
            for r in results[: a.reference]:
                if "grid" not in r:
                    continue
                g = run_puae(r["id"], a.frames, w)
                if g:
                    r["mad"] = sum(abs(x - y) for x, y in zip(r["grid"], g)) / len(g)
                    print(f"{r['id']} PUAE mean luminance difference {r['mad']:.1f}", flush=True)
    if a.out:
        with open(a.out, "w", encoding="utf-8") as f:
            f.write(f"# Amiga disk sweep ({a.frames} frames, {MODEL['title']})\n\nGenerated by `machines/amiga/scenarios/sweep.py`. Result: black / still / changing picture; `stopped` = the machine stopped at an access without a fact row; `PANIC` = a bug.\n\n")
            f.write("| RomM id | Disk | Result | ms/frame | vs PUAE (mean luminance diff, 0-255) | Detail |\n|---|---|---|---|---|---|\n")
            for r in results:
                f.write(f"| {r['id']} | {r['name']} | {r['result']} | {r.get('ms', 0):.1f} | {r['mad']:.1f} | {r.get('detail', '')} |\n" if "mad" in r else f"| {r['id']} | {r['name']} | {r['result']} | {r.get('ms', 0):.1f} | | {r.get('detail', '')} |\n")
            counts = {}
            for r in results:
                counts[r["result"]] = counts.get(r["result"], 0) + 1
            f.write(f"\nTotals: {counts}\n")
    bad = [r for r in results if r["result"] in ("PANIC",)]
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
