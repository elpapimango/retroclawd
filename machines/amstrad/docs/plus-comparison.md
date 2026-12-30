# CPC Plus and GX4000 against Caprice32 (2026-12-29, issue 111)

Reference: RetroArch's `cap32` core, model `6128+ (experimental)`, read as a black box. Our side: `amstrad-gx4000`. 25 GX4000
games from RomM, frames 400 and 1000. The share of pixels that differ clearly (more than 40 of 255 in a channel):

| RomM id | frame 400 | frame 1000 |
|---|---|---|
| 4886 | 0.00% | 0.00% |
| 4887 | 1.19% | 1.19% |
| 4888 | 1.19% | 1.19% |
| 4889 | 3.77% | 3.77% |
| 4890 | 0.03% | 0.02% |
| 4892 | 0.13% | 0.13% |
| 4893 | 0.07% | 0.07% |
| 4894 | 0.00% | 0.00% |
| 4895 | 0.00% | 0.00% |
| 4897 | 0.00% | 0.00% |
| 4898 | 0.00% | 0.00% |
| 4900 | 0.22% | 0.44% |
| 4902 | 0.00% | 0.00% |
| 4904 | 0.00% | 2.37% |
| 4906 | 2.16% | 2.16% |
| 4907 | 1.40% | 1.40% |
| 4909 | 0.00% | 0.00% |
| 4911 | 0.17% | 0.07% |
| 4913 | 0.23% | 0.19% |
| 4914 | 0.00% | 0.00% |
| 4915 | 0.00% | 0.36% |
| 4917 | 0.18% | 0.25% |
| 4918 | 0.00% | 0.00% |
| 4919 | 0.00% | 0.00% |
| 4921 | 0.00% | 0.00% |

What is left is moving objects a few frames apart (the two do not start a game in the same frame) and the core's smoothing.

Found and fixed:

- **13 of the 25 games were refused**: 10 are 512K cartridges (32 pages; the limit was 8) and 3 begin with an empty RIFF `fmt `
  chunk (`rc-cpc-cartridge` 0.1.1).
- **Upper ROM numbers**: 128-159 are cartridge pages 0-31, 7 is page 3, any other number page 1; ours took a small number as a page. All 256
  numbers equal the reference's (`romsel.cpr`).
- **Power-on**: `&C000` is RAM until the first upper ROM select or Gate Array mode write (`romsel.cpr`). No Exit (4900) restarted
  for ever without it.
- **Screen split**: it takes effect at the end of its line. At the last line of a character row ours put the new address on that line and
  then added a row, so the part below stood 8 lines off (Pang, 4904). Now 0% of the pixels differ for splits in and at the end
  of a row (`split*.cpr`).

Repeat it with `scenarios/plus/compare_plus.py` (games) and `scenarios/plus/probe_cartridges.py` (the probes).

The 464 Plus and 6128 Plus start from a cartridge as well (`--rom system.cpr`, issue 361): the system cartridge's menu differs in 0.00%
of the pixels at frames 200 and 500 (`compare_plus.py --machine amstrad-cpc6128plus`). Without one they still take the firmware ROMs.

Not compared: sound, and anything that needs a key press.
