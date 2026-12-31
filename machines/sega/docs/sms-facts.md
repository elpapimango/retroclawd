# Sega Master System and Game Gear: hardware facts (2026-12-11)

Tags: `[H]` hardware documentation as recalled (not re-checked against a page here), `[O]` observed with Genesis Plus GX 1.7.4 as a black box
(`machines/sega/scenarios/sms/`), `[?]` open. A fact marked `[O]` names the test that shows it.

## Timing

- **T1 [H]** Z80 at 3 579 545 Hz (NTSC) / 3 546 893 Hz (PAL); a line is 228 Z80 clocks (342 dots); 262 (NTSC) or 313 (PAL) lines. Frame = 59 736 / 71 364 clocks = 59.9227 Hz NTSC. [O] equal to the reference's reported rate.
- **V5 [O]** The line counter steps and the line interrupt rises 11 clocks after the V counter's step. Measured 2026-12-17 with `scenarios/sms/irq_probe.asm` (V counter change, H counter latched in the handler), in which Genesis Plus GX 1.7.4 and Gearsystem 3.9.23 give the same values; 10 fits them too. Before, the V counter change was not the fixed point and 43 was chosen between two games.
- **V6 [O]** The frame flag (status bit 7) rises 11 clocks after the V counter steps to the line after the first one below the picture (`$C1` with 192 lines). Same probe, same two references.
- **V7/V8 [H]** V counter jumps: NTSC 192-line `$DA` -> `$D5`, 224-line `$EA` -> `$E5`; PAL 192-line `$F2` -> `$BA`, 224-line `$102` -> `$CA`, 240-line `$10A` -> `$D2`. The H counter is latched by a TH transition on port `$3F`; **[O]** it reads 0 about 15 clocks after the V counter's step (the probe above).

## VDP (mode 4)

- **V1 [O]** With no BIOS the machine starts with the display off, registers zero, stack `$DFF0`, memory control `$A8`, RAM byte 0 `$A8` (the BIOS keeps its copy of the memory control there). Ace of Aces needs the stack, Sonic 2 and Golden Axe Warrior show the RAM byte in the reference.
- **V12 [O]** With no BIOS the processor starts inside a frame: the V counter reads line 159 on NTSC and 132 on PAL at the first instructions, and the frame flag is already set (probe ROM in the reference, Master System and Game Gear, 2026-12-16). Starting at line 0 put us about one frame ahead of the reference in 70 Master System and 26 Game Gear frames of the sweep. Real hardware leaves this to whatever ran before the cartridge.
- **V2 [H][O]** Tall modes (224 and 240 lines, revised chip only) need R0 bits 1 and 2 (M2, M4) and are chosen by R1: bit 4 (M1) gives 224 lines, bit 3 (M3) gives 240. A first-version chip ignores them. Observed 2026-12-14: Fantastic Dizzy runs with R0 `$26`, R1 `$70` and the reference's picture is 224 lines high (the mapping was the other way round before, 240).
- **V3 [H]** Control port: two writes (low byte, then command), the second selects VRAM read (0), VRAM write (1), register (2), CRAM write (3). A data read refills a buffer; a control write clears the pending flag and the line interrupt and frame flags clear on a status read.
- **V4 [H]** 8 sprites a line; the ninth sets overflow (status bit 6); two overlapping opaque sprite pixels set the collision flag (bit 5); `$D0` ends the sprite list in 192-line mode; zoom doubles sprites, 8x16 uses tile pairs; R0 bit 3 shifts sprites left 8 pixels; R0 bit 5 hides column 0.
- **V9 [O]** Background scroll locks (R0 bits 6 and 7: top two rows, right eight columns) and the mask column match the reference across the sweep.
- **V10 [H]** Game Gear: 12-bit palette (CRAM 64 bytes), visible window 160x144 at (48, 24) of the 256x192 picture, start button on port `$00` bit 7, stereo register `$06`. [O] 160x144 pictures equal the reference's (first Game Gear check: Ax Battler frames 120 and 400).

## Memory and I/O

