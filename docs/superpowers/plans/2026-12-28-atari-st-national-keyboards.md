# Atari ST National Keyboards Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `--keymap sv` (de, es, fr, no) boots the matching EmuTOS on `atari-st`, `atari-mega-st` and `atari-ste`, and every typed character arrives as itself.

**Architecture:** A keymap file names a `country`; the host passes it to any machine that declares a `country` option, and the firmware lookup picks that image. The ST adapter finds the key tables in the loaded ROM and, after creation, tells the host which characters it can type, as virtual key names that it turns into scancodes with Shift, Alternate or a dead key.

**Tech Stack:** Rust workspace; EmuTOS 1.4; `rcasm` (68000, `-f gemdos`) for the check program.

**Spec:** `docs/superpowers/specs/2026-12-28-atari-st-national-keyboards-design.md`

## Global Constraints

- Countries, exactly: `us uk de fr es it se fi sg no nl ca`.
- Keymaps: `sv` → `se`; `de`, `es`, `fr`, `no` → same name; `uk`, `us`, `da`, `us-c64`, `us-amiga` name none.
- With several keymaps the last one naming a country wins. `--country` and `[machines.<id>] country` beat the keymap.
- `--region ntsc` without an explicit country: the keymap's country is not applied, and one line on stderr says so.
- `--rom` is never replaced.
- No Atari code in the host or app. No EmuTOS tables copied into the source.
- A user's own key bindings still win.
- `cargo clippy --workspace --all-targets -- -D warnings` stays clean with and without `--features debug`.
- Commits end with `Co-Authored-By: Claude Sonnet 5.6 <noreply@anthropic.com>`.

## Review Focus

1. A ROM with no findable table (old or odd Atari TOS): the machine still starts and types as today (Task 3, 4).
2. Host Shift held while typing a capital or a shifted symbol: Shift is neither lost nor left stuck (Task 3).
3. Two virtual keys sharing a modifier, released in either order: the modifier goes up only after the last (Task 3).
4. A keymap with a country on a machine without a `country` option (C64): no error, nothing changes (Task 1).
5. A national image that cannot be downloaded: an error naming it, not a silent US or UK image (Task 2).

---

### Task 1: Keymap country reaches the machine options

**Files:**
- Modify: `crates/formats/app-config/src/lib.rs` (`KeymapFile`), `assets/keymaps/{sv,de,es,fr,no}.toml`, `apps/retroclawd/src/lib.rs`

**Interfaces:**
- Produces: `KeymapFile { country: Option<String>, .. }`; in `apps/retroclawd/src/lib.rs`, `fn apply_keymap_country(declared: &[MachineOptionInfo], keymaps: &[gui::keys::LoadedKeymap], region: Region, values: &mut HashMap<String, DebugValue>)` (use the type of `resolved.region`).

- [ ] **Step 1: Failing tests**, next to the `load_keymaps` tests:
  - `a_keymap_country_fills_the_option_the_machine_declares`: keymaps `de` then `sv`, declared `country` → `values["country"] == Text("se")`.
  - `an_explicit_country_beats_the_keymap`: values already `uk` → stays `uk`.
  - `ntsc_keeps_the_keymap_country_out`: region NTSC → no `country`.
  - `a_machine_without_the_option_ignores_the_keymap_country`: declared empty → `values` empty.
  - `the_shipped_keymaps_name_their_countries`: parse each of `builtin_keymaps::names()`; `sv`→`Some("se")`, `de es fr no`→own name, the rest `None`.
