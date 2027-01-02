# Credits

Third-party references this codebase's implementation is based on -- none
of this code is copied from these sources; each is a fresh Rust
implementation of documented behavior, cited here because that behavior
(file layouts, byte offsets, register constants) came from reading them,
not from independent derivation.


> Sources for the machine families (ZX81/Spectrum, CPC, C64/C128 and their chips and formats)
> are credited in `CREDITS.md` of `retroclawd-sinclair`, `retroclawd-amstrad` and
> `retroclawd-commodore`.


> Sources for the shared crates (AY-3-8910, uPD765A, `.dsk`, tape formats, the 6502 core) are credited in
> `CREDITS.md` of `retroclawd-crates`.

## Debugger web UI structure (`assets/debugger.html`, 2026-09-17/18)

The tabbed layout (CPU/Memory/Bitmap Explorer), dark theme with an orange
active-tab/Continue-button accent, disassembly panel's PC-arrow/
breakpoint-dot/selected-line visual language, and bottom toolbar shape
(Step/Breakpoint/Run until breakpoint/Clear breakpoints/Save listing/Back
to PC/hex-address-Go) were modeled on the Atari ST Emulator (ASE)'s own
web debugger, per the user's own reference: <https://github.com/
thebitculture/ase/wiki#12-the-debugger> ("Chapter 12: The Debugger"),
plus two screenshots of ASE's actual UI the user looked at (not redistributed here). ASE's own "Bitmap explorer"
tab -- a generic Atari-bitplane memory-to-pixel viewer, config'able start
address/bytes-width/bitplane-count/zoom, mouse-wheel scroll (one line/
Shift+wheel eight lines/Ctrl+wheel one byte to realign bitplanes),
"Wrap"/single-strip toggle, a palette swatch row, and PNG export -- was
adapted closely, all of it real behavior visible in
the screenshot's own panel text ("Reads RAM as Atari bitplanes
and paints it with the palette the machine is holding right now"), not
copied verbatim: retroclawd's own visualization palette is a fixed
16-color generic one, not each emulated machine's real hardware palette
(that would need a new cross-`AnyMachine` palette accessor, not built in
this pass -- see `TODO.md`). First draft of this tab got the whole
premise backwards -- built it as a live screenshot of the emulated
display instead (`GET /api/screen.png` off `emu_thread`'s own
`FrameBuffer`), on the mistaken read that ASE's Bitmap Explorer showed
"what's on screen." User corrected this directly after reviewing:
"screens is not supposed to be a screenshot of current screen but a
visual representation of the memory visualized as bitmaps... that is
what ase can do and what is described in chapter 12" -- the screenshot
route was removed entirely and replaced with a real raw-memory bitplane
viewer (`GET /api/memory-bytes?addr=&len=` handing back bytes, all
decode/palette/zoom/export done client-side on a `<canvas>`), same day.
The interleaved-bitplane decode (`width` bytes per bitplane per scanline,
`bitplanes` planes per row, MSB-first bit order -- the same row shape
Atari ST/Amiga planar graphics use) was verified pixel-exact against a
hand-computed expected image via Playwright's `canvas.getImageData`, for
both a 1-bitplane and a 4-bitplane case, not just eyeballed.

## CRT/scanline shader (`assets/shaders/crt.wgsl`, `assets/shaders/scanlines.wgsl`, 2026-09-20)

