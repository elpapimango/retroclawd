//! The Hudson HuC6270 video display controller: 32K words of VRAM, a background of 8x8 tiles in a virtual screen
//! of up to 128x64 tiles, 64 sprites of 16x16 to 32x64 pixels, VRAM and sprite-table DMA, and the interrupts
//! (collision, overflow, raster compare, DMA ends, vertical blank).
//!
//! The chip draws a line at a time into palette indexes (0-255 background, 256-511 sprites) that the colour
//! encoder (`huc6260`) turns into colours. Facts: `machines/nec/docs/hardware-facts.md`, rows V1-V30.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

const VRAM_WORDS: usize = 0x8000;

/// Status bits.
pub const ST_CR: u8 = 0x01;
pub const ST_OR: u8 = 0x02;
pub const ST_RR: u8 = 0x04;
pub const ST_DS: u8 = 0x08;
/// Lines from the start of the sprite table transfer to its end flag (fact V15).
const SATB_DMA_LINES: u8 = 4;
pub const ST_DV: u8 = 0x10;
pub const ST_VD: u8 = 0x20;

#[derive(Clone, Serialize, Deserialize)]
pub struct Vdc {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub hidden_layers: u32,
    #[serde(with = "serde_words")]
    vram: Vec<u16>,
    #[serde(with = "serde_words")]
    satb: Vec<u16>,
    reg: [u16; 0x14],
    select: u8,
    status: u8,
    read_buf: u16,
    low_latch: u8,
    /// A write to the SATB register asks for a transfer at the next vertical blank.
    satb_pending: bool,
    /// Lines until the sprite table transfer started at the blank ends (its end flag and interrupt), 0 = none running.
    satb_busy: u8,
    /// The background's line counter (the row of the virtual screen drawn on the current line).
    bg_y: u16,
    /// BYR was written: the next line starts from it instead of counting on.
    byr_reload: bool,
    /// The first active line of the frame, and the line counter within the display.
    active_start: u16,
    pub frame: u32,
    frame_total: u16,
    /// The colour encoder's frame (262 or 263 lines): a frame is never shorter (fact V16). Set by the machine every line.
    #[serde(skip)]
    min_lines: u16,
    /// The controller's own frame (fact V19): its line counter, and the display height and frame length latched with
    /// `active_start` when it began; a display the encoder's sync cut short blanks on the next line. Not in a save state:
    /// `resync` rebuilds them from the registers and the encoder's line (exact while frames follow the encoder's).
    #[serde(skip)]
    vline: u16,
    #[serde(skip)]
    latched_height: u16,
    #[serde(skip)]
    latched_total: u16,
    #[serde(skip)]
    cut_blank: bool,
    /// The controller's frame began at the encoder's sync (not of itself after its VCR lines).
    #[serde(skip)]
    from_sync: bool,
}

/// The controller's own frame (fact V19) for a save state: kept apart from `Vdc` so that older states still read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VdcTiming {
    vline: u16,
    latched_height: u16,
    latched_total: u16,
    cut_blank: bool,
    from_sync: bool,
}

impl VdcTiming {
    /// A saved frame position in range (a frame is never past 1024 lines here, a display never past 512).
    pub fn validate(&self) -> Result<(), String> {
        if self.vline > 1024 || self.latched_height > 512 || self.latched_total > 1024 {
            return Err(
                "the video controller's frame in the save state is out of range".to_string(),
            );
        }
        Ok(())
    }
}

mod serde_words {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &[u16], s: S) -> Result<S::Ok, S::Error> {
        v.serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u16>, D::Error> {
        Vec::<u16>::deserialize(d)
    }
}

impl Default for Vdc {
    fn default() -> Self {
        Self::new()
    }
}

impl Vdc {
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