- **M1 [H]** Sega mapper: `$FFFC` control, `$FFFD`/`$FFFE`/`$FFFF` bank registers for `$0000-$3FFF` (first 1 KB fixed), `$4000-$7FFF`, `$8000-$BFFF`; `$FFFC` bit 3 maps 16 KB cartridge RAM at `$8000` (bit 2 selects the half). 8 KB system RAM at `$C000`, mirrored at `$E000`.
- **M2 [H]** Codemasters mapper: writes to `$0000`, `$4000`, `$8000` select banks; detected by the header checksum at `$7FE6/$7FE8`.
- **M3 [H]** A 512-byte header in front of the dump (copier) is detected by file size modulo 16 384 and removed. [O] After Burner, Alien Storm, Alien Syndrome and Altered Beast (all with headers) match the reference.
- **M4 [H]** The cartridge header (`TMR SEGA` at `$7FF0`) holds a region nibble at `$7FFF` (3 SMS Japan, 4 SMS export, 5 GG Japan, 6/7 GG export).
- **I1 [H]** Ports decode on bits 7, 6 and 0 only: `$3E` memory control, `$3F` I/O control, `$7E/$7F` V/H counters (read) and PSG (write), `$BE/$BF` VDP data/control, `$DC/$DD` pads.
- **I3 [H]** TH/TR pin direction and level come from `$3F`; a pad line shows the output level when it is an output, else the input pin.
- **S11 [H]** The PSG is AC coupled: the output has a DC pole (0.9994) in the mixer.
- **V11 [O]** Nine Game Gear cartridges are shown by the reference as 256x192 Master System pictures (224 lines for the Dizzy games), not as the 160x144 window: Excellent Dizzy Collection, Fantastic Dizzy, Mickey Mouse - Castle of Illusion, Olympic Gold - Barcelona '92, Out-Run Europa, Predator 2, Prince of Persia, R.C. Grand Prix and WWF - Steel Cage Challenge (checked 2026-12-14, frames 120, 400, 900 of the 246-game Game Gear sweep). Their headers say Game Gear (region nibble 4, 6 or 7, like the 109 and 117 games that show the 160x144 window), so the header does not tell. Added 2026-12-17 [H]: SMS Power lists 18 cartridges as "Game Gear games running in Master System compatibility mode" (https://www.smspower.org/Tags/SMS-GG); these nine are all on it. No source read says how a cartridge selects the mode, so they are recognised by CRC-32 (`cart::GG_SMS_MODE`); the option `gg_mode` (`auto`, `gg`, `sms`) overrides. In this mode the machine is a Master System inside (256x192 or 224 lines, the SMS palette, C. MacDonald's SMS/GG hardware notes; Start is the pause button [O]: it changes the games' state in the reference, no document read says it). The real console shrinks that picture to its 160x144 screen (SMS Power, Development/GGLCD); that is not modelled.
- **V13 [O]** A Game Gear in Master System mode does not let a write to ports `$00-$06` reach memory control: R.C. Grand Prix does `out ($02),$FF`, which would switch the cartridge off (a black screen here before this rule; the reference shows the game). C. MacDonald's notes give the console's decode (even ports `$00-$3F` are memory control) for this mode too, so the sources disagree with the software; only `$00-$06` are excepted.
- **V14 [O]** Some European cartridges need a 50 Hz console. Back to the Future Part III waits for the frame flag, counts 65 040 clocks and hangs if the flag is up again: that fits a PAL frame (71 364) and not an NTSC one (59 736). Nothing in the header tells; the 13 Master System and one Game Gear cartridge of the two libraries that the reference runs at 49.70 Hz are listed by CRC-32 (`cart::PAL`) and `tv = auto` (the default) runs them as PAL.
- **V15 [O]** A status read sees a frame flag that rises before the clock of the read (taken as 9 clocks into the `IN`), and clears it before the interrupt can be taken. Chicago Syndicate and Monster Truck Wars poll the flag with the frame interrupt enabled and hung when the chip only caught up between instructions. The exact clock is not measured.
- **V16 [H][O]** Game Gear link registers with no cable: port `$02` sets each line of port `$01` as output (0) or input (1) (SMS Power, Development/GearToGearCable), an output reads what was written and an open input reads high; bits 3-7 of port `$05` read back as written, its status bits 0-2 read 0. [O] Stargate waits for port `$01`, Pac-Attack for port `$05`; both hung on fixed values. `[?]` Power-on values (`$7F`, `$FF`, `$00`).
- **V17 [O]** A Japanese Master System does not read back a TH output. Probe `scenarios/sms/th_probe.asm`: Genesis Plus GX reads 0 there, Gearsystem 1; both read 1 from an input. We read 0 like the main reference. Both also treat a cartridge without a header as Japanese, and so does `console_region = auto` for a Master System.
- **V18 [H]** NTSC 240-line mode has no V counter jump: `$00`-`$FF`, then `$00`-`$05`. We used the 224-line table there until 2026-12-22.
- **V19 [O]** Interrupt and counter timing (V5-V8) holds at 50 Hz and in the tall modes: `scenarios/sms/irq_variants.py`, 2026-12-22. At 192 lines, NTSC and PAL, every sample equals Genesis Plus GX 1.7.4, and Gearsystem 3.9.23 but one status byte. At 224 lines the samples equal Gearsystem's but one status byte (Genesis Plus GX stays at 192 there, V2). At 240 lines neither reference draws the mode, so only the line samples that do not depend on the height agree.
- **R1 [D]** `LD (IX+d),n` and `LD (IY+d),n` take 19 clocks (Zilog UM0080). The core charged 22 until `rc-z80` 0.1.3 (2026-12-31), so a game that unpacks with it ran 0.6 % slow. Found by finding, for each frame, the clock at which our work RAM equals the reference's (`cargo run --release -p sms --example phase`): the distance grew by 350 clocks a frame in Sonic the Hedgehog 2 against both references, and is now constant.
- **R2 [O]** The refresh register counts the interrupt acknowledge cycle. Probe `scenarios/sms/r_probe.asm`: after every kind of instruction, `LDIR`, `OTIR` and `HALT` the three emulators read the same; in an interrupt handler Gearsystem 3.9.23 reads what we do and Genesis Plus GX 1.7.4 one less. A game that takes its chance from R (`LD A,R`) therefore plays differently in Genesis Plus GX after its first interrupt, and is no evidence of a fault here.
- **G1 [H]** A Game Gear shows a Master System mode picture shrunk (SMS Power, Development/GGLCD): 8 columns go from each side, 3 pixels become 2 as `[R1 G1 B2] [R2 G3 B3]`; a 192-line picture gets 13 border lines above and below, a 224-line one loses 3 at each end, and 218 lines become 146. Option `gg_screen = lcd` (default `full`). Ours: two of every three lines are taken and one of the 146 is dropped at each end to fit 144. `[?]` The page's line rule is terse, its 146 disagrees with the 144-line screen, and no reference emulator does any of this.
- **P1 [H]** The pause button is the NMI on the SMS; on the Game Gear start is a normal button.

