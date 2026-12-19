# AY stereo layouts (issue 105)

Option `ay_stereo` (`mono`, `abc`, `acb`; 128K, +2 and +2A/+3 only; default `mono`).

- **S1 [H]** The layout names say where the channels go: ABC is A left, B centre, C right; ACB is A left, C centre, B right.
  Not checked against a reference emulator or a stereo program.
- **S2 [?]** Decision: the centre channel is heard at half weight on each ear, a side channel at full weight on its own ear,
  all scaled by 1/1.5 so three equal channels are as loud as in mono. No source gives the real weights (the hardware
  interfaces mix with resistors, and emulators choose their own).
- **S3 [?]** Decision: the beeper sits in the centre (equal on both sides). The speaker filter runs once per side.
- **S4** A second AY (Turbosound) follows the same layout; its channels add to the first chip's.
- **S5** Pipeline: with `mono` nothing changed (`drain_audio` returns one sample per frame, the profile says one channel).
  With a stereo layout `drain_audio` returns left/right pairs and the adapter reports two channels, both in the profile
  and in each `AudioPcm`. The host reads the channel count from the profile when the machine is created, so the layout
  is chosen at start (a layout cannot change while running). The AY chip gained `channel_levels()`; `output()` is unchanged.
- **S6** Save states carry the layout and the right side's filter state; states saved before this change do not load.

## DAC peripherals: Covox and SpecDrum (2026-12-19)

Option `--dac none|covox|specdrum` (every model). Sources: the ZX Spectrum Next's port table
(`https://github.com/MrKWatkins/ZXSpectrumNextTests/blob/develop/ports.txt`, "These i/o ports originate in various spectrum
peripherals and are mapped to the four DACs"), a secondary source `[H]`. The page lists the SpecDrum at `0xDF` and the Pentagon/ATM
Covox at `0xFB`, both feeding the mono pair of channels. The Sinclair Wiki pages for both are empty and the World of Spectrum FAQ
pages have no ports.

- **D1 [H]** SpecDrum: an 8-bit DAC latch written on port `0xDF`.
- **D2 [H]** Covox: an 8-bit DAC latch written on port `0xFB` (the Pentagon and ATM board; the Next table also lists other boards'
  ports, for example `0x0F`/`0x4F`/`0x5F` for the Soundrive and `0xB3` for the GS Covox, none done here).
- **D3 [?]** How many address lines each board decodes is not given; the whole low byte is compared, the high byte is not.
- **D4 [?]** The latch's power-on value, the output level and the filtering are not documented. Decisions: the latch starts at `0x80`
  (so a fitted DAC is silent until written), the output is `(level - 128) / 128 * 0.5` added to the beeper's place in the mix (on both
  ears in a stereo layout), clamped with the rest. The write is not a read: the ports stay unmapped for `IN`.
- **Checked** on the real 128K ROM: `OUT 251,255` with `--dac covox` puts the last audio sample at 16255 (0.5 * 127/128 of full scale),
  `OUT 223,255` does nothing with it, and the reverse holds for `--dac specdrum`; without `--dac` the sound is the beeper only.
  Not heard with a real board or compared with another emulator; no program that plays samples through either was on hand.
- Save states carry the latch (a third value after the storage part; older states still load).

## Not done

- **Currah uSpeech:** an SP0256-AL2 allophone speech chip. No page gave its ports or how the expansion decodes them, and the chip's ROM
  and filter would be a separate emulation: kept in the backlog.
- The Fuller Audio Box AY (ports `0x3F` select and read, `0x5F` data, joystick on `0x7F` already done) and the Melodik (an AY at the 128K
  ports on a 48K) have documented ports and are not built.
