//! The memory map (facts M1-M9): who answers at an address. `None` is a bus error.

use crate::bus::Bus;

/// The even byte beside an eight-bit chip's register.
const OPEN: u8 = 0xFF;

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 5] = ["text", "graphics", "sprites", "bg0", "bg1"];

/// The chips the write log knows, by index.
pub const LOG_CHIPS: &[&str] = &[
    "crtc", "video", "palette", "dmac", "mfp", "opm", "adpcm", "fdc", "scc", "ppi", "sprites",
    "system",
];

fn odd(a: u32) -> bool {
    a & 1 != 0
}

impl Bus {
    pub(crate) fn read_byte(&mut self, a: u32, sup: bool) -> Option<u8> {
        let i = a as usize;
        if a < 0xC0_0000 {
            if self.booting && a < 8 {
                return Some(self.ipl[0x1_0000 + i]);
            }
            if a < self.protected && !sup {
                return None;
            }
            return self.ram.get(i).copied();
        }
        if !sup {
            return None;
        }
        match a >> 13 & 0x3FF {
            // chips with byte registers on the odd addresses, and the DMA controller with both
            0x342..=0x34E => self.read_register(a),
            _ => self
                .read_word(a & !1, sup)
                .map(|w| if odd(a) { w as u8 } else { (w >> 8) as u8 }),
        }
    }

