//! What the three processors share: the memories, the registers of both sides, the interrupts, the queue from the 68000 and the
//! scheduler of the lines and pulses. Clocks are SH-2 clocks.

use crate::idle::{Seen, place};
use crate::pwm::Pwm;
use crate::video::{FRAME_SIZE, NEAR, Video};
use crate::{Bios, SDRAM_SIZE};
use genesis::{Cart, LINE_CLOCKS};
use serde::{Deserialize, Serialize};
use sh2::Size;
use std::collections::VecDeque;

/// Interrupt sources as the bits of the mask register, and the reset button's above them.
const PWM: u8 = 1;
const CMD: u8 = 2;
const H: u8 = 4;
const V: u8 = 8;
const VRES: u8 = 16;
/// Their levels, the most urgent first (fact X14).
const LEVELS: [(u8, u8); 5] = [(VRES, 14), (V, 12), (H, 10), (CMD, 8), (PWM, 6)];

/// Master clocks from the start of a line of the console's video chip to what happens in it, in order (facts X31, X32). The
/// horizontal blank before a line begins 80 clocks before the line does, so the line is counted from there.
const BLANK_LEAD: u64 = 80;
const PALETTE_OPENS: u64 = 24;
const VBLANK: u64 = 224;
const LATCH: u64 = 668;
const DISPLAY: u64 = 860;

/// Clocks of a bus access: the shortest bus cycle of two and the waits (fact X34).
const BOOT_ROM: u64 = 3;
const SYSTEM_REGISTER: u64 = 3;
const VIDEO_ACCESS: u64 = 7;
const CART: u64 = 8;
const SDRAM_READ: u64 = 12;
const SDRAM_WRITE: u64 = 2;

/// Words the queue from the 68000 holds, in two halves (fact X16).
const QUEUE: usize = 8;
const HALF: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    M68k,
    Sh2(usize),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum LineEvent {
    Blank,
    PaletteOpens,
    VBlank,
    Latch,
    Display,
}

/// Where a register of the 68000's side is on the SH-2s': the system registers have the same places, the video part follows
/// them more closely there.
fn sh2_offset(addr: u32) -> u32 {
    match addr - 0xA1_5100 {
        o @ 0..0x40 => o,
        o @ 0x80..0x90 => o + 0x80,
        o @ 0x100..0x300 => o + 0x100,
        // nothing there on either side
        _ => 0x40,
    }
}

/// Whether the 68000 shares the address with the SH-2s.
pub fn shared(addr: u32) -> bool {
    (0xA1_5100..0xA1_5400).contains(&addr) || (0x84_0000..0x88_0000).contains(&addr)
}

/// The parts that never change stay out of a saved state.
#[derive(Clone, Serialize, Deserialize)]
pub struct Hardware {
    #[serde(skip, default = "no_bios")]
    pub bios: Bios,
    #[serde(skip)]
    exact: bool,
    pal: bool,
    pub sdram: Vec<u8>,
    pub video: Video,
    pub pwm: Pwm,
    /// The H interrupt vector, which programs may change (fact X5).
    hint_vector: [u16; 2],

    /// The access right to the video side: set for the SH-2s.
    fm: bool,
    aden: bool,
    /// The SH-2s are out of reset.
    res: bool,
    bank: u8,
    cart_mode: u8,
    comm: [u16; 8],
    standby: u16,

    /// ROM to VRAM DMA: the 68000 has the cartridge for itself.
    rv: bool,
    /// The queue takes the 68000's words.
    capture: bool,
    source: [u16; 2],
    destination: [u16; 2],
    length: u16,
    queue: VecDeque<u16>,
    /// Words of complete halves that the DMA may take.
    ready: u8,

    mask: [u8; 2],
    pending: [u8; 2],
    /// What `find_level` gives, for every instruction to ask.
    level: [u8; 2],
    /// H interrupts in the vertical blank as well.
    hen: bool,
    h_interval: u8,
    h_counter: u8,
    h_reload: bool,
    pwm_dma: [bool; 2],

    line: u32,
    /// The start of the blank before the line, in master clocks.
    line_base: u64,
    line_event: LineEvent,

