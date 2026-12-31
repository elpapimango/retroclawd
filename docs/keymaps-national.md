# National keyboards: which versions existed (issue #340)

What works (2026-12-31), and the research of 2026-12-28 it started from.

| Machine | How | Checked |
|---|---|---|
| Atari ST, Mega ST, STE | `--country` (19 of them) or the keymap's own country picks the EmuTOS image; its key tables say what types what | EmuTOS |
| C128 | `--country de ch se fi no fr it`, or the keymap's; the KERNAL's DIN tables (`$FD29`, `$FD82`, `$FDDB`) say which key types what. CAPS LOCK is the ASCII/DIN key and starts down; up, it brings back the American keys and characters | typed national text on all six pairs of ROMs; VICE 3.10 shows the same character set with the key up |
| Amiga 500, 500 Plus, 1200 | `--system-keymap s d dk n f e i is ch1 ch2 cdn gb`: the one the Workbench disk loads with `SetMap` (Kickstart only has the American one). Dead keys included | Kickstart 1.3 CLI after `SetMap s`, `d` and `f` |
| ZX Spectrum 128 | `--country es` picks the Spanish ROM pair (its keys are the British ones) | boots |

The C128's national ROMs are not on every RomM server: a keymap that names a country falls back to the usual ROMs with a line
saying so, an explicit `--country` does not. Not done, for want of the ROMs: C64 and VIC-20 (Sweden, Denmark, Japan), CPC (France, Spain,
Sweden, Denmark), Spectrum 48K, +2, +2A and +3 (Spain, France).

## Research

## Per machine

