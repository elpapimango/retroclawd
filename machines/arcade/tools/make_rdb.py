"""Writes the RetroArch database of the arcade games (a libretro-db `.rdb`): names and checksums, never ROM data.

usage: make_rdb.py --xml mame0289.xml --db "FBNeo - Arcade Games.rdb" --db MAME.rdb

`--xml` is `mame -listxml`, `--db` the databases of a RetroArch install (`database/rdb`). Per game:
- contents: the fingerprints RetroArch takes of a zip's members, for the set merged or not, with the device ROMs or
  without (two fingerprints a record: `set_fp1`, `set_fpm1`);
- one ROM: `crc` and `size` of a file no other game has, for a scanner that looks inside a zip;
- whole zip: the `crc` and `size` of the packings the given databases know.
"""
import argparse
import collections
import pathlib
import struct
import sys
import tomllib
import xml.etree.ElementTree as ET
import zlib

ROOT = pathlib.Path(__file__).resolve().parents[3]
OUT = ROOT / "apps" / "retroclawd-libretro" / "retroclawd - Arcade Games.rdb"


def load_games():
    tables = sorted((ROOT / "machines" / "arcade" / "games").glob("*.toml"))
    return [g for f in tables if f.name != "status.toml" for g in tomllib.loads(f.read_text("utf-8"))["game"]]


def load_xml(path):
    """name -> (CRCs of its ROMs, names of its devices)"""
    machines = {}
    for _, e in ET.iterparse(path):
        if e.tag == "machine":
            roms = {int(r.get("crc"), 16) for r in e.findall("rom") if r.get("crc") and int(r.get("size"))}
            machines[e.get("name")] = (roms, [d.get("name") for d in e.findall("device_ref")])
            e.clear()
    return machines


def fingerprint(crcs):
    """`task_database_members_fp` of RetroArch's scanner."""
    return zlib.crc32(b"".join(struct.pack(">I", c) for c in sorted(crcs)))


def fingerprints(game, games, machines):
    """The sets a person may have: the game alone or with its clones (merged), each with and without device ROMs."""
    family = [game["name"]] + [g["name"] for g in games if g.get("parent") == game["name"]]
    out = []
    for names in ([game["name"]], family):
        roms = set().union(*(machines[n][0] for n in names))
        devices = set().union(*(machines[d][0] for n in names for d in machines[n][1] if d in machines))
        for crcs in (roms, roms | devices):
            if fingerprint(crcs) not in out:
                out.append(fingerprint(crcs))
    return out


def read_value(data, i):
    """One MessagePack value of an `.rdb`."""
    tag, i = data[i], i + 1
    if tag < 0x80:
        return tag, i
    if tag & 0xF0 == 0x80 or tag == 0xDE:
        count = tag & 15
        if tag == 0xDE:
            count, i = int.from_bytes(data[i : i + 2], "big"), i + 2
        out = {}
        for _ in range(count):
            key, i = read_value(data, i)
            out[key], i = read_value(data, i)
        return out, i
    if tag & 0xE0 == 0xA0:
        return data[i : i + (tag & 31)].decode("utf-8", "replace"), i + (tag & 31)
    if tag in (0xC4, 0xC5, 0xC6, 0xD9, 0xDA, 0xDB):
        width = 1 << (tag - (0xC4 if tag < 0xD0 else 0xD9))
        length = int.from_bytes(data[i : i + width], "big")
        i += width
        raw = data[i : i + length]
        return (raw if tag < 0xD0 else raw.decode("utf-8", "replace")), i + length
    if 0xCC <= tag <= 0xD3:
        width = 1 << ((tag - 0xCC) % 4)
        return int.from_bytes(data[i : i + width], "big"), i + width
    raise ValueError(f"MessagePack tag {tag:#x}")


def read_rdb(path):
    data = pathlib.Path(path).read_bytes()
    if data[:8] != b"RARCHDB\0":
        sys.exit(f"{path}: not a libretro database")
    i = 16
    while data[i] != 0xC0:
        record, i = read_value(data, i)
        yield record


def pack(value):
    if isinstance(value, dict):
        assert len(value) < 16
        return bytes([0x80 | len(value)]) + b"".join(pack(k) + pack(v) for k, v in value.items())
    if isinstance(value, str):
        raw = value.encode()
        assert len(raw) < 256
        return (bytes([0xA0 | len(raw)]) if len(raw) < 32 else bytes([0xD9, len(raw)])) + raw
    if isinstance(value, bytes):
        assert len(value) < 256
        return bytes([0xC4, len(value)]) + value
    for tag, code in ((0xCC, ">B"), (0xCD, ">H"), (0xCE, ">I")):
        if value < 1 << 8 * struct.calcsize(code):
            return bytes([tag]) + struct.pack(code, value)
    return bytes([0xCF]) + struct.pack(">Q", value)


def records(games, machines, known):
    """`known`: rom_name -> records of other databases."""
    owners = collections.Counter(c for g in games for c in {f["crc"] for f in g["files"]})
    for game in sorted(games, key=lambda g: g["name"]):
        base = {"name": game["title"], "rom_name": game["name"] + ".zip"}
        fps = fingerprints(game, games, machines)
        for i in range(0, len(fps), 2):
            keys = zip(("set_fp1", "set_fpm1"), fps[i : i + 2])
            yield base | {key: struct.pack(">I", fp) for key, fp in keys}
        own = next((f for f in game["files"] if owners[f["crc"]] == 1), None)
        if own:
            yield base | {"size": own["size"], "crc": struct.pack(">I", own["crc"])}
        seen = set()
        for other in known.get(base["rom_name"], []):
            if "crc" in other and "size" in other and other["crc"] not in seen:
                seen.add(other["crc"])
                extra = {k: other[k] for k in ("releaseyear", "publisher") if k in other}
                yield base | {"size": other["size"], "crc": other["crc"]} | extra


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--xml", required=True, help="mame -listxml")
    ap.add_argument("--db", action="append", default=[], help="a database whose whole-zip checksums are added")
    ap.add_argument("--out", default=OUT)
    args = ap.parse_args()

    games = load_games()
    machines = load_xml(args.xml)
    absent = [g["name"] for g in games if g["name"] not in machines]
    if absent:
        sys.exit(f"not in {args.xml}: {absent}")
    known = collections.defaultdict(list)
    for db in args.db:
        for record in read_rdb(db):
            known[record.get("rom_name", "")].append(record)

    body = [pack(r) for r in records(games, machines, known)]
    data = b"".join(body) + b"\xc0"
    header = b"RARCHDB\0" + struct.pack(">Q", 16 + len(data))
    pathlib.Path(args.out).write_bytes(header + data + pack({"count": len(body)}))
    print(f"{args.out}: {len(games)} games, {len(body)} records")


if __name__ == "__main__":
    main()