    /// The last access of the shared bus.
    bus: (u64, u64),
    /// The place the running processor changed that the parked other one may look at, and when.
    pub changed: Option<(u32, u64)>,
    pub other_parked: bool,
    /// How much a parked processor's loop slows the running one (`Wait::load`), and the part of a clock left over.
    pub load: (u64, u64),
    load_rest: u64,
    /// The SH-2 waits for a cartridge the 68000 has taken.
    pub stalled: [bool; 2],
    pub start_cpus: bool,
    pub limit: u64,
    /// 68000 cycles its last access waited.
    pub wait_68k: u64,
    /// The register writes of all three processors, in master clocks.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub write_log: write_log::ClockLog,
}

fn no_bios() -> Bios {
    Bios {
        m68k: Vec::new(),
        master: Vec::new(),
        slave: Vec::new(),
    }
}

fn lines(pal: bool) -> u32 {
    if pal { 313 } else { 262 }
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

impl Hardware {
    pub fn new(bios: Bios, pal: bool, exact: bool) -> Self {
        Self {
            hint_vector: [word(&bios.m68k, 0x70), word(&bios.m68k, 0x72)],
            bios,
            exact,
            pal,
            sdram: vec![0; SDRAM_SIZE],
            video: Video::new(pal),
            pwm: Pwm::new(),
            fm: false,
            aden: false,
            res: false,
            bank: 0,
            cart_mode: 0,
            comm: [0; 8],
            standby: 0,
            rv: false,
            capture: false,
            source: [0; 2],
            destination: [0; 2],
            length: 0,
            queue: VecDeque::new(),
            ready: 0,
            mask: [0; 2],
            pending: [0; 2],
            level: [0; 2],
            hen: false,
            h_interval: 0,
            h_counter: 0,
            h_reload: false,
            pwm_dma: [false; 2],
            line: 0,
            line_base: 0,
            line_event: LineEvent::PaletteOpens,
            bus: (0, 0),
            changed: None,
            other_parked: false,
            load: (0, 1),
            load_rest: 0,
            stalled: [false; 2],
            start_cpus: false,
            limit: 0,
            wait_68k: 0,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
        }
    }

    /// The console's reset: the 32X starts again, its clocks go on.
    pub fn reset(&mut self, now: u64) {
        let mut new = Self::new(self.bios.clone(), self.pal, self.exact);
        new.pwm.run_to(now);
        (new.line, new.line_base, new.line_event) = (self.line, self.line_base, self.line_event);
        new.video.in_vblank = self.video.in_vblank;
        new.video.in_hblank = self.video.in_hblank;
        new.video.palette_open = self.video.palette_open;
        new.limit = self.limit;
        #[cfg(feature = "debug")]
        {
            new.write_log = std::mem::take(&mut self.write_log);
        }
        *self = new;
    }

    pub fn is_consistent(&self, now: u64) -> bool {
        self.sdram.len() == SDRAM_SIZE
            && now < 1 << 60
            && self.video.is_consistent(now)
            && self.pwm.is_consistent(now)
            && self.bus.0.max(self.bus.1) < now + NEAR
            && self.limit < now + NEAR
            && self.wait_68k < NEAR
            && self.changed.is_none_or(|c| c.1 < now + NEAR)
            && self.load.0.max(self.load.1).max(self.load_rest) < 1 << 40
            && self.queue.len() <= QUEUE
            && usize::from(self.ready) <= self.queue.len()
            && self.bank < 4
            && self.line < lines(self.pal)
            && self.line_base < u64::MAX / 8
            && self.load.1 > 0
            && [0, 1].map(|i| self.find_level(i)) == self.level
            && self.next_event().saturating_add(LINE_CLOCKS) >= now
    }

    /// Takes over from the running machine what a state does not hold.
    pub fn take_fixed_parts(&mut self, of: &Self) -> Result<(), String> {
        if self.pal != of.pal {
            return Err("the state was saved for another region".to_string());
        }
        self.bios = of.bios.clone();
        self.exact = of.exact;
        #[cfg(feature = "debug")]
        {
            self.write_log = of.write_log.clone();
        }
        Ok(())
    }

    pub fn enabled(&self) -> bool {
        self.aden
    }

    pub fn running(&self) -> bool {
        self.res
    }

    // ---- lines and pulses ----

    fn line_event_at(&self) -> u64 {
        let offset = match self.line_event {
            LineEvent::Blank => 0,
            LineEvent::PaletteOpens => PALETTE_OPENS,
            LineEvent::VBlank => VBLANK,
            LineEvent::Latch => LATCH,
            LineEvent::Display => DISPLAY,
        };
        ((self.line_base + offset).saturating_sub(BLANK_LEAD) * 3).div_ceil(7)
    }

    pub fn next_event(&self) -> u64 {
        let line = self.line_event_at();
        self.pwm.next_event().map_or(line, |p| p.min(line))
    }

    /// Does what is due at `next_event`.
    pub fn event(&mut self) {
        let line = self.line_event_at();
        if let Some(t) = self.pwm.next_event()
            && t <= line
        {
            if self.pwm.cycle_starts(t) {
                self.raise(PWM);
                if self.pwm.asks_for_dma() {
                    self.pwm_dma = [true; 2];
                }
            }
            return;
        }
        let shown = self.line < self.video.active_lines();
        self.line_event = match self.line_event {
            LineEvent::Blank => {
                self.video.in_hblank = true;
                if !self.video.in_vblank || self.hen {
                    if self.h_counter == 0 {
                        self.h_reload = true;
                        self.raise(H);
                    } else {
                        self.h_counter -= 1;
                    }
                }
                LineEvent::PaletteOpens
            }
            LineEvent::PaletteOpens => {
                self.video.palette_open = true;
                self.video.refresh(line);
                LineEvent::VBlank
            }
            LineEvent::VBlank => {
                if self.line == 0 {
                    self.video.in_vblank = false;
                } else if self.line == self.video.active_lines() {
                    self.video.finish_picture();
                    self.video.start_vblank();
                    self.raise(V);
                }
                LineEvent::Latch
            }
            LineEvent::Latch => {
                self.video.latch();
                LineEvent::Display
            }
            LineEvent::Display => {
                self.video.in_hblank = false;
                self.video.palette_open = false;
                if self.h_reload || self.video.in_vblank && !self.hen {
                    self.h_counter = self.h_interval;
                    self.h_reload = false;
                }
                if shown {
                    self.video.draw_line(self.line as usize);
                }
                self.line = (self.line + 1) % lines(self.pal);
                self.line_base += LINE_CLOCKS;
                LineEvent::Blank
            }
        };
    }

    /// An interrupt for the processors that let it in; one that is masked is lost (fact X15).
    fn raise(&mut self, source: u8) {
        for (p, m) in self.pending.iter_mut().zip(self.mask) {
            *p |= source & m;
        }
        self.set_levels();
    }

    fn find_level(&self, cpu: usize) -> u8 {
        let active = self.pending[cpu] & (self.mask[cpu] | VRES);
        if active == 0 {
            return 0;
        }
        LEVELS
            .iter()
            .find(|(source, _)| active & source != 0)
            .map_or(0, |&(_, level)| level)
    }

    /// The interrupt level a processor sees. Everything that changes `pending` or `mask` calls `set_levels`.
    pub fn level(&self, cpu: usize) -> u8 {
        self.level[cpu]
    }

    fn set_levels(&mut self) {
        self.level = [self.find_level(0), self.find_level(1)];
    }

    // ---- the queue from the 68000 ----

    fn queue_word(&mut self, value: u16) {
        if !self.capture || self.queue.len() == QUEUE {
            return;
        }
        self.queue.push_back(value);
        self.length = self.length.wrapping_sub(1);
        if self.queue.len() - usize::from(self.ready) == HALF {
            self.ready += HALF as u8;
        }
        if self.length == 0 {
            self.capture = false;
        }
    }

    fn unqueue_word(&mut self) -> u16 {
        self.ready = self.ready.saturating_sub(1);
        self.queue.pop_front().unwrap_or(0)
    }

    // ---- registers ----

    /// A register of the system or video part, `offset` from $20004000 (`sh2_offset` for the 68000's). The queue is read without taking a word.
    pub fn peek_register(&self, side: Side, offset: u32, now: u64) -> Option<u16> {
        let sh2 = match side {
            Side::Sh2(cpu) => Some(cpu),
            Side::M68k => None,
        };
        Some(match offset {
            // the access right does not matter for reading them (fact X21)
            0x100..0x110 => return self.video.read_register(offset & 0xF, now),
            0x200..0x400 => {
                if self.fm != sh2.is_some() {
                    return Some(0);
                }
                self.video.palette[(offset >> 1 & 0xFF) as usize]
            }
            0x00 => match sh2 {
                None => {
                    u16::from(self.fm) << 15
                        | 0x80
                        | u16::from(self.res) << 1
                        | u16::from(self.aden)
                }
                Some(cpu) => {
                    u16::from(self.fm) << 15
                        | u16::from(self.aden) << 9
                        | u16::from(self.hen) << 7
                        | u16::from(self.mask[cpu])
                }
            },
            0x02 => match sh2 {
                None => u16::from(self.pending[0] & CMD != 0) | u16::from(self.pending[1] & CMD),
                Some(_) => self.standby,
            },
            0x04 => match sh2 {
                None => self.bank.into(),
                Some(_) => self.h_interval.into(),
            },
            0x06 => {
                let full = u16::from(self.queue.len() == QUEUE);
                let control = u16::from(self.capture) << 2 | u16::from(self.rv);
                match sh2 {
                    None => full << 7 | control,
                    Some(_) => full << 15 | u16::from(self.queue.is_empty()) << 14 | control,
                }
            }
            0x08 => self.source[0],
            0x0A => self.source[1],
            0x0C => self.destination[0],
            0x0E => self.destination[1],
            0x10 => self.length,
            0x12 => match sh2 {
                None => 0xFFFF,
                Some(_) => self.queue.front().copied().unwrap_or(0),
            },
            0x1A if sh2.is_none() => self.cart_mode.into(),
            0x14..0x20 | 0x3A..0x40 => 0,
            0x20..0x30 => self.comm[(offset >> 1 & 7) as usize],
            0x30..0x3A => self.pwm.read(offset & 0xF),
            // nothing there (fact X12)
            0x40..0x200 => 0,
            _ => return None,
        })
    }

    /// Writes the bits of `mask` of a register that both sides have; `false` outside the registers.
    fn write_shared(&mut self, side: Side, offset: u32, value: u16, mask: u16, now: u64) -> bool {
        let sh2 = side != Side::M68k;
        match offset {
            0x100..0x110 => {
                return self.fm != sh2 || self.video.write_register(offset & 0xF, value, mask, now);
            }
            0x200..0x400 => {
                if self.fm == sh2 {
                    let c = &mut self.video.palette[(offset >> 1 & 0xFF) as usize];
                    *c = *c & !mask | value & mask;
                }
            }
            0x20..0x30 => {
                let c = &mut self.comm[(offset >> 1 & 7) as usize];
                *c = *c & !mask | value & mask;
            }
            0x30..0x3A => {
                self.pwm.write(offset & 0xF, value, mask, sh2, now);
                if let Side::Sh2(cpu) = side
                    && offset >= 0x34
                {
                    self.pwm_dma[cpu] = false;
                }
            }
            0x3A..0x100 | 0x110..0x200 => {}
            _ => return false,
        }
        true
    }

    /// A register's offset, the address it was written at and the bits written.
    #[cfg(feature = "debug")]
    fn log_write(&mut self, offset: u32, addr: u32, value: u16, mask: u16, now: u64) {
        let chip = match offset {
            0x30..0x3A => 2,
            0x100..0x110 | 0x200..0x400 => 1,
            _ => 0,
        };
        // a byte of the low half has the odd address
        let (addr, value) = match mask {
            0xFF00 => (addr, value >> 8),
            0x00FF => (addr | 1, value & 0xFF),
            _ => (addr, value),
        };
        let chip = (genesis::LOG_CHIPS.len() + chip) as u8;
        // 7 master clocks are 3 of these
        self.write_log.push(chip, now * 7 / 3, addr, value.into());
    }

    fn write_register_68k(&mut self, offset: u32, value: u16, mask: u16, now: u64) -> bool {
        let low = mask & 0xFF != 0;
        let put = |old: u16| old & !mask | value & mask;
        match offset {
            0x00 => {
                if mask & 0x8000 != 0 {
                    self.fm = value & 0x8000 != 0;
                }
                if low {
                    self.aden = value & 1 != 0;
                    let res = value & 2 != 0;
                    self.start_cpus |= res && !self.res;
                    self.res = res;
                }
            }
            0x02 => {
                if low {
                    for (cpu, p) in self.pending.iter_mut().enumerate() {
                        *p = *p & !CMD | if value >> cpu & 1 != 0 { CMD } else { 0 };
                    }
                    self.set_levels();
                }
            }
            0x04 => {
                if low {
                    self.bank = (value & 3) as u8;
                }
            }
            0x06 => {
                if low {
                    self.rv = value & 1 != 0;
                    if !self.rv {
                        self.stalled = [false; 2];
                    }
                    let capture = value & 4 != 0;
                    if !capture {
                        self.queue.clear();
                        self.ready = 0;
                    }
                    self.capture = capture;
                }
            }
            0x08 => self.source[0] = put(self.source[0]) & 0xFF,
            0x0A => self.source[1] = put(self.source[1]) & !1,
            0x0C => self.destination[0] = put(self.destination[0]) & 0xFF,
            0x0E => self.destination[1] = put(self.destination[1]),
            0x10 => self.length = put(self.length) & !3,
            0x12 => self.queue_word(value),
            0x1A => {
                if low {
                    self.cart_mode = (value & 1) as u8;
                }
            }
            0x14..0x20 => {}
            _ => return self.write_shared(Side::M68k, offset, value, mask, now),
        }
        true
    }

    fn write_register_sh2(&mut self, cpu: usize, offset: u32, value: u16, mask: u16, now: u64) {
        let clear = match offset {
            0x00 => {
                if mask & 0x8000 != 0 {
                    self.fm = value & 0x8000 != 0;
                }
                if mask & 0xFF != 0 {
                    self.hen = value & 0x80 != 0;
                    self.mask[cpu] = (value & 0xF) as u8;
                    self.set_levels();
                }
                return;
            }
            0x02 => {
                self.standby = self.standby & !mask | value & mask;
                return;
            }
            0x04 => {
                if mask & 0xFF != 0 {
                    self.h_interval = (value & 0xFF) as u8;
                }
                return;
            }
            // the 68000's
            0x06..0x14 => return,
            0x14 => VRES,
            0x16 => V,
            0x18 => H,
            0x1A => CMD,
            0x1C => PWM,
            0x1E => 0,
            _ => {
                self.write_shared(Side::Sh2(cpu), offset, value, mask, now);
                return;
            }
        };
        self.pending[cpu] &= !clear;
        self.set_levels();
    }

    // ---- the 68000's map ----

    /// The address in the cartridge behind an address of the 68000, where the 32X shows it.
    fn cart_address(&self, addr: u32) -> Option<u32> {
        match addr {
            0x100..0x40_0000 => Some(addr),
            0x88_0000..0x90_0000 => Some(addr - 0x88_0000),
            0x90_0000..0xA0_0000 => Some((addr - 0x90_0000) | (u32::from(self.bank) << 20)),
            _ => None,
        }
    }

    /// A word of memory as the 68000 sees it, no side effects; `None` for registers.
    pub fn memory_68k(&self, addr: u32, cart: &Cart) -> Option<u16> {
        if let Some(a) = self.cart_address(addr) {
            return Some(u16::from_be_bytes([cart.read(a), cart.read(a | 1)]));
        }
        Some(match addr {
            0x70 | 0x72 => self.hint_vector[(addr >> 1 & 1) as usize],
            0..0x100 => word(&self.bios.m68k, addr as usize),
            0x84_0000..0x88_0000 if self.fm => 0,
            0x84_0000..0x88_0000 => self.video.read_frame(addr),
            0xA1_30EC => 0x4D41,
            0xA1_30EE => 0x5253,
            _ => return None,
        })
    }

    /// What the debugger sees there; `None` for a register that does not exist.
    pub fn peek_68k(&self, addr: u32, cart: &Cart, now: u64) -> Option<u16> {
        self.memory_68k(addr, cart)
            .or_else(|| self.peek_register(Side::M68k, sh2_offset(addr), now))
    }

    pub fn read_68k(&mut self, addr: u32, cart: &Cart, now: u64) -> Option<u16> {
        if let Some(w) = self.memory_68k(addr, cart) {
            if (0x84_0000..0x88_0000).contains(&addr) {
                self.wait_68k = 2;
            }
            return Some(w);
        }
        if addr >= 0xA1_5180 {
            self.wait_68k = 2;
        }
        self.peek_register(Side::M68k, sh2_offset(addr), now)
    }

    pub fn write_68k(
        &mut self,
        addr: u32,
        value: u16,
        mask: u16,
        cart: &mut Cart,
        now: u64,
    ) -> bool {
        if let Some(a) = self.cart_address(addr) {
            write_cart(cart, a, value, mask);
            return true;
        }
        match addr {
            0x70 | 0x72 => {
                let v = &mut self.hint_vector[(addr >> 1 & 1) as usize];
                *v = *v & !mask | value & mask;
            }
            0..0x40_0000 | 0xA1_30EC | 0xA1_30EE => {}
            0x84_0000..0x88_0000 => {
                if !self.fm {
                    self.video.write_frame(addr & 0x3_FFFF, value, mask);
                }
            }
            0xA1_5100..0xA1_5400 => {
                if addr >= 0xA1_5200 {
                    self.wait_68k = 3;
                }
                #[cfg(feature = "debug")]
                self.log_write(sh2_offset(addr), addr, value, mask, now);
                return self.write_register_68k(sh2_offset(addr), value, mask, now);
            }
            _ => return false,
        }
        true
    }

    // ---- the SH-2s' map ----

    /// The clocks at which an access that asks for the bus at `now` and holds it `length` begins and ends.
    fn take_bus(&mut self, now: u64, length: u64, seen: &mut Seen) -> u64 {
        if !self.exact {
            return now + length;
        }
        seen.bus(length);
        // the other processor has it
        let mut start = if (self.bus.0..self.bus.1).contains(&now) {
            self.bus.1
        } else {
            now
        };
        if self.other_parked {
            self.load_rest += self.load.0;
            start += self.load_rest / self.load.1;
            self.load_rest %= self.load.1;
        }
        self.bus = (start, start + length);
        start + length
    }

    /// The master clock at which the blank before the next line opens the palette.
    fn palette_wait(&self, now: u64) -> u64 {
        if self.video.palette_free() {
            return now;
        }
        let next = (self.line_base + PALETTE_OPENS).saturating_sub(BLANK_LEAD) * 3 / 7;
        now.max(next)
    }

    pub fn peek_sh2(&self, cpu: usize, addr: u32, cart: &Cart) -> u8 {
        let addr = decode(addr);
        let a = addr as usize;
        match addr {
            0..0x4000 => {
                let rom = self.boot_rom(cpu);
                rom[a % rom.len()]
            }
            0x4000..0x4400 => self
                .peek_register(Side::Sh2(cpu), addr & 0x3FE, self.limit)
                .map_or(0xFF, |w| w.to_be_bytes()[a & 1]),
            0x0200_0000..0x0240_0000 => cart.read(addr & 0x3F_FFFF),
            0x0400_0000..0x0404_0000 => self.video.read_frame(addr & 0x1_FFFE).to_be_bytes()[a & 1],
            0x0600_0000..0x0604_0000 => self.sdram[a & (SDRAM_SIZE - 1)],
            _ => 0,
        }
    }

    pub fn poke(&mut self, addr: u32, value: u8) -> bool {
        match decode(addr) {
            0x0600_0000..0x0604_0000 => self.sdram[addr as usize & (SDRAM_SIZE - 1)] = value,
            0x0400_0000..0x0404_0000 => {
                self.video
                    .poke_frame(addr as usize & (FRAME_SIZE - 1), value);
            }
            _ => return false,
        }
        true
    }

    fn boot_rom(&self, cpu: usize) -> &[u8] {
        if cpu == 0 {
            &self.bios.master
        } else {
            &self.bios.slave
        }
    }

    pub fn fields(&self) -> Vec<(&'static str, u64)> {
        let mut f = vec![
            ("fm", u64::from(self.fm)),
            ("aden", self.aden.into()),
            ("res", self.res.into()),
            ("bank", self.bank.into()),
            ("rv", self.rv.into()),
            ("capture", self.capture.into()),
            ("length", self.length.into()),
            ("queued", self.queue.len() as u64),
            ("mask_master", self.mask[0].into()),
            ("mask_slave", self.mask[1].into()),
            ("pending_master", self.pending[0].into()),
            ("pending_slave", self.pending[1].into()),
            ("h_interval", self.h_interval.into()),
            ("line", self.line.into()),
        ];
        const COMM: [&str; 8] = [
            "comm0", "comm2", "comm4", "comm6", "comm8", "comm10", "comm12", "comm14",
        ];
        f.extend(COMM.into_iter().zip(self.comm.map(u64::from)));
        f
    }
}

fn write_cart(cart: &mut Cart, addr: u32, value: u16, mask: u16) {
    if mask == 0xFFFF && cart.write_word(addr, value) {
        return;
    }
    let [high, low] = value.to_be_bytes();
    if mask & 0xFF00 != 0 {
        cart.write(addr, high);
    }
    if mask & 0xFF != 0 {
        cart.write(addr | 1, low);
    }
}

/// The bus of one SH-2.
pub struct Port<'a> {
    pub hw: &'a mut Hardware,
    pub cart: &'a mut Cart,
    pub cpu: usize,
    /// What the processor reads, for `idle`.
    pub seen: &'a mut Seen,
}

