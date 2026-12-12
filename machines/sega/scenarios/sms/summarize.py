#!/usr/bin/env python3
"""summarize.py SWEEP.txt: games compared, how many match the reference at every checked frame, and the rest ordered by worst frame."""
import re, sys
games = []
for l in open(sys.argv[1], encoding="utf-8", errors="replace").read().splitlines():
    if l.startswith("== "):
        games.append([l[3:], []])
    elif games:
        m = re.match(r"frame (\d+): (\d+) of", l)
        games[-1][1].append(int(m.group(2)) if m else -1)
ok = [g for g in games if g[1] and all(n == 0 for n in g[1])]
err = [g for g in games if any(n < 0 for n in g[1]) or not g[1]]
bad = [g for g in games if g not in ok and g not in err]
print(f"{len(games)} games: {len(ok)} identical at every frame, {len(bad)} differ, {len(err)} could not be compared")
for title, grp in (("DIFFER", sorted(bad, key=lambda g: -max(g[1]))), ("COULD NOT COMPARE", err)):
    print(f"\n{title}")
    for g in grp:
        print(f"  {g[0][:60]:60} {g[1]}")