| Machine | National versions found | Where the key table comes from | Source of the list |
|---|---|---|---|
| Atari ST / Mega ST / STE | EmuTOS 1.4: us uk de fr es it se no fi sg cz gr hu nl pl ro ru tr ca. Atari TOS: de es fr nl se sg uk it (by model) | EmuTOS national image (`etos192de.img` ...), tables `bios/keyb_*.h` | EmuTOS zip and `country.mk`; MAME `st_*`, `megast_*`, `ste_*`. **Done 2026-12-28** for us uk de fr es it se fi sg no nl ca (`--country`), **2026-12-29** for cz gr hu pl ro ru tr (no keymap of their own: use `--country`) |
| C64 | Sweden/Finland (C64, C64C, SX-64), Denmark, Japan, Turkey, Croatia; Spain (C64C, character ROM only) | National KERNAL + character ROM | MAME `c64_se`, `c64_jp`, `c64c_es`, `c64c_se`; zimmers.net |
| C128 | German, Swedish/Finnish, Danish, French/Belgian, Italian, Norwegian, Spanish, Swiss (and a Swedish/Norwegian/Danish C64-mode KERNAL) | National KERNAL or DCR system ROM + character ROM (DIN set) | MAME `c128_de`, `c128_se`; zimmers.net |
| VIC-20 | Japan (VIC-1001), Sweden/Finland, Denmark (patched KERNAL) | National KERNAL + character ROM | MAME `vic1001`, `vic20_se`; zimmers.net |
| CPC 6128 | France (AZERTY), Spain, Sweden/Finland ("s"); Denmark reported | National firmware ROM (32 KB) | MAME `cpc6128f/sp/s`; CPCWiki (search summary only) |
| CPC 464 / 664 | Spain, France, Denmark reported; no MAME sets | Not found yet | CPCWiki (search summary only) |
| ZX Spectrum 48K | Spain (`48e.rom`) | National ROM | MAME `spectrum` BIOS `sp` |
| ZX Spectrum 128 / +2 / +2A / +3 | Spain (128, +2, +2A, +3), France (+2) | National ROMs | MAME `spec128`, `specpls2`, `specpl2a`, `specpls3` |
| Amiga 500 / 1200 / CD32 | Keyboards: us gb de fr es it se no dk ch. System keymaps: the same and more (`devs:Keymaps`) | Kickstart has only `usa`; the rest load from the Workbench disk. AROS has open descriptions in `workbench/devs/keymaps` | MAME `a500kbd_*`; AmigaOS wiki (structure only); AROS repository |
| Atari 8-bit | No national OS in MAME. Regional character sets reported (Arabic 65XE, Hebrew, Polish) | Not found yet | web search only |
| Sharp X68000 / X68030 | Japanese only | Its one keyboard: `x68000-adapter` declares the characters (#339) | |
| Sega SC-3000 | Not checked | The keyboard emulated: `sms-adapter` declares the characters (#339) | |
| ZX81 | No national ROM found (TK85 and others are clones) | | MAME clone list |

Not emulated yet, national versions exist: Sinclair QL (MAME `ql_de/dk/es/fr/gr/it/se/us`), Apple IIe (`apple2ee*`), C16/Plus4.

## National ROM hashes (MAME 0.289, SHA-1)

| Machine | File | SHA-1 |
|---|---|---|
| C64 Sweden | `kernel.u4` | `e4f52d9b36c030eb94524eb49f6f0774c1d02e5e` |
| C64 Sweden | `charswe.u5` | `446ae58f7110d74d434301491209299f66798d8a` |
| C64 Japan | `906145-02.u4` | `4ff0f11e80f4b57430d8f0c3799ed0f0e0f4565d` |
| C64C Spain | `325056-03.u5` | `4f57259fff9ef1963a4e87165a6f35ca23864c76` |
| C128 German | `315078-02.u35` | `78ac5dcdd840b092ba1ee6d19b33af079613291f` |
| C128 German | `315079-01.u18` | `638f8aff51c2ac4f99a55b12c4f8c985ef4bebd3` |
| C128 Sweden | `325182-01.u32` | `267654823c4fdf2167050f41faa118218d2569ce` |
| C128 Sweden | `325189-01.u35` | `a01dd871241c801db51e8ebc30fedfafd8cc506b` |
| C128 Sweden | `325181-01.bin` | `aca3f7321ee7e6152f1f0afad646ae41964de4fb` |
| VIC-20 Sweden | `nec22081.206` | `cb3e2f6e661ea7f567977751846ce9ad524651a3` |
| VIC-20 Sweden | `nec22101.207` | `f403f0b0ce5922bd61bbd768bdd6f0b38e648c9f` |
| VIC-20 Japan | `901486-02` | `c9ead45e6674d1042ca6199160e8583c23aeac22` |
| CPC6128 France | `cpc6128f.rom` | `200d59076dfef36db061d6d7d21d80021cab1237` |
| CPC6128 Sweden | `cpc6128s.rom` | `6765a91a42fed68a807325bf62a728e5ac5d622f` |
| CPC6128 Spain | `amstrad_40038.ic103` | `1acd01c2c03424a78b32c9440f4d890fb1104815` |
| Spectrum 48K Spain | `48e.rom` | `9e535e2e24231ccb65e33d107f6d0ceb23e99477` |
| Spectrum 128 Spain | `zx128s0.rom` / `zx128s1.rom` | `968937b1c750f0ef6205f01c6db4148da4cca4e3` / `bea3f397cc705eafee995ea629f4a82550562f90` |
| Spectrum +2 France | `plus2fr0.rom` / `plus2fr1.rom` | `56684c4c85a616e726a50707483b9a42d8e724ed` / `7e398f62689c9d90a36d3a101351ec9987207308` |
| Spectrum +2 Spain | `plus2sp0.rom` / `plus2sp1.rom` | `8259241b28ff85441f1bedc2bee53445767c51c5` / `ec0d5a158842d20601b4fbeaefc6668db979d0e1` |

Danish, Norwegian, French, Italian, Swiss and Spanish Commodore files are on zimmers.net without hashes.

## The three links

- [davervw/c-keymaps](https://github.com/davervw/c-keymaps) (MIT): tools that draw and patch the KERNAL key tables of
  VIC-20, C64, C128 and TED; screenshots of Danish, Japanese, Turkish, Swedish/Finnish and French layouts. It points to
  zimmers.net for the ROMs. Useful to see the tables; the ROM itself is the authority.
- [AmigaOS Keymap Library](https://wiki.amigaos.net/wiki/Keymap_Library): the raw key codes and the keymap file
  structure. It has no national tables.
- [CPCtelera keyboard.h](https://lronaldo.github.io/cpctelera/files/keyboard/keyboard-h.html): the CPC key matrix
  numbers. One (English) layout, no national variants.

## Not checked

- CPCWiki's [Keyboard Versions](https://www.cpcwiki.eu/index.php/Keyboard_Versions) page is behind a bot check.
- Which of the ROMs are on RomM, and whether each boots here.