impl Port<'_> {
    /// This processor changes something the other may wait for.
    #[inline]
    fn change(&mut self, addr: u32, now: u64) {
        if self.hw.other_parked && self.hw.changed.is_none() {
            self.hw.changed = Some((place(addr), now));
        }
    }

    /// Reads a word from anything but the memories.
    fn read_word(&mut self, addr: u32, now: u64) -> u16 {
        let hw = &mut *self.hw;
        let offset = addr & 0x3FE;
        if offset == 0x12 {
            self.change(addr, now);
            return self.hw.unqueue_word();
        }
        if offset == 0x10A && hw.video.frame_busy(now) {
            self.seen.passing();
        }
        hw.peek_register(Side::Sh2(self.cpu), offset, now)
            .unwrap_or(0)
    }

    /// The clock at which `words` accesses to the register or palette at `addr` are over.
    fn register_time(&mut self, addr: u32, words: u64, now: u64) -> u64 {
        match addr & 0x3FF {
            0..0x100 => self.hw.take_bus(now, SYSTEM_REGISTER * words, self.seen),
            0x100..0x200 => self.hw.take_bus(now, VIDEO_ACCESS * words, self.seen),
            _ => {
                let free = self.hw.palette_wait(now);
                self.hw.take_bus(free, VIDEO_ACCESS * words, self.seen)
            }
        }
    }

    fn cart_time(&mut self, words: u64, now: u64) -> u64 {
        if self.hw.rv {
            // the access is over when the 68000 gives the cartridge back
            self.hw.stalled[self.cpu] = true;
            return self.hw.limit.max(now + 1);
        }
        self.hw.take_bus(now, CART * words, self.seen)
    }
}