## Serial EEPROM (three Game Gear baseball games)

- **E1 [D]** Xicor X24C01, 128 x 8, two wires. Data changes while the clock is low; data falling while the clock is high is a start, rising is a stop. Bytes go most significant bit first and the receiver pulls the ninth clock low to acknowledge. Source: Xicor X24C01 datasheet 3837-1.2 (copy at https://xdevs.com/doc/xDevs.com/K1801/X24C01SM-3.5.pdf).
- **E2 [D]** The first byte after a start is a 7-bit word address and a read/write bit (1 reads). No device address. A read goes on while the console acknowledges, through all 128 bytes and round to 0.
- **E3 [D]** A write takes up to four bytes; only the two low address bits count up. The bytes are stored after the stop (typically 5 ms, not modelled: the chip answers at once).
- **E4 [?]** A new chip's contents: `$FF` here.
- **E5 [O]** The cartridge puts the data line on bit 0 and the clock on bit 1 of `$8000`, with `$FFFC` bit 3 set; read off the writes and reads of World Series Baseball (its first byte is `address * 4 + 1` for a two-byte word, which fits E2) and seen alike in World Series Baseball '95 and Majors Pro Baseball. Bit 2 (the game sets it around reads) and other addresses of the window are not modelled. The three games are recognised by CRC-32 (`cart::EEPROM`).
- **E6 [O]** A season survives a restart: in World Series Baseball '95 a 32-game pennant started in one run comes back from Pennant Continue in the next, with the team chosen (2026-12-22). No game was played to change the standings.

## Results (Genesis Plus GX 1.7.4, pictures at frames 120, 400 and 900, no BIOS, no input)

| Set | Games | Identical at all three | Differ | Not comparable |
|---|---|---|---|---|
| Master System (RomM platform 118, `.sms`) | 259 | 160 | 96 | 3 |
| Game Gear (platform 50, `.gg`/`.GG`, 160x144) | 246 | 185 | 52 | 9 |

2026-12-16, after V12: Master System 196 of 259 games identical at every frame (61 differ, 2 cannot be compared), Game Gear 206 of 246 (31 differ, 9 cannot be compared). Newly differing: Vigilante (frame 900) and Zaxxon 3D (all three frames). The paragraph below is the sweep before V12.

2026-12-17: Game Gear 216 of 246 identical at every frame (30 differ, none left that cannot be compared), after the Master System mode cartridges (V11, V13) and after the handheld's window was moved to the middle of 224-line pictures (lines 40-183, not 24-167: Micro Machines and Cosmic Spacehead now equal the reference). Master System unchanged (196 of 259).

2026-12-17, with the serial EEPROM (E1-E5): Game Gear 217 of 246 identical (29 differ). World Series Baseball '95 is equal at frames 120, 400 and 900; World Series Baseball and Majors Pro Baseball are equal at 120 and 400 and differ at 900 only in the brightness of the blinking "PRESS START BUTTON".

Triage of the differing games against a second reference (Gearsystem 3.9.23, black box, our frame against its frames within a few of the same one; run before the window fix): in 26 games ours equals Gearsystem at every frame that differs from Genesis Plus GX, so the two references disagree there. In 67 it equals neither.

Command: `python machines/sega/scenarios/sms/sweep.py software/roms/sms --core <genesis_plus_gx_libretro.dll> --system <its system folder>` (the whole folder in about a minute; the lists above came from the older `sweep.sh`). Of 771 frames compared on the Master System, 611 were identical and 46 differed by more than 10 % of the picture (mostly boot-timing drift at frame 120: Sonic 2, Great Golf and the other Japanese games show a Mark III logo in the reference at frame 120, which we do not). The three not comparable (Cosmic Spacehead, Fantastic Dizzy, Micro Machines) failed on a later frame because the picture height differed. Fantastic Dizzy was our 224/240 mapping the wrong way round (fact V2, fixed 2026-12-14; at frame 400 the sweep of 259 games now has 216 identical pictures and only the two below differ in size). Cosmic Spacehead and Micro Machines (closed 2026-12-17, no code change): both set R0 `$26`, R1 `$70` and our picture is 224 lines high, Genesis Plus GX's stays 192. That is Genesis Plus GX's own choice, not the software taking another path: the system RAM of both follows the same sequence (a few frames apart); probe ROMs that set the 224-line mode by themselves also come out 192 lines there (and 224 in its Game Gear mode); and Fantastic Dizzy, 224 lines there, drops to 192 when one byte of the ROM is changed. Gearsystem 3.9.23-1-g8819211 (libretro core, black box, SHA-256 `75454a4e225cf7d4d550a5420b9d86dfbb5631aee134baabd4fccfe3102a4197`) shows 224 lines for the probe and for all three games, 192 for the probe without M1, and its pictures of Cosmic Spacehead equal ours at frames 300, 600 and 900 (Micro Machines at 300 and 900; 11 % differ at 600). Genesis Plus GX is therefore no reference for the tall modes.

2026-12-17, after the interrupt timing was measured (V5, V6, V8): Master System 204 of 259 identical (was 196, none lost), Game Gear 223 of 246 (was 217; Dr. Robotnik's Mean Bean Machine now differs at frame 900).

2026-12-22 (#135): line 0 of every picture came from the next frame (it was drawn into the finished picture as the frame ended). With it held back until line 1, Master System 213 of 259 identical (was 204 the same day; 2 cannot be compared, the tall-mode games), Game Gear unchanged at 224 of 246. Of the games still differing, most match the reference exactly when our picture is taken a few frames earlier or later (timing drift, the 3D games' alternating eyes among them); the others match at no offset within 30 frames, cause not traced. Running as a Japanese console changes none of them. Run the sweep with `--sram none`: a save file of an earlier run changes Popils.
2026-12-22 (#135), after V14: Master System 219 of 259 identical (38 differ, 2 cannot be compared), Game Gear unchanged at 224 of 246.
2026-12-22 (#135), after V15-V17: Master System 222 of 259 identical (35 differ, 2 cannot be compared), Game Gear 228 of 246 (18 differ).

2026-12-31 (#135), after R1, with the core's FM chip off (`genesis_plus_gx_ym2413=disabled`; it is on by default for export consoles, which changes six games): **Master System 233 of 259 identical, Game Gear 233 of 246.** Every game left is one of these:

| Why it differs | Games |
|---|---|
| Equal to Gearsystem, the reference's own setting differs: it takes the console region from a list of its own (ours with `--console-region japan` is identical) | Fantasy Zone 2 (J), Penguin Land (J), Thunder Blade (J) |
| Equal to Gearsystem: the reference cuts a 224-line picture to 192 | Cosmic Spacehead, Micro Machines |
| Equal to Gearsystem: 3D games, the other eye's picture | Blade Eagle 3D, Maze Hunter 3D, Poseidon Wars 3D, Space Harrier 3D; Zaxxon 3D (equal to Gearsystem one frame away) |
| The game reads R (R2) | equal to Gearsystem: Sonic-Boy; the two references differ from each other too: Alex Kidd - The Lost Stars, Battle Out Run, Dr. Robotnik's Mean Bean Machine, Fantasy Zone, Hang-On, Pro Wrestling, Rampage, Rescue Mission, Shadow of the Beast, Sonic 2 (frame 400), Time Soldiers, Ultima 4, World Grand Prix, Xenon 2; Super Tennis (its random number in RAM is `$0B` in one reference and `$06` in the other, the pictures happen to agree) |
| SG-1000 games, equal in shape, a few shades of the fixed palette differ | Choplifter, Wonder Boy |
| Game Gear: identical one to four frames away | Excellent Dizzy Collection, FIFA Soccer '96, Majors Pro Baseball, NBA Action, World Series Baseball |
| Game Gear: small differences, the two references differ from each other too | Greendog, Power Strike 2, Sonic 2, Star Trek (both), Stargate |

Where the two references agree with each other and not with us: Super Tennis and Zaxxon 3D (above), and on the Game Gear Dr. Robotnik's Mean Bean Machine at frame 900 (125 pixels, a game that reads R) and Micro Machines 2 at frame 120 (6 pixels, equal to Gearsystem one frame away).

## Sound and BIOS boot (2026-12-17)

- **A1 [O]** Pitch: `scenarios/sms/tone_probe.asm` (channel 0, period `$0FE`) gives 440.40 Hz here and in Genesis Plus GX 1.7.4, 440.62 Hz in Gearsystem 3.9.23.
- **A2 [O]** Level: the same tone peaks at 4165 of 32767 here (mixer `GAIN = 0.25`), 2231 in Genesis Plus GX and 7233 in Gearsystem, both with default options. The references disagree and ours lies between, so the gain stays.
- **A3 [O]** The noise channel's level against the tone's (`noise_probe.asm`, white noise at full volume; RMS): 0.957 here, 0.953 Genesis Plus GX, 0.950 Gearsystem (2026-12-22).
- **B2 [O]** With the US BIOS (`--bios on --rom-bios bios_U.sms`) Sonic the Hedgehog gives the same pictures as both references at frames 30, 100, 200, 300, 400, 600 and 900. The references need their BIOS option turned on (`genesis_plus_gx_bios=enabled`, `gearsystem_bios_sms=Enabled`).

## Light Phaser (2026-12-17)

Probe `scenarios/sms/gun_probe.asm` (a white picture; records V and H each time TH reads 0), run with `libretro_run.py --device 0=260 --gun X,Y,256,192,t`.
The pin assignment (TL trigger, TH sensor, both active low) is SMS Power's "Light Phaser" page `[H]`.

- **L1 [O]** Genesis Plus GX 1.7.4 pulls TH low on the lines from 5 above to 5 below the aim point (cut at the picture's edges); Gearsystem 3.9.23 on about 3 above and below. We use 5.
- **L2 [O]** One pulse a line, short enough that the probe catches it once, and never read on the next line. We hold TH low for 64 Z80 clocks from clock 100 of the line; neither number is measured.
- **L3 [O]** The latched H counter is `x / 2 + 20` in Genesis Plus GX (x 16 gives 28, 128 gives 84, 255 gives 147); Gearsystem gives about `x / 2 + 16`, scattered by 4. We use `+ 20`.
- **L4 [H]** The trigger is the port's button 1 (TL).
- **L5 [O]** Both references light the sensor whatever the colour under it, even black. Real hardware needs a bright picture (no threshold is documented); we follow the references.
- **Checked** in Shooting Gallery: a trigger pull starts the game and a shot hits the same bird as in Genesis Plus GX. Not checked with a real Light Phaser, and not in the window with a real mouse.

## Paddle Control (2026-12-18)

The Sega HPD-200, Japan only. Source for the protocol: SMS Power, "Paddle" page (https://www.smspower.org/Development/Paddle, read 2026-12-18) `[H]`;
probes `scenarios/sms/paddle_probe.asm` and `paddle_read.asm` (the page's own read routine and its detection routine, written again) run in Genesis Plus GX
1.7.4 as a black box (`libretro_run.py --device 0=261 --axis FRAME:X`).

- **PD1 [H][O]** The position is 8 bits, 0 fully anti-clockwise, 255 fully clockwise, 128 the middle. It comes as two nibbles on the four direction lines (`$DC` bits 0-3 for port A). [O] The reference gives the low nibble first, the nibbles are the plain bits (not inverted), and the reference's position is `(axis + 32768) >> 8`.
- **PD2 [H][O]** An internal clock in the paddle drives TR (`$DC` bit 5 for port A): TR low shows the low nibble, TR high the high nibble, with a 50 % duty cycle. A game finds the paddle by reading `$DC` 256 times and counting the reads with TR low (between `$60` and `$9F` means a paddle). [O] The reference gives 128 of 256, ours 131 with the read loop of `paddle_read.asm`.
- **PD3 [H][O]** The fire button is the pad's button 1 (`$DC` bit 4), low when pressed. TH plays no part in the Japanese paddle: [O] the nibble in the reference changes with its own cadence whatever is written to `$3F`.
- **PD4 [?]** The clock's rate is not documented. The reference toggles every third read of `$DC`, whatever the time between reads (probe `paddle_probe2.asm`); we toggle every 256 Z80 clocks, which a game's wait for TR sees at any speed and which keeps the detection count at about half.
- **PD5 [?]** The export console's paddle (TH driven by the console to select the nibble) is not modelled; no export paddle game was available.
- **Checked** with `paddle_read.asm` in both: the same detection, the same positions (00, 31, 80, CE, FF for axis -32768, -20000, 0, 20000, 32767 in the reference; ours 00, 38, 80, C8, FF for mouse steps of -70, -36, 0, 36, 70, which are the intended positions) and the same fire bit. Not checked with a game (none of the paddle games was on hand) or a real paddle. In the window the host mouse turns the knob (one step is two positions) and its left button fires; `--port1 paddle` or `--port2 paddle`, Master System only.

## Other mappers (2026-12-18)

Source for all of them: SMS Power, "Mappers" page (https://www.smspower.org/Development/Mappers, read 2026-12-18) `[H]`. **None of them was run with a game or compared with a reference**: no Korean cartridge and no Ernie Els Golf was on hand (RomM platform 118 and `software/roms/sms` hold none), so the unit tests (`cart.rs`) only check that the code does what the page says. The Korean ones cannot be told from the Sega mapper by the ROM, so they are named with `--mapper korean|msx|nemesis|janggun` (`auto`, the default, finds the Sega and Codemasters ones).

- **M6 [H]** Codemasters cartridge RAM (Ernie Els Golf): a write to `$4000` with bit 7 set maps 8 KB of RAM over `$A000-$BFFF`; `$8000-$9FFF` stays ROM. `[?]` The page does not say whether the low bits of that write still bank slot 1 (they do here), how the RAM is switched off (bit 7 clear here, the RAM keeps its contents) or its state at power on (zero). No battery (nothing is saved).
- **M7 [H]** "Korean" (Run! Dodgeball King): one register at `$A000` banks slot 2 (16 KB); slots 0 and 1 are fixed to banks 0 and 1, and the Sega registers do nothing. `[?]` No mask or power-on state given: bank 2 at power on here.
- **M8 [H]** MSX-style (many Korean ports of MSX games): 8 KB registers at `$0000-$0003` bank `$8000`, `$A000`, `$4000` and `$6000` in that order; the first 16 KB are fixed. `[?]` Power-on banks are the ones the Sega mapper starts with (8 KB banks 4, 5, 2, 3).
- **M9 [H]** Nemesis: as M8, with the last 8 KB of the ROM at `$0000-$1FFF` and a second fixed 8 KB bank at `$2000-$3FFF`. `[?]` The page does not say which bank that is: ROM bank 1 here.
- **M10 [H]** Janggun-ui Adeul: `$0000-$3FFF` fixed; `$4000`, `$6000`, `$8000`, `$A000` each select an 8 KB bank (bits 0-5) of its own quarter; `$FFFE` and `$FFFF` select a 16 KB bank for `$4000-$7FFF` and `$8000-$BFFF` (two 8 KB banks each here); a flag in the register makes reads of that bank come with their bits reversed. `[?]` The page calls the flag both "1 bit value" and "the 6th bit": bit 6 here (bits 0-5 are the bank). No power-on state given (8 KB banks 2-5 here).
- **M11 [?]** Not done: the 4 Pak All Action mapper (registers `$3FFE`, `$7FFF`, `$BFFF` are not on the SMS Power pages and nothing else was read), the Sega mapper's unused bits (`$FFFC` bit 7 ROM write enable, bit 4 RAM over `$C000`, bits 1-0 bank shift: no known software uses them) and the Sega mapper's power-on state for the 315-5208 chip (undefined).

## SG-1000 and SC-3000 (2026-12-18)

Machine ids `sega-sg-1000` (short names `sg1000`, `sg`) and `sega-sc-3000` (`sc3000`, `sc`), run with `rcd sg1000 --rom game.sg`. Sources: SMS Power's documents (`[H]`): Sean Young's TMS9918A description (`uploads/Development/tms9918a.txt`), Charles MacDonald's SC-3000H notes (`uploads/Development/sc3000h-20040729.txt`), the Memory Map, I/O Port Map (SG-1000), Palette and Keyboard pages, read 2026-12-18. Checked against Genesis Plus GX 1.7.4 with the two SG-1000 games on hand (Wonder Boy, Choplifter): every pixel at frame 900 is the same apart from the palette (T9). **There is no SC-3000 software to check the keyboard with:** the six files named `(SC-3000)` in `software/roms/sms` are Master System programs (they set VDP mode 4 and the scroll registers); they run as `sega-master-system` games, not as SC-3000 ones.

- **T1 [H]** The VDP is a new `sms-vdp` model, `Tms9918`: registers R0-R7, no line interrupt, no mode 4, a 192-line picture. Colour 0 (of a pattern, a sprite or the colour table) is transparent and shows the backdrop colour of R7; colour 1 is black.
- **T2 [H]** Graphics I: 32 x 24 name table at `(R2 & 15) * $400`, eight-byte patterns at `(R4 & 7) * $800`, one colour byte for each eight characters at `R3 * $40`, high nibble the set pixels and low nibble the clear ones.
- **T3 [H]** Graphics II (R0 bit 1): patterns at `$0000` or `$2000` (R4 bit 2) and colours at `$0000` or `$2000` (R3 bit 7), each character with eight colour bytes, one for each pixel row. The screen's three thirds take their characters from three banks; R4 bits 1-0 AND the character number's bits 9-8, R3 bits 6-0 AND its bits 9-3 (so a mask of 0 repeats the first bank).
- **T4 [H]** Text (R1 bit 4): 40 x 24 cells of 6 pixels (the left six bits of the pattern), set pixels in the colour of R7's high nibble, clear ones in its low nibble, between 8 pixels of backdrop each side; no sprites. `[?]` Which side of the byte is the left pixel is inferred (bit 7 is first, the two lowest bits are ignored).
- **T5 [H?]** Multicolor (R1 bit 3): 64 x 48 blocks of 4 x 4, two to a byte at `pattern + character * 8 + (row & 3) * 2 + ((y & 7) >> 2)`, the high nibble the left block. `[?]` The nibble order is the usual one; SMS Power's text could be read the other way and no game here uses the mode. The undocumented mixes of M1, M2 and M3 are not drawn as such (Text, then Graphics II, then Multicolor win in that order).
- **T6 [H]** 32 sprites from the table at `(R5 & $7F) * $80`, patterns at `(R6 & 7) * $800`; Y `$D0` ends the list; a sprite shows from line Y + 1; bit 7 of the colour byte moves it 32 pixels left; 8 x 8 or 16 x 16 (R1 bit 1, a 16 x 16 sprite's four quarters in the order top-left, bottom-left, top-right, bottom-right), doubled by R1 bit 0. Four a line: the fifth raises status bit 6 and puts its number in the low five bits (they read as `$1F` while the flag is down); two opaque sprite pixels on top of each other raise bit 5, whatever their colour. Lower numbers are in front. The status read clears all three flags (SMS Power says only the first and the last; the Master System's VDP does clear all).
- **T7 [H]** SG-1000: the cartridge is mapped from `$0000` to `$BFFF`, 1 KB of RAM repeats through `$C000-$FFFF`; SC-3000: 2 KB of RAM. `[?]` The Memory Map page gives 1 KB for the SG-1000 and an older draft (`sg1000.txt`) says 8 KB; no game here depends on it. Neither has the `$3E` memory control, the `$3F` I/O control, the V and H counters, a BIOS or the Sega mapper's `$FFFC-$FFFF` registers (those addresses are RAM). Both start with a zeroed CPU and RAM (no BIOS state).
- **T8 [H]** Ports: `$7E/$7F` the PSG, `$BE/$BF` the VDP, `$DC/$DD` the two joypads as on the Master System (bits 6 and 7 of `$DD` and its bit 4 read 1; the reset button is not modelled), everything else reads `$FF`. Joy1Start is the pause button's NMI as on the Master System. `[?]` The VDP register number is three bits: a write to a register 8-15 is ignored here (SMS-style start-up code writes the scroll registers; aliasing them onto R0-R2 would break such games).
- **T9 [H]** Palette (hex RGB): 0 transparent, 1 `000000`, 2 `21C842`, 3 `5EDC78`, 4 `5455ED`, 5 `7D76FC`, 6 `D4524D`, 7 `42EBF5`, 8 `FC5554`, 9 `FF7978`, A `D4C154`, B `E6CE80`, C `21B03B`, D `C95BBA`, E `CCCCCC`, F `FFFFFF` (SMS Power's Palette page, NTSC TMS9918A). `[O]` Genesis Plus GX shows slightly different values for six colours (for example 6 as `D6514A`, D as `C65DBD`, 5 as `7B75F7`); the PAL TMS9929A's colours are not documented.
- **K1 [H]** SC-3000 keyboard: an 8255 at `$DC-$DF` (A `$DC`, B `$DD`, C `$DE`, control `$DF`; the decode is `$C0-$DF` by the two low bits). Port C bits 2-0 select a matrix row; port A bits 0-7 and port B bits 0-3 are the twelve columns, read 0 for a pressed key (the inputs have pull-ups); row 7 is the two joypads, laid out as the SG-1000 `$DC/$DD`. Port B bits 7-4 read `0111`. Port C reads back what was written (games write 0 and read it to tell an SC-3000 from an SG-1000). The matrix is `sms::SC_KEYS`. `[?]` SMS Power's text says a pressed key reads 1 in one place and that the inputs are active low in another: active low here. The control register (the 8255's mode, `$92` is what software writes) and port C's printer and cassette bits are not modelled. Host keys: letters, digits, space, enter, shift, control (escape is Break, insert/delete the INS DEL key); the arrow keys stay on the joypad.
- **K2 [H]** What the SC-3000's keys type (a photograph of the keyboard and the character tables at msxblue.com, `manual/sc3000keyboard_c.htm`, which agree): letters are capitals, and small with Shift. With Shift the top row is `! " # $ % & ' ( )`, nothing on `0`, then `=` on `-` and `~` on `^`; `@` gives `` ` ``, `[` `{`, `;` `+`, `:` `*`, `]` `}`, the yen key a bar, `,` `<`, `.` `>`, `/` `?`. The host types a backslash on the yen key. No BASIC cartridge was at hand to try it in.

## Open

- `[?]` When in a line the picture is taken; wait states on mapper access; the Sports Pad (trackball); the export paddle; Codemasters cartridge RAM; Korean mappers; H counter latched only on `$3F` writes.

## FM sound (2026-12-30, #136)

- **F1** `[H]` The YM2413's address is written at `$F0`, its data at `$F1`. The two low bits written at `$F2` choose what is heard: 0 the PSG, 1 the FM
  chip, 2 neither, 3 both. After power-on it is 0.
- **F2** `[H]` `$F2` reads those bits back when the I/O chip is off (`$3E` bit 2 set): that is how a game finds the unit.
- **F3** `[O]` The balance: `scenarios/sms/fm_probe.asm` in Genesis Plus GX 1.7.4 with its Nuked OPLL. Against it `fm_compare.py` gives the 15
  instruments and 5 drums at the PSG's own ratio within 1 dB (the hi-hat 2.3 dB louder), spectra 0.93 to 1.00 alike.
- **F4** `[O]` When a carrier starts, its modulator's wave starts with it; a modulator that is still fading from the last note restarts nothing
  when it starts later. Found with the same probe: with each restarting its own, the oboe's spectrum was 0.53 alike instead of 0.99.
