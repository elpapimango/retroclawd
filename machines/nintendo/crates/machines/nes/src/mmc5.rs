//! Mapper 5 (MMC5, ExROM): PRG and RAM banking, two CHR bank sets (sprites and background), 1 KiB of ExRAM used as a nametable
//! or as per-tile attributes, a fill nametable, a scanline interrupt and a multiplier. Written from the register description in
//! Disch's mapper notes (`005.txt`): also the vertical split screen, two pulse channels and a sample channel.

use crate::apu::{Apu, Pulse};
use serde::{Deserialize, Serialize};

/// CPU cycles between two clocks of the sound channels' envelopes (240 a second); lengths run at half that.
const SOUND_STEP: u16 = 7457;

/// What the PPU is reading for: the MMC5 watches this to pick its CHR banks and to replace background attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fetch {
    /// `$2007`, or anything outside a line's tile fetches.
    #[default]
    Cpu,
    Background,
    Sprite,
}

pub(crate) const EXRAM_SIZE: usize = 0x400;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Mmc5 {
    prg_mode: u8,
    chr_mode: u8,
    protect: [u8; 2],
    exram_mode: u8,
    nt_map: u8,
    fill_tile: u8,
    fill_attr: u8,
    ram_bank: u8,
    prg: [u8; 4],
    /// `$5120-$512B`, ten bits each.
    chr: [u16; 12],
    chr_high: u8,
    /// The background set (`$5128-$512B`) was written after the sprite set.
    last_b: bool,
    target: u8,
    irq_enable: bool,
    pending: bool,
    in_frame: bool,
    line: u8,
    factors: [u8; 2],
    pub(crate) exram: Vec<u8>,
    fetch: Fetch,
    tall: bool,
    /// The nametable position of the background tile being fetched.
    tile: u16,
    split_ctl: u8,
    split_scroll: u8,
    split_bank: u8,
    /// The line the background fetches are for, and the number (0-33) of the next tile on it.
    fetch_line: u16,
    column: u8,
    /// The next background nametable read is the tile's attribute byte.
    attribute_next: bool,
    /// The tile being fetched belongs to the split.
    in_split: bool,
    pulses: [Pulse; 2],
    pcm: u8,
    sound_cycle: u16,
    half_step: bool,
}

/// Where an 8 KiB window of the CPU's address space comes from.
pub(crate) enum Bank {
    Rom(usize),
    Ram(usize),
}

impl Mmc5 {
    pub(crate) fn new() -> Self {
        Mmc5 {
            prg_mode: 3,
            chr_mode: 0,
            protect: [0; 2],
            exram_mode: 0,
            nt_map: 0,
            fill_tile: 0,
            fill_attr: 0,
            ram_bank: 0,
            prg: [0xFF; 4],
            chr: [0; 12],
            chr_high: 0,
            last_b: false,
            target: 0,
            irq_enable: false,
            pending: false,
            in_frame: false,
            line: 0,
            factors: [0; 2],
            exram: vec![0; EXRAM_SIZE],
            fetch: Fetch::Cpu,
            tall: false,
            tile: 0,
            split_ctl: 0,
            split_scroll: 0,
            split_bank: 0,
            fetch_line: 0,
            column: 0,
            attribute_next: false,
            in_split: false,
            pulses: Default::default(),
            pcm: 0,
            sound_cycle: 0,
            half_step: false,
        }
    }

    /// The bank behind `$6000-$FFFF`, in units of 8 KiB.
    pub(crate) fn bank(&self, addr: u16) -> Bank {
        if addr < 0x8000 {
            return Bank::Ram(usize::from(self.ram_bank & 7));
        }
        let slot = usize::from((addr - 0x8000) >> 13);
        // (the register, how many low bits of it the window's size replaces)
        let (reg, mask) = match (self.prg_mode, slot) {
            (0, _) => (3, 3),
            (1, 0 | 1) => (1, 1),
            (1, _) => (3, 1),
            (2, 0 | 1) => (1, 1),
            (_, s) => (s, 0),
        };
        let v = self.prg[reg];
        let n = usize::from(v & 0x7F & !mask) | (slot & usize::from(mask));
        if reg == 3 || v & 0x80 != 0 {
            Bank::Rom(n)
        } else {
            Bank::Ram(n & 7)
        }
    }

    pub(crate) fn ram_writable(&self) -> bool {
        self.protect[0] & 3 == 2 && self.protect[1] & 3 == 1
    }