fn words(size: Size) -> u64 {
    if size == Size::Long { 2 } else { 1 }
}

/// The value of `size` at `addr` of a memory whose length is a power of two.
fn fetch(data: &[u8], addr: u32, size: Size) -> u32 {
    let at = addr as usize & (data.len() - 1);
    match size {
        Size::Byte => data[at].into(),
        Size::Word => word(data, at).into(),
        Size::Long => u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]),
    }
}

/// The first copy of what answers at `addr`: the memories repeat in their areas (fact X11).
fn decode(addr: u32) -> u32 {
    match addr >> 25 {
        1 => addr & 0x023F_FFFF,
        2 => addr & 0x0403_FFFF,
        3 => addr & 0x0603_FFFF,
        _ => addr,
    }
}

impl sh2::Bus for Port<'_> {
    fn read(&mut self, addr: u32, size: Size, now: u64) -> (u32, u64) {
        let addr = decode(addr);
        self.seen.read(addr);
        let n = words(size);
        match addr {
            0x0600_0000..0x0604_0000 => (
                fetch(&self.hw.sdram, addr, size),
                self.hw.take_bus(now, SDRAM_READ, self.seen),
            ),
            0x0200_0000..0x0240_0000 => {
                let v = (0..size.bytes()).fold(0, |v, i| {
                    v << 8 | u32::from(self.cart.read((addr & 0x3F_FFFF) + i))
                });
                (v, self.cart_time(n, now))
            }
            0x0400_0000..0x0404_0000 => {
                let start = self.hw.video.frame_free_at(now);
                let end = self.hw.take_bus(start, VIDEO_ACCESS * n, self.seen);
                if !self.hw.fm {
                    return (0, end);
                }
                let w = |a: u32| u32::from(self.hw.video.read_frame(a));
                let v = match size {
                    Size::Byte => w(addr) >> (8 * (!addr & 1)) & 0xFF,
                    Size::Word => w(addr),
                    Size::Long => w(addr) << 16 | w(addr + 2),
                };
                (v, end)
            }
            0..0x4000 => (
                fetch(self.hw.boot_rom(self.cpu), addr, size),
                self.hw.take_bus(now, BOOT_ROM * n, self.seen),
            ),
            0x4000..0x4400 => {
                let end = self.register_time(addr, n, now);
                let v = match size {
                    Size::Byte => {
                        u32::from(self.read_word(addr & !1, now)) >> (8 * (!addr & 1)) & 0xFF
                    }
                    Size::Word => self.read_word(addr, now).into(),
                    Size::Long => {
                        u32::from(self.read_word(addr, now)) << 16
                            | u32::from(self.read_word(addr + 2, now))
                    }
                };
                (v, end)
            }
            // nothing answers (fact X12)
            _ => (0, now + 2),
        }
    }

    fn write(&mut self, addr: u32, size: Size, value: u32, now: u64) -> u64 {
        let addr = decode(addr);
        self.change(addr, now);
        let n = words(size);
        // each word with the bits written and its address
        let parts = match size {
            Size::Byte => {
                let v = (value & 0xFF) as u16;
                let mask = if addr & 1 == 0 { 0xFF00 } else { 0x00FF };
                [Some((addr & !1, v << 8 | v, mask)), None]
            }
            Size::Word => [Some((addr, value as u16, 0xFFFF)), None],
            Size::Long => [
                Some((addr, (value >> 16) as u16, 0xFFFF)),
                Some((addr + 2, value as u16, 0xFFFF)),
            ],
        };
        match addr {
            0x0600_0000..0x0604_0000 => {
                let at = addr as usize & (SDRAM_SIZE - 1);
                let bytes = size.bytes() as usize;
                self.hw.sdram[at..at + bytes].copy_from_slice(&value.to_be_bytes()[4 - bytes..]);
                self.hw.take_bus(now, SDRAM_WRITE * n, self.seen)
            }
            0x0400_0000..0x0404_0000 => {
                let start = self.hw.video.frame_free_at(now);
                let mut end = start;
                for (a, v, mask) in parts.into_iter().flatten() {
                    if self.hw.fm {
                        self.hw.video.write_frame(a & 0x3_FFFF, v, mask);
                    }
                    end = self.hw.video.queue_write(end);
                }
                self.hw.take_bus(start, end - start, self.seen)
            }
            0x4000..0x4400 => {
                let end = self.register_time(addr, n, now);
                for (a, v, mask) in parts.into_iter().flatten() {
                    #[cfg(feature = "debug")]
                    self.hw.log_write(a & 0x3FE, a, v, mask, now);
                    self.hw
                        .write_register_sh2(self.cpu, a & 0x3FE, v, mask, now);
                }
                end
            }
            0x0200_0000..0x0240_0000 => {
                for (a, v, mask) in parts.into_iter().flatten() {
                    write_cart(self.cart, a & 0x3F_FFFF, v, mask);
                }
                self.cart_time(n, now)
            }
            // the boot ROM takes no notice
            0..0x4000 => now + BOOT_ROM,
            _ => now + 2,
        }
    }

    fn read_line(&mut self, addr: u32, now: u64) -> ([u32; 4], u64) {
        let addr = decode(addr);
        if let 0x0600_0000..0x0604_0000 = addr {
            self.seen.read(addr);
            let at = addr as usize & (SDRAM_SIZE - 16);
            let mut line = [0; 4];
            for (v, b) in line
                .iter_mut()
                .zip(self.hw.sdram[at..at + 16].as_chunks().0)
            {
                *v = u32::from_be_bytes(*b);
            }
            return (line, self.hw.take_bus(now, SDRAM_READ, self.seen));
        }
        let mut line = [0; 4];
        let mut t = now;
        for (a, v) in (addr & !15..).step_by(4).zip(&mut line) {
            (*v, t) = self.read(a, Size::Long, t);
        }
        (line, t)
    }

    fn irl(&mut self) -> u8 {
        self.hw.level(self.cpu)
    }

    /// Interrupts come from the lines, the pulses and the 68000: not before the limit.
    fn alone_until(&mut self) -> u64 {
        self.hw.limit
    }

    /// The other processor stopped waiting: it is behind now.
    fn yields(&mut self) -> bool {
        self.hw.changed.is_some()
    }

    fn dreq(&mut self, channel: usize, _now: u64) -> bool {
        match channel {
            0 => self.hw.ready > 0,
            _ => self.hw.pwm_dma[self.cpu],
        }
    }
}