    pub(crate) fn read_word(&mut self, a: u32, sup: bool) -> Option<u16> {
        let i = a as usize;
        if a < 0xC0_0000 {
            if self.booting && a < 8 {
                return Some(u16::from_be_bytes([
                    self.ipl[0x1_0000 + i],
                    self.ipl[0x1_0001 + i],
                ]));
            }
            if a < self.protected && !sup {
                return None;
            }
            return self
                .ram
                .get(i..i + 2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]));
        }
        if !sup {
            return None;
        }
        let rom = |r: &[u8], i: usize| Some(u16::from_be_bytes([r[i], r[i + 1]]));
        match a {
            0xC0_0000..0xE0_0000 => Some(self.video.read_graphic(i >> 1 & 0xF_FFFF)),
            0xE0_0000..0xE8_0000 => Some(self.video.read_text(i >> 1)),
            0xE8_0000..0xE8_2000 => Some(match i & 0x7FF {
                r @ 0..0x400 => self.video.read_crtc((r & 0x3F) >> 1),
                r if r & 0xFE == 0x80 => u16::from(self.video.operation()),
                _ => 0,
            }),
            0xE8_2000..0xE8_4000 => Some(match i & 0x1FFF {
                r @ 0..0x400 => self.video.read_palette(r >> 1),
                r @ 0x400..0x700 => self.video.control((r >> 8) - 4),
                _ => 0,
            }),
            0xE8_4000..0xE9_E000 => {
                let hi = self.read_register(a)?;
                Some(u16::from_be_bytes([hi, self.read_register(a + 1)?]))
            }
            0xEB_0000..0xEC_0000 => Some(self.video.read_sprite(i >> 1 & 0x7FFF).unwrap_or(0xFFFF)),
            0xED_0000..0xED_4000 => rom(&self.sram, i & 0x3FFE),
            0xF0_0000..0xFC_0000 => rom(&self.cg, i - 0xF0_0000),
            // the SCSI ROM's place: none is fitted, so nothing answers and the IPL ROM moves on to the next drive (fact R4)
            0xFC_0000..0xFE_0000 => None,
            0xFE_0000.. => rom(&self.ipl, i & 0x1_FFFE),
            _ => None,
        }
    }

    fn read_register(&mut self, a: u32) -> Option<u8> {
        if a >> 13 == 0x742 {
            return Some(self.dmac.read(a as u8));
        }
        if !odd(a) {
            return Some(OPEN);
        }
        let n = (a >> 1 & 0xFFF) as u8;
        Some(match a >> 13 {
            0x743 => OPEN,
            0x744 => {
                self.sync_mfp();
                let v = self.mfp.read(n & 31);
                self.wake();
                v
            }
            0x745 => self
                .rtc
                .read_reg(usize::from(n & 15), self.now, u64::from(self.cpu_hz)),
            0x746 => OPEN,
            0x747 => match a & 15 {
                1 => 0xF0 | self.contrast,
                3 => 0xF8,
                5 => 0xE0,
                7 => 0xF0 | self.sysport[7] & 0x0A,
                // the processor's clock (fact M6)
                0xB => match (self.x68030, self.cpu_hz) {
                    (true, _) => 0xDC,
                    (false, 13_000_000..) => 0xFE,
                    _ => 0xFF,
                },
                _ => OPEN,
            },
            0x748 => {
                self.sync_sound();
                if a & 3 == 3 { self.opm.status() } else { OPEN }
            }
            0x749 => {
                self.sync_sound();
                if a & 3 == 1 {
                    self.adpcm.status()
                } else {
                    OPEN
                }
            }
            0x74A => {
                self.sync_slow();
                match a & 7 {
                    1 => self.fdc.status(),
                    3 => {
                        let v = self.fdc.read_data();
                        self.wake();
                        v
                    }
                    5 => {
                        let there = (0..4).any(|u| {
                            self.drives.selected >> u & 1 != 0 && self.fdc.disk(u).is_some()
                        });
                        if there { 0x80 } else { 0 }
                    }
                    _ => OPEN,
                }
            }
            // no hard disk: the bus is free and stays so
            0x74B => {
                if a & 7 == 3 {
                    0
                } else {
                    OPEN
                }
            }
            0x74C => {
                self.sync_slow();
                match a & 7 {
                    1 => self.scc.read_control(z8530::B),
                    3 => self.scc.read_data(z8530::B),
                    5 => self.scc.read_control(z8530::A),
                    _ => self.scc.read_data(z8530::A),
                }
            }
            0x74D => match a & 7 {
                // port C's high bits 4 and 5 low cut a joystick off (fact K6)
                1 if self.ppi_c & 0x10 == 0 => self.joy[0],
                3 if self.ppi_c & 0x20 == 0 => self.joy[1],
                5 => self.ppi_c,
                _ => OPEN,
            },
            0x74E => {
                self.sync_slow();
                if a & 15 == 1 { self.ioc_status() } else { OPEN }
            }
            _ => return None,
        })
    }

    pub(crate) fn write_byte(&mut self, a: u32, v: u8, sup: bool) -> Option<()> {
        if a < 0xC0_0000 {
            if a < self.protected && !sup {
                return None;
            }
            *self.ram.get_mut(a as usize)? = v;
            return Some(());
        }
        if !sup {
            return None;
        }
        match a {
            0xE8_4000..0xE9_E000 => self.write_register(a, v),
            0xED_0000..0xED_4000 => {
                self.write_sram(a as usize & 0x3FFF, v);
                Some(())
            }
            _ => {
                let (w, lanes) = if odd(a) {
                    (u16::from(v), 0xFF)
                } else {
                    (u16::from(v) << 8, 0xFF00)
                };
                self.write_video(a & !1, w, lanes)
            }
        }
    }

    pub(crate) fn write_word(&mut self, a: u32, v: u16, sup: bool) -> Option<()> {
        if a < 0xC0_0000 {
            if a < self.protected && !sup {
                return None;
            }
            let i = a as usize;
            self.ram
                .get_mut(i..i + 2)?
                .copy_from_slice(&v.to_be_bytes());
            return Some(());
        }
        if !sup {
            return None;
        }
        let [hi, lo] = v.to_be_bytes();
        match a {
            0xE8_4000..0xE9_E000 => {
                self.write_register(a, hi)?;
                self.write_register(a + 1, lo)
            }
            0xED_0000..0xED_4000 => {
                self.write_sram(a as usize & 0x3FFF, hi);
                self.write_sram(a as usize & 0x3FFF | 1, lo);
                Some(())
            }
            _ => self.write_video(a, v, 0xFFFF),
        }
    }

    fn write_sram(&mut self, i: usize, v: u8) {
        if self.sram_write && self.sram[i] != v {
            self.sram[i] = v;
            self.sram_dirty = true;
        }
    }

    fn log(&mut self, chip: u8, a: u32, v: u32) {
        #[cfg(feature = "debug")]
        {
            let (line, clock) = self.beam();
            self.write_log.push(chip, line as u16, Some(clock), a, v);
        }
        #[cfg(not(feature = "debug"))]
        let _ = (chip, a, v);
    }

    /// The word-wide video side: graphics and text memory, CRTC, video controller, sprites.
    fn write_video(&mut self, a: u32, v: u16, lanes: u16) -> Option<()> {
        let i = a as usize;
        match a {
            0xC0_0000..0xE0_0000 => self.video.write_graphic(i >> 1 & 0xF_FFFF, v, lanes),
            0xE0_0000..0xE8_0000 => self.video.write_text(i >> 1, v, lanes),
            0xE8_0000..0xE8_2000 => {
                self.log(0, a, v.into());
                match i & 0x7FF {
                    r @ 0..0x400 => self.video.write_crtc((r & 0x3F) >> 1, v, lanes),
                    r if r & 0xFE == 0x80 && lanes & 0xFF != 0 => {
                        self.video.write_operation(v as u8)
                    }
                    _ => {}
                }
                self.wake();
            }
            0xE8_2000..0xE8_4000 => {
                self.log(if i & 0x1FFF < 0x400 { 2 } else { 1 }, a, v.into());
                match i & 0x1FFF {
                    r @ 0..0x400 => self.video.write_palette(r >> 1, v, lanes),
                    r @ 0x400..0x700 => self.video.write_control((r >> 8) - 4, v, lanes),
                    _ => {}
                }
            }
            0xEB_0000..0xEC_0000 => {
                if i & 0xFFFF < 0x1000 {
                    self.log(10, a, v.into());
                }
                self.video.write_sprite(i >> 1 & 0x7FFF, v, lanes);
            }
            // ROM: the write goes nowhere
            0xF0_0000.. => {}
            _ => return None,
        }
        Some(())
    }

    fn write_register(&mut self, a: u32, v: u8) -> Option<()> {
        if a >> 13 == 0x742 {
            self.log(3, a, v.into());
            let mut dmac = std::mem::take(&mut self.dmac);
            dmac.write(a as u8, v, self);
            self.dmac = dmac;
            self.wake();
            return Some(());
        }
        if !odd(a) {
            return Some(());
        }
        let n = (a >> 1 & 0xFFF) as u8;
        match a >> 13 {
            0x743 => self.protected = (u32::from(v) + 1) * 0x2000,
            0x744 => {
                self.log(4, a, v.into());
                self.sync_mfp();
                self.mfp.write(n & 31, v);
                self.wake();
            }
            0x745 => self
                .rtc
                .write_reg(usize::from(n & 15), v, self.now, u64::from(self.cpu_hz)),
            0x746 => {}
            0x747 => self.write_system(a & 15, v),
            0x748 => {
                self.sync_sound();
                if a & 3 == 3 {
                    self.log(5, a, v.into());
                    self.opm.write_data(v);
                    self.mfp.set_input(crate::bus::gpip::OPM, !self.opm.irq());
                    self.update_ready();
                    self.wake();
                } else {
                    self.opm.write_address(v);
                }
            }
            0x749 => {
                self.log(6, a, v.into());
                self.sync_sound();
                if a & 3 == 1 {
                    self.adpcm.command(v);
                } else {
                    self.adpcm.write_data(v);
                }
                self.wake();
            }
            0x74A => {
                self.log(7, a, v.into());
                self.sync_slow();
                self.write_floppy(a & 7, v);
                self.wake();
            }
            0x74B => {}
            0x74C => {
                self.log(8, a, v.into());
                self.sync_slow();
                match a & 7 {
                    1 => self.scc.write_control(z8530::B, v),
                    3 => self.scc.write_data(z8530::B, v),
                    5 => self.scc.write_control(z8530::A, v),
                    _ => self.scc.write_data(z8530::A, v),
                }
                self.mouse_request();
            }
            0x74D => {
                self.log(9, a, v.into());
                self.sync_sound();
                match a & 7 {
                    5 => self.ppi_c = v,
                    // the 8255's bit set/reset, or its mode
                    7 if v & 0x80 == 0 => {
                        let bit = 1 << (v >> 1 & 7);
                        self.ppi_c = if v & 1 != 0 {
                            self.ppi_c | bit
                        } else {
                            self.ppi_c & !bit
                        };
                    }
                    7 => self.ppi_mode = v,
                    _ => {}
                }
                self.wake();
            }
            0x74E => match a & 15 {
                1 => self.ioc_enable = v & 15,
                3 => self.ioc_vector = v,
                _ => {}
            },
            _ => return None,
        }
        Some(())
    }

    fn write_floppy(&mut self, r: u32, v: u8) {
        match r {
            1 => {}
            3 => self.fdc.write_data(v),
            5 => {
                self.drives.selected = v & 15;
                for u in 0..upd72065::UNITS {
                    if v >> u & 1 == 0 {
                        continue;
                    }
                    self.drives.locked = self.drives.locked & !(1 << u) | (v >> 6 & 1) << u;
                    if v & 0x20 != 0 {
                        self.eject_by_program(u);
                    }
                }
            }
            _ => self.set_motor(v & 0x80 != 0),
        }
    }

    fn write_system(&mut self, r: u32, v: u8) {
        self.log(11, 0xE8_E000 | r, v.into());
        self.sysport[r as usize] = v;
        match r {
            1 => self.contrast = v & 15,
            7 => {
                self.video.set_hrl(v & 2 != 0);
                if v & 4 != 0 {
                    self.nmi = false;
                }
                self.wake();
            }
            0xD => {
                self.sram_write = v == 0x31;
                if !self.sram_write {
                    self.fit_ram_setting();
                }
            }
            0xF => {
                self.power_off = match (self.power_off, v) {
                    (0, 0) | (3, 0) => 1,
                    (n @ (1 | 2), 0x0F) => n + 1,
                    _ => 0,
                }
            }
            _ => {}
        }
    }
}