Curvature distortion (`distort`'s barrel-distortion formula), scanline
weighting (`scan_line_weight`, including the 3-tap `MULTISAMPLE`
averaging ported as `scan_line`), the simple two-column green/magenta
phosphor mask, and the `BLOOM_FACTOR` brightening of bright scanlines are
hand-ported from **crt-pi**, Copyright 2015-2016 davej, licensed **GNU
General Public License v2 or later**:
<https://github.com/libretro/glsl-shaders/blob/master/crt/shaders/crt-pi.glsl>.
Fetched and read directly this session, not summarized from a
description. `CURVATURE`/`SCANLINE_WEIGHT`/`SCANLINE_GAP_BRIGHTNESS`/
`BLOOM_FACTOR`/`MASK_BRIGHTNESS` are that shader's own default parameter
values. Simplified from the original: no gamma correction, and
`screenScale` dropped (always 1.0 for this project's own texture, which
is never a padded power-of-two size the way crt-pi's can be).

**License note**: GPL v2-or-later code may be combined into a GPL v3-or-later work, so these two files
stay under their own GPL-2.0-or-later notice and the project as a whole is distributed under
GPL-3.0-or-later (`LICENSE`).

## Selected libretro CRT ports (`assets/shaders/crt-geom.wgsl`, `assets/shaders/zfast-crt.wgsl`, `assets/shaders/crt-potato.wgsl`, 2026-09-24)

These are fresh WGSL ports/approximations based on the single-pass upstream
slang shaders in **libretro/slang-shaders**, not copied source:

- `crt-geom`: <https://github.com/libretro/slang-shaders/blob/master/crt/shaders/crt-geom.slang>
- `zfast-crt`: <https://github.com/libretro/slang-shaders/blob/master/crt/shaders/zfast_crt/zfast_crt_impl.inc>
- `crt-potato`: <https://github.com/libretro/slang-shaders/blob/master/crt/shaders/crt-potato/shader-files/crt-potato.slang>

The upstream shaders are GPL-licensed. The ports preserve their core
single-pass effects while fitting this renderer's one-texture `Material2d`:
`crt-geom` keeps curved geometry, beam scanlines, and a procedural aperture
mask; `zfast-crt` keeps cubic-style resampling, luminance-dependent scanlines,
and its fine mask; `crt-potato` uses a procedural RGB mask in place of the
upstream external PNG mask texture. Progressive rendering and the existing
`shader_intensity`/`scanline_intensity` controls replace upstream's larger
per-preset parameter sets. Full `crt-royale` and `mame_hlsl` remain deferred;
their presets require 12 and 11 render passes, intermediate targets, and mask
textures rather than one fragment shader.

The license note from the crt-pi entry above applies here too: the GPL-derived shader work is
distributed under GPL-3.0-or-later with the rest of the project.

## More libretro shader ports (`crt-easymode`, `crt-lottes`, `crt-caligari`, `crt-aperture`, `lcd3x`, `bicubic`, `pixellate`, 2026-12-20)

Fresh WGSL ports of single-pass shaders from **libretro/slang-shaders**, read as references, with the upstream defaults baked
in and `shader_intensity` / `scanline_intensity` scaling the mask and scanlines:

- `crt-easymode` (EasyMode, GPL): `crt/shaders/crt-easymode.slang`
- `crt-lottes` (Timothy Lottes' CRTS, public domain, adapted by hunterk): `crt/shaders/crt-lottes-fast.slang`
- `crt-caligari` (caligari, ported by Hyllian, GPL v2 or later): `crt/shaders/crt-caligari.slang`
- `crt-aperture` (GPL): `crt/shaders/crt-aperture.slang`
- `lcd3x` (Gigaherz, public domain): `handheld/shaders/lcd3x.slang`
- `bicubic` (Mitchell-Netravali with B = C = 0.33): `interpolation/shaders/bicubic.slang`
- `pixellate`: `pixel-art-scaling/shaders/pixellate.slang`

Second batch (same day, same approach; the hardware-bilinear reads of upstream are done by hand because the input is sampled
unfiltered): `lcd1x` (jdgleaver after Gigaherz, GPL v2 or later), `zfast-lcd` (Greg Hogan, GPL v2 or later), `dot` (Themaister, public
domain), `smootheststep` (after Inigo Quilez), `smuberstep`, `controlled-sharpness`, `sharp-bilinear-scanlines` (rsn8887 after
TheMaister, public domain), `aa-shader-4` and `advanced-aa` (guest(r), GPL v2 or later), from `handheld/shaders`,
`pixel-art-scaling/shaders` and `anti-aliasing/shaders`.

Third batch (2026-12-20): the edge-directed pixel-art scalers `scale2x`, `scale2xplus`, `epx`, `scale3x` (libretro
`edge-smoothing/scalenx`, GPL), `sabr` (Joshua Street, `edge-smoothing/sabr/shaders/sabr-v3.0.slang`, GPL v2 or later) and `xbr-lv2`
(Hyllian, `edge-smoothing/xbr/shaders/xbr-lv2-standalone.slang`, MIT licence: the copyright and permission notice is kept in the shader's header). They are the single-pass forms: a scaler that decides each output pixel from the
source texel under it gives the same picture as the upstream chain's integer-scale pass followed by the display scaler.

Multi-pass presets (2026-12-20): `smaa` (`assets/shaders/smaa-*.wgsl`, `smaa.toml`; SMAA by Jorge Jimenez, Jose I. Echevarria, Belen
Masia, Fernando Navarro and Diego Gutierrez, MIT licence, <https://github.com/iryoku/smaa>; the libretro passes and the AreaTex and
SearchTex tables in `anti-aliasing/shaders/smaa/` are Unlicense / the original authors') and `crt-hyllian` (`crt-hyllian-*.wgsl`,
`crt-hyllian.toml`; Hyllian, MIT licence, with the Sony Wega 29FA310 colour table from `crt/shaders/hyllian/support/LUT/`; the glow, the
curvature and the dot and slot masks of the upstream chain are not ported). The notices are in the shaders' headers.

The GPL-derived ones are distributed under GPL-3.0-or-later with the rest of the project (see the crt-pi entry).

## Smooth-upscale shader (`assets/shaders/sharp-bilinear.wgsl`, 2026-09-20)

Not a literal port -- `sharp-bilinear.wgsl` is a plain hand-rolled 4-tap
bilinear filter (see its own header comment for why: this project's
texture is always nearest-filtered, so there's no hardware bilinear
sampler to lean on). It was written with **sharp-bilinear-simple**,
Copyright rsn8887 (based on TheMaister), **public domain**, as the
reference for "prescale + bilinear is the standard smooth-upscale
technique" and for what problem that family of shaders solves:
<https://github.com/libretro/glsl-shaders/blob/master/interpolation/shaders/sharp-bilinear-simple.glsl>.
Fetched and read directly this session. The original shader's actual
integer-prescale-then-clamp trick (the part that avoids "wobble" at a
*non-integer* output scale) isn't reproduced -- this project's own window
fitting (`gui::video::fit_screen`) only ever applies whole-number scale
factors, so that specific problem doesn't come up here.

## Spectrum `.POK` trainer format (`crates/formats/pok`, 2026-09-24)

Record semantics (`N` trainer name, `M`/`Z` bank/address/value/original entries,
`Y` terminator) were read directly from ZEsarUX's `src/utils.c`
(`util_parse_pok_mem`) and its embedded format comment,
<https://github.com/chernandezba/zesarux>. This project contains a fresh Rust
parser and does not copy ZEsarUX code. Bank-specific entries use the existing
family memory-write path with a named `ram-bank:N` address space.

## Bitmap Explorer machine palettes (2026-09-24)

Debugger palette metadata reuses this project's existing machine palette
constants: ZX Spectrum's conventional normal/bright ULA levels, CPC's
hardware-numbered Gate Array palette from CPCTech, and C64's Pepto palette
from `vic-ii`. ZX81 exposes its monochrome black/white display colors. The
Bitmap Explorer receives these through `adapter-api`; it does not read or
mutate live renderer state.

## NEC PC Engine / TurboGrafx-16 (2026-11-22)

- Reference emulator: Beetle PCE Fast 1.31.0.0, Mednafen's PC Engine core through its libretro build (https://github.com/libretro/beetle-pce-fast-libretro), used as a black box (pictures, RAM, audio, input). Its source was not read, except for the CD unit's disc change, `$1803-$1806` and the Arcade Card (facts D25, D26, A1-A4, 2026-12-31: `pcecd.c`, `pcecd_drive.c`, `arcade_card.c`, GPL-2.0-or-later), where it was read for facts; nothing was copied.
- Hardware documentation: the HuC6280, HuC6270 and HuC6260 documentation as the author knew it (the community's PC Engine technical notes); each fact is a row of `machines/nec/docs/hardware-facts.md` and rows tagged `[H]` were recalled, not re-fetched, and need a source check (`machines/nec/docs/review-notes.md`).

## Arcade database (`apps/retroclawd-libretro/retroclawd - Arcade Games.rdb`, 2027-01-02)

Names and checksums only. The set contents come from `mame -listxml` (MAME 0.289); the whole-zip checksums, years and
publishers from the FBNeo and MAME databases of **libretro-database** (<https://github.com/libretro/libretro-database>).
The file format and the scanner's set fingerprint follow RetroArch's `libretro-db` and `task_database.c`.
