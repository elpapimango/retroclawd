//! The custom chip registers: CPU and Copper access, and the per-colour-clock chip cycle (facts R1-R6, K1-K8, D1-D12).

use crate::bus::Bus;
use crate::config::Model;
use agnus::{ChipBus, CopperAction};
use m68k::Size;

/// The raw raster: 227 colour clocks of 4 hires pixels by 313 lines.
pub const RASTER_W: usize = 227 * 4;
pub const RASTER_H: usize = 313;

/// The programmable beam the registers ask for, when VARBEAMEN (BEAMCON0 bit 7) is set (facts V25, V26).
pub(crate) fn programmed(shadow: &[u16]) -> Option<agnus::Programmed> {
    let con = shadow[0x1DC / 2];
    (con & 0x80 != 0).then(|| agnus::Programmed {
        htotal: shadow[0x1C0 / 2] as u8,
        vtotal: shadow[0x1C8 / 2] & 0x7FF,
        long_lines: con & 0x0820 == 0,
    })
}

/// The colour clocks and lines the rasters hold with these registers: the PAL ones, or a programmable mode's largest line and its frame.
pub(crate) fn raster_size(model: Model, shadow: &[u16]) -> (usize, usize) {
    match programmed(shadow) {
        Some(p) if model != Model::A500 => (257, RASTER_H.max(usize::from(p.vtotal) + 2)),
        _ => (RASTER_W / 4, RASTER_H),
    }
}

struct ChipView<'a>(&'a [u8], &'a mut bool);

impl ChipBus for ChipView<'_> {
    fn read_chip(&mut self, addr: u32) -> u16 {
        *self.1 = true;
        let m = self.0.len() as u32 - 1;
        let i = (addr & m & !1) as usize;
        u16::from(self.0[i]) << 8 | u16::from(self.0[i + 1])
    }
}

fn reg_name(off: u16) -> &'static str {
    crate::regnames::name(off).unwrap_or("(unnamed)")
}

impl Bus {
    /// A word or byte read of a custom register (the offset is within `$DFF000`).
    pub(crate) fn custom_read(&mut self, off: u32, size: Size) -> u32 {
        let o = (off & 0x1FE) as u16;
        let w = match o {
            0x02 => self.dmacon.read(self.blit_end.is_some(), self.blitter.zero),
            // The AGA Alice: chip identification $23 (PAL) in bits 14-8, fact X14 [O] p24.
            0x04 if self.model.is_aga() => self.beam.vposr_ecs() | 0x2300,
            // The ECS Agnus (8372A): identification $20 (PAL) or $30 (NTSC) in bits 14-8, fact V11 [O] p45.
            0x04 if self.model == Model::A500Plus => {
                let id = if self.beam.region() == crate::Region::Pal {
                    0x20
                } else {
                    0x30
                };
                self.beam.vposr_ecs() | id << 8
            }
            0x04 => self.beam.vposr(),
            // DENISEID: the ECS Denise reads $FC (fact V11 [O] p45).
            0x7C if self.model == Model::A500Plus => 0xFFFC,
            // DENISEID: the AGA Lisa reads $F8 (fact X14 [O] p24).
            0x7C if self.model.is_aga() => 0x00F8,
            0x06 => self.beam.vhposr(),
            // The mouse/joystick counters and the pot counters read 0 with nothing moving (fact R2, observed).
            0x0A => self.ports[0].dat(),
            0x0C => self.ports[1].dat(),
            0x12 | 0x14 => 0,
            // CLXDAT: the collisions since the last read, bit 15 reads 1 (facts R2, S8).
            0x0E => self.denise.read_clxdat(),
            0x10 => self.adkcon,
            0x16 => self.potgor(),
            // SERDATR: transmit buffer and shift register state, RXD high with nothing connected (facts R3, Y10).
            0x18 => self.uart.serdatr(),
            // DSKBYTR: the disk byte stream and the DMA state (fact F7).
            0x1A => {
                let on = self.dmacon.enabled(agnus::dmacon::bit::DISK);
                self.diskdma.read_dskbytr(on)
            }
            0x1C => self.ints.intenar(),
            0x1E => self.ints.intreqr(),
            // A read of a write-only or unused register returns all ones (fact R1, observed on 242 of 256 offsets).
            _ if o < 0x1E || crate::regnames::name(o).is_some() || o < 0x200 => 0xFFFF,
            _ => 0xFFFF,
        };
        match size {
            Size::Word => u32::from(w),
            Size::Byte => u32::from(if off & 1 == 0 {
                (w >> 8) as u8
            } else {
                w as u8
            }),
            Size::Long => unreachable!("a long is split into words before this"),
        }
    }

