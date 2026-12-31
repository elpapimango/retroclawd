#!/usr/bin/env python3
"""Makes the goldens of a manifest whose goldens are our own pictures (the reference's palette differs, so its picture cannot be the golden):
runs every screen and memory scenario, writes the file it names below --goldens and pins its hash in the manifest.

Only after `compare_shapes.py` found our picture equal to the reference's: the manifest's comments say which were compared.

    pin_goldens.py MANIFEST... --goldens DIR        (RETROCLAWD_BIN and RC_ROMS as for rc-scenarios)
"""
import argparse
import hashlib
import os
import re
import subprocess
import tomllib
from pathlib import Path

p = argparse.ArgumentParser()
p.add_argument("manifests", nargs="+", type=Path)
p.add_argument("--goldens", type=Path, required=True)
a = p.parse_args()
app, roms = os.environ["RETROCLAWD_BIN"], Path(os.environ["RC_ROMS"])

for manifest in a.manifests:
    text = manifest.read_text(encoding="utf8")
    m = tomllib.loads(text)
    for s in m["scenario"]:
        if "golden" not in s:
            continue
        out = a.goldens / s["golden"]
        out.parent.mkdir(parents=True, exist_ok=True)
        files = {**m.get("files", {}), **s.get("files", {})}
        cmd = [app, m["machine"], *m.get("args", []), *s.get("args", []), "--headless", "--frames", str(s["frames"])]
        for k, v in files.items():
            cmd += [f"--{k}", str(roms / v)]
        if s["kind"] == "screen":
            subprocess.run([*cmd, "--dump-screen", str(out)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        else:
            dump = subprocess.run([*cmd, "--dump-memory", f"{s['start']:#x}:{s['len']}"], check=True, capture_output=True, text=True).stdout
            rows = re.findall(r"^\s+0x[0-9A-F]+:((?: [0-9A-F]{2})+)", dump, re.M)
            out.write_bytes(bytes.fromhex("".join(rows)))
        pin = hashlib.sha256(out.read_bytes()).hexdigest()
        text = re.sub(rf'(id = "{re.escape(s["id"])}"\n(?:(?!\[\[).*\n)*?golden_sha256 = ")[^"]*', rf"\g<1>{pin}", text)
        print(manifest.name, s["id"], pin)
    manifest.write_text(text, encoding="utf8", newline="\n")
