#!/usr/bin/env python3
"""Builds the firmware registry: every ROM the machines accept, with its hashes, and whether we have run with it.

    firmware_registry.py [--retrobios database.json] [--out docs/firmware-registry.toml] [--md docs/firmware.md] [--check]

Reads every `machines/<family>/firmware.toml` (the lists `--firmware auto` resolves by SHA-1) and completes each entry:

* size, MD5, SHA-1, SHA-256 and CRC32 from the file itself where we hold it (the `roms/` folders under `machines/`, the firmware
  cache of `--firmware auto`, the RomM cache), else from the RetroBIOS collection's `database.json`
  (https://github.com/Abdess/retrobios, `gh api -H "Accept: application/vnd.github.raw" repos/Abdess/retrobios/contents/database.json`);
* `status = "tested"` when a file with that SHA-1 sits in a `machines/<family>/roms/` folder (which holds only what we run with), was used
  by a scenario manifest, or was resolved by `--firmware auto` into the cache; `"accepted"` when the machine takes it but this project has not run with it;
* `retrobios`: the path of the file in that collection (its folder is `bios/Manufacturer/Console/`), empty when it holds none.

The result is `docs/firmware-registry.toml` (embedded in the program: `rcd firmware list`, `rcd firmware check`) and the readable
`docs/firmware.md`. No ROM is read into either file, only hashes. Unresolved hashes (no file, not in the collection) are listed on
stderr; `--check` exits 1 when there are any, or when the written files differ from what is on disk. Standard library only."""
import argparse
import hashlib
import json
import os
import sys
import tomllib
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
FAMILIES = ["sinclair", "amstrad", "commodore", "atari", "sega", "snk", "nec", "amiga", "nintendo", "sharp", "coleco", "msx"]
CACHE = Path(os.environ.get("RETROCLAWD_CACHE_DIR") or Path(os.environ.get("LOCALAPPDATA", Path.home())) / "retroclawd" / "cache")


def hashes(data):
    return {
        "size": len(data),
        "md5": hashlib.md5(data).hexdigest(),
        "sha1": hashlib.sha1(data).hexdigest(),
        "sha256": hashlib.sha256(data).hexdigest(),
        "crc32": f"{zlib.crc32(data) & 0xFFFFFFFF:08x}",
    }


def scan(folder, found):
    for path in sorted(Path(folder).rglob("*")) if Path(folder).exists() else []:
        if path.is_file() and path.stat().st_size <= 64 * 1024 * 1024:
            h = hashes(path.read_bytes())
            h["file"] = path.name
            h["path"] = str(path)
            found.setdefault(h["sha1"], h)


