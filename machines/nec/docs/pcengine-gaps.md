# PC Engine / TurboGrafx-16: what is not done

Status 2026-11-22: HuCards boot and play their title screens; of 84 games sampled across the owner's 417 TurboGrafx-16 files (every 5th,
`scenarios/sweep.py --step 5`, picture at frame 600) 68 agree with Beetle PCE Fast within a mean luminance difference of 8 and most within 1. The 16 that
do not are listed below. Everything here is open.

## Backup memory: done (2026-11-27)
The backup unit is in (facts M9, M10): 2 KB at bank `$F7` behind the `$1807`/`$1803` lock, a newly formatted RAM when there is no file,
option `backup_ram` (default `saves/pcengine-backup.bin`; `none` keeps no file, `off` removes the unit), written at exit when it changed, part
of save states (format `RCPC` 2; a format 1 state is refused with a message). Lady Sword (RomM 7347) now saves its record and reaches its title:
after 600 frames its backup RAM equals the reference's byte for byte and the picture is 0.18 apart; manifest scenario `G-ladysword-600` passes.
Not known: what `$1800-$1BFF` read back with only a backup unit attached (`$FF` here).

## CD-ROM² and Super CD-ROM²: in (2026-11-28), machine `pcengine-cd`
Design `docs/superpowers/specs/2026-11-28-pcengine-cd-design.md`, plan `docs/superpowers/plans/2026-11-28-pcengine-cd.md`. Facts D1-D21: the
registers, banks and IPL from developer documentation, the drive's replies and timing, the CD audio, the fade, ADPCM playback and the window's
mirroring measured with our own test discs (`examples/mkdisc.rs` + `scenarios/cards/cdregs.asm`, `cddrive.asm`, `cdadpcm.asm`;
`scenarios/cddrive_log.py`) in Beetle PCE and Beetle PCE Fast. Both of the owner's discs (Hyper Dyne SideArms Special, Space Fantasy Zone)
boot with System Card 3 and match Beetle PCE Fast at frames 900, 1500 and 2400 (mean difference 0.13-0.76); all five System Cards show
their title screens; SideArms' title music has the reference's RMS within 0.5%. Manifest `pcengine-cd.manifest.toml`: 14 pass, no gap (Zero Wing's title and demo added 2026-11-29; System Card 2 US as a TurboGrafx-16 boots since the region
bit's polarity was put right, fact M5, 2026-11-29).
Open:
- ADPCM: confirmed by a game (2026-11-29, fact D20). Zero Wing (RomM 8782, named "Zero 4 Champ" there) plays two samples in its
  demo; copied into a test disc and played alone they match Beetle PCE Fast sample for sample (0.99) once the high nibble goes first
  (it was the low one: four times too loud and the wrong sound). Left: the reference's output drifts 0.05% against ours over a sample
  (its resampling, as the play times agree to 0.003%) and starts about 3 ms earlier. The demo's mix was 20% louder here where the sound generator played: with the CD unit attached the references
  carry it at 0.678 of its level (fact D22, 2026-11-29); now within 1.1% over the demo's first 12 s.
- Zero Wing's start-up and demo follow the reference since 2026-11-29: the drive gives the next record as soon as the last is taken,
  in 16.25 ms steps (fact D16), and a video frame is never longer than the encoder's (fact V17). Probe aids: `ADPCMLOG`, `ADPCMOUT`,
  `ADPCMRAM`, `CDCMDS`. Frame numbering: `libretro_run.py` counts frames from 1, so its input at 400 is the probe's and `rcdd`'s 399. The
  second frame the System Card needed before (398) is solved (fact M15, 2026-11-29): frames ended at line 0, after the blank, so a
  press missed the System Card's blank-time pad read; they now end just before the blank, as the reference's do.
- Timing: the reference has no seek time (D16), so neither has this machine; a read's first record comes after a fixed 1 047 324 master
  clocks and each further one at the first 16.25 ms step after the last was taken, as measured there, not the drive's 75 a second. The CD test tone starts 72 ms
  later and plays 2.4 sectors shorter than in the reference.
- Closed 2026-12-31 (#146): `$1805/$1806` and `$1803` bit 1 (fact D26), the Arcade Card (option `arcade_card`, facts A1-A4: 3800 random
  register and bank reads equal Beetle PCE Fast's, `scenarios/arcade_probe.py`; no Arcade Card game was at hand), disc swapping (`--disc list.m3u`,
  the `next_disk`/`prev_disk` keys, `--at N:next_disc`; fact D25).
- Not modelled: the ADPCM transfer's own rate (DMA takes each byte as it comes), Games Express, the subcode bytes at `$1807`.
- The Super System Card's 192 KB and ID marks are given to card 3 only (Archaic Pixels' map); the reference has them with every card.
- The CD level follows Beetle PCE Fast (half scale); Beetle PCE mixes it at 0.6.

