//! The Sega Master System / Game Gear VDP: 16 KB of video RAM, 32 colours of palette RAM, eleven registers, background
//! layer and 64 sprites in "mode 4", a frame interrupt and a line interrupt.
//!
//! Facts used are listed in `machines/sega/docs/sms-facts.md` (tag `[H]` documentation recalled, `[O]` observed in a
//! reference emulator through a probe program). The chip renders a whole line when the machine says the line starts
//! (`render_line`); registers written during the line therefore take effect from the next line.
#![forbid(unsafe_code)]

mod tms;

use serde::{Deserialize, Serialize};

pub const VRAM_SIZE: usize = 0x4000;
/// The widest and tallest picture the chip makes (256 x 240 in the tall mode).
pub const MAX_WIDTH: usize = 256;
pub const MAX_HEIGHT: usize = 240;

/// The bits of a byte spread over eight bytes, bit 7 (the leftmost pixel of a pattern row) in the lowest one.
const SPREAD: [u64; 256] = {
    let mut table = [0u64; 256];
    let mut v = 0;
    while v < 256 {
        let mut bit = 0;
        while bit < 8 {
            table[v] |= ((v as u64 >> (7 - bit)) & 1) << (8 * bit);
            bit += 1;
        }
        v += 1;
    }
    table
};