    /// The registers as little-endian words, and the state beside them, for the debugger's dumps.
    pub fn debug_dump(&self) -> (Vec<(&'static str, u64)>, Vec<u8>) {
        let fields = vec![
            ("select", self.select.into()),
            ("status", self.status.into()),
            ("line", self.vline.into()),
        ];
        (
            fields,
            self.reg.iter().flat_map(|r| r.to_le_bytes()).collect(),
        )
    }

    #[must_use]
    pub fn new() -> Self {
        let mut v = Self {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            vram: vec![0; VRAM_WORDS],
            satb: vec![0; 256],
            reg: [0; 0x14],
            select: 0,
            status: 0,
            read_buf: 0xFFFF, // fact V18: the data ports read $FF until a read address is set
            low_latch: 0,
            satb_pending: false,
            satb_busy: 0,
            bg_y: 0,
            byr_reload: false,
            active_start: 0,
            frame: 0,
            frame_total: 263,
            min_lines: 262,
            vline: 0,
            latched_height: 0,
            latched_total: 0,
            cut_blank: false,
            from_sync: true,
        };
        // at power-on the display runs on past every sync, a blank on the line after it (fact V19): VDW reads as $1FF
        v.reg[0x0D] = 0x1FF;
        v.resync(0);
        v
    }

    /// Sets the controller's own frame to be at line `line` of a frame begun with the registers as they are now: at
    /// power-on, and after a save state is loaded (fact V19).
    pub fn resync(&mut self, line: u16) {
        self.frame_total = self.min_lines.max(262);
        self.latch();
        self.vline = line;
        self.cut_blank = false;
        self.from_sync = true;
    }

    /// The controller's own frame, for a save state.
    #[must_use]
    pub fn timing(&self) -> VdcTiming {
        VdcTiming {
            vline: self.vline,
            latched_height: self.latched_height,
            latched_total: self.latched_total,
            cut_blank: self.cut_blank,
            from_sync: self.from_sync,
        }
    }

    /// Takes back a saved frame position; refused when out of range (a frame is never past 1024 lines here).
    pub fn set_timing(&mut self, t: VdcTiming) -> Result<(), String> {
        t.validate()?;
        self.vline = t.vline;
        self.latched_height = t.latched_height;
        self.latched_total = t.latched_total;
        self.cut_blank = t.cut_blank;
        self.from_sync = t.from_sync;
        Ok(())
    }

    /// A new frame of the controller's own; its registers are latched 2 lines in (`latch`, fact V19).
    fn restart(&mut self) {
        self.vline = 0;
    }

    /// The vertical registers taken for the frame (fact V19).
    fn latch(&mut self) {
        self.active_start = self.active_start();
        self.latched_height = self.display_height();
        self.latched_total = self.active_start + self.latched_height + (self.reg[0x0E] & 0xFF);
    }

    /// The raw VRAM, for debuggers.
    #[must_use]
    pub fn vram(&self) -> &[u16] {
        &self.vram
    }

    /// The sprite attribute table copy (256 words), for debuggers.
    #[must_use]
    pub fn satb(&self) -> &[u16] {
        &self.satb
    }

    /// A register's value (for debuggers and tests).
    #[must_use]
    pub fn register(&self, index: usize) -> u16 {
        self.reg[index]
    }

    fn increment(&self) -> u16 {
        [1, 32, 64, 128][usize::from((self.reg[5] >> 11) & 3)]
    }

    /// A read of port 0 (status), 2 (data low) or 3 (data high). Reading the status clears the flags.
    pub fn read(&mut self, port: u8) -> u8 {
        match port & 3 {
            0 => {
                let s = self.status;
                self.status &= !(ST_CR | ST_OR | ST_RR | ST_DS | ST_DV | ST_VD);
                s
            }
            1 => 0,
            // the read buffer, whatever register is selected; the high byte moves on to the next word only when VRR is (fact V18)
            2 => self.read_buf as u8,
            _ => {
                let v = (self.read_buf >> 8) as u8;
                if self.select == 2 {
                    self.reg[1] = self.reg[1].wrapping_add(self.increment());
                    self.read_buf = self.vram[usize::from(self.reg[1]) & (VRAM_WORDS - 1)];
                }
                v
            }
        }
    }

    /// A write to port 0 (register select), 2 (data low) or 3 (data high).
    pub fn write(&mut self, port: u8, v: u8) {
        match port & 3 {
            0 => self.select = v & 0x1F,
            1 => {}
            2 => {
                let r = usize::from(self.select);
                if r < 0x14 {
                    if r == 2 {
                        self.low_latch = v;
                    } else {
                        self.reg[r] = (self.reg[r] & 0xFF00) | u16::from(v);
                    }
                }
            }
            _ => {
                let r = usize::from(self.select);
                if r >= 0x14 {
                    return;
                }
                if r != 2 {
                    self.reg[r] = (self.reg[r] & 0x00FF) | (u16::from(v) << 8);
                }
                self.after_high_write(r, v);
            }
        }
    }

    fn after_high_write(&mut self, r: usize, v: u8) {
        match r {
            1 => {
                self.read_buf = self.vram[usize::from(self.reg[1]) & (VRAM_WORDS - 1)];
            }
            2 => {
                let word = (u16::from(v) << 8) | u16::from(self.low_latch);
                // there is no VRAM at $8000-$FFFF: a write there is lost, it does not wrap to $0000 (fact V14)
                if let Some(cell) = self.vram.get_mut(usize::from(self.reg[0])) {
                    *cell = word;
                }
                self.reg[0] = self.reg[0].wrapping_add(self.increment());
            }
            8 => self.byr_reload = true,
            0x12 => self.vram_dma(),
            0x13 => self.satb_pending = true,
            _ => {}
        }
    }

    fn vram_dma(&mut self) {
        let dcr = self.reg[0x0F];
        let mut src = self.reg[0x10];
        let mut dst = self.reg[0x11];
        let count = u32::from(self.reg[0x12]) + 1;
        for _ in 0..count {
            let w = self.vram[usize::from(src) & (VRAM_WORDS - 1)];
            if let Some(cell) = self.vram.get_mut(usize::from(dst)) {
                *cell = w;
            }
            src = if dcr & 4 != 0 {
                src.wrapping_sub(1)
            } else {
                src.wrapping_add(1)
            };
            dst = if dcr & 8 != 0 {
                dst.wrapping_sub(1)
            } else {
                dst.wrapping_add(1)
            };
        }
        self.reg[0x10] = src;
        self.reg[0x11] = dst;
        if dcr & 2 != 0 {
            self.status |= ST_DV;
        }
    }

    fn satb_dma(&mut self) {
        let base = usize::from(self.reg[0x13]);
        for i in 0..256 {
            self.satb[i] = self.vram[(base + i) & (VRAM_WORDS - 1)];
        }
        // the transfer takes a few lines: its end flag comes after the vertical-blank flag, so a game whose handler
        // reads the status once sees two interrupts (fact V15)
        self.satb_busy = SATB_DMA_LINES;
    }

    /// Whether the interrupt line to the CPU (`IRQ1`) is asserted.
    #[must_use]
    pub fn irq(&self) -> bool {
        let cr = self.reg[5];
        let dcr = self.reg[0x0F];
        let s = self.status;
        (s & ST_CR != 0 && cr & 1 != 0)
            || (s & ST_OR != 0 && cr & 2 != 0)
            || (s & ST_RR != 0 && cr & 4 != 0)
            || (s & ST_VD != 0 && cr & 8 != 0)
            || (s & ST_DS != 0 && dcr & 1 != 0)
            || (s & ST_DV != 0 && dcr & 2 != 0)
    }

    /// The visible width in dots: `(HDW + 1) * 8`.
    #[must_use]
    pub fn display_width(&self) -> u16 {
        (self.reg[0x0B] & 0x7F) * 8 + 8
    }

    /// The number of active lines: `VDW + 1`.
    #[must_use]
    pub fn display_height(&self) -> u16 {
        (self.reg[0x0D] & 0x1FF) + 1
    }

    /// The number of lines in a frame: the lines before the picture, the picture and the `VCR` lines after it.
    /// Latched at the start of each frame, clamped to what a television can show.
    #[must_use]
    pub fn frame_lines(&self) -> u16 {
        self.frame_total
    }

    /// The first active line of the frame as latched when the frame began.
    #[must_use]
    pub fn frame_start(&self) -> u16 {
        self.active_start
    }

    /// The first active line of the frame (counted from the first line of the frame).
    #[must_use]
    pub fn active_start(&self) -> u16 {
        let vsw = self.reg[0x0C] & 0x1F;
        let vds = self.reg[0x0C] >> 8;
        vsw + vds + 2
    }

    /// Whether the next `start_line` (of encoder line `line`) raises the vertical blank (fact V19).
    #[must_use]
    pub fn blank_at_next_start(&self, line: u16, encoder_lines: u16) -> bool {
        self.lines_to_blank_limited(line, encoder_lines, 1) == 0
    }

    /// How many `start_line` calls from now (0: the next) the vertical blank starts on, the next one being encoder line
    /// `line` of the encoder's `encoder_lines`-line frames; later frames are taken with the registers as they are now (fact
    /// V19). For the host's frame end.
    #[must_use]
    pub fn lines_to_blank(&self, line: u16, encoder_lines: u16) -> u32 {
        self.lines_to_blank_limited(
            line,
            encoder_lines,
            u32::from(encoder_lines.max(262)) * 2 + 4,
        )
    }

    fn lines_to_blank_limited(&self, line: u16, encoder_lines: u16, limit: u32) -> u32 {
        let lines = encoder_lines.max(262);
        let (mut vline, mut start, mut height, mut total, mut cut, mut from_sync) = (
            self.vline,
            self.active_start,
            self.latched_height,
            self.latched_total,
            self.cut_blank,
            self.from_sync,
        );
        let mut l = line % lines;
        for k in 0..limit {
            let mut blank = std::mem::take(&mut cut);
            if l == 0 {
                if vline == start + height {
                    blank = true;
                } else if (from_sync && vline >= start && vline < start + height)
                    || vline + 1 == start + height
                {
                    cut = true;
                }
                from_sync = true;
                vline = 0;
            } else if vline >= total {
                blank |= vline == start + height;
                from_sync = false;
                vline = 0;
            }
            if vline == 2 {
                start = self.active_start();
                height = self.display_height();
                total = start + height + (self.reg[0x0E] & 0xFF);
            }
            if blank || vline == start + height {
                return k;
            }
            vline += 1;
            l = (l + 1) % lines;
        }
        u32::from(lines)
    }

    /// The colour encoder's frame length in lines (262 or 263), the shortest frame (fact V16).
    pub fn set_min_lines(&mut self, lines: u16) {
        self.min_lines = lines;
    }

    /// Called at the start of every line of the frame. `line` counts from 0 at the first line of the frame.
    /// Sets the line-based status flags and, for an active line, draws it into `out` (palette indexes, one per
    /// dot, `display_width()` of them) and returns its row within the picture (0 for the first active line).
    pub fn start_line(&mut self, line: u16, out: &mut Vec<u16>) -> Option<u16> {
        // a display the last sync cut short blanks on this line (fact V19)
        let mut blank = std::mem::take(&mut self.cut_blank);
        let end = self.active_start + self.latched_height;
        if line == 0 {
            self.frame = self.frame.wrapping_add(1);
            // the colour encoder's sync starts every frame of its own (262 or 263 lines, facts V16, V17) and restarts the
            // controller's (fact V19): a display it ends exactly blanks now; one it cuts short blanks on the next line when
            // that frame began at the last sync, and not when it began of itself in the middle of the encoder's frame
            self.frame_total = self.min_lines.max(262);
            if self.vline == end {
                blank = true;
            } else if (self.from_sync && self.vline >= self.active_start && self.vline < end)
                || self.vline + 1 == end
            {
                self.cut_blank = true;
            }
            self.restart();
            self.from_sync = true;
        } else if self.vline >= self.latched_total {
            // the controller's frame ends of itself after start + height + VCR lines; with VCR 0 that is the blank's line
            // (fact V19)
            blank |= self.vline == end;
            self.restart();
            self.from_sync = false;
        }
        let line = self.vline;
        self.vline = self.vline.saturating_add(1);
        if line == 2 {
            self.latch();
        }
        if self.satb_busy > 0 {
            self.satb_busy -= 1;
            if self.satb_busy == 0 && self.reg[0x0F] & 1 != 0 {
                self.status |= ST_DS;
            }
        }
        let start = self.active_start;
        let height = self.latched_height;
        let active = line >= start && line < start + height;
        // raster compare: the counter is 64 on the first active line
        if line >= start {
            let counter = 64 + (line - start);
            if counter == (self.reg[6] & 0x3FF) && self.reg[5] & 4 != 0 {
                self.status |= ST_RR;
            }
        }
        if blank || line == start + height {
            if self.reg[5] & 8 != 0 {
                self.status |= ST_VD;
            }
            if self.satb_pending || self.reg[0x0F] & 0x10 != 0 {
                self.satb_pending = false;
                self.satb_dma();
            }
        }
        if !active {
            return None;
        }
        if line == start || self.byr_reload {
            self.bg_y = self.reg[8] & 0x1FF;
            self.byr_reload = false;
        } else {
            self.bg_y = (self.bg_y + 1) & 0x1FF;
        }
        self.draw_line(line - start, out);
        Some(line - start)
    }

    fn draw_line(&mut self, row: u16, out: &mut Vec<u16>) {
        let width = usize::from(self.display_width());
        out.clear();
        out.resize(width, 0);
        let cr = self.reg[5];
        let mut bg_opaque = vec![false; width];
        if cr & 0x80 != 0 && !self.hides(0) {
            self.draw_background(out, &mut bg_opaque);
        }
        if cr & 0x40 != 0 {
            let without = self.hides(1).then(|| out.clone());
            self.draw_sprites(row, out, &bg_opaque);
            if let Some(without) = without {
                *out = without;
            }
        }
    }

    /// Draws the background's line a tile at a time: the eight pixels of a tile share a map entry and a pattern row.
    /// `draw_background_reference` is the plain form.
    fn draw_background(&self, out: &mut [u16], opaque: &mut [bool]) {
        let mwr = self.reg[9];
        let vw_tiles = [32usize, 64, 128, 128][usize::from((mwr >> 4) & 3)];
        let vh_tiles = if mwr & 0x40 != 0 { 64usize } else { 32 };
        let vy = usize::from(self.bg_y) & (vh_tiles * 8 - 1);
        let map_row = (vy >> 3) * vw_tiles;
        let mut vx = usize::from(self.reg[7] & 0x3FF) & (vw_tiles * 8 - 1);
        let mut x = 0;
        while x < out.len() {
            let entry = self.vram[(map_row + (vx >> 3)) & (VRAM_WORDS - 1)];
            let addr = usize::from(entry & 0x0FFF) * 16 + (vy & 7);
            let p01 = self.vram[addr & (VRAM_WORDS - 1)];
            let p23 = self.vram[(addr + 8) & (VRAM_WORDS - 1)];
            let from = vx & 7;
            let n = (8 - from).min(out.len() - x);
            if p01 | p23 != 0 {
                let pal = (entry >> 12) << 4;
                let dots = out[x..x + n].iter_mut().zip(&mut opaque[x..x + n]);
                for (i, (px, opaque)) in dots.enumerate() {
                    let bit = 7 - (from + i);
                    let pix = ((p01 >> bit) & 1)
                        | (((p01 >> (8 + bit)) & 1) << 1)
                        | (((p23 >> bit) & 1) << 2)
                        | (((p23 >> (8 + bit)) & 1) << 3);
                    if pix != 0 {
                        *px = pal | pix;
                        *opaque = true;
                    }
                }
            }
            x += n;
            vx = (vx + n) & (vw_tiles * 8 - 1);
        }
    }

    /// The plain per-pixel form of `draw_background`, kept as the reference the tests compare it with.
    #[cfg(test)]
    fn draw_background_reference(&self, out: &mut [u16], opaque: &mut [bool]) {
        let mwr = self.reg[9];
        let vw_tiles = [32usize, 64, 128, 128][usize::from((mwr >> 4) & 3)];
        let vh_tiles = if mwr & 0x40 != 0 { 64usize } else { 32 };
        let vy = usize::from(self.bg_y) & (vh_tiles * 8 - 1);
        let bxr = usize::from(self.reg[7] & 0x3FF);
        let ty = vy >> 3;
        let fine_y = vy & 7;
        for (x, px) in out.iter_mut().enumerate() {
            let vx = (bxr + x) & (vw_tiles * 8 - 1);
            let entry = self.vram[(ty * vw_tiles + (vx >> 3)) & (VRAM_WORDS - 1)];
            let tile = usize::from(entry & 0x0FFF);
            let pal = entry >> 12;
            let addr = tile * 16 + fine_y;
            let p01 = self.vram[addr & (VRAM_WORDS - 1)];
            let p23 = self.vram[(addr + 8) & (VRAM_WORDS - 1)];
            let bit = 7 - (vx & 7);
            let pix = ((p01 >> bit) & 1)
                | (((p01 >> (8 + bit)) & 1) << 1)
                | (((p23 >> bit) & 1) << 2)
                | (((p23 >> (8 + bit)) & 1) << 3);
            if pix != 0 {
                *px = (pal << 4) | pix;
                opaque[x] = true;
            }
        }
    }

    fn draw_sprites(&mut self, row: u16, out: &mut [u16], bg_opaque: &[bool]) {
        // sprite coordinates: Y = line + 64 and X = dot + 32 on the sprite table's scale
        let line = i32::from(row);
        let width = out.len() as i32;
        let mut chosen: Vec<usize> = Vec::with_capacity(16);
        let mut cells_used = 0u32;
        let mut overflow = false;
        for i in 0..64 {
            let y = i32::from(self.satb[i * 4] & 0x3FF) - 64;
            let attr = self.satb[i * 4 + 3];
            let h = [16, 32, 64, 64][usize::from((attr >> 12) & 3)];
            if line < y || line >= y + h {
                continue;
            }
            let cells = if attr & 0x100 != 0 { 2 } else { 1 };
            if cells_used + cells > 16 {
                overflow = true;
                continue;
            }
            cells_used += cells;
            chosen.push(i);
        }
        if overflow && self.reg[5] & 2 != 0 {
            self.status |= ST_OR;
        }
        let bg_line = out.to_vec();
        // the dots the other sprites drew: sprite 0 comes last (the lowest index is drawn last), and a dot of it over one
        // of these is a collision (fact V10: only sprite 0 collides)
        let mut others = vec![false; out.len()];
        // draw in reverse so a lower index lands on top; `owner` records the winner for the priority test
        for &i in chosen.iter().rev() {
            let y = i32::from(self.satb[i * 4] & 0x3FF) - 64;
            let x0 = i32::from(self.satb[i * 4 + 1] & 0x3FF) - 32;
            let pat = self.satb[i * 4 + 2];
            let attr = self.satb[i * 4 + 3];
            let wide = attr & 0x100 != 0;
            let hmode = usize::from((attr >> 12) & 3);
            let h = [16, 32, 64, 64][hmode];
            let pal = 256 + ((attr & 0x0F) << 4);
            let hflip = attr & 0x800 != 0;
            let vflip = attr & 0x8000 != 0;
            let mut n = usize::from((pat >> 1) & 0x3FF);
            if wide {
                n &= !1;
            }
            match hmode {
                1 => n &= !2,
                2 | 3 => n &= !6,
                _ => {}
            }
            let mut r = (line - y) as usize;
            if vflip {
                r = (h as usize) - 1 - r;
            }
            let cell_row = r >> 4;
            let in_row = r & 15;
            let total_w = if wide { 32 } else { 16 };
            for sx in 0..total_w {
                let dx = x0 + sx;
                if dx < 0 || dx >= width {
                    continue;
                }
                let fx = if hflip { total_w - 1 - sx } else { sx } as usize;
                let cell_x = fx >> 4;
                let bit = 15 - (fx & 15);
                let cell = n + cell_x + cell_row * 2;
                let base = (cell << 6) + in_row;
                let p0 = (self.vram[base & (VRAM_WORDS - 1)] >> bit) & 1;
                let p1 = (self.vram[(base + 16) & (VRAM_WORDS - 1)] >> bit) & 1;
                let p2 = (self.vram[(base + 32) & (VRAM_WORDS - 1)] >> bit) & 1;
                let p3 = (self.vram[(base + 48) & (VRAM_WORDS - 1)] >> bit) & 1;
                let pix = p0 | (p1 << 1) | (p2 << 2) | (p3 << 3);
                if pix == 0 {
                    continue;
                }
                let d = dx as usize;
                if i != 0 {
                    others[d] = true;
                } else if others[d] && self.reg[5] & 1 != 0 {
                    self.status |= ST_CR;
                }
                let behind = attr & 0x80 == 0 && bg_opaque[d];
                // a lower-numbered sprite wins the dot even when it hides behind the background
                out[d] = if behind { bg_line[d] } else { pal + pix };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_background_line_drawn_by_tiles_is_the_one_drawn_pixel_by_pixel() {
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut v = Vdc::new();
        for w in v.vram.iter_mut() {
            *w = random() as u16;
        }
        for n in 0..3000 {
            v.reg[7] = random() as u16;
            v.reg[9] = random() as u16;
            v.bg_y = random() as u16 & 0x1FF;
            let at = random() as usize & (VRAM_WORDS - 16);
            v.vram[at..at + 16].fill(0);
            let width = 8 * (1 + random() as usize % 64);
            let (mut fast, mut plain) = (
                (vec![0; width], vec![false; width]),
                (vec![0; width], vec![false; width]),
            );
            v.draw_background(&mut fast.0, &mut fast.1);
            v.draw_background_reference(&mut plain.0, &mut plain.1);
            assert!(fast == plain, "case {n}");
        }
    }

    fn setup_reg(v: &mut Vdc, r: u8, value: u16) {
        v.write(0, r);
        v.write(2, value as u8);
        v.write(3, (value >> 8) as u8);
    }

    /// Runs the controller line by line from `from` (an encoder line) for `lines` lines in 262-line encoder frames, applying
    /// `writes` (encoder line, register, value) as it goes; returns the encoder lines (counted from the start) whose start
    /// raised the vertical blank.
    fn blanks(v: &mut Vdc, from: u32, lines: u32, writes: &[(u32, u8, u16)]) -> Vec<u32> {
        let mut out = Vec::new();
        let mut buf = Vec::new();
        v.set_min_lines(262);
        setup_reg(v, 5, 8); // the blank's flag on
        for n in 0..lines {
            for &(at, r, val) in writes {
                if at == n {
                    setup_reg(v, r, val);
                }
            }
            v.start_line(((from + n) % 262) as u16, &mut buf);
            if v.read(0) & ST_VD != 0 {
                out.push(n);
            }
        }
        out
    }

    fn usual(v: &mut Vdc) {
        setup_reg(v, 0x0C, 0x0F02);
        setup_reg(v, 0x0D, 0x00EF);
        setup_reg(v, 0x0E, 3);
    }

    fn gaps(b: &[u32]) -> Vec<u32> {
        b.windows(2).map(|w| w[1] - w[0]).collect()
    }

    /// Fact V19, as measured in Beetle PCE Fast with the `latch` cards (lines between vertical blanks).
    #[test]
    fn the_vertical_registers_take_effect_at_the_next_frame_start() {
        // steady with the usual registers: a blank on line 259 of every 262
        let mut v = Vdc::new();
        usual(&mut v);
        let b = blanks(&mut v, 0, 262 * 6, &[]);
        assert_eq!(&b[1..4], &[259 + 262, 259 + 524, 259 + 786]);
        // VDW $7F written just after a blank: the next blank on line 147 of the next frame, then every 262 lines (the
        // controller's second frame of 150 lines is still before its display when the encoder's sync restarts it)
        let mut v = Vdc::new();
        usual(&mut v);
        let b = blanks(&mut v, 0, 262 * 6, &[(262 + 260, 0x0D, 0x7F)]);
        assert_eq!(gaps(&b[1..])[..3], [150, 262, 262]);
        // the same written mid-display (line 166): that frame keeps its height, the next has the new one
        let mut v = Vdc::new();
        usual(&mut v);
        let b = blanks(&mut v, 0, 262 * 6, &[(262 + 166, 0x0D, 0x7F)]);
        assert_eq!(gaps(&b[1..])[..2], [150, 262]);
    }

    /// Fact V19: a short frame repeats within the encoder's (start + height + VCR lines), the encoder's sync restarting it.
    #[test]
    fn a_short_frame_repeats_until_the_encoder_restarts_it() {
        for (vdw, want) in [
            (0x3Fu16, vec![86, 86, 90, 86, 86, 90]),
            (0x5F, vec![118, 144, 118, 144]),
        ] {
            let mut v = Vdc::new();
            usual(&mut v);
            let b = blanks(&mut v, 0, 262 * 7, &[(262 + 260, 0x0D, vdw)]);
            let g = gaps(&b);
            let first = g
                .iter()
                .position(|&x| x == 262 - 259 + 19 + vdw as u32 + 1)
                .unwrap();
            assert_eq!(
                &g[first + 1..first + 1 + want.len()],
                &want[..],
                "VDW {vdw:02X}"
            );
        }
        // VCR 0: start + height alone (19 + 11 = 30)
        let mut v = Vdc::new();
        usual(&mut v);
        let b = blanks(
            &mut v,
            0,
            262 * 3,
            &[(262 + 260, 0x0D, 0x0A), (262 + 260, 0x0E, 0)],
        );
        assert!(
            gaps(&b).windows(3).any(|w| w == [30, 30, 30]),
            "{:?}",
            gaps(&b)
        );
    }

    /// Fact V19: the registers are latched 2 lines into the frame: VDW $7F written on line 1 still makes that frame's blank
    /// line 147; written on line 2 it waits for the next frame (the `l_` cards).
    #[test]
    fn the_registers_are_latched_two_lines_into_the_frame() {
        // a write applied before `start_line(n)` is one made during line n - 1
        for (at, first) in [(2u32, 147u32), (3, 259)] {
            let mut v = Vdc::new();
            usual(&mut v);
            let b = blanks(&mut v, 0, 262 * 4, &[(262 + at, 0x0D, 0x7F)]);
            assert_eq!(b[1], 262 + first, "written on line {at}");
        }
    }

    /// Fact V19: at the sync a display of a frame that began of itself is cut without a blank, unless it would have ended on
    /// the next line anyway (VPR 0, VDW $7F: 2 + 128 lines, frames of 133: blanks 133, 133, then 129 lines apart).
    #[test]
    fn a_display_ending_on_the_line_after_the_sync_still_blanks() {
        let mut v = Vdc::new();
        usual(&mut v);
        let b = blanks(
            &mut v,
            0,
            262 * 6,
            &[(262 + 260, 0x0C, 0x0000), (262 + 260, 0x0D, 0x7F)],
        );
        let g = gaps(&b[1..]);
        assert!(g.windows(4).any(|w| w == [133, 129, 133, 129]), "{g:?}");
    }

    /// Fact V19: a display the encoder's sync cuts short ends with a blank on the next line (VPR $1702: 27 + 240 lines).
    #[test]
    fn a_display_cut_by_the_sync_blanks_on_the_next_line() {
        let mut v = Vdc::new();
        usual(&mut v);
        let b = blanks(&mut v, 0, 262 * 6, &[(262 + 260, 0x0C, 0x1702)]);
        assert_eq!(gaps(&b[1..])[..3], [262 - 259 + 263, 262, 262]);
    }

    /// After Burner II's registers add up to 259 lines; the frame is the colour encoder's 263 (fact V16).
    #[test]
    fn a_frame_is_never_shorter_than_the_colour_encoder_s() {
        let mut v = Vdc::new();
        setup_reg(&mut v, 0x0C, 0x1B02);
        setup_reg(&mut v, 0x0D, 0x00DF);
        setup_reg(&mut v, 0x0E, 0x0004);
        let mut out = Vec::new();
        v.set_min_lines(263);
        v.start_line(0, &mut out);
        assert_eq!(v.frame_lines(), 263);
        v.set_min_lines(262);
        v.start_line(0, &mut out);
        assert_eq!(v.frame_lines(), 262);
    }

    /// Zero Wing's registers add up to 506 lines; the colour encoder's sync ends the frame at its 263 (fact V17).
    #[test]
    fn a_frame_is_never_longer_than_the_colour_encoder_s() {
        let mut v = Vdc::new();
        setup_reg(&mut v, 0x0C, 0x0F02);
        setup_reg(&mut v, 0x0D, 0x00EF);
        setup_reg(&mut v, 0x0E, 0x00F6);
        let mut out = Vec::new();
        v.set_min_lines(263);
        v.start_line(0, &mut out);
        assert_eq!(v.frame_lines(), 263);
    }

    /// Fact V18: the data ports read the read buffer whatever register is selected, and move on to the next word only when
    /// VRR is; the buffer starts at `$FFFF` (Battle Royale keeps what `$00FF` reads at power-on).
    #[test]
    fn the_read_buffer_starts_at_ffff_and_reads_with_any_register_selected() {
        let mut v = Vdc::new();
        assert_eq!(v.read(2), 0xFF);
        assert_eq!(v.read(3), 0xFF);
        setup_reg(&mut v, 0, 0x0100); // MAWR
        setup_reg(&mut v, 2, 0x1234); // VWR
        setup_reg(&mut v, 1, 0x0100); // MARR: the buffer takes the word
        v.write(0, 5);
        assert_eq!((v.read(2), v.read(3)), (0x34, 0x12));
        v.write(0, 0);
        assert_eq!(
            (v.read(2), v.read(3)),
            (0x34, 0x12),
            "not moved on with register 5 selected"
        );
        v.write(0, 2);
        assert_eq!((v.read(2), v.read(3)), (0x34, 0x12));
    }

    /// Turrican clears from $4400 on for 16K words: the writes past $7FFF must not wrap onto the map at $0000 (fact V14).
    #[test]
    fn writes_past_the_end_of_vram_are_lost() {
        let mut v = Vdc::new();
        setup_reg(&mut v, 0, 0x0000);
        v.write(0, 2);
        v.write(2, 0x40);
        v.write(3, 0x04);
        setup_reg(&mut v, 0, 0x8000);
        v.write(0, 2);
        v.write(2, 0);
        v.write(3, 0);
        assert_eq!(v.vram()[0], 0x0440);
    }

    #[test]
    fn vram_write_and_read_back_with_increment() {
        let mut v = Vdc::new();
        setup_reg(&mut v, 0, 0x100); // MAWR
        v.write(0, 2);
        v.write(2, 0x34);
        v.write(3, 0x12);
        v.write(2, 0x78);
        v.write(3, 0x56);
        assert_eq!(v.vram()[0x100], 0x1234);
        assert_eq!(v.vram()[0x101], 0x5678);
        setup_reg(&mut v, 1, 0x100); // MARR
        v.write(0, 2);
        assert_eq!(v.read(2), 0x34);
        assert_eq!(v.read(3), 0x12);
        assert_eq!(v.read(2), 0x78);
    }

    #[test]
    fn background_tile_pixels() {
        let mut v = Vdc::new();
        // tile 1: row 0 plane0 = 0x80 (leftmost pixel colour 1)
        v.vram[16] = 0x0080;
        // BAT entry (0,0) = tile 1, palette 3
        v.vram[0] = 0x3001;
        setup_reg(&mut v, 5, 0x0080); // BG on
        setup_reg(&mut v, 0x0B, 0x001F); // 256 wide (HDW is the low byte of HDR)
        setup_reg(&mut v, 0x0D, 0x00EF);
        setup_reg(&mut v, 0x0C, 0x0F02);
        let mut line = Vec::new();
        let start = v.active_start();
        for l in 0..=start {
            let drew = v.start_line(l, &mut line);
            assert_eq!(drew.is_some(), l == start);
        }
        assert_eq!(line.len(), 256);
        assert_eq!(line[0], (3 << 4) | 1);
        assert_eq!(line[1], 0);
    }

    #[test]
    fn a_sprite_shows_its_rows() {
        let mut v = Vdc::new();
        // pattern 1 (cell at word 64): plane 0 rows: row 1 = 0xF000 (leftmost 4 dots), row 2 = 0x0F00
        v.vram[64 + 1] = 0xF000;
        v.vram[64 + 2] = 0x0F00;
        // sprite 0: y=64+10 (line 10), x=32+8 (dot 8), pattern number 1 (bits 1-10 of the word => 2), palette 5
        v.satb[0] = 64 + 10;
        v.satb[1] = 32 + 8;
        v.satb[2] = 1 << 1;
        v.satb[3] = 0x0080 | 5;
        setup_reg(&mut v, 5, 0x0040); // sprites on
        setup_reg(&mut v, 0x0B, 0x001F);
        setup_reg(&mut v, 0x0D, 0x00EF);
        setup_reg(&mut v, 0x0C, 0x0F02);
        let start = v.active_start();
        let mut line = Vec::new();
        for l in 0..start + 13 {
            let drew = v.start_line(l, &mut line);
            if l == start + 11 {
                assert!(drew.is_some());
                assert_eq!(line[8], 256 + (5 << 4) + 1);
                assert_eq!(line[11], 256 + (5 << 4) + 1);
                assert_eq!(line[12], 0);
            }
            if l == start + 12 {
                assert_eq!(line[8], 0);
                assert_eq!(line[12], 256 + (5 << 4) + 1);
            }
        }
    }

    /// Fact V10, the `sprcoll` card in Beetle PCE Fast and Beetle PCE: sprite 0 over another sprite raises the collision
    /// flag (with CR bit 0), two other sprites over each other do not.
    #[test]
    fn only_sprite_0_over_another_sprite_raises_the_collision_flag() {
        let collided = |pair: [usize; 2]| {
            let mut v = Vdc::new();
            v.vram[64] = 0xFFFF; // pattern 1, row 0: 16 dots of colour 1
            for (k, &i) in pair.iter().enumerate() {
                v.satb[i * 4] = 64 + 10;
                v.satb[i * 4 + 1] = 32 + 8 + 4 * k as u16;
                v.satb[i * 4 + 2] = 1 << 1;
                v.satb[i * 4 + 3] = 0x0080;
            }
            setup_reg(&mut v, 5, 0x0041); // sprites on, collision flag enabled
            setup_reg(&mut v, 0x0B, 0x001F);
            setup_reg(&mut v, 0x0D, 0x00EF);
            setup_reg(&mut v, 0x0C, 0x0F02);
            let start = v.active_start();
            let mut line = Vec::new();
            for l in 0..start + 12 {
                v.start_line(l, &mut line);
            }
            v.read(0) & ST_CR != 0
        };
        assert!(collided([0, 1]), "sprite 0 and sprite 1");
        assert!(collided([0, 5]), "sprite 0 and sprite 5");
        assert!(!collided([1, 2]), "sprites 1 and 2");
        assert!(!collided([5, 6]), "sprites 5 and 6");
    }

    #[test]
    fn vblank_flag_and_irq() {
        let mut v = Vdc::new();
        setup_reg(&mut v, 5, 0x0008); // vblank interrupt enable
        setup_reg(&mut v, 0x0D, 0x0003);
        setup_reg(&mut v, 0x0C, 0x0000);
        let mut line = Vec::new();
        let end = v.active_start() + v.display_height();
        for l in 0..end {
            v.start_line(l, &mut line);
            assert!(!v.irq(), "line {l}");
        }
        v.start_line(end, &mut line);
        assert!(v.irq());
        assert_eq!(v.read(0) & ST_VD, ST_VD);
        assert!(!v.irq());
    }
}