    /// POTGOR: the pot pins. A pin driven by POTGO reads what it was told, the others are pulled up, except DATRX, which was observed low (fact R4);
    /// a pressed button pulls even a pin that is driven high low (fact I11).
    fn potgor(&self) -> u16 {
        let g = self.potgo;
        let mut v = 0u16;
        // Buttons pull their pin low: port 0 middle (bit 8) and right (bit 10), port 1 middle (bit 12) and right (bit 14) (fact I11).
        let (p0, p1) = (&self.ports[0], &self.ports[1]);
        // A CD32 pad's pin 9 is its blue button or its shift register's output (fact CP2).
        let pin9 = |n: usize| self.pad_pins(n).map_or(self.ports[n].right(), |p| p.1);
        for (out, dat, default, pressed) in [
            (1u16 << 9, 1u16 << 8, 1u16, p0.middle()),
            (1 << 11, 1 << 10, 1, pin9(0)),
            (1 << 13, 1 << 12, 0, p1.middle()),
            (1 << 15, 1 << 14, 1, pin9(1)),
        ] {
            let high = if g & out != 0 {
                g & dat != 0
            } else {
                default != 0
            };
            if high && !pressed {
                v |= dat;
            }
        }
        v
    }

    pub(crate) fn custom_write(&mut self, off: u32, size: Size, v: u32) {
        // A byte write puts the byte on both lanes of the word (fact G11, [H?]).
        let w = match size {
            Size::Word => v as u16,
            Size::Byte => u16::from(v as u8) << 8 | u16::from(v as u8),
            Size::Long => unreachable!("a long is split into words before this"),
        };
        self.write_reg((off & 0x1FE) as u16, w);
    }