/// Which chip: the Master System's original, its revision (the one with the 224- and 240-line modes) or the Game Gear's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Model {
    Sms1,
    Sms2,
    GameGear,
    /// The TMS9918A of the SG-1000 and SC-3000: eight registers, the four legacy modes and four sprites a line (`tms.rs`).
    Tms9918,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Vdp {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub hidden_layers: u32,
    model: Model,
    vram: Vec<u8>,
    /// Palette RAM as 12-bit 0BGR colours (the Master System's two bits a channel are kept as four-bit values 0, 5, 10, 15).
    cram: [u16; 32],
    /// The Game Gear's palette RAM is written as bytes: the low byte waits here for its high byte.
    cram_latch: u8,
    regs: [u8; 16],
    addr: u16,
    code: u8,
    /// The first byte of a control port write is waiting for the second.
    pending: Option<u8>,
    read_buffer: u8,
    /// Status bits 7-5: frame interrupt, sprite overflow, sprite collision.
    status: u8,
    line_irq: bool,
    counter: u8,
    vscroll: u8,
    /// The picture: RGB, `MAX_WIDTH * MAX_HEIGHT * 3`.
    frame: Vec<u8>,
    /// Line 0 of the frame being drawn. It waits here until line 1 starts, so that the picture the host takes when a frame
    /// ends still has that frame's own first line.
    #[serde(skip)]
    first_line: Vec<u8>,
    /// Lines in the picture now (192, 224 or 240) and the line number the next `render_line` draws.
    height: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StateError(pub &'static str);

impl Vdp {
    /// Whether a debugger keeps this layer out of the picture.
    #[inline]
    pub(crate) fn hides(&self, layer: u32) -> bool {
        #[cfg(feature = "debug")]
        return self.hidden_layers >> layer & 1 != 0;
        #[cfg(not(feature = "debug"))]
        {
            let _ = layer;
            false
        }
    }

    pub fn new(model: Model) -> Self {
        let mut v = Self {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            model,
            vram: vec![0; VRAM_SIZE],
            cram: [0; 32],
            cram_latch: 0,
            regs: [0; 16],
            addr: 0,
            code: 0,
            pending: None,
            read_buffer: 0,
            status: 0,
            line_irq: false,
            counter: 0,
            vscroll: 0,
            frame: vec![0; MAX_WIDTH * MAX_HEIGHT * 3],
            height: 192,
            first_line: Vec::new(),
        };
        // The registers the console's BIOS leaves behind (fact V1): mode 4 off, display off, the table bases of the BIOS.
        v.regs[2] = 0xFF;
        v.regs[5] = 0xFF;
        v.regs[10] = 0xFF;
        v.counter = 0xFF;
        v
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn register(&self, n: usize) -> u8 {
        self.regs[n & 15]
    }

    /// Sets a register directly (the machine does it to start where the BIOS leaves off).
    pub fn set_register(&mut self, n: usize, value: u8) {
        self.regs[n & 15] = value;
        self.update_mode();
    }

    pub fn vram(&self) -> &[u8] {
        &self.vram
    }

    /// Writes video memory for a debugger, without moving the address register.
    pub fn poke_vram(&mut self, address: usize, value: u8) {
        self.vram[address & 0x3FFF] = value;
    }

    pub fn cram(&self) -> &[u16; 32] {
        &self.cram
    }

    /// The frame: `(width, height, rgb)` for the lines drawn so far.
    pub fn frame(&self) -> (usize, usize, &[u8]) {
        (
            MAX_WIDTH,
            usize::from(self.height),
            &self.frame[..MAX_WIDTH * usize::from(self.height) * 3],
        )
    }

    /// The border's colour now.
    pub fn backdrop(&self) -> [u8; 3] {
        self.colour(16 + usize::from(self.regs[7] & 15))
    }

    /// The internal state the registers do not show, for the debugger's dumps.
    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("address", self.addr.into()),
            ("code", self.code.into()),
            ("status", self.status.into()),
            ("line_irq", self.line_irq.into()),
            ("line_counter", self.counter.into()),
            ("vscroll", self.vscroll.into()),
            ("height", self.height.into()),
        ]
    }

    pub fn registers(&self) -> &[u8; 16] {
        &self.regs
    }

    /// Lines of the active picture now.
    pub fn height(&self) -> u16 {
        self.height
    }

    fn update_mode(&mut self) {
        // M1 = R1 bit 4, M2 = R0 bit 1, M3 = R1 bit 3, M4 = R0 bit 2. The tall modes need M4 and M2 and exist from the
        // revised chip on (fact V2).
        let m4 = self.regs[0] & 4 != 0;
        let m2 = self.regs[0] & 2 != 0;
        let m1 = self.regs[1] & 0x10 != 0;
        let m3 = self.regs[1] & 8 != 0;
        self.height = if m4 && m2 && self.model != Model::Sms1 {
            match (m1, m3) {
                (true, false) => 224,
                (false, true) => 240,
                _ => 192,
            }
        } else {
            192
        };
    }

    // ---------------------------------------------------------------------------------------------------------------
    // The CPU's ports

    pub fn write_control(&mut self, value: u8) {
        match self.pending.take() {
            None => {
                self.pending = Some(value);
                // the low address byte is effective at once (fact V3)
                self.addr = self.addr & 0x3F00 | u16::from(value);
            }
            Some(first) => {
                self.code = value >> 6;
                self.addr = u16::from(value & 0x3F) << 8 | u16::from(first);
                match self.code {
                    2 if self.model == Model::Tms9918 => {
                        if value & 0x38 == 0 {
                            self.regs[usize::from(value & 7)] = first;
                        }
                    }
                    0 => {
                        self.read_buffer = self.vram[usize::from(self.addr)];
                        self.addr = (self.addr + 1) & 0x3FFF;
                    }
                    2 => {
                        self.regs[usize::from(value & 15)] = first;
                        self.update_mode();
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn write_data(&mut self, value: u8) {
        self.pending = None;
        if self.code == 3 {
            self.write_cram(value);
        } else {
            self.vram[usize::from(self.addr)] = value;
        }
        self.read_buffer = value;
        self.addr = (self.addr + 1) & 0x3FFF;
    }

    fn write_cram(&mut self, value: u8) {
        if self.model == Model::GameGear {
            let a = usize::from(self.addr) & 0x3F;
            if a & 1 == 0 {
                self.cram_latch = value;
            } else {
                self.cram[a >> 1] = u16::from(value & 0x0F) << 8 | u16::from(self.cram_latch);
            }
        } else {
            let two = |v: u8| u16::from(v & 3) * 5;
            self.cram[usize::from(self.addr) & 0x1F] =
                two(value >> 4) << 8 | two(value >> 2) << 4 | two(value);
        }
    }

    pub fn read_data(&mut self) -> u8 {
        self.pending = None;
        let v = self.read_buffer;
        self.read_buffer = self.vram[usize::from(self.addr)];
        self.addr = (self.addr + 1) & 0x3FFF;
        v
    }

    /// The status register; reading clears the interrupt flags and the control port's first-byte latch.
    pub fn read_status(&mut self) -> u8 {
        let v = if self.model == Model::Tms9918 {
            // the low five bits are the number of the fifth sprite while that flag is up (fact T6)
            if self.status & 0x40 != 0 {
                self.status
            } else {
                self.status | 0x1F
            }
        } else {
            self.status | 0x1F
        };
        self.status = 0;
        self.line_irq = false;
        self.pending = None;
        v
    }

    /// The level of the interrupt line to the Z80.
    pub fn irq(&self) -> bool {
        (self.status & 0x80 != 0 && self.regs[1] & 0x20 != 0)
            || (self.line_irq && self.regs[0] & 0x10 != 0 && self.model != Model::Tms9918)
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Time: the machine tells the chip when things happen in the frame

    /// The start of line `line` (counted from 0 at the top of the picture): the picture's line is drawn from the registers
    /// as they are now. Lines past the picture draw nothing.
    pub fn start_line(&mut self, line: u16) {
        if line == 0 {
            self.vscroll = self.regs[9];
        }
        const ROW: usize = MAX_WIDTH * 3;
        if line == 0 {
            let finished = self.frame[..ROW].to_vec();
            self.render_line(0);
            self.first_line = self.frame[..ROW].to_vec();
            self.frame[..ROW].copy_from_slice(&finished);
            return;
        }
        if line == 1 && self.first_line.len() == ROW {
            self.frame[..ROW].copy_from_slice(&self.first_line);
        }
        if line < self.height {
            self.render_line(usize::from(line));
        }
    }

    /// The line counter's step, taken at the end of the active part of each line (fact V5): lines 0 to the last picture line
    /// count down and a counter that passes zero raises the line interrupt; later lines reload it.
    pub fn line_event(&mut self, line: u16) {
        if line <= self.height {
            let (c, under) = self.counter.overflowing_sub(1);
            self.counter = c;
            if under {
                self.counter = self.regs[10];
                self.line_irq = true;
            }
        } else {
            self.counter = self.regs[10];
        }
    }

    /// The frame interrupt flag: the machine sets it at the first line after the picture (fact V6).
    pub fn frame_event(&mut self) {
        self.status |= 0x80;
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Drawing

    fn colour(&self, index: usize) -> [u8; 3] {
        let c = self.cram[index & 31];
        let e = |v: u16| (v & 15) as u8 * 17;
        [e(c), e(c >> 4), e(c >> 8)]
    }

    fn render_line(&mut self, y: usize) {
        if self.model == Model::Tms9918 {
            self.render_tms_line(y);
            return;
        }
        let r = self.regs;
        let backdrop = 16 + usize::from(r[7] & 15);
        let mut pixels = [backdrop as u8; 256];
        if r[1] & 0x40 != 0 && r[0] & 4 != 0 {
            let mut bg_prio = [false; 256];
            if !self.hides(0) {
                self.render_background(y, &mut pixels, &mut bg_prio);
            }
            let without = pixels;
            self.render_sprites(y, &mut pixels, &bg_prio);
            if self.hides(1) {
                pixels = without;
            }
            if r[0] & 0x20 != 0 {
                pixels[..8].fill(backdrop as u8);
            }
        }
        let colours: [[u8; 3]; 32] = std::array::from_fn(|i| self.colour(i));
        let base = y * MAX_WIDTH * 3;
        let out = &mut self.frame[base..base + MAX_WIDTH * 3];
        for (rgb, p) in out.as_chunks_mut::<3>().0.iter_mut().zip(&pixels) {
            *rgb = colours[usize::from(*p & 31)];
        }
    }

    /// Draws the background's line a tile at a time: the eight pixels of a tile share a name table entry and a pattern row.
    /// `render_background_reference` is the plain form.
    fn render_background(&self, y: usize, pixels: &mut [u8; 256], prio: &mut [bool; 256]) {
        let r = &self.regs;
        let tall = self.height != 192;
        let nt = if tall {
            usize::from(r[2] & 0x0C) << 10 | 0x0700
        } else {
            usize::from(r[2] & 0x0E) << 10
        };
        let rows = if tall { 256 } else { 224 };
        let hscroll = if y < 16 && r[0] & 0x40 != 0 { 0 } else { r[8] };
        let mut x = 0;
        while x < 256 {
            // the right eight columns can stay out of the vertical scroll
            let fixed = x >= 192 && r[0] & 0x80 != 0;
            let vs = if fixed { 0 } else { usize::from(self.vscroll) };
            let sx = usize::from((x as u8).wrapping_sub(hscroll));
            let ty = (y + vs) % rows;
            let entry_addr = (nt + ((ty >> 3) * 32 + (sx >> 3)) * 2) & 0x3FFF;
            let entry = u16::from(self.vram[entry_addr])
                | u16::from(self.vram[(entry_addr + 1) & 0x3FFF]) << 8;
            let row = if entry & 0x400 != 0 {
                7 - (ty & 7)
            } else {
                ty & 7
            };
            let a = usize::from(entry & 0x1FF) * 32 + row * 4;
            let mut tile = 0u64;
            for plane in 0..4 {
                tile |= SPREAD[usize::from(self.vram[(a + plane) & 0x3FFF])] << plane;
            }
            // the leftmost pixel is in the lowest byte
            if entry & 0x200 != 0 {
                tile = tile.swap_bytes();
            }
            let tile = tile.to_le_bytes();
            let palette = if entry & 0x800 != 0 { 16 } else { 0 };
            let high = entry & 0x1000 != 0;
            let from = sx & 7;
            // to the end of the tile, or to the column where the vertical scroll stops
            let end = (x + 8 - from).min(if x < 192 { 192 } else { 256 });
            for (i, at) in (x..end).enumerate() {
                let c = tile[from + i];
                pixels[at] = c | palette;
                prio[at] = high && c != 0;
            }
            x = end;
        }
    }

    /// The plain per-pixel form of `render_background`, kept as the reference the tests compare it with.
    #[cfg(test)]
    fn render_background_reference(
        &self,
        y: usize,
        pixels: &mut [u8; 256],
        prio: &mut [bool; 256],
    ) {
        let r = &self.regs;
        let tall = self.height != 192;
        let nt = if tall {
            usize::from(r[2] & 0x0C) << 10 | 0x0700
        } else {
            usize::from(r[2] & 0x0E) << 10
        };
        let rows = if tall { 256 } else { 224 };
        let hscroll = if y < 16 && r[0] & 0x40 != 0 { 0 } else { r[8] };
        for x in 0..256usize {
            let vs = if x >= 192 && r[0] & 0x80 != 0 {
                0
            } else {
                usize::from(self.vscroll)
            };
            let sx = (x as u8).wrapping_sub(hscroll) as usize;
            let ty = (y + vs) % rows;
            let entry_addr = (nt + ((ty >> 3) * 32 + (sx >> 3)) * 2) & 0x3FFF;
            let entry = u16::from(self.vram[entry_addr])
                | u16::from(self.vram[(entry_addr + 1) & 0x3FFF]) << 8;
            let tile = usize::from(entry & 0x1FF);
            let (hflip, vflip) = (entry & 0x200 != 0, entry & 0x400 != 0);
            let row = if vflip { 7 - (ty & 7) } else { ty & 7 };
            let col = sx & 7;
            let shift = if hflip { col } else { 7 - col };
            let a = tile * 32 + row * 4;
            let mut c = 0u8;
            for plane in 0..4 {
                c |= (self.vram[(a + plane) & 0x3FFF] >> shift & 1) << plane;
            }
            pixels[x] = c | if entry & 0x800 != 0 { 16 } else { 0 };
            prio[x] = entry & 0x1000 != 0 && c != 0;
        }
    }

    fn render_sprites(&mut self, y: usize, pixels: &mut [u8; 256], prio: &[bool; 256]) {
        let r = self.regs;
        let sat = usize::from(r[5] & 0x7E) << 7;
        let tall_sprites = r[1] & 2 != 0;
        let zoom = if r[1] & 1 != 0 { 2 } else { 1 };
        let h = if tall_sprites { 16 } else { 8 } * zoom;
        let shift = if r[0] & 8 != 0 { 8 } else { 0 };
        let mut found = 0;
        let mut line = [0u8; 256];
        let yy = y as i32;
        for i in 0..64usize {
            let sy = self.vram[sat + i];
            if self.height == 192 && sy == 0xD0 {
                break;
            }
            let mut top = i32::from(sy) + 1;
            if top > 240 {
                top -= 256;
            }
            if yy < top || yy >= top + h {
                continue;
            }
            found += 1;
            if found > 8 {
                self.status |= 0x40;
                break;
            }
            let sx = i32::from(self.vram[sat + 0x80 + 2 * i]) - shift;
            let mut tile = usize::from(self.vram[sat + 0x81 + 2 * i]);
            if tall_sprites {
                tile &= 0xFE;
            }
            if r[6] & 4 != 0 {
                tile += 256;
            }
            let row = ((yy - top) / zoom) as usize;
            if tall_sprites && row >= 8 {
                tile += 1;
            }
            let a = tile * 32 + (row & 7) * 4;
            for px in 0..8 * zoom {
                let bit = 7 - (px / zoom) as usize;
                let mut c = 0u8;
                for plane in 0..4 {
                    c |= (self.vram[(a + plane) & 0x3FFF] >> bit & 1) << plane;
                }
                let xp = sx + px;
                if c == 0 || !(0..256).contains(&xp) {
                    continue;
                }
                let xp = xp as usize;
                if line[xp] != 0 {
                    self.status |= 0x20;
                } else {
                    line[xp] = c | 16;
                }
            }
        }
        for x in 0..256 {
            if line[x] != 0 && !prio[x] {
                pixels[x] = line[x];
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Save states

    pub fn check_state(&self) -> Result<(), StateError> {
        if self.vram.len() != VRAM_SIZE || self.frame.len() != MAX_WIDTH * MAX_HEIGHT * 3 {
            return Err(StateError("the video memory has the wrong size"));
        }
        if self.addr > 0x3FFF || self.code > 3 || ![192, 224, 240].contains(&self.height) {
            return Err(StateError("a VDP register is out of range"));
        }
        if self.cram.iter().any(|c| *c > 0x0FFF) {
            return Err(StateError("a palette entry is out of range"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(v: &mut Vdp, n: u8, value: u8) {
        v.write_control(value);
        v.write_control(0x80 | n);
    }

    fn set_addr(v: &mut Vdp, code: u8, addr: u16) {
        v.write_control(addr as u8);
        v.write_control(code << 6 | (addr >> 8) as u8);
    }

    fn write_vram(v: &mut Vdp, addr: u16, bytes: &[u8]) {
        set_addr(v, 1, addr);
        for b in bytes {
            v.write_data(*b);
        }
    }

    fn colour(v: &mut Vdp, index: u16, bgr: u8) {
        set_addr(v, 3, index);
        v.write_data(bgr);
    }

    /// A VDP in mode 4 with the display on, name table at 0x3800, sprite table at 0x3F00.
    fn mode4() -> Vdp {
        let mut v = Vdp::new(Model::Sms2);
        reg(&mut v, 0, 0x04);
        reg(&mut v, 1, 0x60);
        reg(&mut v, 2, 0xFF);
        reg(&mut v, 5, 0xFF);
        reg(&mut v, 7, 0xF0);
        v
    }

    #[test]
    fn the_next_frames_first_line_waits_until_that_frame_is_under_way() {
        let mut v = mode4();
        colour(&mut v, 0, 0x03); // the empty background: red
        v.start_line(0);
        v.start_line(1);
        colour(&mut v, 0, 0x0C); // green, for the next frame
        v.start_line(0);
        assert_eq!(pixel(&v, 0, 0), [0xFF, 0, 0], "the finished frame's line");
        v.start_line(1);
        assert_eq!(pixel(&v, 0, 0), [0, 0xFF, 0]);
    }

    fn pixel(v: &Vdp, x: usize, y: usize) -> [u8; 3] {
        let (_, _, f) = v.frame();
        let i = (y * MAX_WIDTH + x) * 3;
        [f[i], f[i + 1], f[i + 2]]
    }

    #[test]
    fn a_background_line_drawn_by_tiles_is_the_one_drawn_pixel_by_pixel() {
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut v = mode4();
        for b in v.vram.iter_mut() {
            *b = random() as u8;
        }
        for n in 0..6000 {
            for reg in [0, 1, 2, 8] {
                v.regs[reg] = random() as u8;
            }
            v.vscroll = random() as u8;
            v.height = [192, 224, 240][n % 3];
            let y = random() as usize % usize::from(v.height);
            let (mut fast, mut plain) = (([0; 256], [false; 256]), ([0; 256], [false; 256]));
            v.render_background(y, &mut fast.0, &mut fast.1);
            v.render_background_reference(y, &mut plain.0, &mut plain.1);
            assert!(fast == plain, "case {n}: line {y}");
        }
    }

    #[test]
    fn registers_are_written_by_the_second_control_byte() {
        let mut v = Vdp::new(Model::Sms2);
        reg(&mut v, 7, 0x5A);
        assert_eq!(v.register(7), 0x5A);
        v.write_control(0x12);
        assert_eq!(v.register(7), 0x5A, "one byte alone changes nothing");
    }

    #[test]
    fn vram_reads_lag_one_byte_behind_the_address() {
        let mut v = Vdp::new(Model::Sms2);
        write_vram(&mut v, 0x100, &[1, 2, 3]);
        set_addr(&mut v, 0, 0x100);
        assert_eq!([v.read_data(), v.read_data(), v.read_data()], [1, 2, 3]);
    }

    #[test]
    fn a_status_read_clears_flags_and_the_control_latch() {
        let mut v = Vdp::new(Model::Sms2);
        v.frame_event();
        v.write_control(0x34);
        assert_eq!(v.read_status() & 0xE0, 0x80);
        assert_eq!(v.read_status() & 0xE0, 0);
        v.write_control(0x07);
        v.write_control(0x87);
        assert_eq!(
            v.register(7),
            0x07,
            "the latch was reset, so these two bytes are a register write"
        );
    }

    #[test]
    fn master_system_palette_entries_expand_two_bits_a_channel() {
        let mut v = Vdp::new(Model::Sms1);
        colour(&mut v, 3, 0b00_11_10_01);
        assert_eq!(v.cram()[3], 0xF << 8 | 0xA << 4 | 0x5);
    }

    #[test]
    fn game_gear_palette_entries_take_two_byte_writes() {
        let mut v = Vdp::new(Model::GameGear);
        set_addr(&mut v, 3, 2);
        v.write_data(0x21);
        v.write_data(0x03);
        assert_eq!(v.cram()[1], 0x0321);
    }

    #[test]
    fn the_background_draws_tiles_with_flips_and_palette_select() {
        let mut v = mode4();
        // tile 1: row 0 is plane 0 = 0x80 (pixel 0 is colour 1), the other rows empty
        write_vram(&mut v, 32, &[0x80, 0, 0, 0]);
        // name table entry (0,0) = tile 1; entry (1,0) = tile 1 flipped horizontally with the second palette
        write_vram(&mut v, 0x3800, &[1, 0, 1, 0x0A]);
        colour(&mut v, 1, 0x03); // red
        colour(&mut v, 17, 0x30); // blue
        v.start_line(0);
        v.start_line(1);
        assert_eq!(pixel(&v, 0, 0), [255, 0, 0]);
        assert_eq!(pixel(&v, 1, 0), [0, 0, 0]);
        assert_eq!(
            pixel(&v, 15, 0),
            [0, 0, 255],
            "mirrored: pixel 7 of the second tile"
        );
    }

    #[test]
    fn horizontal_scroll_moves_the_picture_right() {
        let mut v = mode4();
        write_vram(&mut v, 32, &[0x80, 0, 0, 0]);
        write_vram(&mut v, 0x3800, &[1, 0]);
        colour(&mut v, 1, 0x03);
        reg(&mut v, 8, 5);
        v.start_line(0);
        v.start_line(1);
        assert_eq!(pixel(&v, 5, 0), [255, 0, 0]);
        assert_eq!(pixel(&v, 0, 0), [0, 0, 0]);
    }

    #[test]
    fn a_sprite_appears_one_line_below_its_y_and_collides_with_another() {
        let mut v = mode4();
        write_vram(&mut v, 32, &[0xFF, 0, 0, 0]);
        // two sprites at the same place, Y = 9 (first line 10), then the end marker
        write_vram(&mut v, 0x3F00, &[9, 9, 0xD0]);
        write_vram(&mut v, 0x3F80, &[20, 1, 20, 1]);
        colour(&mut v, 17, 0x0C); // green
        v.start_line(9);
        assert_eq!(pixel(&v, 20, 9), [0, 0, 0]);
        v.start_line(10);
        assert_eq!(pixel(&v, 20, 10), [0, 255, 0]);
        assert_eq!(v.read_status() & 0x20, 0x20);
    }

    #[test]
    fn a_ninth_sprite_on_a_line_sets_the_overflow_flag_and_is_not_drawn() {
        let mut v = mode4();
        write_vram(&mut v, 32, &[0xFF, 0, 0, 0]);
        let mut ys = vec![9u8; 9];
        ys.push(0xD0);
        write_vram(&mut v, 0x3F00, &ys);
        let mut xt = Vec::new();
        for i in 0..9u8 {
            xt.extend_from_slice(&[i * 10, 1]);
        }
        write_vram(&mut v, 0x3F80, &xt);
        colour(&mut v, 17, 0x0C);
        v.start_line(10);
        assert_eq!(v.read_status() & 0x40, 0x40);
        assert_eq!(pixel(&v, 80, 10), [0, 0, 0]);
        assert_eq!(pixel(&v, 70, 10), [0, 255, 0]);
    }

    #[test]
    fn a_background_tile_with_priority_hides_a_sprite() {
        let mut v = mode4();
        write_vram(&mut v, 32, &[0xFF, 0, 0, 0]);
        write_vram(&mut v, 0x3800, &[1, 0x10]);
        write_vram(&mut v, 0x3F00, &[0xFF, 0xD0]);
        write_vram(&mut v, 0x3F80, &[0, 1]);
        colour(&mut v, 1, 0x03);
        colour(&mut v, 17, 0x30);
        v.start_line(0);
        v.start_line(1);
        assert_eq!(pixel(&v, 0, 0), [255, 0, 0]);
    }

    #[test]
    fn the_line_counter_raises_the_interrupt_every_n_plus_one_lines() {
        let mut v = mode4();
        reg(&mut v, 0, 0x14);
        reg(&mut v, 10, 2);
        v.line_event(0xFFFF); // a line past the picture reloads the counter
        let mut at = Vec::new();
        for line in 0..12 {
            v.line_event(line);
            if v.irq() {
                at.push(line);
                v.read_status();
            }
        }
        assert_eq!(at, [2, 5, 8, 11]);
    }

    #[test]
    fn the_frame_flag_raises_the_interrupt_only_when_enabled() {
        let mut v = mode4();
        v.frame_event();
        assert!(v.irq());
        reg(&mut v, 1, 0x40);
        assert!(!v.irq());
    }

    #[test]
    fn the_tall_modes_exist_on_the_revised_chip_only() {
        let mut v = Vdp::new(Model::Sms2);
        reg(&mut v, 0, 0x06);
        reg(&mut v, 1, 0x50);
        assert_eq!(v.height(), 224);
        reg(&mut v, 1, 0x48);
        assert_eq!(v.height(), 240);
        let mut old = Vdp::new(Model::Sms1);
        reg(&mut old, 0, 0x06);
        reg(&mut old, 1, 0x50);
        assert_eq!(old.height(), 192);
    }

    fn tms() -> Vdp {
        let mut v = Vdp::new(Model::Tms9918);
        for (n, value) in [
            (0u8, 0u8),
            (1, 0x40),
            (2, 0x0E),
            (3, 0xFF),
            (4, 0x03),
            (5, 0x76),
            (6, 0x03),
            (7, 0x04),
        ] {
            reg(&mut v, n, value);
        }
        v
    }

    fn rgb(v: &Vdp, x: usize, y: usize) -> [u8; 3] {
        let (_, _, f) = v.frame();
        f[(y * MAX_WIDTH + x) * 3..][..3].try_into().unwrap()
    }

    #[test]
    fn graphics_1_draws_a_pattern_in_the_colours_of_its_group() {
        let mut v = tms();
        // name table 0x3800: cell 0 is character 8; colour table 0x3FC0 (R3 = 0xFF): group 1 is white on dark red
        write_vram(&mut v, 0x3800, &[8]);
        write_vram(&mut v, 0x1800 + 8 * 8, &[0b1000_0000]);
        write_vram(&mut v, 0x3FC0 + 1, &[0xF6]);
        v.start_line(0);
        v.start_line(1);
        assert_eq!(rgb(&v, 0, 0), [0xFF, 0xFF, 0xFF]);
        assert_eq!(rgb(&v, 1, 0), [0xD4, 0x52, 0x4D]);
        assert_eq!(rgb(&v, 100, 0), [0x54, 0x55, 0xED], "backdrop 4");
    }

    #[test]
    fn text_mode_has_forty_six_pixel_cells_between_borders() {
        let mut v = tms();
        reg(&mut v, 1, 0x50);
        reg(&mut v, 7, 0xF1);
        write_vram(&mut v, 0x3800, &[1]);
        write_vram(&mut v, 0x1800 + 8, &[0b1111_1100]);
        v.start_line(0);
        v.start_line(1);
        assert_eq!(rgb(&v, 7, 0), [0, 0, 0], "border is the backdrop");
        assert_eq!(rgb(&v, 8, 0), [0xFF, 0xFF, 0xFF]);
        assert_eq!(rgb(&v, 13, 0), [0xFF, 0xFF, 0xFF]);
        assert_eq!(rgb(&v, 14, 0), [0, 0, 0]);
    }

    #[test]
    fn graphics_2_takes_each_third_of_the_screen_from_its_own_bank() {
        let mut v = tms();
        reg(&mut v, 0, 2);
        reg(&mut v, 3, 0xFF);
        reg(&mut v, 4, 0x03);
        // pattern and colour tables at 0x0000 and 0x2000 are selected by R4 bit 2 and R3 bit 7: here 0 and 0x2000
        reg(&mut v, 3, 0xFF);
        write_vram(&mut v, 0x3800 + 8 * 32, &[1]); // row 8, column 0: the second bank's character 1
        write_vram(&mut v, 0x0800 + 8, &[0xFF]);
        write_vram(&mut v, 0x2000 + 0x0800 + 8, &[0x2A]);
        v.start_line(64);
        assert_eq!(rgb(&v, 0, 64), [0x21, 0xC8, 0x42]);
    }

    #[test]
    fn a_fifth_sprite_on_a_line_raises_its_flag_with_its_number() {
        let mut v = tms();
        write_vram(&mut v, 0x1800, &[0xFF; 8]); // sprite pattern 0 (R6 = 3: 0x1800)
        let mut sat = Vec::new();
        for i in 0..5u8 {
            sat.extend_from_slice(&[9, i * 16, 0, 0x0F]);
        }
        sat.push(0xD0);
        write_vram(&mut v, 0x3B00, &sat);
        v.start_line(10);
        assert_eq!(v.read_status() & 0x7F, 0x40 | 4);
        assert_eq!(
            v.read_status() & 0x7F,
            0x1F,
            "the flags are clear after a read"
        );
    }

    #[test]
    fn a_clean_state_passes_its_check() {
        assert_eq!(mode4().check_state(), Ok(()));
    }
}
