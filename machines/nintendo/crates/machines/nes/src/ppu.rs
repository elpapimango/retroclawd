//! The 2C02 picture processor, one dot at a time (341 dots by 262 lines, NTSC). Written from the nesdev wiki's description of
//! the registers, the `v`/`t`/`x`/`w` scroll registers, the background fetch pattern and the sprite rules.

use crate::cart::{Cart, Fetch};
use serde::{Deserialize, Serialize};

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 240;
const READ_CANCEL_WINDOW: u64 = 2;
const WRITE_CANCEL_WINDOW: u64 = 2;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Sprite {
    x: u8,
    attr: u8,
    lo: u8,
    hi: u8,
    zero: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Ppu {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub hidden_layers: u32,
    // registers
    ctrl: u8,
    mask: u8,
    status: u8,
    oam_addr: u8,
    v: u16,
    t: u16,
    fine_x: u8,
    w: bool,
    read_buffer: u8,
    open_bus: u8,
    #[serde(with = "crate::state::bytes")]
    pub oam: [u8; 256],
    #[serde(with = "crate::state::bytes")]
    pub vram: [u8; 4096],
    pub palette: [u8; 32],
    // position
    pub scanline: u16,
    pub dot: u16,
    pub odd_frame: bool,
    pub dots: u64,
    // background pipeline
    next_tile: u8,
    next_attr: u8,
    next_lo: u8,
    next_hi: u8,
    shift_lo: u16,
    shift_hi: u16,
    attr_lo: u16,
    attr_hi: u16,
    // sprites for the line being drawn
    sprites: [Sprite; 8],
    sprite_count: usize,
    // nmi
    nmi_prev: bool,
    pub nmi_edge: bool,
    /// PPU dot count at which the NMI line last rose, and whether a late $2002 read or $2000 write took it back.
    nmi_edge_dots: Option<u64>,
    pub cancel_nmi: bool,
    /// The new NMI-enable bit of a $2000 write and the dots left before the NMI logic sees it.
    pending_enable: Option<(bool, u8)>,
    nmi_enable: bool,
    suppress_vbl: bool,
    /// Palette index (low 6 bits) and emphasis bits (bits 6-8) of every pixel of the frame in progress.
    pub frame: Vec<u16>,
    pub frame_done: bool,
    /// The PAL chip (2C07): 312 lines, no short odd frame, a black border, red and green emphasis swapped. Set from the
    /// machine, not from a saved state.
    #[serde(skip)]
    pub(crate) pal: bool,
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    /// Whether a debugger keeps this layer out of the picture.
    #[inline]
    fn hides(&self, layer: u32) -> bool {
        #[cfg(feature = "debug")]
        return self.hidden_layers >> layer & 1 != 0;
        #[cfg(not(feature = "debug"))]
        {
            let _ = layer;
            false
        }
    }

    /// The registers and the beam, for the debugger's dumps (palette and OAM are memory spaces).
    pub(crate) fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("ctrl", self.ctrl.into()),
            ("mask", self.mask.into()),
            ("status", self.status.into()),
            ("oam_addr", self.oam_addr.into()),
            ("v", self.v.into()),
            ("t", self.t.into()),
            ("fine_x", self.fine_x.into()),
            ("w", self.w.into()),
            ("scanline", self.scanline.into()),
            ("dot", self.dot.into()),
        ]
    }

    /// Whether the fields a saved state sets are inside what the picture code indexes with.
    pub fn check_state(&self) -> Result<(), String> {
        if self.scanline > self.last_line() || self.dot > 340 {
            return Err("the picture position is out of range".to_string());
        }
        if self.sprite_count > self.sprites.len() {
            return Err("more sprites than a line holds".to_string());
        }
        if self.frame.len() != WIDTH * HEIGHT {
            return Err("the picture has the wrong size".to_string());
        }
        Ok(())
    }

    /// The pre-render line: the last of the frame.
    pub fn last_line(&self) -> u16 {
        if self.pal { 311 } else { 261 }
    }

    pub fn new_tv(tv: crate::Tv) -> Ppu {
        let mut p = Ppu::new();
        p.pal = tv == crate::Tv::Pal;
        p.scanline = p.last_line();
        p
    }

    pub fn new() -> Ppu {
        Ppu {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            pal: false,
            ctrl: 0,
            mask: 0,
            status: 0xA0,
            oam_addr: 0,
            v: 0,
            t: 0,
            fine_x: 0,
            w: false,
            read_buffer: 0,
            open_bus: 0,
            oam: [0; 256],
            vram: [0; 4096],
            palette: [
                0x09, 0x01, 0x00, 0x01, 0x00, 0x02, 0x02, 0x0D, 0x08, 0x10, 0x08, 0x24, 0x00, 0x00,
                0x04, 0x2C, 0x09, 0x01, 0x34, 0x03, 0x00, 0x04, 0x00, 0x14, 0x08, 0x3A, 0x00, 0x02,
                0x00, 0x20, 0x2C, 0x08,
            ],
            scanline: 261,
            dot: 0,
            odd_frame: false,
            dots: 0,
            next_tile: 0,
            next_attr: 0,
            next_lo: 0,
            next_hi: 0,
            shift_lo: 0,
            shift_hi: 0,
            attr_lo: 0,
            attr_hi: 0,
            sprites: [Sprite::default(); 8],
            sprite_count: 0,
            nmi_prev: false,
            nmi_edge: false,
            nmi_edge_dots: None,
            cancel_nmi: false,
            pending_enable: None,
            nmi_enable: false,
            suppress_vbl: false,
            frame: vec![0; WIDTH * HEIGHT],
            frame_done: false,
        }
    }

    pub fn reset(&mut self) {
        self.ctrl = 0;
        self.mask = 0;
        self.w = false;
        self.read_buffer = 0;
        self.odd_frame = false;
        self.nmi_prev = false;
    }

    fn rendering(&self) -> bool {
        self.mask & 0x18 != 0
    }
    fn tall(&self) -> bool {
        self.ctrl & 0x20 != 0
    }
    pub fn ctrl(&self) -> u8 {
        self.ctrl
    }
    pub fn mask(&self) -> u8 {
        self.mask
    }
    pub fn v(&self) -> u16 {
        self.v
    }
    pub fn t(&self) -> u16 {
        self.t
    }

    fn cancel_if_recent(&mut self, window: u64) {
        if self
            .nmi_edge_dots
            .is_some_and(|d| self.dots.wrapping_sub(d) <= window)
        {
            self.cancel_nmi = true;
        }
    }

    fn update_nmi(&mut self) {
        let now = self.status & 0x80 != 0 && self.nmi_enable;
        if now && !self.nmi_prev {
            self.nmi_edge = true;
            self.nmi_edge_dots = Some(self.dots);
        }
        self.nmi_prev = now;
    }

    // ---- PPU bus -----------------------------------------------------------------------------------------------

    fn bus_read(&mut self, cart: &mut Cart, addr: u16) -> u8 {
        let addr = addr & 0x3FFF;
        cart.ppu_bus(addr, self.dots);
        match addr {
            0..=0x1FFF => match cart.chr_in_vram(addr) {
                Some(o) => self.vram[o],
                None => cart.chr_read(addr),
            },
            0x2000..=0x3EFF => cart.nt_read(addr, &self.vram),
            _ => self.palette[Self::palette_index(addr)],
        }
    }

    fn bus_write(&mut self, cart: &mut Cart, addr: u16, v: u8) {
        let addr = addr & 0x3FFF;
        cart.ppu_bus(addr, self.dots);
        match addr {
            0..=0x1FFF => match cart.chr_in_vram(addr) {
                Some(o) => self.vram[o] = v,
                None => cart.chr_write(addr, v),
            },
            0x2000..=0x3EFF => {
                cart.nt_write(addr, v, &mut self.vram);
            }
            _ => self.palette[Self::palette_index(addr)] = v & 0x3F,
        }
    }

    fn palette_index(addr: u16) -> usize {
        let i = (addr & 0x1F) as usize;
        if i & 0x13 == 0x10 { i & !0x10 } else { i }
    }

    // ---- CPU-visible registers -------------------------------------------------------------------------------

    pub fn read_reg(&mut self, reg: u16, cart: &mut Cart) -> u8 {
        let v = match reg & 7 {
            2 => {
                let s = (self.status & 0xE0) | (self.open_bus & 0x1F);
                self.status &= !0x80;
                self.w = false;
                // Reading on the dot the flag would be set suppresses it (and the NMI) for this frame.
                if self.scanline == 241 && self.dot == 1 {
                    self.suppress_vbl = true;
                }
                self.cancel_if_recent(READ_CANCEL_WINDOW);
                self.update_nmi();
                s
            }
            4 => {
                let visible_clear =
                    self.rendering() && self.scanline < 240 && (1..=64).contains(&self.dot);
                if visible_clear {
                    0xFF
                } else {
                    let b = self.oam[self.oam_addr as usize];
                    if self.oam_addr & 3 == 2 { b & 0xE3 } else { b }
                }
            }
            7 => {
                let a = self.v & 0x3FFF;
                let r = if a >= 0x3F00 {
                    let r = self.bus_read(cart, a);
                    self.read_buffer = self.bus_read(cart, a - 0x1000);
                    (r & 0x3F) | (self.open_bus & 0xC0)
                } else {
                    let r = self.read_buffer;
                    self.read_buffer = self.bus_read(cart, a);
                    r
                };
                self.bump_v();
                r
            }
            _ => self.open_bus,
        };
        self.open_bus = v;
        v
    }

    fn bump_v(&mut self) {
        if self.rendering() && (self.scanline < 240 || self.scanline == 261) {
            self.inc_x();
            self.inc_y();
        } else {
            self.v = self.v.wrapping_add(if self.ctrl & 4 != 0 { 32 } else { 1 }) & 0x7FFF;
        }
    }

    pub fn write_reg(&mut self, reg: u16, val: u8, cart: &mut Cart) {
        self.open_bus = val;
        match reg & 7 {
            0 => {
                self.ctrl = val;
                self.t = (self.t & !0x0C00) | ((val as u16 & 3) << 10);
                // The NMI logic sees the new enable bit one dot later.
                if val & 0x80 != 0 {
                    self.pending_enable = Some((true, 0));
                } else {
                    self.pending_enable = None;
                    self.nmi_enable = false;
                    self.cancel_if_recent(WRITE_CANCEL_WINDOW);
                    self.update_nmi();
                }
            }
            1 => self.mask = val,
            3 => self.oam_addr = val,
            4 => {
                if self.rendering() && self.scanline < 240 {
                    self.oam_addr = self.oam_addr.wrapping_add(4);
                } else {
                    let a = self.oam_addr as usize;
                    self.oam[a] = if a & 3 == 2 { val & 0xE3 } else { val };
                    self.oam_addr = self.oam_addr.wrapping_add(1);
                }
            }
            5 => {
                if !self.w {
                    self.t = (self.t & !0x1F) | (val as u16 >> 3);
                    self.fine_x = val & 7;
                } else {
                    self.t =
                        (self.t & !0x73E0) | ((val as u16 & 7) << 12) | ((val as u16 >> 3) << 5);
                }
                self.w = !self.w;
            }
            6 => {
                if !self.w {
                    self.t = (self.t & 0x00FF) | ((val as u16 & 0x3F) << 8);
                } else {
                    self.t = (self.t & 0x7F00) | val as u16;
                    self.v = self.t;
                    cart.ppu_bus(self.v & 0x3FFF, self.dots);
                }
                self.w = !self.w;
            }
            7 => {
                let a = self.v & 0x3FFF;
                self.bus_write(cart, a, val);
                self.bump_v();
            }
            _ => {}
        }
    }

    // ---- scroll ---------------------------------------------------------------------------------------------

    fn inc_x(&mut self) {
        if self.v & 0x1F == 31 {
            self.v &= !0x1F;
            self.v ^= 0x0400;
        } else {
            self.v += 1;
        }
    }

    fn inc_y(&mut self) {
        if self.v & 0x7000 != 0x7000 {
            self.v += 0x1000;
        } else {
            self.v &= !0x7000;
            let mut y = (self.v & 0x03E0) >> 5;
            if y == 29 {
                y = 0;
                self.v ^= 0x0800;
            } else if y == 31 {
                y = 0;
            } else {
                y += 1;
            }
            self.v = (self.v & !0x03E0) | (y << 5);
        }
    }

    // ---- one dot --------------------------------------------------------------------------------------------

    pub fn tick(&mut self, cart: &mut Cart) {
        let (s, d) = (self.scanline, self.dot);
        let rendering = self.rendering();
        let last = self.last_line();
        let line = s < 240 || s == last;

        if s == 241 && d == 1 {
            if self.suppress_vbl {
                self.suppress_vbl = false;
            } else {
                self.status |= 0x80;
                self.update_nmi();
            }
            self.frame_done = true;
        }
        if s == last && d == 1 {
            self.status &= !0xE0;
            self.update_nmi();
        }

        if (s == 240 && d == 1) || !rendering {
            cart.ppu_idle();
            cart.set_fetch(Fetch::Cpu, self.tall());
        } else if s < 240 && d == 4 {
            cart.scanline();
        }

        if line && rendering {
            if d == 1 || d == 321 {
                cart.set_fetch(Fetch::Background, self.tall());
                // the first two tiles of a line are fetched at the end of the line before it
                if d == 1 {
                    cart.set_line(s, 2);
                } else {
                    cart.set_line(if s == last { 0 } else { s + 1 }, 0);
                }
            }
            if (2..=257).contains(&d) || (322..=337).contains(&d) {
                self.shift_lo <<= 1;
                self.shift_hi <<= 1;
                self.attr_lo <<= 1;
                self.attr_hi <<= 1;
            }
            if (1..=256).contains(&d) || (321..=336).contains(&d) {
                match (d - 1) & 7 {
                    0 => {
                        self.load_shifters();
                        self.next_tile = self.bus_read(cart, 0x2000 | (self.v & 0x0FFF));
                    }
                    2 => {
                        let a = 0x23C0
                            | (self.v & 0x0C00)
                            | ((self.v >> 4) & 0x38)
                            | ((self.v >> 2) & 7);
                        let mut at = self.bus_read(cart, a);
                        if self.v & 0x40 != 0 {
                            at >>= 4;
                        }
                        if self.v & 0x02 != 0 {
                            at >>= 2;
                        }
                        self.next_attr = at & 3;
                    }
                    4 => {
                        let a = self.bg_pattern_addr();
                        self.next_lo = self.bus_read(cart, a);
                    }
                    6 => {
                        let a = self.bg_pattern_addr() + 8;
                        self.next_hi = self.bus_read(cart, a);
                    }
                    _ => {
                        if (d & 7) == 0 {
                            self.inc_x();
                        }
                    }
                }
            }
            if d == 256 {
                self.inc_y();
            }
            if d == 257 {
                self.load_shifters();
                self.v = (self.v & !0x041F) | (self.t & 0x041F);
                cart.set_fetch(Fetch::Sprite, self.tall());
                self.sprites_for_next_line(cart, s);
                cart.set_fetch(Fetch::Cpu, self.tall());
            }
            if s == last && (280..=304).contains(&d) {
                self.v = (self.v & !0x7BE0) | (self.t & 0x7BE0);
            }
            if d == 337 {
                cart.set_fetch(Fetch::Cpu, self.tall());
            }
            if d == 338 || d == 340 {
                let _ = self.bus_read(cart, 0x2000 | (self.v & 0x0FFF));
            }
        } else if line && d == 257 {
            self.sprite_count = 0;
        }

        if s < 240 && (1..=256).contains(&d) {
            self.draw_pixel((d - 1) as usize, s as usize);
        }

        if let Some((b, n)) = self.pending_enable {
            if n == 0 {
                self.pending_enable = None;
                self.nmi_enable = b;
                self.update_nmi();
            } else {
                self.pending_enable = Some((b, n - 1));
            }
        }

        // advance
        self.dots += 1;
        self.dot += 1;
        if s == last && d == 338 && self.odd_frame && rendering && !self.pal {
            self.dot = 340; // the odd frame is one dot short: dot 339 never happens
        }
        if self.dot >= 341 {
            self.dot = 0;
            self.scanline += 1;
            if self.scanline > last {
                self.scanline = 0;
                self.odd_frame = !self.odd_frame;
            }
        }
    }

    fn bg_pattern_addr(&self) -> u16 {
        (((self.ctrl as u16 >> 4) & 1) << 12) + self.next_tile as u16 * 16 + ((self.v >> 12) & 7)
    }

    fn load_shifters(&mut self) {
        self.shift_lo = (self.shift_lo & 0xFF00) | self.next_lo as u16;
        self.shift_hi = (self.shift_hi & 0xFF00) | self.next_hi as u16;
        self.attr_lo = (self.attr_lo & 0xFF00) | if self.next_attr & 1 != 0 { 0xFF } else { 0 };
        self.attr_hi = (self.attr_hi & 0xFF00) | if self.next_attr & 2 != 0 { 0xFF } else { 0 };
    }

    /// Dot 257: pick the sprites of the next line (sprite `Y + 1` is its first line; the overflow flag keeps the hardware's
    /// diagonal scan bug), then fetch their patterns the way dots 257-320 do, so mappers watching A12 see the reads.
    fn sprites_for_next_line(&mut self, cart: &mut Cart, line: u16) {
        self.sprite_count = 0;
        let h: i32 = if self.tall() { 16 } else { 8 };
        let mut found: Vec<(usize, i32)> = Vec::new();
        if line < 240 && self.rendering() {
            let mut n = 0usize;
            while n < 64 && found.len() < 8 {
                let row = line as i32 - self.oam[n * 4] as i32;
                if (0..h).contains(&row) {
                    found.push((n, row));
                }
                n += 1;
            }
            if found.len() == 8 {
                let mut m = 0usize;
                while n < 64 {
                    let row = line as i32 - self.oam[n * 4 + m] as i32;
                    if (0..h).contains(&row) {
                        self.status |= 0x20;
                        break;
                    }
                    n += 1;
                    m = (m + 1) & 3;
                }
            }
        }
        for slot in 0..8 {
            if let Some(&(n, row)) = found.get(slot) {
                let (tile, attr, x) = (
                    self.oam[n * 4 + 1],
                    self.oam[n * 4 + 2],
                    self.oam[n * 4 + 3],
                );
                let mut row = row as u16;
                if attr & 0x80 != 0 {
                    row = h as u16 - 1 - row;
                }
                let (table, index) = if self.tall() {
                    (((tile & 1) as u16) << 12, (tile & 0xFE) as u16 + (row >> 3))
                } else {
                    (((self.ctrl as u16 >> 3) & 1) << 12, tile as u16)
                };
                let a = table + index * 16 + (row & 7);
                let (mut lo, mut hi) = (self.bus_read(cart, a), self.bus_read(cart, a + 8));
                if attr & 0x40 != 0 {
                    lo = lo.reverse_bits();
                    hi = hi.reverse_bits();
                }
                self.sprites[slot] = Sprite {
                    x,
                    attr,
                    lo,
                    hi,
                    zero: n == 0,
                };
                self.sprite_count = slot + 1;
            } else {
                let a = if self.tall() {
                    0x1000 | (0xFE << 4)
                } else {
                    (((self.ctrl as u16 >> 3) & 1) << 12) | (0xFF << 4)
                };
                let _ = self.bus_read(cart, a);
                let _ = self.bus_read(cart, a + 8);
            }
        }
    }

    fn draw_pixel(&mut self, x: usize, y: usize) {
        let mask = self.mask;
        let mut bg = 0u8;
        let mut bg_pal = 0u8;
        if mask & 0x08 != 0 && (x >= 8 || mask & 0x02 != 0) {
            let bit = 15 - self.fine_x as u16;
            let p = ((self.shift_hi >> bit) & 1) << 1 | ((self.shift_lo >> bit) & 1);
            bg = p as u8;
            bg_pal = ((((self.attr_hi >> bit) & 1) << 1) | ((self.attr_lo >> bit) & 1)) as u8;
        }
        let mut fg = 0u8;
        let mut fg_pal = 0u8;
        let mut fg_behind = false;
        let mut zero_pixel = false;
        if mask & 0x10 != 0 && (x >= 8 || mask & 0x04 != 0) {
            for sp in self.sprites.iter().take(self.sprite_count) {
                let dx = x as i32 - sp.x as i32;
                if (0..8).contains(&dx) {
                    let b = 7 - dx as u32;
                    let p = ((sp.hi >> b) & 1) << 1 | ((sp.lo >> b) & 1);
                    if p != 0 {
                        fg = p;
                        fg_pal = (sp.attr & 3) + 4;
                        fg_behind = sp.attr & 0x20 != 0;
                        zero_pixel = sp.zero;
                        break;
                    }
                }
            }
        }
        if zero_pixel && bg != 0 && fg != 0 && x != 255 && mask & 0x18 == 0x18 {
            self.status |= 0x40;
        }
        if self.hides(0) {
            bg = 0;
        }
        if self.hides(1) {
            fg = 0;
        }
        let idx = if mask & 0x18 == 0 && self.v & 0x3F00 == 0x3F00 {
            // Rendering is off and the VRAM address points into the palette: the PPU shows that entry, not the backdrop.
            self.palette[Self::palette_index(self.v)]
        } else if bg == 0 && fg == 0 {
            self.palette[0]
        } else if bg == 0 || (fg != 0 && !fg_behind) {
            self.palette[Self::palette_index(0x3F00 | (fg_pal as u16) << 2 | fg as u16)]
        } else {
            self.palette[Self::palette_index(0x3F00 | (bg_pal as u16) << 2 | bg as u16)]
        };
        let idx = if mask & 1 != 0 { idx & 0x30 } else { idx } & 0x3F;
        let mut emphasis = mask as u16 >> 5;
        if self.pal {
            if y == 0 || !(2..254).contains(&x) {
                self.frame[y * WIDTH + x] = 0x0F;
                return;
            }
            emphasis = (emphasis & 4) | (emphasis & 1) << 1 | (emphasis & 2) >> 1;
        }
        self.frame[y * WIDTH + x] = idx as u16 | (emphasis << 6);
    }
}