    /// A register write from the CPU or the Copper.
    pub(crate) fn write_reg(&mut self, o: u16, w: u16) {
        #[cfg(feature = "debug")]
        self.log_write(crate::bus::LOG_CUSTOM, 0xDF_F000 + u32::from(o), w.into());
        match o {
            0x20 => self.diskdma.write_ptr(true, w),
            0x22 => self.diskdma.write_ptr(false, w),
            0x24 => self.diskdma.write_len(w),
            0x7E => self.diskdma.write_dsksync(w),
            0x2A => self.beam.write_vposw(w),
            0x2C => self.beam.write_vhposw(w),
            0x2E => self.copper.write_copcon(w),
            0x34 => {
                self.potgo = w;
                self.cd32_lines();
            }
            0x40 => self.blitter.con0 = w,
            0x42 => self.blitter.con1 = w,
            0x44 => self.blitter.afwm = w,
            0x46 => self.blitter.alwm = w,
            0x48..=0x56 => {
                // CPT, BPT, APT, DPT pairs at $48, $4C, $50, $54
                let ch = match (o - 0x48) / 4 {
                    0 => 2,
                    1 => 1,
                    2 => 0,
                    _ => 3,
                };
                self.blitter.write_ptr(ch, o & 2 == 0, w);
            }
            0x60 => self.blitter.modulo[2] = w as i16,
            0x62 => self.blitter.modulo[1] = w as i16,
            0x64 => self.blitter.modulo[0] = w as i16,
            0x66 => self.blitter.modulo[3] = w as i16,
            0x70 => self.blitter.cdat = w,
            0x72 => self.blitter.bdat = w,
            0x74 => self.blitter.adat = w,
            // BLTCON0L: the ECS Agnus' write of the minterm byte alone (fact B3).
            0x5A if self.model != Model::A500 => {
                self.shadow[(o / 2) as usize] = w;
                self.blitter.con0 = self.blitter.con0 & 0xFF00 | w & 0x00FF;
            }
            0x58 => self.blitter_start(w),
            0x5E if self.model != Model::A500 => self.blitter_start_big(w),
            0x98 => self.denise.write_clxcon(w),
            0x30 => self.uart.write_serdat(w),
            0x32 => self.uart.write_serper(w),
            // The four audio channels (facts Y1-Y9): LCH, LCL, LEN, PER, VOL, DAT at $A0 + 16 n.
            0xA0..=0xDA if (o & 0xF) <= 0xA => {
                let n = usize::from((o - 0xA0) / 16);
                match o & 0xF {
                    0 => self.audio.write_ptr(n, true, w),
                    2 => self.audio.write_ptr(n, false, w),
                    4 => self.audio.write_len(n, w),
                    6 => self.audio.write_per(n, w),
                    8 => self.audio.write_vol(n, w),
                    _ => self.audio.write_dat(n, w),
                }
            }
            // The sprite pointers and the eight sprites' position, control and data registers (facts S1-S9).
            0x120..=0x13E => self
                .sprite_dma
                .write_pt(usize::from((o - 0x120) / 4), o & 2 == 0, w),
            0x140..=0x17E => {
                let n = usize::from((o - 0x140) / 8);
                self.denise.write_sprite(n, usize::from((o & 7) / 2), w);
            }
            0x80 => self.copper.write_cop1lc(true, w),
            0x82 => self.copper.write_cop1lc(false, w),
            0x84 => self.copper.write_cop2lc(true, w),
            0x86 => self.copper.write_cop2lc(false, w),
            0x88 => self.copper.strobe_cop1(),
            0x8A => self.copper.strobe_cop2(),
            0x8E => self.bitplane.write_diwstrt(w),
            0x90 => self.bitplane.write_diwstop(w),
            0x92 => self.bitplane.ddfstrt = w & 0xFE,
            0x94 => self.bitplane.ddfstop = w & 0xFE,
            0x96 => {
                self.dmacon.write(w);
                self.audio_dma();
            }
            0x9A | 0x9C => {
                // A request the processor itself raises is first seen by the sample of the next instruction (fact P7, probe p63).
                let before = self.ints.level();
                if o == 0x9A {
                    self.ints.write_intena(w);
                } else {
                    self.ints.write_intreq(w);
                }
                if self.ints.level() > before && self.ipl_hold.is_none() {
                    self.ipl_hold = Some(before);
                }
            }
            0x9E => {
                let b = w & 0x7FFF;
                if w & 0x8000 != 0 {
                    self.adkcon |= b;
                } else {
                    self.adkcon &= !b;
                }
                self.audio.set_adkcon(self.adkcon);
            }
            0x100 => {
                self.bitplane.bplcon0 = w;
                self.denise.write_bplcon0(w);
            }
            0x102 => self.denise.write_bplcon1(w),
            0x104 => self.denise.write_bplcon2(w),
            0x108 => self.bitplane.write_bplmod(true, w),
            0x10A => self.bitplane.write_bplmod(false, w),
            0xE0..=0xF6 | 0xF8..=0xFE if o <= 0xF6 || self.model.is_aga() => {
                let plane = ((o - 0xE0) / 4) as usize;
                self.bitplane.write_bplpt(plane, o & 2 == 0, w);
            }
            // The AGA registers (BPLCON3/4, the ECS/AGA beam registers, DIWHIGH, FMODE) are stored on the A1200 until slice 11 gives them an effect.
            // BPLCON3's BRDSPRT shows sprites in the border with ECSENA on the AGA chip only (fact S12); the rest is AGA's.
            0x106 if self.model.is_aga() => {
                self.shadow[(o / 2) as usize] = w;
                self.denise.write_bplcon3(w);
            }
            0x10C if self.model.is_aga() => {
                self.shadow[(o / 2) as usize] = w;
                self.denise.write_bplcon4(w);
            }
            // DIWHIGH takes effect on the ECS and AGA chips (fact V19, [O]: the A1200's Kickstart 3.1 blanks the window with it).
            0x1E4 if self.model != Model::A500 => {
                self.shadow[(o / 2) as usize] = w;
                self.bitplane.write_diwhigh(w);
            }
            0x1FC if self.model.is_aga() => {
                self.shadow[(o / 2) as usize] = w;
                self.bitplane.write_fmode(w);
                self.sprite_dma.write_fmode(w);
                self.denise.write_fmode(w);
            }
            // BEAMCON0 on the ECS and AGA chips: the PAL bit (fact V20) and the programmable beam (V25, V26); bit 15, unused by the chip,
            // marks the register as written for a restored state.
            0x1DC if self.model != Model::A500 => {
                self.shadow[(o / 2) as usize] = w | 0x8000;
                self.beam_registers();
            }
            0x1C0 | 0x1C8 if self.model != Model::A500 => {
                self.shadow[(o / 2) as usize] = w;
                self.beam_registers();
            }
            0x1C0..=0x1EE if self.model != Model::A500 => {
                self.shadow[(o / 2) as usize] = w;
            }
            0x11C..=0x11E if self.model.is_aga() => {
                self.shadow[(o / 2) as usize] = w;
            }
            // The OCS Agnus has no BEAMCON0: Kickstart 2.04 writes it anyway and the write goes nowhere (fact I20, [O]: 2.04 reaches its
            // insert-disk screen in the reference's A500 this way). The other ECS registers still stop the machine.
            0x1DC => self.shadow[(o / 2) as usize] = w,
            0x180..=0x1BE => self.denise.write_color(((o - 0x180) / 2) as usize, w),
            // Registers whose effect arrives with a later slice are stored; the ones that would change memory or the picture stop the machine
            // when they are used (the blitter and sprite DMA checks are in `blitter_start` and `sprite_check`).
            0x26
            | 0x36..=0x3E
            | 0x5A..=0x5E
            | 0x68..=0x6E
            | 0x76
            | 0x110..=0x11A
            | 0x8C
            | 0x1FE => self.shadow[(o / 2) as usize] = w,
            // Writes the hardware ignores (facts V18-V21): BLTDDAT (the blitter's dummy address), the read-only registers, BPLCON3 and the AGA registers the OCS chips do not have. Games
            // write them blind (they probe for newer chips) and run on in the reference.
            0x00..=0x1E | 0x7C | 0x0BC | 0x0CC | 0x106 | 0x10C | 0x10E | 0x1E8 | 0x1F2 | 0x1FC => {
                self.unmapped_writes += 1
            }
            _ => self.stop_with(format!(
                "write ${w:04X} to custom register ${o:03X} {} (no fact row yet)",
                reg_name(o)
            )),
        }
    }