## SuperGrafx: in (2026-11-27), checked with a test card only
Option `supergrafx` (facts S1-S3): the second video controller, the priority controller (modes, windows, the ST target) and 32 KB of RAM. The
RomM server has no SuperGrafx games (platform 124 is empty), so it was checked with the `sgx` test card (`scenarios/cards/sgx.asm`) against
Beetle PCE (the accurate core; Beetle PCE Fast does not run a card as a SuperGrafx): five manifest scenarios (`SGX-*`, mean difference
0.3-1.8). Not checked: games, mid-line changes of the priority controller, what `$0018-$001F` and the controller registers read back, timing
differences between the two controllers. The machine is chosen by the option, not by the `.sgx` file name.

## Games that do not match yet (sweep of 84, frame 600; 2026-11-28: 83 of 84 within 8, was 68 on 2026-11-27 morning)
Fixed 2026-11-27, each with the fact it needed: Battle Royale's timer seed loop (M11), narrow pictures centred (C5: Galaga '90, TV Sports
Hockey, Toy Shop Boys), the picture window fixed in the frame (C3: Heavy Unit, Jack Nicklaus' Golf, Aoi Blink), the vertical blank of a
picture that runs past the frame's end (V13: Drop Off, Bullfight Ring no Hasha), VRAM writes past `$7FFF` lost instead of wrapped (V14:
Turrican), the sprite table transfer's end flag some lines after the blank (V15: Kore ga Pro Yakyuu '90, Walkure no Densetsu) and the CPU's
port buffer (M12: the 'Download' card, Cyber-Core). Fixed 2026-11-28: After Burner II's crash (an interrupt handler that unmasks itself
nested until the stack wrapped; M13: a mask write reaches the interrupt decision one instruction late) and its frame length (V16: never
shorter than the colour encoder's); Momotaro Densetsu II's one-frame lead (C6: the first vertical blank after power-on is 259 lines
away). Measured with test cards in both and added: the extra cycle of every access to the video chips (M14, `vdcwait`). Debugging aids:
probe `VRAMOUT`, `libretro_run.py --vram-at`, the `timerpoll`, `hpos`, `vdcwait`, `vbphase` and `vbslow` test cards. Still different:
- Neutopia II (7395): the same fade 46 frames later. Not a defect here: its start-up delay loop runs in slow mode, which the reference
  does not slow down (fact H5); without the extra video cycle of M14 it was 35 frames later and just within the threshold.
- Battle Royale's demo goes another way, within the threshold, and the two references disagree with each other more than we
  differ from either (2026-11-29). Its random number (`$2003`) follows the timer interrupt, which it runs every 1024 cycles
  (reload 0; the handler counts them in `$2504`): our count differs from Beetle PCE Fast's by -2 to +2 in no fixed direction
  (that core does not keep the timer to the cycle, see M11's `timerphase`), and Beetle PCE's count differs from both. At
  frames 600, 900 and 1200 our picture differs from Beetle PCE Fast's by 5-6, Beetle PCE's from ours by 11-12 and from Beetle
  PCE Fast's by 9-12: three different fights. Found on the way and fixed: the video controller's read ports (fact V18; Battle
  Royale keeps what `$00FF` reads at power-on).
- V15's 4 lines are a guess.
- Since frames follow the encoder's length (fact V17, 2026-11-29; measured with `vblong` variants: 262 lines whenever the encoder
  is at 262, also with the video controller's registers at 263-309), a game with the encoder at 262 runs 262-line frames. The probe
  counted a frame as a fixed 263 lines (`FRAME_CLOCKS`), so Bloody Wolf and Bullfight Ring no Hasha (whose 263-line registers had hidden
  this) drifted a frame every 262 against the reference and fell to 6.77 and 7.46; the probe now counts the video controller's frames
  and both are back at 0.07 and 0.12 (the `vplace` card shows the picture's place equal in both for their registers).
- **The host's frame follows the machine (2026-11-29).** A machine can now answer `MachineCommand::GetFrameRate` with the frame it
  runs now; the host spends that many clocks a frame and paces by it (`adapter_bridge` asks once a frame, a machine that does not
  answer keeps its metadata's rate). The PC Engine answers with the video controller's frame (262 or 263 lines), so `rcd` runs a
  262-line game at 60.05 frames a second and `rcdd`'s frame numbers are the reference's. A frame ends 100 master clocks before
  the vertical blank (fact M15). The video controller's own frames and their latching are in since 2026-11-29 (fact V19), so the first frame after
  power-on now ends where the reference's does (the System Card's RAM equal at frame 1). The machine also says in which instruction a frame ends (`step_frame`, fact M15), so a frame whose blank registers
  move after it began ends where the reference's does: the System Card's frame counter matches at every frame from power-on.

## Other
- **Populous** (a 256 KB card with 32 KB of battery RAM at banks `$40-$43`) and other cards with save RAM have no RAM bank.
- **Sprite collision: closed 2026-12-01.** Only sprite 0 over another sprite raises the flag, as both references show with the `sprcoll`
  card (fact V10, manifest `V10-sprcoll`); the card found that the flag was never raised here (sprite 0 is drawn last), now fixed.
- **Populous**: on hold, no such game on RomM to compare with.
- **VRAM DMA and the sprite DMA** finish at once (their real duration is a few hundred cycles); a game that polls the busy bit sees it clear.
  Measured 2026-12-01 with the `dmatime` card (status polls of about 27 CPU cycles until the end flag): a VRAM-to-VRAM DMA of `$100` words
  takes 26 polls in Beetle PCE Fast and 48 in Beetle PCE, one of `$800` words 157 in Beetle PCE Fast and does not end within 65535 polls
  in Beetle PCE (it seems to move words only in the blank); the sprite table's end flag comes 28 polls (about 1.7 lines) after the
  vertical blank's in Beetle PCE Fast, 44 (2.6 lines) in Beetle PCE and 64 (3.8 lines, fact V15's guess of 4) here. The two references
  disagree with each other on both, so neither is modelled from them; open until a third source decides.
- **Display start and end** (`HSR`, `HDR` bits 8-14) are not used for the position, as in the reference (fact C5); a picture narrower than the
  window is centred. CG mode (`MWR` bit 7) is ignored.
- **Mid-line effects**: palette, scroll and register writes take effect at the next line, never mid-line.
- **Frame-rate dependent games**: the frame length follows the video controller's registers (fact V6) but the machine always reports 59.83 Hz to the
  host's pacing.
- **Sound**: noise period, the LFO and the direct D/A path were written from the documentation and are not compared with the reference (fact P6);
  the overall level is calibrated on one channel (P5). Game music through a mixed set of channels was compared only by level.
- **Multitap**: pads 2-5 are read only with the `multitap` option; the second pad's keys are named `Joy2*`.
- **Region**: bit 6 of the I/O port's polarity is a guess (fact M5); the `console` option selects it and no card seen cares.
- **Tools**: retroclawd-tools 0.2 has the HuC6280 (`rcasm`, `rcdis`) and `rcld` writes HuCards; the test cards are built by them (`scenarios/cards/`).
- **Save-state compatibility**: states are bincode of the whole machine (`RCPC` v1); there is no versioned migration yet.