- [ ] **Step 2:** `cargo test -p retroclawd keymap_country shipped_keymaps` fails to compile.
- [ ] **Step 3:** Add the field and the `country = "…"` lines (top level, beside `layout`, with a comment saying it picks the ST's EmuTOS image). Move the `load_keymaps` call in `run` above the `firmware::auto_fill` block and call `apply_keymap_country` between option resolution and `auto_fill`.
- [ ] **Step 4:** `cargo test -p retroclawd` and `cargo test -p app-config` pass.
- [ ] **Step 5: Commit** `feat: keymaps name a country for machines that take one`

### Task 2: `--country` picks the EmuTOS image

**Files:**
- Modify: `crates/host/src/firmware.rs` (`fill_from`, `plan`), `machines/atari/firmware.toml`, `machines/atari/crates/adapters/atari-st-adapter/src/lib.rs`
- Regenerate: `docs/firmware-registry.toml`, `docs/firmware.md`

**Interfaces:**
- Consumes: `values["country"]` from Task 1.
- Produces: ST option `country`, `text_choices` of the 12 countries, default `None`; `create` accepts and ignores it. Firmware rule: when any applicable entry's `when` names `country`, entries that do not are dropped.

- [ ] **Step 1: Failing tests** in `firmware.rs`, using the test fetcher already there: `a_country_entry_beats_the_region_entry` (values `country=se`, `region=pal` → the se label), `without_a_country_the_region_entry_is_used` (→ uk), `a_country_image_that_cannot_be_fetched_is_an_error` (fetch fails → `Err` naming the se label). In the adapter: `country_is_an_option_with_twelve_choices`, and `create` with `country = "se"` succeeds.
- [ ] **Step 2:** `cargo test -p retroclawd-host --features all-machines,debug country` and `cargo test -p atari-st-adapter country` fail.
- [ ] **Step 3:** Implement the rule and the option. Add to `firmware.toml` one entry per country and size (24), `when = { country = "xx" }`, 192K for `atari-st` and `atari-mega-st`, 256K for `atari-ste`, `url` and `archive_sha1` as the existing entries, `entry = "emutos-{size}k-1.4/etos{size}xx.img"`. Download `emutos-256k-1.4.zip` to the scratchpad and take each image's SHA-1; check the 192K zip against the manifest's `archive_sha1` too. If the 256K zip lacks a country, leave it out and report it.
- [ ] **Step 4:** Run `rcd atari-st --headless --frames 1 --firmware auto --country xx` (and `atari-ste`) for each country so the images are cached, then `python rctools/scripts/firmware_registry.py --retrobios <database.json>` as its docstring says.
- [ ] **Step 5:** Both test commands and `cargo test --workspace --features debug firmware` pass.
- [ ] **Step 6: Commit** `feat: atari ST --country picks the national EmuTOS`

### Task 3: The adapter types through the ROM's key tables

**Files:**
- Create: `machines/atari/crates/adapters/atari-st-adapter/src/keytables.rs`, `.../src/charset.rs`
- Modify: `.../src/lib.rs`, `shared/crates/adapter-api/src/protocol.rs`

**Interfaces:**
- Produces:
  - `adapter_api`: `MachineCommand::GetKeyNames`, `MachineResponse::KeyNames(Vec<MachineKeyInfo>)`.
  - `charset::to_char(byte: u8) -> char` (Atari ST set).
  - `keytables::find(rom: &[u8]) -> Option<KeyTables>`; `KeyTables::typing(&self) -> BTreeMap<char, Typed>`; `struct Typed { dead: Option<Stroke>, stroke: Stroke }`; `struct Stroke { scancode: u8, shift: bool, alt: bool }`.
  - `GetKeyNames` answers the virtual keys first (name `Char{code point:04X}`, `chars` = the character, one uppercase entry per letter pair), then every `ikbd::SCANCODES` name with empty `chars`, then the joystick and pad names. `Err` when no table was found. `machine_profile()` is unchanged.
  - `KeyEvent` accepts the `Char….` names.

**Table layout (checked in the 19 EmuTOS 1.4 192K images):**
- ROM base = the big-endian long at header offset 8.
- A normal table is 128 bytes indexed by scancode with `[0]=0, [1]=0x1b, [14]=8, [15]=9, [28]=0x0d, [57]=0x20`.
- EmuTOS has a struct of longs `norm, shift, caps, altnorm, altshift, altcaps, dead`, with `shift = norm+128`, `caps = norm+256`: search for that triple. Without it (Atari TOS) take the first signature match, `shift = norm+128`, no alt and no dead.
- Alt tables: `(scancode, char)` pairs ended by a 0 byte.
- Chars 1 to 7 in a table are dead keys: `dead[c-1]` is a long to `(base, result)` pairs ended by 0. A dead key followed by space gives the accent itself.
- Use scancodes `0x02..=0x35`, `0x39`, `0x60` only (no keypad). Skip bytes below `0x20` and `0x7F`. Where several strokes give a character prefer: plain, Shift, Alt, Alt+Shift, dead.
- Every out-of-range pointer or unterminated list makes `find` return `None`, never panic.

Charset: `0x20..=0x7E` ASCII; `0x80..=0xFF` transcribed from `https://www.unicode.org/Public/MAPPINGS/VENDORS/MISC/ATARIST.TXT`.

- [ ] **Step 1: Failing tests** with a synthetic ROM built in the test (header base `0xFC0000`, tables at `0x1000`, struct after them):
  - `charset_maps_the_national_letters`: `0x82 é, 0x84 ä, 0x86 å, 0x94 ö, 0x9c £, 0x9e ß, 0xb9 ¨, 0xdd §`.
  - `finds_the_struct_tables`, `falls_back_to_plain_and_shift_without_a_struct`, `a_rom_without_tables_is_none`, `a_truncated_rom_is_none`.
  - `typing_prefers_the_fewest_modifiers`, `a_dead_key_gives_two_strokes`.
  - Adapter, reading the scancodes the IKBD was sent (use the adapter tests' existing way of running a guest program that stores ACIA bytes, or add a `#[cfg(test)]` log in the adapter): `a_shifted_virtual_key_holds_shift_around_the_key`, `a_shared_modifier_goes_up_after_the_last_key` (both release orders), `a_physical_shift_stays_down_after_a_virtual_key`, `key_names_without_tables_is_an_error`.
  - `#[ignore]` `every_emutos_image_types_ascii`: reads `RC_TOS_DIR/*.img`; for the 12 countries asserts every char `' '..='~'` is in `typing()`.
- [ ] **Step 2:** `cargo test -p atari-st-adapter` fails.
- [ ] **Step 3:** Implement. Modifiers: ShiftLeft `0x2A`, Alternate `0x38`; count holders (physical press counts as one) and send make/break only on 0↔1. A dead stroke is pressed and released first. Release goes key then modifiers.
- [ ] **Step 4:** `cargo test -p atari-st-adapter` passes; with `RC_TOS_DIR` set, `-- --ignored` passes. A character missing for a country goes into the report, not into a hand-written table.
- [ ] **Step 5: Commit** `feat: atari ST types through the loaded ROM's key tables`

### Task 4: The host uses the machine's characters; drop the US-only sections

**Files:**
- Modify: `crates/host/src/adapter_bridge.rs`, `apps/retroclawd/src/lib.rs` (after `build_machine_from_rom_blobs`), `apps/retroclawd/src/gui/keys.rs` (tests), `assets/keymaps/*.toml`

**Interfaces:**
- Consumes: `GetKeyNames` from Task 3.
- Produces: `AdapterBridge::key_names(&self) -> Option<Vec<MachineKeyInfo>>` (None on `Err` or any other answer); when `Some`, the app sets `app_settings.symbols = SymbolMap::from_names(&names)` before the GUI, `--type` or paste use it.

- [ ] **Step 1: Failing tests** in `keys.rs`, with a name list shaped like Task 3's: `virtual_keys_win_over_the_position_names` (`z` → `Char005A`, not `KeyZ`), `a_capital_keeps_shift_and_a_symbol_consumes_it`. Replace the Atari assertions in `every_shipped_keymap_resolves_against_the_atari_st_keys_and_a_german_keyboard_types_its_keycaps` with: every shipped keymap resolves, and none has an `atari-st`, `atari-mega-st` or `atari-ste` section.
- [ ] **Step 2:** `cargo test -p retroclawd` fails.
- [ ] **Step 3:** Implement; delete the three sections from every keymap and the header comments about them; say in the header that the ST takes its characters from its ROM.
- [ ] **Step 4:** `cargo test --workspace --features debug`, `cargo test -p retroclawd` and clippy (both ways) pass.
- [ ] **Step 5: Commit** `feat: type the characters a machine reports after it is created`

### Task 5: Check against EmuTOS and document

**Files:**
- Create: `machines/atari/scenarios/keyboard/echo.s`, `.../keyboard/run.sh`
- Modify: `CLAUDE.md`, `machines/atari/CLAUDE.md`, `apps/retroclawd/src/gui/example_config.rs` if `retroclawd.example.toml` lists ST options, `docs/keymaps-national.md`

- [ ] **Step 1:** `echo.s`: a 68000 program that reads keys with GEMDOS `Crawcin` and stores each low byte from `$60000` on. `run.sh`: assemble with `rcasm --cpu 68000 -f gemdos`, then for `se de fr` run `rcdd atari-st --headless --firmware auto --keymap {sv,de,fr} --program echo.prg --type TEXT --type-after N --frames M --dump-memory main@$60000:LEN` and compare with `TEXT` in the Atari charset. `TEXT` is every printable ASCII character plus the country's own letters.
- [ ] **Step 2:** `machines/atari/scenarios/keyboard/run.sh` prints `se ok`, `de ok`, `fr ok`. A mismatch is a bug: use superpowers:systematic-debugging.
- [ ] **Step 3:** Capture the Swedish desktop with `rctools/scripts/capture_hatari_screen.py` and compare it with ours as the `atari-st` S1 scenario does. Hatari takes no input here, so this checks the boot picture only.
- [ ] **Step 4:** Run `rc-scenarios run machines/atari/atari-st.manifest.toml` and the STE one: same pass counts as before.
- [ ] **Step 5:** Update the docs (keymap `country`, `--country`, typing from the ROM; the ST row of `docs/keymaps-national.md`).
- [ ] **Step 6: Commit** `test: check national ST keyboards against EmuTOS`
- [ ] **Step 7:** Tell the owner what a follow-up issue for `cz gr hu pl ro ru tr` would say and ask before filing it.