    /// The audio channels whose DMA is on: DMAEN and the channel's bit (fact Y1).
    fn audio_dma(&mut self) {
        let mut mask = 0;
        for n in 0..4u16 {
            if self.dmacon.enabled(1 << n) {
                mask |= 1 << n;
            }
        }
        self.audio.set_dma(mask);
    }

    fn blitter_start(&mut self, w: u16) {
        self.shadow[0x58 / 2] = w;
        let h = match (w >> 6) as usize {
            0 => 1024,
            n => n,
        };
        let wd = match (w & 0x3F) as usize {
            0 => 64,
            n => n,
        };
        self.blit_run(h, wd);
    }

    /// The ECS/AGA big blit: BLTSIZV ($05C, 15 bits, 0 = 32768 lines) then BLTSIZH ($05E, 11 bits, 0 = 2048 words) starts it (fact A5).
    fn blitter_start_big(&mut self, w: u16) {
        let h = match self.shadow[0x5C / 2] & 0x7FFF {
            0 => 32768,
            n => usize::from(n),
        };
        let wd = match w & 0x7FF {
            0 => 2048,
            n => usize::from(n),
        };
        self.shadow[0x5E / 2] = w;
        self.blit_run(h, wd);
    }

    fn blit_run(&mut self, h: usize, wd: usize) {
        // A blit runs only with blitter DMA enabled (fact T1, [H]).
        if !self.dmacon.enabled(agnus::dmacon::bit::BLITTER) {
            return;
        }
        let clocks = if self.blitter.line_mode() {
            self.blitter.run_line(&mut self.chip, h)
        } else {
            self.blitter.run_area(&mut self.chip, wd, h)
        };
        // 7.09 MHz clocks to colour clocks; at least one so the busy flag is seen (fact T2).
        // Area blits stay busy a little longer than the per-word count: 4 clocks, 8 when only one of C and D (or none) is used,
        // or when no cycle is free (A with C or D), where the processor's poll waits for its slot (fact T11, probe p66).
        let channels = self.blitter.con0 & 0x0F00;
        let full = channels & 0x0800 != 0 && channels & 0x0300 != 0;
        let extra = if self.blitter.line_mode() || !self.catch_up {
            0
        } else if full || matches!(channels, 0 | 0x0100 | 0x0200) {
            8
        } else {
            4
        };
        let busy = if self.fast_mode {
            1
        } else {
            u64::from((clocks + extra) / 2).max(1)
        };
        self.blit_end = Some(self.cc_total + busy);
    }

