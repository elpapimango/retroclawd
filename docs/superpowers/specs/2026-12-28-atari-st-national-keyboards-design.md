# Atari ST national keyboards (issue #340, first machine)

## Intent

A user in Sweden (Germany, France, Spain, Norway ...) who names their keymap gets an Atari ST with that keyboard:
the national EmuTOS image, and every character on the host keyboard typed as itself. Applies to `atari-st`,
`atari-mega-st` and `atari-ste`.

## Behaviour

- A keymap file may say `country = "se"`. The shipped `sv` (`se`), `de`, `es`, `fr` and `no` do. `uk`, `us` and `da`
  do not (EmuTOS 1.4 has no Danish image), so they keep today's `--region` choice. With several keymaps the last one
  that names a country wins.
- The ST machines get an option `country`, set from the keymap when not given. `--country`, or `country` under
  `[machines.atari-st]`, overrides it.
- `--firmware auto` picks the EmuTOS 1.4 image for that country (192K, or 256K for the STE), pinned by SHA-1.
- National images are PAL builds. An explicit `--region ntsc` without an explicit `--country` keeps the US image and
  says so.
- `--rom` is never replaced. The keyboard follows the country in whatever ROM is loaded, so a national Atari TOS
  works too.
- Typed characters come out right on every ST ROM, including those that need Shift, Alternate or a dead key.
- The `[machines.atari-st|atari-mega-st|atari-ste.keys]` sections in the shipped keymaps are removed. A user's own
  bindings still win.

## Approaches

How the country is chosen (owner picked the first):

1. **Follow the keymap, with `--country` to override.** Nothing to set; a German, French or Spanish keymap also changes
   the desktop language.
2. A separate `--country` option only. No surprises, but two settings for one thing.
3. The user's own ROM only. No downloads, least convenient.

Where the adapter gets the key tables (my call: the first):

1. **Read them from the loaded ROM.** No tables in our source, and Atari TOS and future EmuTOS releases work.
2. Copy EmuTOS `bios/keyb_*.h` (GPL-2.0) into the adapter. Simpler, but wrong for any other ROM's differences.

## How

- The country is the header word `os_conf` (offset `$1C`) shifted right by one: us 0, de 1, fr 2, uk 3, es 4, it 5,
  se 6, sg 8, tr 9, fi 10, no 11, nl 14 (checked in the 19 EmuTOS 1.4 192K images).
- The host passes a keymap's `country` to any machine that declares a `country` option, with no Atari code in the
  host, so later machines reuse it.
- `machines/atari/firmware.toml` gets an entry per image with `when = { country = ... }`;
  `docs/firmware-registry.toml` is regenerated.
- The adapter turns the ROM's tables into its declared characters; how a modified character is named is the
  builder's choice.

## Scope

Countries: those whose characters are in the ST's Western character set: us uk de fr es it se fi sg no nl ca.
Not now (my call): cz gr hu pl ro ru tr, which use other fonts; they go in a follow-up issue.
Not a goal: other machines, a Danish ROM, translating the ST's desktop.

## Constraints and checks

- A save state made on one image does not load on another (the existing ROM check).
- Unit tests: table found and read for each image; keymap, option and region precedence.
- Against the machine: for se, de and fr, type every printable character into EmuTOS headless and read back what
  arrived; compare one country with Hatari's picture.
- The existing ST manifests (no keymap) stay unchanged.
- Building it downloads `emutos-256k-1.4.zip` from the URL already in the manifest, to hash the STE images. Which
  countries that zip holds is not yet checked.