    /// The CHR memory offset of pattern address `a` (`$0000-$1FFF`), before wrapping to the CHR size.
    pub(crate) fn chr_offset(&self, a: usize) -> usize {
        if self.in_split && self.fetch == Fetch::Background {
            // the tile and plane are the PPU's, the row is the split's own
            return usize::from(self.split_bank) * 0x1000 + (a & 0xFF8) + (self.split_y() & 7);
        }
        if self.exram_mode == 1 && self.fetch == Fetch::Background {
            let ex = self.exram[usize::from(self.tile) % EXRAM_SIZE];
            let bank = usize::from(ex & 0x3F) | usize::from(self.chr_high & 3) << 6;
            return bank * 0x1000 + (a & 0xFFF);
        }
        let background = match self.fetch {
            Fetch::Background if self.tall => true,
            Fetch::Sprite if self.tall => false,
            _ => self.last_b,
        };
        // the size of a bank in 1 KiB units
        let size = 8usize >> (self.chr_mode & 3);
        let (first, a) = if background { (8, a & 0xFFF) } else { (0, a) };
        let reg = if background {
            // four registers: the last one of a window's group, the whole group for 8 KiB
            ((a / 0x400) / size * size + size - 1).min(3)
        } else {
            (a / 0x400) / size * size + size - 1
        };
        usize::from(self.chr[first + reg]) * size * 0x400 + a % (size * 0x400)
    }

    /// Which of the four sources a nametable address uses (0, 1: the console's memory; 2: ExRAM; 3: fill).
    fn source(&self, addr: u16) -> u8 {
        self.nt_map >> (((addr >> 10) & 3) * 2) & 3
    }

    pub(crate) fn nt_peek(&self, addr: u16, vram: &[u8]) -> u8 {
        let o = usize::from(addr & 0x3FF);
        match self.source(addr) {
            2 if self.exram_mode < 2 => self.exram[o],
            2 => 0,
            3 if o >= 0x3C0 => (self.fill_attr & 3) * 0x55,
            3 => self.fill_tile,
            page => vram[usize::from(page) * 0x400 + o],
        }
    }

    pub(crate) fn nt_read(&mut self, addr: u16, vram: &[u8]) -> u8 {
        if self.fetch != Fetch::Background {
            return self.nt_peek(addr, vram);
        }
        let attribute = self.attribute_next;
        self.attribute_next = !attribute;
        if !attribute {
            self.tile = addr & 0x3FF;
            let t = self.split_ctl & 0x1F;
            self.in_split = self.split_ctl & 0x80 != 0
                && self.exram_mode < 2
                && (self.column < t) != (self.split_ctl & 0x40 != 0);
            self.column = self.column.wrapping_add(1);
        }
        if self.in_split {
            let y = self.split_y();
            let x = usize::from(self.column.wrapping_sub(1) & 0x1F);
            return if attribute {
                let byte = self.exram[0x3C0 + (y / 32) * 8 + x / 4];
                let shift = ((y / 16) & 1) * 4 + ((x / 2) & 1) * 2;
                (byte >> shift & 3) * 0x55
            } else {
                self.exram[(y / 8) * 32 + x]
            };
        }
        if attribute && self.exram_mode == 1 {
            // the tile's own palette, in all four quadrants so the PPU's choice does not matter
            return (self.exram[usize::from(self.tile) % EXRAM_SIZE] >> 6) * 0x55;
        }
        self.nt_peek(addr, vram)
    }

    /// The row of the split's picture on the line being fetched. A scroll of 240 or more starts in the attribute bytes.
    fn split_y(&self) -> usize {
        let (scroll, line) = (usize::from(self.split_scroll), usize::from(self.fetch_line));
        match scroll + line {
            y if scroll < 240 => y % 240,
            y if y < 256 => y,
            y => (y - 256) % 240,
        }
    }

    /// Background fetches for `line` start, at tile number `column`.
    pub(crate) fn set_line(&mut self, line: u16, column: u8) {
        self.fetch_line = line;
        self.column = column;
        self.attribute_next = false;
    }

    pub(crate) fn nt_write(&mut self, addr: u16, v: u8, vram: &mut [u8]) {
        let o = usize::from(addr & 0x3FF);
        match self.source(addr) {
            2 if self.exram_mode < 2 => self.exram[o] = v,
            2 | 3 => {}
            page => vram[usize::from(page) * 0x400 + o] = v,
        }
    }