    /// Takes the line and frame lengths from BEAMCON0, HTOTAL and VTOTAL (facts V20-V26).
    pub(crate) fn beam_registers(&mut self) {
        let con = self.shadow[0x1DC / 2];
        if self.model == Model::A500 || con & 0x8000 == 0 {
            return;
        }
        self.beam.set_pal_timing(con & 0x20 != 0);
        self.beam.set_programmed(programmed(&self.shadow));
        let (clocks, lines) = raster_size(self.model, &self.shadow);
        if (clocks, lines) != (self.raster_clocks, self.shres_lines.len()) {
            self.raster_clocks = clocks;
            for r in [&mut self.raster, &mut self.raster_prev] {
                r.clear();
                r.resize(clocks * 4 * lines, 0);
            }
            for l in [&mut self.shres_lines, &mut self.shres_lines_prev] {
                l.clear();
                l.resize(lines, false);
            }
            self.raster_shres.clear();
            self.raster_shres_prev.clear();
        }
    }

    /// The pixels of a super-hires colour clock: eight into the double-width raster, and their means into the ordinary one.
    fn shres_pixels(&mut self, vpos: u16, hpos: u16, v_ok: bool, hs: u16, he: u16) {
        let mut disp = [false; 8];
        for (i, d) in disp.iter_mut().enumerate() {
            let lx = 2 * hpos + (i as u16) / 4;
            *d = v_ok && lx >= hs && lx < he;
        }
        self.denise.set_vertical_window(v_ok);
        let px = self.denise.colour_clock_shres(disp);
        if (vpos as usize) < self.shres_lines.len() && (hpos as usize) < self.raster_clocks {
            if self.raster_shres.is_empty() {
                self.raster_shres = vec![0; 2 * self.raster.len()];
            }
            self.shres_lines[usize::from(vpos)] = true;
            let base = (vpos as usize * self.raster_clocks + hpos as usize) * 4;
            let rgb = |c: [u8; 3]| u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]);
            for i in 0..4 {
                let (a, b) = (px[2 * i], px[2 * i + 1]);
                self.raster_shres[2 * (base + i)] = rgb(a);
                self.raster_shres[2 * (base + i) + 1] = rgb(b);
                self.raster[base + i] = rgb([0, 1, 2].map(|g| a[g].midpoint(b[g])));
            }
        }
    }

    /// The A500 blitter's part of a colour clock (facts T3, CW5, CW6): `taken` says whether other DMA used it, and the answer
    /// whether it is used now. Each word takes `total` colour clocks of which the last `used` are bus cycles (one for each
    /// channel; a line pixel: two of four, every other one). A blit that cannot go on ends a colour clock later.
    fn blitter_cycle(&mut self, taken: bool) -> bool {
        let Some(end) = self.blit_end else {
            return taken;
        };
        let con0 = self.blitter.con0;
        // colour clocks still to come, this one included
        let left = end.saturating_sub(self.cc_total).saturating_add(1);
        let uses = if self.blitter.line_mode() {
            left % 2 == 1
        } else {
            let used = u64::from((con0 & 0x0F00).count_ones());
            let total = 2 + u64::from(con0 & 0x0400 != 0) + u64::from(con0 & 0x0300 == 0x0300);
            (left - 1) % total < used
        };
        let yields =
            uses && self.cpu_waited >= 3 && !self.dmacon.enabled(agnus::dmacon::bit::BLTPRI);
        if taken || yields {
            self.blit_end = Some(end.saturating_add(1));
            return taken;
        }
        uses
    }

    /// One colour clock of the chip set: the beam is at `(vpos, hpos)` (before it advances).
    pub(crate) fn chip_cycle(&mut self) {
        self.cc_total += 1;
        if self.blit_end.is_some_and(|e| self.cc_total >= e) {
            self.blit_end = None;
            self.ints.raise(paula::bit::BLIT);
        }
        let vpos = self.beam.vpos();
        let hpos = self.beam.hpos();
        // whether DMA used this colour clock, for the CPU's wait
        let mut taken = false;
        if hpos == 0 {
            self.slot_line ^= 1;
            self.slots[usize::from(self.slot_line)] = [0; 4];
            self.bitplane.end_line();
            if vpos == 0 {
                // Interlace (fact V9): each frame flips LOF, so the fields alternate between 313 and 312 lines; the field just drawn is kept for the weave.
                let lace = self.bitplane.bplcon0 & 4 != 0;
                if lace {
                    self.raster_prev.copy_from_slice(&self.raster);
                    self.raster_shres_prev.clone_from(&self.raster_shres);
                    self.shres_lines_prev.copy_from_slice(&self.shres_lines);
                    let lof = self.beam.lof();
                    self.beam.set_lof(!lof);
                }
                self.interlaced = lace;
                self.bitplane.start_frame();
                self.copper.vertical_restart();
                self.sprite_dma.start_frame();
            }
            if let Some(line) = self.shres_lines.get_mut(usize::from(vpos)) {
                *line = false;
            }
            self.bitplane.start_line(vpos);
            self.denise.start_line();
        }
        // Copper
        let cop_on = self.dmacon.enabled(agnus::dmacon::bit::COPPER);
        let action = {
            let mut view = ChipView(&self.chip, &mut taken);
            self.copper.tick(&mut view, vpos, hpos, cop_on)
        };
        if let CopperAction::Write { reg, value } = action {
            self.write_reg(reg, value);
        }
        // Audio: the channels' DMA slots and the output of this colour clock
        let ev = {
            let chip = &self.chip;
            let m = chip.len() as u32 - 1;
            self.audio.colour_clock(hpos, |a| {
                taken = true;
                let i = (a & m & !1) as usize;
                u16::from(chip[i]) << 8 | u16::from(chip[i + 1])
            })
        };
        for (n, f) in ev.irq.iter().enumerate() {
            if *f {
                self.ints.raise(paula::bit::AUD0 + n as u8);
            }
        }
        // The keyboard clocks a byte into CIA-A's serial port, bit by bit (facts I1-I6)
        if let Some(sp) = self.keyboard.tick(self.cia_a.spmode_out()) {
            self.cia_a.cnt_edge(sp);
        }
        self.rtc.tick();
        self.uart.colour_clock();
        if self.uart.take_tbe() {
            self.ints.raise(paula::bit::TBE);
        }
        let (l, r) = self.audio.sample();
        let (level, driven) = self.cia_a.port_a_output();
        // the power LED, and with it the second filter, is lit while PA1 is driven low or not driven at all (fact Y9)
        self.mixer.set_led(driven & 2 == 0 || level & 2 == 0);
        if self.mixer.push(l, r) && self.cd32.is_some() {
            let (l, r) = self.cd_sample();
            self.mixer.add_to_last(l, r);
        }
        // The disks turn; disk DMA moves the words that pass the head (facts F2, F4-F7)
        let t = self.drives.tick();
        if t.index {
            self.cia_b.set_flag(false);
            self.cia_b.set_flag(true);
        }
        let disk_at = self.diskdma.pointer();
        let ev = self.diskdma.tick(
            &t,
            self.dmacon.enabled(agnus::dmacon::bit::DISK),
            self.adkcon & 0x0400 != 0,
            &mut self.chip,
            &mut self.drives,
            self.fast_mode,
        );
        taken |= self.diskdma.pointer() != disk_at;
        if ev.blk {
            self.ints.raise(paula::bit::DSKBLK);
        }
        if ev.syn {
            self.ints.raise(paula::bit::DSKSYN);
        }
        // Sprite DMA
        let spr = {
            let chip = &self.chip;
            let m = chip.len() as u32 - 1;
            let on = self.dmacon.enabled(agnus::dmacon::bit::SPRITE);
            self.sprite_dma.slot(vpos, hpos, on, |a| {
                taken = true;
                let i = (a & m & !1) as usize;
                u16::from(chip[i]) << 8 | u16::from(chip[i + 1])
            })
        };
        match spr {
            Some(agnus::SpriteWrite::Control { sprite, pos, ctl }) => {
                self.denise.write_sprite(usize::from(sprite), 0, pos);
                self.denise.write_sprite(usize::from(sprite), 1, ctl);
            }
            Some(agnus::SpriteWrite::WideData { sprite, a, b, n }) => {
                let k = usize::from(n).min(4);
                self.denise
                    .write_sprite_wide(usize::from(sprite), &a[..k], &b[..k]);
            }
            Some(agnus::SpriteWrite::Data { sprite, a, b }) => {
                self.denise.write_sprite(usize::from(sprite), 3, b);
                self.denise.write_sprite(usize::from(sprite), 2, a);
            }
            None => {}
        }
        // Bitplane DMA
        if self.dmacon.enabled(agnus::dmacon::bit::BITPLANE) {
            let chip = &self.chip;
            let m = chip.len() as u32 - 1;
            let f = self.bitplane.fetch(hpos, |a| {
                taken = true;
                let i = (a & m & !1) as usize;
                u16::from(chip[i]) << 8 | u16::from(chip[i + 1])
            });
            if let Some(f) = f {
                self.denise
                    .feed_bitplane_words(f.plane, &f.words[..usize::from(f.n).min(4)]);
                if f.last_of_group {
                    if self.bitplane.shres() {
                        self.denise.group_complete_shres(hpos);
                    } else {
                        self.denise.group_complete(hpos);
                    }
                }
            }
        }
        if self.catch_up && !self.fast_mode {
            taken = self.blitter_cycle(taken);
        } else {
            // a blit with priority leaves the A1200's processor no cycle
            taken |= self.blit_end.is_some() && self.dmacon.enabled(agnus::dmacon::bit::BLTPRI);
        }
        self.cc_taken = taken;
        if taken {
            let h = usize::from(hpos);
            // the longest programmable line has a 257th clock, which `dma_wait` does not look at
            if let Some(word) = self.slots[usize::from(self.slot_line)].get_mut(h / 64) {
                *word |= 1 << (h % 64);
            }
        }
        // Pixels: the display window in lores pixels (fact D4).
        let (hs, he) = self.bitplane.h_window();
        let v_ok = self.bitplane.v_active();
        if self.bitplane.shres() {
            self.shres_pixels(vpos, hpos, v_ok, hs, he);
            return;
        }
        let shown = |lx: u16| v_ok && lx >= hs && lx < he;
        let (a, b) = (shown(2 * hpos), shown(2 * hpos + 1));
        let disp = [a, a, b, b];
        self.denise.set_vertical_window(v_ok);
        let px = self.denise.colour_clock_packed(disp);
        if (vpos as usize) < self.shres_lines.len() && (hpos as usize) < self.raster_clocks {
            let base = (vpos as usize * self.raster_clocks + hpos as usize) * 4;
            self.raster[base..base + 4].copy_from_slice(&px);
        }
    }
}