def manifest_files():
    """Paths below machines/ that scenario manifests name (their `files` tables, command lines and the like)."""
    paths = set()

    def walk(value):
        if isinstance(value, dict):
            for v in value.values():
                walk(v)
        elif isinstance(value, list):
            for v in value:
                walk(v)
        elif isinstance(value, str) and "/roms/" in value:
            p = REPO / "machines" / value
            if p.is_file():
                paths.add(p)

    for manifest in (REPO / "machines").glob("*/*.manifest.toml"):
        walk(tomllib.loads(manifest.read_text(encoding="utf-8")))
    return paths


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--retrobios", default=str(REPO / "target" / "retrobios" / "database.json"))
    ap.add_argument("--out", default=str(REPO / "docs" / "firmware-registry.toml"))
    ap.add_argument("--md", default=str(REPO / "docs" / "firmware.md"))
    ap.add_argument("--also", action="append", default=[], metavar="FOLDER", help="another folder of firmware files (repeatable)")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()

    retro = {}
    if Path(a.retrobios).exists():
        db = json.loads(Path(a.retrobios).read_text(encoding="utf-8"))["files"]
        retro = {f["sha1"]: f for f in db.values()}
    else:
        print(f"no RetroBIOS database at {a.retrobios}: hashes are completed from local files only", file=sys.stderr)

    # the names the owner's RomM server gives its firmware (`rcd romm firmware > target/romm_fw.txt`): a last resort for a name
    romm_names = {}
    romm_list = REPO / "target" / "romm_fw.txt"
    if romm_list.exists():
        for line in romm_list.read_text(encoding="utf-8", errors="replace").splitlines():
            parts = line.split()
            if len(parts) >= 4 and len(parts[-1]) == 40 and parts[-2].isdigit():
                romm_names.setdefault(parts[-1], " ".join(parts[1:-2]))

    # what the list says already: this checkout may lack files another one had
    before = {}
    if Path(a.out).exists():
        for f in tomllib.loads(Path(a.out).read_text(encoding="utf-8")).get("file", []):
            if f["sha256"]:
                before.setdefault(f["sha1"], f)

    local = {}
    for folder in [REPO / "machines" / f / "roms" for f in FAMILIES] + [CACHE / "firmware", CACHE / "romm"] + a.also:
        scan(folder, local)
    tested = set()
    # the roms/ folders under machines/ hold only what this project runs with
    for f in FAMILIES:
        for path in (REPO / "machines" / f / "roms").rglob("*") if (REPO / "machines" / f / "roms").exists() else []:
            if path.is_file():
                tested.add(hashes(path.read_bytes())["sha1"])
    for path in manifest_files():
        tested.add(hashes(path.read_bytes())["sha1"])
    tested |= {p.stem for p in (CACHE / "firmware").glob("*.bin")} if (CACHE / "firmware").exists() else set()

    # an image the machine joins from parts (the C128's two BASIC halves) is listed under the joined file's hash too
    for family in FAMILIES:
        manifest = tomllib.loads((REPO / "machines" / family / "firmware.toml").read_text(encoding="utf-8"))
        for entry in manifest.get("rom", []):
            if entry.get("parts") and all(p in local for p in entry["parts"]):
                blob = b"".join(Path(local[p]["path"]).read_bytes() for p in entry["parts"])
                joined = hashes(blob)
                joined["file"] = entry["label"]
                local.setdefault(joined["sha1"], joined)
                for sha1 in entry.get("sha1", []):
                    if sha1 == joined["sha1"]:
                        tested_join = all(p in tested for p in entry["parts"])
                        if tested_join:
                            tested.add(sha1)

    tested |= {s for s, f in before.items() if f["status"] == "tested"}

    rows, unresolved = [], []
    for family in FAMILIES:
        manifest = tomllib.loads((REPO / "machines" / family / "firmware.toml").read_text(encoding="utf-8"))
        for entry in manifest.get("rom", []):
            wanted = [("any", s) for s in entry.get("sha1", [])] + [("part", s) for s in entry.get("parts", [])]
            for index, (kind, sha1) in enumerate(wanted):
                info = local.get(sha1)
                rb = retro.get(sha1)
                old = before.get(sha1, {})
                src = info or rb or old
                if not src:
                    unresolved.append(f"{family} {entry['label']}: {sha1}")
                row = {
                    "family": family,
                    "machines": entry["machines"],
                    "option": entry["option"],
                    "label": entry["label"],
                    "region": ", ".join(f"{k}={v}" for k, v in entry.get("when", {}).items()) or "any",
                    "role": "part" if kind == "part" else ("preferred" if index == 0 else "alternate"),
                    "name": (rb or {}).get("name") or romm_names.get(sha1) or old.get("name") or (info or {}).get("file", ""),
                    "size": src["size"] if src else 0,
                    "md5": src["md5"] if src else "",
                    "sha1": sha1,
                    "sha256": src["sha256"] if src else "",
                    "crc32": src.get("crc32", "") if src else "",
                    "status": "tested" if sha1 in tested else "accepted",
                    "retrobios": rb["path"] if rb else old.get("retrobios", ""),
                }
                if entry.get("when"):
                    row["when"] = dict(entry["when"])
                rows.append(row)

    def q(s):
        return json.dumps(s, ensure_ascii=False)

    out = ["# Generated by rctools/scripts/firmware_registry.py: do not edit.",
           "# Every firmware file the machines accept, with its hashes; `rcd firmware list|check` reads it. Hashes only, no ROM.", ""]
    for r in rows:
        out.append("[[file]]")
        for key in ("family", "option", "label", "region", "role", "name", "md5", "sha1", "sha256", "crc32", "status", "retrobios"):
            out.append(f"{key} = {q(r[key])}")
        out.append(f"machines = [{', '.join(q(m) for m in r['machines'])}]")
        out.append(f"size = {r['size']}")
        out.append("")
    text = "\n".join(out)

    md = ["# Firmware", "",
          "Generated by `rctools/scripts/firmware_registry.py` from the `firmware.toml` of each family (do not edit). Every file a machine accepts,",
          "with its hashes. **tested**: this project has run a scenario or `--firmware auto` with a file of that hash; **accepted**: the machine takes",
          "it but we have not run with it. Preferred files come first; `region` is the console region it is meant for. No ROM is part of this repository:",
          "`rcd firmware check <folder>` tells which of these a folder of yours holds, and `--firmware auto` fetches them from a RomM server.",
          "The last column is the file's path in the [RetroBIOS](https://github.com/Abdess/retrobios) collection, where one exists.", ""]
    start, seen = [], set()
    for r in rows:
        if r["role"] == "preferred" and r["status"] == "tested" and r["sha1"] not in seen:
            seen.add(r["sha1"])
            start.append(r)
    md += [f"## Start here: {len(start)} files that run everything we have tested", "",
           "One file per machine and option, the preferred and tested one. Variants and regions follow in the per-family tables.", "",
           "| machines | option | file | size | SHA-1 |", "|---|---|---|---|---|"]
    for r in start:
        md.append(f"| {', '.join(r['machines'])} | {r['option']} | {r['name'] or r['label']} | {r['size']} | `{r['sha1']}` |")
    md += ["", "Not covered yet: original Atari 8-bit OS ROMs (only the Altirra replacements are verified), ParaDOS (the CPC images carry AMSDOS), the Amiga.", ""]
    for family in FAMILIES:
        md += [f"## {family}", "", "| machines | option | file | region | role | size | SHA-1 | SHA-256 | status | RetroBIOS |", "|---|---|---|---|---|---|---|---|---|---|"]
        for r in (x for x in rows if x["family"] == family):
            md.append(f"| {', '.join(r['machines'])} | {r['option']} | {r['name'] or r['label']} | {r['region']} | {r['role']} | {r['size']} | `{r['sha1']}` | `{r['sha256'] or '?'}` | {r['status']} | {r['retrobios'].removeprefix('bios/') or '-'} |")
        md.append("")
    missing, seen_missing = [], set()
    for r in rows:
        if not r["retrobios"] and r["sha1"] not in seen_missing:
            seen_missing.add(r["sha1"])
            missing.append(r)
    distinct = len({r["sha1"] for r in rows})
    md += ["## Not yet in RetroBIOS", "",
           f"{len(missing)} of the {distinct} distinct files are not in the [RetroBIOS](https://github.com/Abdess/retrobios) collection by hash: candidates to "
           "submit (`bios/Manufacturer/Console/filename`, see its CONTRIBUTING.md). EmuTOS and the Altirra OS/BASIC replacements are free software.", "",
           "| file | machines | status | size | SHA-1 |", "|---|---|---|---|---|"]
    for r in missing:
        md.append(f"| {r['name'] or r['label']} | {', '.join(r['machines'])} | {r['status']} | {r['size']} | `{r['sha1']}` |")
    md.append("")
    md_text = "\n".join(md)

    out_p, md_p = Path(a.out), Path(a.md)
    stale = (not out_p.exists() or out_p.read_text(encoding="utf-8") != text) or (not md_p.exists() or md_p.read_text(encoding="utf-8") != md_text)
    if not a.check:
        out_p.parent.mkdir(parents=True, exist_ok=True)
        out_p.write_text(text, encoding="utf-8", newline="\n")
        md_p.write_text(md_text, encoding="utf-8", newline="\n")
    n = len(rows)
    print(f"{n} entries: {sum(r['status'] == 'tested' for r in rows)} tested, {n - sum(r['status'] == 'tested' for r in rows)} accepted, "
          f"{sum(1 for r in rows if r['retrobios'])} in RetroBIOS, {len(unresolved)} without hashes")
    for u in unresolved:
        print("unresolved:", u, file=sys.stderr)
    return 1 if a.check and (unresolved or stale) else 0


if __name__ == "__main__":
    sys.exit(main())
