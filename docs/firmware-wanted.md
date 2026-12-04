# Firmware wanted, and where it comes from

Firmware this project needs or could use that `docs/firmware.md` does not list yet, with hashes. Found 2026-12-03 in a RetroArch
`system` folder and compared by SHA-1 with the owner's RomM server (`rcd romm firmware`). Hashes only; no ROM is part of this repository.

## Amiga 500 and 1200 (next machines)

Everything the A500 and A1200 need is **already on RomM** (platform firmware list). Nothing to add.

| machine | Kickstart | RomM name (fw id) | size | SHA-1 | SHA-256 (first 16) |
|---|---|---|---|---|---|
| A500 | 1.3 (34.5) | kick34005.A500 (280) | 262144 | `891e9a547772fe0c6c19b610baf8bc4ea7fcb785` | `ee05862d8102a084` |
| A500 | 2.04 (37.175) | kick37175.A500 (281) | 524288 | `c5839f5cb98a7a8947065c3ed2f14f5f42e334a1` | `d0b70e8a1772614b` |
| A500 (alternate) | 1.2 (33.180) | kick33180.A500 (279) | 262144 | `11f9e62cf299f72184835b7b2a70a16333fc0d88` | `87cddb1f499e3275` |
| A1200 | 3.1 (40.68) | kick40068.A1200 (286) | 524288 | `e21545723fe8374e91342617604f1b3d703094f1` | `6d43840d4099a741` |
| A1200 (alternate) | 3.0 (39.106) | kick39106.A1200 (283) | 524288 | `70033828182fffc7ed106e5373a8b89dda76faa5` | `293beea59d7de4ca` |

The RetroArch folder holds the same files under other names (`kick13.rom`, `amiga-os-130.rom` = kick34005.A500 and so on); the hashes
are identical. The PUAE core finds them by the `kick*.A500/.A1200` names.

## In the RetroArch folder, not on RomM

Add these to RomM if the machines below are wanted. SHA-1 and size as read from the files.

| file (RetroArch name) | for | size | SHA-1 |
|---|---|---|---|
| amiga-os-310-a3000.rom | Amiga 3000, Kickstart 3.1 | 524288 | `f8e210d72b4c4853e0c9b85d223ba20e3d1b36ee` |
| kick40060.CD32 (= amiga-os-310-cd32.rom) | CD32 | 524288 | `3525be8887f79b5929e017b42380a79edfee542d` |
| kick40060.CD32.ext (= cd32ext.rom, amiga-ext-310-cd32.rom) | CD32 extended ROM | 524288 | `5bef3d628ce59cc02a66e6e4ae0da48f60e78f7f` |
| cd32fmv.rom | CD32 FMV cartridge | 262144 | `03ca81c7a7b259cf64bc9582863eca0f6529f435` |
| kick34005.CDTV | CDTV (1.3) | 262144 | `7ba40ffa17e500ed9fed041f3424bd81d9c907be` |
| cdtvext.rom (= amiga-ext-130-cdtv.rom) | CDTV extended ROM | 262144 | `7ba40ffa17e500ed9fed041f3424bd81d9c907be` |
| aros-rom.bin / aros-ext.bin | AROS, a free Kickstart replacement | 524288 each | `a11d51c995610d9028c8958279e602a37fa76050` / `af84797f89eb906350e82c718dddbf7c96695cc1` |

(CDTV's `kick34005.CDTV` and `cdtvext.rom` have the same hash: two names for one file in that folder.)

### Atari 8-bit originals

`docs/firmware.md` notes that only the Altirra replacements are verified. These original Atari ROMs, named as in the folder, are not on RomM
either; with them in RomM the original OS and BASIC could be tried (not claimed to work: nothing has been run with them).

| file (RetroArch name) | size | SHA-1 |
|---|---|---|
| ATARIOSA.ROM | 10240 | `6dd53356159a129ed12367beb3b24a771d41adb0` |
| ATARIOSB.ROM | 10240 | `db1031585968cfc6ec2ecda5c9a5a52f61444a3b` |
| atari-800-os-a-ntsc.rom | 10240 | `f821911f16ed613d72d4b255b3e68ab2d07041ac` |
| ATARIXL.ROM | 16384 | `ae4f523ba08b6fd59f3cae515a2b2410bbd98f55` |
| atari-xl-os-ver-1.rom | 16384 | `881d030656b40bbe48f15a696b28f22c0b752ab0` |
| atari-xl-os-ver-3.rom | 16384 | `f03b9b93000ee84abb9cf8d6367241006f172182` |
| atari-1200xl-os-rev-10.rom | 16384 | `83c9afee8828a4026c55f10f920c42f76ad9ff65` |
| atari-1200xl-os-rev-11.rom | 16384 | `5833e3a51d3a966a42baea37c40c01186e8a89cc` |
| ATARIBAS.ROM | 8192 | `3693c9cb9bf3b41bae1150f7a8264992468fc8c0` |
| atari-basic-rev-a.rom | 8192 | `70cdf57469a208528f78a14275837352e90e20f1` |
| atari-basic-rev-b.rom | 8192 | `7ad88dd99ff4a6ee66f6d162074db6f8bef7a9b6` |
| atari-5200-os-2port.rom, XEGAME.ROM | 2048, 8192 | `1d2a3f00109d75d2d79fecb565775eb95b7d04d5`, `a107db7f16a1129cf9d933c9cf4f013b068c9e82` (5200 and XEGAME: no machine here) |

## PUAE reference core: what a headless run needs (2026-12-03)

`puae_libretro.dll` (RetroArch-Win64/cores) with `--system-dir` holding the Kickstart under its `kick*.A500/.A1200` name boots with
`--no-game --option puae_model=A500|A1200 --option puae_kickstart=<name>`; two runs of 400 frames give byte-identical pictures and RAM
(A500 1.3 and 2.04: insert-disk screens; A1200 3.1: RAM 2 MiB chip). Model options: `A500OG A500 A500ECS A500PLUS A600 A1200 ...`.
