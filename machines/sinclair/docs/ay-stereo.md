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

## DAC peripherals: not done

No page I could read gives the port protocol of the Covox, the SpecDrum or the Currah uSpeech (WoS peripherals FAQ,
the Sinclair Wiki and the WoS hardware index have no port, decoding or data format for them), so none is implemented:
the backlog entry says to wait for a verified protocol. What the pages do give: the Fuller Audio Box AY is on ports
`0x3F` (register select and read) and `0x5F` (data), its joystick on `0x7F` (already done); the Melodik is an AY on a
48K at the 128K ports `0xFFFD`/`0xBFFD`. Neither is built.