    /// CPU read of `$5000-$5FFF`, without the read's side effect.
    pub(crate) fn read(&self, addr: u16) -> Option<u8> {
        let product = u16::from(self.factors[0]) * u16::from(self.factors[1]);
        match addr {
            0x5015 => {
                Some(u8::from(self.pulses[0].playing()) | u8::from(self.pulses[1].playing()) << 1)
            }
            0x5204 => Some(u8::from(self.pending) << 7 | u8::from(self.in_frame) << 6),
            0x5205 => Some(product as u8),
            0x5206 => Some((product >> 8) as u8),
            0x5C00..=0x5FFF if self.exram_mode >= 2 => Some(self.exram[usize::from(addr & 0x3FF)]),
            _ => None,
        }
    }

    pub(crate) fn read_done(&mut self, addr: u16) {
        if addr == 0x5204 {
            self.pending = false;
        }
    }

    /// CPU write of `$5000-$5FFF`.
    pub(crate) fn write(&mut self, addr: u16, v: u8) {
        match addr {
            0x5000..=0x5007 => {
                self.pulses[usize::from(addr >> 2 & 1)].write(addr & 3, v);
            }
            0x5011 => self.pcm = v,
            0x5015 => {
                for (n, p) in self.pulses.iter_mut().enumerate() {
                    p.enable(v & 1 << n != 0);
                }
            }
            0x5200 => self.split_ctl = v,
            0x5201 => self.split_scroll = v,
            0x5202 => self.split_bank = v,
            0x5100 => self.prg_mode = v & 3,
            0x5101 => self.chr_mode = v & 3,
            0x5102 => self.protect[0] = v,
            0x5103 => self.protect[1] = v,
            0x5104 => self.exram_mode = v & 3,
            0x5105 => self.nt_map = v,
            0x5106 => self.fill_tile = v,
            0x5107 => self.fill_attr = v & 3,
            0x5113 => self.ram_bank = v,
            0x5114..=0x5117 => self.prg[usize::from(addr - 0x5114)] = v,
            0x5120..=0x512B => {
                let r = usize::from(addr - 0x5120);
                self.chr[r] = u16::from(v) | u16::from(self.chr_high & 3) << 8;
                self.last_b = r >= 8;
            }
            0x5130 => self.chr_high = v,
            0x5203 => self.target = v,
            0x5204 => self.irq_enable = v & 0x80 != 0,
            0x5205 => self.factors[0] = v,
            0x5206 => self.factors[1] = v,
            0x5C00..=0x5FFF => {
                let o = usize::from(addr & 0x3FF);
                match self.exram_mode {
                    // as a nametable or attributes it takes writes only while the picture is drawn, else zero
                    0 | 1 => self.exram[o] = if self.in_frame { v } else { 0 },
                    2 => self.exram[o] = v,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub(crate) fn set_fetch(&mut self, fetch: Fetch, tall: bool) {
        self.fetch = fetch;
        self.tall = tall;
    }

    /// A visible line has started with rendering on.
    pub(crate) fn scanline(&mut self) {
        if !self.in_frame {
            self.in_frame = true;
            self.line = 0;
            self.pending = false;
        } else {
            self.line = self.line.wrapping_add(1);
            if self.line == self.target && self.target != 0 {
                self.pending = true;
            }
        }
    }

    /// The PPU stopped drawing: the picture ended or rendering was switched off.
    pub(crate) fn idle(&mut self) {
        self.in_frame = false;
    }

    /// One CPU cycle of the sound channels.
    pub(crate) fn sound_tick(&mut self) {
        self.sound_cycle += 1;
        if self.sound_cycle & 1 == 0 {
            self.pulses[0].clock_timer();
            self.pulses[1].clock_timer();
        }
        if self.sound_cycle >= SOUND_STEP {
            self.sound_cycle = 0;
            self.half_step = !self.half_step;
            for p in &mut self.pulses {
                p.clock_envelope();
                if !self.half_step {
                    p.clock_length();
                }
            }
        }
    }

    /// The channels' share of the mixer's output. The sample channel has eight bits to the 2A03's seven.
    pub(crate) fn sound(&self) -> f64 {
        let p = self.pulses[0].unswept_output() + self.pulses[1].unswept_output();
        if p == 0 && self.pcm < 2 {
            return 0.0;
        }
        Apu::external_mix(p, self.pcm >> 1)
    }

    /// A saved state must keep the sound channels inside their tables.
    pub(crate) fn state_ok(&self) -> bool {
        self.exram.len() == EXRAM_SIZE && self.pulses.iter().all(Pulse::in_range)
    }

    pub(crate) fn irq(&self) -> bool {
        self.pending && self.irq_enable
    }
}
