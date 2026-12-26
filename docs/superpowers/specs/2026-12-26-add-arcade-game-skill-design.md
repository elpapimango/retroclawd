# Skill `add-arcade-game`

Status: approved by the owner, 2026-12-26.

## Intent
The owner names a MAME game; one run adds it to the `arcade` machine and works until it looks like MAME and runs faster.
Same coding rules as consoles and home computers; the difference is that a board is added, not a machine.

## Goals
- A game on a known board is a data entry; a new board is one crate.
- Pictures equal MAME's; FBNeo is a second check, of code and pixels.
- Faster than MAME.

## Non-goals
retroclawd-tools work (arcade games load no program of the user's), split and merged sets, browser play, a ROM manager.

## Decisions
- MAME's and FBNeo's source may be read for hardware facts on every board (owner). No code is copied: FBNeo's licence is
  non-commercial and clashes with our GPL-3.0-or-later.
- Non-merged sets only: the owner's pack puts BIOS and device files in each game's zip.

## Approaches
1. A skill that copies `add-machine` and edits it: reads on its own, but the coding rules drift apart.
2. **A skill that points to `add-machine`'s rules and steps and lists the differences (chosen).**
3. An arcade section inside `add-machine`: one file, but its "never ask, never read emulator source" rules conflict.
