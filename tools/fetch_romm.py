#!/usr/bin/env python3
"""fetch_romm.py DEST ID [ID ...]: download games from RomM ($ROMM_URL, $ROMM_TOKEN) by id and unpack the zips into DEST.

Nothing is committed: DEST is under the git-ignored software/. Files that are not zips are saved as they are."""
import io, os, sys, urllib.parse, urllib.request, zipfile

dest, ids = sys.argv[1], sys.argv[2:]
base, token = os.environ["ROMM_URL"].rstrip("/"), os.environ["ROMM_TOKEN"]
os.makedirs(dest, exist_ok=True)

def get(path):
    req = urllib.request.Request(base + path, headers={"Authorization": "Bearer " + token})
    return urllib.request.urlopen(req, timeout=120).read()

import json
for i in ids:
    meta = json.loads(get(f"/api/roms/{i}"))
    name = meta["fs_name"]
    data = get(f"/api/roms/{i}/content/{urllib.parse.quote(name)}")
    if name.lower().endswith(".zip"):
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for m in z.namelist():
                if m.endswith("/"):
                    continue
                out = os.path.join(dest, os.path.basename(m))
                open(out, "wb").write(z.read(m))
                print(i, "->", out)
    else:
        out = os.path.join(dest, name)
        open(out, "wb").write(data)
        print(i, "->", out)
