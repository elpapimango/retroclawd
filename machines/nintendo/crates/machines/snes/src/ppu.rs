//! The S-PPU1 and S-PPU2 picture processors, one scanline at a time. Written from the public register documentation (Fullsnes,
//! the SNES dev wiki): the background modes 0-7, sprites, windows, colour math and the Mode 7 matrix. The picture is drawn
//! from the state the registers hold when the line's visible part ends, so writes in the horizontal blank (HDMA, IRQ handlers)
//! apply to the next line. Every line is kept 512 wide (hi-res modes 5 and 6 and pseudo hi-res use both halves of each
//! column), and an interlaced frame weaves its two fields into twice the lines.

use serde::{Deserialize, Serialize};

pub const WIDTH: usize = 256;
/// The stored width of a line, and the most lines a woven frame has.
pub const STRIDE: usize = 2 * WIDTH;
pub const MAX_HEIGHT: usize = 478;

/// What `Ppu::pick` needs of one screen.
struct Ranked {
    layers: [usize; 5],
    count: usize,
    /// By layer and priority, the place in the mode's order from the front.
    rank: [[u8; 4]; 5],
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Px {
    /// 15-bit BGR colour, or 0 with `opaque` false.
    color: u16,
    opaque: bool,
    prio: u8,
    /// Sprites: the palette number (0-7); only 4-7 take part in colour math.
    pal: u8,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Ppu {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub hidden_layers: u32,
    pub vram: Vec<u16>,
    #[serde(with = "crate::state::array")]
    pub cgram: [u16; 256],
    #[serde(with = "crate::state::array")]
    pub oam: [u8; 544],
    // registers
    pub inidisp: u8,
    obsel: u8,
    oam_addr: u16,
    oam_reload: u16,
    oam_latch: u8,
    oam_priority: bool,
    bgmode: u8,
    mosaic: u8,
    bgsc: [u8; 4],
    bgnba: [u8; 4],
    bg_hofs: [u16; 4],
    bg_vofs: [u16; 4],
    bg_latch: u8,
    hofs_latch: u8,
    vmain: u8,
    vmaddr: u16,
    vram_prefetch: u16,
    m7sel: u8,
    m7: [u16; 6],
    m7_latch: u8,
    mpy: i32,
    cgadd: u8,
    cg_latch: u8,
    cg_second: bool,
    w12sel: u8,
    w34sel: u8,
    wobjsel: u8,
    wh: [u8; 4],
    wbglog: u8,
    wobjlog: u8,
    tm: u8,
    ts: u8,
    tmw: u8,
    tsw: u8,
    cgwsel: u8,
    cgadsub: u8,
    fixed: [u8; 3],
    setini: u8,
    pub range_over: bool,
    pub time_over: bool,
    // frame output
    frame: Vec<u32>,
    pub frame_height: usize,
    /// A line of this frame was hi-res; the frame is interlaced; which of the two fields it is.
    hires: bool,
    interlace: bool,
    pub field: bool,
    // line buffers
    // (line buffers are redrawn for every line: not part of a state)
    #[serde(skip, default = "empty_bg_lines")]
    bg_line: [[Px; STRIDE]; 4],
    #[serde(skip, default = "empty_line")]
    obj_line: [Px; WIDTH],
}

/// The bits of a byte spread over eight bytes, bit 7 (the leftmost pixel of a character row) in the lowest one.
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

fn empty_bg_lines() -> [[Px; STRIDE]; 4] {
    [[Px::default(); STRIDE]; 4]
}

fn empty_line() -> [Px; WIDTH] {
    [Px::default(); WIDTH]
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

/// Sprite sizes (small, large) in pixels by OBSEL bits 5-7.
const OBJ_SIZES: [(u8, u8); 8] = [
    (8, 16),
    (8, 32),
    (8, 64),
    (16, 32),
    (16, 64),
    (32, 64),
    (16, 32),
    (16, 32),
];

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

    /// The registers, most of which software cannot read back, for the debugger's dumps.
    pub(crate) fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("inidisp", self.inidisp.into()),
            ("obsel", self.obsel.into()),
            ("oam_addr", self.oam_addr.into()),
            ("bgmode", self.bgmode.into()),
            ("mosaic", self.mosaic.into()),
            ("vmain", self.vmain.into()),
            ("vmaddr", self.vmaddr.into()),
            ("m7sel", self.m7sel.into()),
            ("cgadd", self.cgadd.into()),
            ("w12sel", self.w12sel.into()),
            ("w34sel", self.w34sel.into()),
            ("wobjsel", self.wobjsel.into()),
            ("wbglog", self.wbglog.into()),
            ("wobjlog", self.wobjlog.into()),
            ("tm", self.tm.into()),
            ("ts", self.ts.into()),
            ("tmw", self.tmw.into()),
            ("tsw", self.tsw.into()),
            ("cgwsel", self.cgwsel.into()),
            ("cgadsub", self.cgadsub.into()),
            ("setini", self.setini.into()),
            ("bg1sc", self.bgsc[0].into()),
            ("bg1hofs", self.bg_hofs[0].into()),
            ("bg1vofs", self.bg_vofs[0].into()),
            ("bg2sc", self.bgsc[1].into()),
            ("bg2hofs", self.bg_hofs[1].into()),
            ("bg2vofs", self.bg_vofs[1].into()),
            ("bg3sc", self.bgsc[2].into()),
            ("bg3hofs", self.bg_hofs[2].into()),
            ("bg3vofs", self.bg_vofs[2].into()),
            ("bg4sc", self.bgsc[3].into()),
            ("bg4hofs", self.bg_hofs[3].into()),
            ("bg4vofs", self.bg_vofs[3].into()),
        ]
    }

    /// Whether the fields a saved state sets are inside what the picture code indexes with (`like` is this machine's unit).
    pub fn check_state(&self, like: &Ppu) -> Result<(), String> {
        if self.vram.len() != like.vram.len() {
            return Err("the video RAM has another size".to_string());
        }
        if self.frame.len() != like.frame.len() {
            return Err("the picture has another size".to_string());
        }
        if self.frame_height > MAX_HEIGHT {
            return Err("the picture is too tall".to_string());
        }
        Ok(())
    }

    pub fn new() -> Ppu {
        Ppu {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            vram: vec![0; 0x8000],
            cgram: [0; 256],
            oam: [0; 544],
            inidisp: 0x80,
            obsel: 0,
            oam_addr: 0,
            oam_reload: 0,
            oam_latch: 0,
            oam_priority: false,
            bgmode: 0,
            mosaic: 0,
            bgsc: [0; 4],
            bgnba: [0; 4],
            bg_hofs: [0; 4],
            bg_vofs: [0; 4],
            bg_latch: 0,
            hofs_latch: 0,
            vmain: 0,
            vmaddr: 0,
            vram_prefetch: 0,
            m7sel: 0,
            m7: [0; 6],
            m7_latch: 0,
            mpy: 0,
            cgadd: 0,
            cg_latch: 0,
            cg_second: false,
            w12sel: 0,
            w34sel: 0,
            wobjsel: 0,
            wh: [0; 4],
            wbglog: 0,
            wobjlog: 0,
            tm: 0,
            ts: 0,
            tmw: 0,
            tsw: 0,
            cgwsel: 0,
            cgadsub: 0,
            fixed: [0; 3],
            setini: 0,
            range_over: false,
            time_over: false,
            frame: vec![0; STRIDE * MAX_HEIGHT],
            frame_height: 224,
            hires: false,
            interlace: false,
            field: false,
            bg_line: empty_bg_lines(),
            obj_line: [Px::default(); WIDTH],
        }
    }

    pub fn debug_regs(&self) -> String {
        format!(
            "inidisp {:02x} mode {} tm {:02x} ts {:02x} mosaic {:02x} bgsc {:02x?} nba {:02x?} hofs {:04x?} vofs {:04x?} obsel {:02x} setini {:02x} cgwsel {:02x} cgadsub {:02x}",
            self.inidisp,
            self.mode(),
            self.tm,
            self.ts,
            self.mosaic,
            self.bgsc,
            self.bgnba,
            self.bg_hofs,
            self.bg_vofs,
            self.obsel,
            self.setini,
            self.cgwsel,
            self.cgadsub
        )
    }

    pub fn overscan(&self) -> bool {
        self.setini & 4 != 0
    }
    pub fn visible_lines(&self) -> u16 {
        if self.overscan() { 239 } else { 224 }
    }
    /// Whether the frame being built is interlaced (it then has one line more in the first field).
    pub fn interlaced(&self) -> bool {
        self.setini & 1 != 0
    }
    /// The width of the picture in `picture()`.
    pub fn frame_width(&self) -> usize {
        if self.hires { STRIDE } else { WIDTH }
    }
    /// The finished picture, `frame_width() x frame_height` pixels of 0RGB.
    pub fn picture(&self) -> impl Iterator<Item = u32> + '_ {
        let step = STRIDE / self.frame_width();
        self.frame[..STRIDE * self.frame_height]
            .iter()
            .step_by(step)
            .copied()
    }
    /// Starts the other field (at the first line of a frame).
    pub fn next_field(&mut self) {
        self.field = !self.field;
    }
    fn hires_mode(&self) -> bool {
        matches!(self.mode(), 5 | 6)
    }
    pub fn forced_blank(&self) -> bool {
        self.inidisp & 0x80 != 0
    }
    pub fn brightness(&self) -> u8 {
        self.inidisp & 15
    }

    // ---- registers -------------------------------------------------------------------------------------------

    fn vram_increment(&self) -> u16 {
        match self.vmain & 3 {
            0 => 1,
            1 => 32,
            _ => 128,
        }
    }

    fn vram_addr(&self) -> usize {
        let a = self.vmaddr;
        let t = match (self.vmain >> 2) & 3 {
            0 => a,
            1 => (a & 0xFF00) | ((a & 0x00E0) >> 5) | ((a & 0x001F) << 3),
            2 => (a & 0xFE00) | ((a & 0x01C0) >> 6) | ((a & 0x003F) << 3),
            _ => (a & 0xFC00) | ((a & 0x0380) >> 7) | ((a & 0x007F) << 3),
        };
        t as usize & 0x7FFF
    }

    pub fn read(&mut self, reg: u8, open_bus: u8) -> u8 {
        match reg {
            0x34..=0x36 => ((self.mpy >> (8 * (reg - 0x34))) & 0xFF) as u8,
            0x38 => {
                let a = self.oam_addr as usize & 0x3FF;
                let b = if a < 0x200 {
                    self.oam[a]
                } else {
                    self.oam[0x200 + (a & 0x1F)]
                };
                self.oam_addr = (self.oam_addr + 1) & 0x3FF;
                b
            }
            0x39 => {
                let v = self.vram_prefetch as u8;
                if self.vmain & 0x80 == 0 {
                    self.vram_prefetch = self.vram[self.vram_addr()];
                    self.vmaddr = self.vmaddr.wrapping_add(self.vram_increment());
                }
                v
            }
            0x3A => {
                let v = (self.vram_prefetch >> 8) as u8;
                if self.vmain & 0x80 != 0 {
                    self.vram_prefetch = self.vram[self.vram_addr()];
                    self.vmaddr = self.vmaddr.wrapping_add(self.vram_increment());
                }
                v
            }
            0x3B => {
                let c = self.cgram[self.cgadd as usize];
                let v = if self.cg_second {
                    (c >> 8) as u8 & 0x7F
                } else {
                    c as u8
                };
                if self.cg_second {
                    self.cgadd = self.cgadd.wrapping_add(1);
                }
                self.cg_second = !self.cg_second;
                v
            }
            0x3E => {
                0x01 | if self.range_over { 0x40 } else { 0 }
                    | if self.time_over { 0x80 } else { 0 }
            }
            _ => open_bus,
        }
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0x00 => self.inidisp = v,
            0x01 => self.obsel = v,
            0x02 => {
                self.oam_reload = (self.oam_reload & 0x100) | v as u16;
                self.oam_addr = self.oam_reload << 1;
            }
            0x03 => {
                self.oam_reload = (self.oam_reload & 0xFF) | ((v as u16 & 1) << 8);
                self.oam_priority = v & 0x80 != 0;
                self.oam_addr = self.oam_reload << 1;
            }
            0x04 => {
                let a = self.oam_addr as usize & 0x3FF;
                if a >= 0x200 {
                    self.oam[0x200 + (a & 0x1F)] = v;
                } else if a & 1 == 0 {
                    self.oam_latch = v;
                } else {
                    self.oam[a - 1] = self.oam_latch;
                    self.oam[a] = v;
                }
                self.oam_addr = (self.oam_addr + 1) & 0x3FF;
            }
            0x05 => self.bgmode = v,
            0x06 => self.mosaic = v,
            0x07..=0x0A => self.bgsc[(reg - 7) as usize] = v,
            0x0B => {
                self.bgnba[0] = v & 15;
                self.bgnba[1] = v >> 4;
            }
            0x0C => {
                self.bgnba[2] = v & 15;
                self.bgnba[3] = v >> 4;
            }
            0x0D..=0x14 => {
                let bg = ((reg - 0x0D) / 2) as usize;
                if reg & 1 == 1 {
                    // horizontal
                    self.bg_hofs[bg] = ((v as u16) << 8)
                        | (self.bg_latch & !7) as u16
                        | (self.hofs_latch & 7) as u16;
                    self.bg_latch = v;
                    self.hofs_latch = v;
                    if bg == 0 {
                        self.m7[4] = (((v as u16) << 8) | self.m7_latch as u16) & 0x1FFF;
                        self.m7_latch = v;
                    }
                } else {
                    self.bg_vofs[bg] = ((v as u16) << 8) | self.bg_latch as u16;
                    self.bg_latch = v;
                    if bg == 0 {
                        self.m7[5] = (((v as u16) << 8) | self.m7_latch as u16) & 0x1FFF;
                        self.m7_latch = v;
                    }
                }
            }
            0x15 => self.vmain = v,
            0x16 => {
                self.vmaddr = (self.vmaddr & 0xFF00) | v as u16;
                self.vram_prefetch = self.vram[self.vram_addr()];
            }
            0x17 => {
                self.vmaddr = (self.vmaddr & 0x00FF) | ((v as u16) << 8);
                self.vram_prefetch = self.vram[self.vram_addr()];
            }
            0x18 => {
                let a = self.vram_addr();
                self.vram[a] = (self.vram[a] & 0xFF00) | v as u16;
                if self.vmain & 0x80 == 0 {
                    self.vmaddr = self.vmaddr.wrapping_add(self.vram_increment());
                }
            }
            0x19 => {
                let a = self.vram_addr();
                self.vram[a] = (self.vram[a] & 0x00FF) | ((v as u16) << 8);
                if self.vmain & 0x80 != 0 {
                    self.vmaddr = self.vmaddr.wrapping_add(self.vram_increment());
                }
            }
            0x1A => self.m7sel = v,
            0x1B..=0x20 => {
                let i = (reg - 0x1B) as usize;
                self.m7[i] = ((v as u16) << 8) | self.m7_latch as u16;
                self.m7_latch = v;
                if i < 2 {
                    // the multiplication result: M7A (16 bit signed) times the last byte written to M7B (8 bit signed)
                }
                self.mpy = (self.m7[0] as i16 as i32) * (self.m7[1] as i16 >> 8) as i32;
            }
            0x21 => {
                self.cgadd = v;
                self.cg_second = false;
            }
            0x22 => {
                if !self.cg_second {
                    self.cg_latch = v;
                } else {
                    self.cgram[self.cgadd as usize] =
                        ((v as u16 & 0x7F) << 8) | self.cg_latch as u16;
                    self.cgadd = self.cgadd.wrapping_add(1);
                }
                self.cg_second = !self.cg_second;
            }
            0x23 => self.w12sel = v,
            0x24 => self.w34sel = v,
            0x25 => self.wobjsel = v,
            0x26..=0x29 => self.wh[(reg - 0x26) as usize] = v,
            0x2A => self.wbglog = v,
            0x2B => self.wobjlog = v,
            0x2C => self.tm = v,
            0x2D => self.ts = v,
            0x2E => self.tmw = v,
            0x2F => self.tsw = v,
            0x30 => self.cgwsel = v,
            0x31 => self.cgadsub = v,
            0x32 => {
                let level = v & 31;
                if v & 0x20 != 0 {
                    self.fixed[0] = level;
                }
                if v & 0x40 != 0 {
                    self.fixed[1] = level;
                }
                if v & 0x80 != 0 {
                    self.fixed[2] = level;
                }
            }
            0x33 => self.setini = v,
            _ => {}
        }
    }

    // ---- scanline ---------------------------------------------------------------------------------------------

    pub fn mode(&self) -> u8 {
        self.bgmode & 7
    }

    fn bpp(&self, bg: usize) -> u8 {
        match (self.mode(), bg) {
            (0, _) => 2,
            (1, 0 | 1) => 4,
            (1, _) => 2,
            (2, _) => 4,
            (3, 0) => 8,
            (3, _) => 4,
            (4, 0) => 8,
            (4, _) => 2,
            (5, 0) => 4,
            (5, _) => 2,
            (6, _) => 4,
            _ => 8,
        }
    }

    /// Puts one finished line into the frame.
    fn store(&mut self, y: usize, line: &[u32; STRIDE]) {
        let row = if self.interlace {
            (y - 1) * 2 + self.field as usize
        } else {
            y - 1
        };
        self.frame[row * STRIDE..(row + 1) * STRIDE].copy_from_slice(line);
    }

    pub fn render_line(&mut self, y: usize) {
        if y == 1 {
            self.hires = false;
            self.interlace = self.interlaced();
        }
        self.frame_height = self.visible_lines() as usize * if self.interlace { 2 } else { 1 };
        if self.inidisp & 0x80 != 0 {
            self.store(y, &[0; STRIDE]);
            return;
        }
        self.hires |= self.hires_mode() || self.setini & 8 != 0;
        let mode = self.mode();
        self.obj_line = [Px::default(); WIDTH];
        self.bg_line = empty_bg_lines();
        if mode == 7 {
            self.render_mode7(y);
        } else {
            let n = match mode {
                0 => 4,
                1 => 3,
                6 => 1,
                _ => 2,
            };
            for bg in 0..n {
                self.render_bg(bg, y);
            }
        }
        self.render_objects(y);
        self.compose(y);
    }

    fn mosaic_xy(&self, bg: usize, x: usize, y: usize) -> (usize, usize) {
        if self.mosaic & (1 << bg) != 0 {
            let m = (self.mosaic >> 4) as usize + 1;
            (x - x % m, ((y - 1) / m) * m + 1)
        } else {
            (x, y)
        }
    }

    /// Draws one line of a background. The eight pixels of a character row share a map entry and a pattern row, so they are
    /// worked out together (`cell_row`) and reused until the line leaves the cell. `render_bg_reference` is the plain form.
    fn render_bg(&mut self, bg: usize, y: usize) {
        let mode = self.mode();
        // a hi-res tile is always 16 of the narrow pixels wide
        let hires = self.hires_mode();
        let columns = if hires { STRIDE } else { WIDTH };
        let scale = columns / WIDTH;
        let offset_mode = matches!(mode, 2 | 4 | 6) && bg < 2;
        // a mosaic block covers both halves of a column, and both fields
        let block = self.mosaic & (1 << bg) != 0;
        let (_, my) = self.mosaic_xy(bg, 0, y);
        // an interlaced hi-res layer has a different row in each field
        let my = if hires && self.interlace {
            my * 2 + if block { 0 } else { self.field as usize }
        } else {
            my
        };
        let hofs = self.bg_hofs[bg] as usize;
        let vofs = self.bg_vofs[bg] as usize;
        let mask = 0x400 * scale - 1;
        let mut line = [Px::default(); STRIDE];
        if !block && !offset_mode {
            let py = (my + vofs) & 0x3FF;
            let mut px = (hofs * scale) & mask;
            let mut x = 0;
            while x < columns {
                let cell = self.cell_row(bg, px >> 3, py);
                let from = px & 7;
                let n = (8 - from).min(columns - x);
                line[x..x + n].copy_from_slice(&cell[from..from + n]);
                x += n;
                px = (px + n) & mask;
            }
        } else {
            let mut key = (usize::MAX, 0);
            let mut cell = [Px::default(); 8];
            for (x, out) in line.iter_mut().enumerate().take(columns) {
                let (mx, _) = self.mosaic_xy(bg, x / scale, y);
                let half = if block { 0 } else { x % scale };
                let (mut hofs, mut vofs) = (hofs, vofs);
                if offset_mode {
                    let col = (mx + (hofs & 7)) / 8;
                    if col >= 1 {
                        let (oh, ov) = self.offset_entry(bg, mode, col - 1);
                        if let Some(h) = oh {
                            hofs = (hofs & 7) | (h as usize & 0x3F8);
                        }
                        if let Some(v) = ov {
                            vofs = v as usize & 0x3FF;
                        }
                    }
                }
                let px = ((mx + hofs) * scale + half) & mask;
                let py = (my + vofs) & 0x3FF;
                if key != (px >> 3, py) {
                    key = (px >> 3, py);
                    cell = self.cell_row(bg, px >> 3, py);
                }
                *out = cell[px & 7];
            }
        }
        self.bg_line[bg] = line;
    }

    /// The eight pixels of row `py` of a background in its eight-pixel column `cx`, flips applied.
    fn cell_row(&self, bg: usize, cx: usize, py: usize) -> [Px; 8] {
        let mut out = [Px::default(); 8];
        let bpp = self.bpp(bg);
        let mode = self.mode();
        let big = self.bgmode & (0x10 << bg) != 0;
        // the tile's size as shifts: in eight-pixel columns and in rows
        let wide_tile = usize::from(big || self.hires_mode());
        let tall_tile = 3 + usize::from(big);
        let sc = self.bgsc[bg];
        let (wide, tall) = (sc & 1 != 0, sc & 2 != 0);
        let map_base = ((sc & 0xFC) as usize) << 8;
        let tx = (cx >> wide_tile) & if wide { 63 } else { 31 };
        let ty = (py >> tall_tile) & if tall { 63 } else { 31 };
        // the second screen beside the first, the lower ones after the upper ones
        let screen = (tx >> 5) + (ty >> 5) * if wide { 2 } else { 1 };
        let entry = self.vram[(map_base + screen * 0x400 + (ty & 31) * 32 + (tx & 31)) & 0x7FFF];
        let hflip = entry & 0x4000 != 0;
        let mut column = cx & wide_tile;
        if hflip {
            column ^= wide_tile;
        }
        let mut row = py & ((1 << tall_tile) - 1);
        if entry & 0x8000 != 0 {
            row = (1 << tall_tile) - 1 - row;
        }
        let words_per_tile = match bpp {
            2 => 8,
            4 => 16,
            _ => 32,
        };
        let ch = (entry & 0x3FF) as usize + column + (row / 8) * 16;
        let base = (((self.bgnba[bg] as usize) << 12) + ch * words_per_tile) & 0x7FFF;
        let mut pixels = self.chr_row(base, row % 8, bpp);
        if pixels == 0 {
            return out;
        }
        // the leftmost pixel is in the lowest byte
        if hflip {
            pixels = pixels.swap_bytes();
        }
        let pal = ((entry >> 10) & 7) as usize;
        let direct = self.cgwsel & 1 != 0 && bpp == 8 && (mode == 3 || mode == 4);
        let first = match bpp {
            2 if mode == 0 => bg * 32 + pal * 4,
            2 => pal * 4,
            4 => pal * 16,
            _ => 0,
        };
        let prio = ((entry >> 13) & 1) as u8;
        for (o, c) in out.iter_mut().zip(pixels.to_le_bytes()) {
            if c == 0 {
                continue;
            }
            let color = if direct {
                let (c, pal) = (c as u16, pal as u16);
                ((c & 7) << 2 | (pal & 1) << 1)
                    | (((c >> 3) & 7) << 2 | ((pal >> 1) & 1) << 1) << 5
                    | ((c >> 6) << 3 | ((pal >> 2) & 1) << 2) << 10
            } else {
                self.cgram[(first + c as usize) & 255]
            };
            *o = Px {
                color,
                opaque: true,
                prio,
                pal: 0,
            };
        }
        out
    }

    /// The colour numbers of one row of a character, the leftmost pixel in the lowest byte.
    fn chr_row(&self, base: usize, fy: usize, bpp: u8) -> u64 {
        let mut c = 0;
        for plane_pair in 0..usize::from(bpp) / 2 {
            let w = self.vram[(base + plane_pair * 8 + fy) & 0x7FFF];
            c |= (SPREAD[usize::from(w & 0xFF)] | SPREAD[usize::from(w >> 8)] << 1)
                << (plane_pair * 2);
        }
        c
    }

    /// The plain per-pixel form of `render_bg`, kept as the reference the tests compare it with.
    #[cfg(test)]
    #[allow(clippy::needless_range_loop)]
    fn render_bg_reference(&mut self, bg: usize, y: usize) {
        let bpp = self.bpp(bg);
        let mode = self.mode();
        let big = self.bgmode & (0x10 << bg) != 0;
        let tile_px = if big { 16 } else { 8 };
        // a hi-res tile is always 16 of the narrow pixels wide
        let hires = self.hires_mode();
        let tile_w = if hires { 16 } else { tile_px };
        let columns = if hires { STRIDE } else { WIDTH };
        let scale = columns / WIDTH;
        let sc = self.bgsc[bg];
        let map_base = ((sc & 0xFC) as usize) << 8;
        let wide = sc & 1 != 0;
        let tall = sc & 2 != 0;
        let chr_base = (self.bgnba[bg] as usize) << 12;
        let words_per_tile = match bpp {
            2 => 8,
            4 => 16,
            _ => 32,
        };
        let direct = self.cgwsel & 1 != 0 && bpp == 8 && (mode == 3 || mode == 4);
        let offset_mode = matches!(mode, 2 | 4 | 6) && bg < 2;
        let mut line = [Px::default(); STRIDE];
        for x in 0..columns {
            let (mx, my) = self.mosaic_xy(bg, x / scale, y);
            // a mosaic block covers both halves of a column, and both fields
            let block = self.mosaic & (1 << bg) != 0;
            let half = if block { 0 } else { x % scale };
            // an interlaced hi-res layer has a different row in each field
            let my = if hires && self.interlace {
                my * 2 + if block { 0 } else { self.field as usize }
            } else {
                my
            };
            let mut hofs = self.bg_hofs[bg] as usize;
            let mut vofs = self.bg_vofs[bg] as usize;
            if offset_mode {
                let col = (mx + (hofs & 7)) / 8;
                if col >= 1 {
                    let (oh, ov) = self.offset_entry(bg, mode, col - 1);
                    if let Some(h) = oh {
                        hofs = (hofs & 7) | (h as usize & 0x3F8);
                    }
                    if let Some(v) = ov {
                        vofs = v as usize & 0x3FF;
                    }
                }
            }
            let px = ((mx + hofs) * scale + half) & (0x400 * scale - 1);
            let py = (my + vofs) & 0x3FF;
            let tx = px / tile_w;
            let ty = py / tile_px;
            let (mut sx, mut sy) = (0, 0);
            let map_w = if wide { 64 } else { 32 };
            let map_h = if tall { 64 } else { 32 };
            let (tx, ty) = (tx % map_w, ty % map_h);
            if tx >= 32 {
                sx = 1;
            }
            if ty >= 32 {
                sy = 1;
            }
            let screen = if wide && tall {
                sx + sy * 2
            } else if wide {
                sx
            } else if tall {
                sy
            } else {
                0
            };
            let entry =
                self.vram[(map_base + screen * 0x400 + (ty % 32) * 32 + (tx % 32)) & 0x7FFF];
            let hflip = entry & 0x4000 != 0;
            let vflip = entry & 0x8000 != 0;
            let mut ix = px % tile_w;
            let mut iy = py % tile_px;
            if hflip {
                ix = tile_w - 1 - ix;
            }
            if vflip {
                iy = tile_px - 1 - iy;
            }
            let mut ch = (entry & 0x3FF) as usize;
            ch += (ix / 8) + (iy / 8) * 16;
            let (fx, fy) = (ix % 8, iy % 8);
            let base = (chr_base + ch * words_per_tile) & 0x7FFF;
            let c = self.chr_pixel(base, fx, fy, bpp);
            if c == 0 {
                continue;
            }
            let pal = ((entry >> 10) & 7) as usize;
            let color = if direct {
                let c = c as u16;
                let (p0, p1, p2) = (
                    (pal & 1) as u16,
                    ((pal >> 1) & 1) as u16,
                    ((pal >> 2) & 1) as u16,
                );
                ((c & 7) << 2 | p0 << 1)
                    | (((c >> 3) & 7) << 2 | p1 << 1) << 5
                    | ((c >> 6) << 3 | p2 << 2) << 10
            } else {
                let idx = match bpp {
                    2 if mode == 0 => bg * 32 + pal * 4 + c as usize,
                    2 => pal * 4 + c as usize,
                    4 => pal * 16 + c as usize,
                    _ => c as usize,
                };
                self.cgram[idx & 255]
            };
            line[x] = Px {
                color,
                opaque: true,
                prio: ((entry >> 13) & 1) as u8,
                pal: 0,
            };
        }
        self.bg_line[bg] = line;
    }

    /// The offset-per-tile entry of BG3 for tile column `col` (counted from the second tile): (horizontal, vertical) scroll.
    fn offset_entry(&self, bg: usize, mode: u8, col: usize) -> (Option<u16>, Option<u16>) {
        let sc = self.bgsc[2];
        let map_base = ((sc & 0xFC) as usize) << 8;
        let wide = sc & 1 != 0;
        let hofs3 = self.bg_hofs[2] as usize;
        let vofs3 = self.bg_vofs[2] as usize;
        let tx = ((col * 8 + (hofs3 & !7)) / 8) % if wide { 64 } else { 32 };
        let ty = (vofs3 / 8) % 32;
        let screen = if tx >= 32 { 1 } else { 0 };
        let at = |row: usize| {
            self.vram[(map_base + screen * 0x400 + ((ty + row) % 32) * 32 + (tx % 32)) & 0x7FFF]
        };
        let flag = 0x2000u16 << bg;
        if mode == 4 {
            let e = at(0);
            if e & flag == 0 {
                return (None, None);
            }
            if e & 0x8000 != 0 {
                (None, Some(e))
            } else {
                (Some(e), None)
            }
        } else {
            let (h, v) = (at(0), at(1));
            ((h & flag != 0).then_some(h), (v & flag != 0).then_some(v))
        }
    }

    fn chr_pixel(&self, base: usize, fx: usize, fy: usize, bpp: u8) -> u8 {
        let shift = 7 - fx;
        let plane = |word: u16, hi: bool| -> u8 {
            let b = if hi { (word >> 8) as u8 } else { word as u8 };
            (b >> shift) & 1
        };
        let w0 = self.vram[(base + fy) & 0x7FFF];
        let mut c = plane(w0, false) | plane(w0, true) << 1;
        if bpp >= 4 {
            let w1 = self.vram[(base + 8 + fy) & 0x7FFF];
            c |= plane(w1, false) << 2 | plane(w1, true) << 3;
        }
        if bpp == 8 {
            let w2 = self.vram[(base + 16 + fy) & 0x7FFF];
            let w3 = self.vram[(base + 24 + fy) & 0x7FFF];
            c |= plane(w2, false) << 4
                | plane(w2, true) << 5
                | plane(w3, false) << 6
                | plane(w3, true) << 7;
        }
        c
    }

    fn render_mode7(&mut self, y: usize) {
        let (a, b, c, d) = (
            self.m7[0] as i16 as i32,
            self.m7[1] as i16 as i32,
            self.m7[2] as i16 as i32,
            self.m7[3] as i16 as i32,
        );
        let sext13 = |v: u16| ((v as i32) << 19) >> 19;
        let (cx, cy) = (sext13(self.m7[4]), sext13(self.m7[5]));
        let (hofs, vofs) = (sext13(self.bg_hofs[0]), sext13(self.bg_vofs[0]));
        let clip = |v: i32| {
            if v & 0x2000 != 0 {
                v | !0x3FF
            } else {
                v & 0x3FF
            }
        };
        let flipx = self.m7sel & 1 != 0;
        let flipy = self.m7sel & 2 != 0;
        let wrap = self.m7sel >> 6;
        let (_, my) = self.mosaic_xy(0, 0, y);
        // the line number as the backgrounds use it: the first visible line is 1
        let yy = if flipy { 255 - my as i32 } else { my as i32 };
        let x0 = clip(hofs - cx);
        let y0 = clip(vofs - cy);
        let ox = ((a * x0) & !63) + ((b * y0) & !63) + ((b * yy) & !63) + (cx << 8);
        let oy = ((c * x0) & !63) + ((d * y0) & !63) + ((d * yy) & !63) + (cy << 8);
        let extbg = self.setini & 0x40 != 0;
        for x in 0..WIDTH {
            let (mx, _) = self.mosaic_xy(0, x, y);
            let xx = if flipx { 255 - mx as i32 } else { mx as i32 };
            let px = (ox + a * xx) >> 8;
            let py = (oy + c * xx) >> 8;
            let outside = !(0..1024).contains(&px) || !(0..1024).contains(&py);
            let (tile, ix, iy) = if outside {
                match wrap {
                    2 => continue, // transparent
                    3 => (0usize, (px & 7) as usize, (py & 7) as usize),
                    _ => (
                        self.vram[(((py >> 3) & 127) * 128 + ((px >> 3) & 127)) as usize] as usize
                            & 0xFF,
                        (px & 7) as usize,
                        (py & 7) as usize,
                    ),
                }
            } else {
                (
                    self.vram[(((py >> 3) & 127) * 128 + ((px >> 3) & 127)) as usize] as usize
                        & 0xFF,
                    (px & 7) as usize,
                    (py & 7) as usize,
                )
            };
            let c = (self.vram[(tile * 64 + iy * 8 + ix) & 0x7FFF] >> 8) as u8;
            if extbg {
                let col = c & 0x7F;
                if col != 0 {
                    self.bg_line[1][x] = Px {
                        color: self.cgram[col as usize],
                        opaque: true,
                        prio: c >> 7,
                        pal: 0,
                    };
                }
            }
            if c != 0 {
                let color = if self.cgwsel & 1 != 0 {
                    let c = c as u16;
                    (c & 7) << 2 | ((c >> 3) & 7) << 7 | (c >> 6) << 13
                } else {
                    self.cgram[c as usize]
                };
                self.bg_line[0][x] = Px {
                    color,
                    opaque: true,
                    prio: 0,
                    pal: 0,
                };
            }
        }
    }

    fn render_objects(&mut self, y: usize) {
        let (small, large) = OBJ_SIZES[(self.obsel >> 5) as usize];
        let base = ((self.obsel & 7) as usize) << 13;
        let gap = (((self.obsel >> 3) & 3) as usize + 1) << 12;
        let first = if self.oam_priority {
            ((self.oam_reload >> 1) & 127) as usize
        } else {
            0
        };
        let line = y as i32; // scanline number (1 = first visible); a sprite starts on scanline Y+1
        let mut sprites = Vec::with_capacity(32);
        for i in 0..128 {
            let n = (first + i) & 127;
            let hi = self.oam[0x200 + (n >> 2)] >> ((n & 3) * 2);
            let is_large = hi & 2 != 0;
            let (sw, sh) = match self.obsel >> 5 {
                6 => {
                    if is_large {
                        (32, 64)
                    } else {
                        (16, 32)
                    }
                }
                7 => {
                    if is_large {
                        (32, 32)
                    } else {
                        (16, 32)
                    }
                }
                _ => {
                    let s = if is_large { large } else { small } as i32;
                    (s, s)
                }
            };
            let sx = self.oam[n * 4] as i32 | if hi & 1 != 0 { -256 } else { 0 };
            let sy = (self.oam[n * 4 + 1] as i32 + 1) & 0xFF;
            // in the sprite interlace mode a sprite is half as tall and shows every other row in each field
            let halved = self.setini & 2 != 0;
            let mut row = (line - sy) & 0xFF;
            if row >= sh >> halved as i32 || sx + sw <= 0 || sx >= 256 {
                continue;
            }
            if sprites.len() == 32 {
                self.range_over = true;
                break;
            }
            let attr = self.oam[n * 4 + 3];
            let vflip = attr & 0x80 != 0;
            if halved {
                row = row * 2 + self.field as i32;
            }
            if vflip {
                row = sh - 1 - row;
            }
            sprites.push((n, sx, row, sw, attr));
        }
        if sprites.is_empty() {
            return;
        }
        // draw in index order: a lower-numbered sprite wins where two overlap
        let mut tiles = 0;
        for &(n, sx, row, sw, attr) in &sprites {
            let tile = self.oam[n * 4 + 2] as usize | ((attr as usize & 1) << 8);
            let pal = ((attr >> 1) & 7) as usize;
            let prio = (attr >> 4) & 3;
            let hflip = attr & 0x40 != 0;
            for tcol in 0..(sw / 8) {
                let tc = if hflip { sw / 8 - 1 - tcol } else { tcol } as usize;
                let tx = sx + tcol * 8;
                if tx + 8 <= 0 || tx >= 256 {
                    continue;
                }
                tiles += 1;
                if tiles > 34 {
                    self.time_over = true;
                    return;
                }
                let t = (tile & 0x100)
                    | ((((tile >> 4) + (row as usize >> 3)) & 15) << 4)
                    | (((tile & 15) + tc) & 15);
                let chr = (if t & 0x100 != 0 { base + gap } else { base }) + (t & 0xFF) * 16;
                for px in 0..8 {
                    let x = tx + px;
                    if !(0..256).contains(&x) {
                        continue;
                    }
                    let fx = if hflip { 7 - px } else { px } as usize;
                    let c = self.chr_pixel(chr & 0x7FFF, fx, row as usize & 7, 4);
                    if c != 0 && !self.obj_line[x as usize].opaque {
                        self.obj_line[x as usize] = Px {
                            color: self.cgram[128 + pal * 16 + c as usize],
                            opaque: true,
                            prio,
                            pal: pal as u8,
                        };
                    }
                }
            }
        }
    }

    // ---- windows and composition -----------------------------------------------------------------------------

    /// Whether window logic masks layer `layer` (0-3 BG, 4 OBJ, 5 colour) at `x`.
    fn window_masked(&self, layer: usize, x: usize) -> bool {
        let sel = match layer {
            0 | 1 => self.w12sel >> (layer * 4),
            2 | 3 => self.w34sel >> ((layer - 2) * 4),
            _ => self.wobjsel >> ((layer - 4) * 4),
        };
        let logic = match layer {
            0..=3 => (self.wbglog >> (layer * 2)) & 3,
            _ => (self.wobjlog >> ((layer - 4) * 2)) & 3,
        };
        let test = |n: usize, inv: bool| -> bool {
            let (l, r) = (self.wh[n * 2] as usize, self.wh[n * 2 + 1] as usize);
            (x >= l && x <= r) != inv
        };
        let (en1, en2) = (sel & 2 != 0, sel & 8 != 0);
        match (en1, en2) {
            (false, false) => false,
            (true, false) => test(0, sel & 1 != 0),
            (false, true) => test(1, sel & 4 != 0),
            (true, true) => {
                let (a, b) = (test(0, sel & 1 != 0), test(1, sel & 4 != 0));
                match logic {
                    0 => a || b,
                    1 => a && b,
                    2 => a != b,
                    _ => a == b,
                }
            }
        }
    }

    /// The layers (BG 0-3, OBJ 4) with their priority bit, front to back, for the current mode.
    fn order(&self) -> Vec<(usize, u8)> {
        let bg3_front = self.bgmode & 8 != 0;
        match self.mode() {
            0 => vec![
                (4, 3),
                (0, 1),
                (1, 1),
                (4, 2),
                (0, 0),
                (1, 0),
                (4, 1),
                (2, 1),
                (3, 1),
                (4, 0),
                (2, 0),
                (3, 0),
            ],
            1 => {
                if bg3_front {
                    vec![
                        (2, 1),
                        (4, 3),
                        (0, 1),
                        (1, 1),
                        (4, 2),
                        (0, 0),
                        (1, 0),
                        (4, 1),
                        (4, 0),
                        (2, 0),
                    ]
                } else {
                    vec![
                        (4, 3),
                        (0, 1),
                        (1, 1),
                        (4, 2),
                        (0, 0),
                        (1, 0),
                        (4, 1),
                        (2, 1),
                        (4, 0),
                        (2, 0),
                    ]
                }
            }
            6 => vec![(4, 3), (0, 1), (4, 2), (4, 1), (0, 0), (4, 0)],
            7 => {
                if self.setini & 0x40 != 0 {
                    vec![(4, 3), (4, 2), (1, 1), (4, 1), (0, 0), (4, 0), (1, 0)]
                } else {
                    vec![(4, 3), (4, 2), (4, 1), (0, 0), (4, 0)]
                }
            }
            _ => vec![
                (4, 3),
                (0, 1),
                (4, 2),
                (1, 1),
                (4, 1),
                (0, 0),
                (4, 0),
                (1, 0),
            ],
        }
    }

    /// The layers of one screen with where each of their priorities stands: the priority lists are walked once a line and not
    /// for every pixel.
    fn ranked(&self, order: &[(usize, u8)], enabled: u8) -> Ranked {
        let mut ranked = Ranked {
            layers: [0; 5],
            count: 0,
            rank: [[u8::MAX; 4]; 5],
        };
        for layer in 0..5 {
            if enabled & (1 << layer) == 0 || self.hides(layer as u32) {
                continue;
            }
            for (at, &(_, prio)) in order.iter().enumerate().filter(|(_, o)| o.0 == layer) {
                ranked.rank[layer][usize::from(prio & 3)] = at as u8;
            }
            ranked.layers[ranked.count] = layer;
            ranked.count += 1;
        }
        ranked
    }

    fn pick(
        &self,
        screen: &Ranked,
        window_mask: u8,
        x: usize,
        column: usize,
    ) -> (u16, usize, bool) {
        let mut best = u8::MAX;
        let mut picked = (self.cgram[0], 5, true);
        for &layer in &screen.layers[..screen.count] {
            let px = if layer == 4 {
                &self.obj_line[x]
            } else {
                &self.bg_line[layer][column]
            };
            let rank = screen.rank[layer][usize::from(px.prio & 3)];
            if !px.opaque || rank >= best {
                continue;
            }
            if window_mask & (1 << layer) != 0 && self.window_masked(layer, x) {
                continue;
            }
            best = rank;
            // objects with palettes 0-3 take no part in colour math
            picked = (px.color, layer, layer != 4 || px.pal >= 4);
        }
        picked
    }

    fn compose(&mut self, y: usize) {
        let order = self.order();
        let bright = (self.inidisp & 15) as u32;
        let main_screen = self.ranked(&order, self.tm & 0x1F);
        let sub_screen = self.ranked(&order, self.ts & 0x1F);
        let fixed =
            (self.fixed[0] as u16) | (self.fixed[1] as u16) << 5 | (self.fixed[2] as u16) << 10;
        let (clip_mode, prevent_mode) = ((self.cgwsel >> 6) & 3, (self.cgwsel >> 4) & 3);
        let add_sub = self.cgwsel & 2 != 0;
        let mut out = [0u32; STRIDE];
        let hires = self.hires_mode();
        let split = hires || self.setini & 8 != 0;
        let subtract = self.cgadsub & 0x80 != 0;
        let blend = |a: u16, b: u16, halve: bool| {
            let mut res = 0u16;
            for ch in 0..3 {
                let a = ((a >> (ch * 5)) & 31) as i32;
                let b = ((b >> (ch * 5)) & 31) as i32;
                let mut v = if subtract { a - b } else { a + b };
                if halve {
                    v >>= 1;
                }
                res |= (v.clamp(0, 31) as u16) << (ch * 5);
            }
            res
        };
        let rgb = |color: u16| {
            let scale = |c: u32| {
                let c5 = (c * bright + 7) / 15;
                (c5 << 3) | (c5 >> 2)
            };
            let c = color as u32;
            scale(c & 31) << 16 | scale((c >> 5) & 31) << 8 | scale((c >> 10) & 31)
        };
        for x in 0..WIDTH {
            // in modes 5 and 6 the main screen has the odd columns of a layer and the sub screen the even ones
            let (main_column, sub_column) = if hires { (2 * x + 1, 2 * x) } else { (x, x) };
            let (main, layer, math_ok) = self.pick(&main_screen, self.tmw, x, main_column);
            let in_color_window = self.window_masked(5, x);
            let region = |m: u8| match m {
                0 => false,
                1 => !in_color_window,
                2 => in_color_window,
                _ => true,
            };
            let below = if split || add_sub {
                Some(self.pick(&sub_screen, self.tsw, x, sub_column))
            } else {
                None
            };
            let mut color = if region(clip_mode) { 0 } else { main };
            let layer_bit = if layer == 5 { 0x20 } else { 1 << layer };
            let math = self.cgadsub & layer_bit != 0 && math_ok && !region(prevent_mode);
            if math {
                let sub = match below {
                    Some((c, l, _)) if add_sub && l != 5 => (c, false),
                    _ => (fixed, add_sub),
                };
                let halve = self.cgadsub & 0x40 != 0 && !sub.1;
                color = blend(color, sub.0, halve);
            }
            let right = rgb(color);
            // with both screens shown side by side the sub screen's pixel is on the left, as it is (bsnes shows no
            // colour math on it)
            let left = match below {
                Some((c, _, _)) if split => rgb(if region(clip_mode) { 0 } else { c }),
                _ => right,
            };
            out[2 * x] = left;
            out[2 * x + 1] = right;
        }
        self.store(y, &out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small repeatable random number source.
    struct Random(u64);
    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// The front pixel as the mode's list of layers and priorities says it, entry by entry.
    fn picked_in_order(p: &Ppu, enabled: u8, window: u8, x: usize) -> (u16, usize, bool) {
        for (layer, prio) in p.order() {
            let px = if layer == 4 {
                p.obj_line[x]
            } else {
                p.bg_line[layer][x]
            };
            let masked = window & (1 << layer) != 0 && p.window_masked(layer, x);
            if enabled & (1 << layer) != 0 && px.opaque && px.prio == prio && !masked {
                return (px.color, layer, layer != 4 || px.pal >= 4);
            }
        }
        (p.cgram[0], 5, true)
    }

    #[test]
    fn the_front_pixel_found_by_rank_is_the_first_in_the_mode_s_order() {
        let mut r = Random(0x0F1E_2D3C_4B5A_6978);
        let mut p = Ppu::new();
        p.cgram[0] = 0x7BDE;
        for n in 0..4000 {
            p.bgmode = r.next() as u8 & 0xF8 | (n % 8) as u8;
            p.setini = r.next() as u8;
            (p.w12sel, p.w34sel, p.wobjsel) = (r.next() as u8, r.next() as u8, r.next() as u8);
            (p.wbglog, p.wobjlog) = (r.next() as u8, r.next() as u8);
            p.wh = std::array::from_fn(|_| r.next() as u8);
            let mut px = |prios: u64| Px {
                color: r.next() as u16 & 0x7FFF,
                opaque: r.next() & 3 != 0,
                prio: (r.next() % prios) as u8,
                pal: r.next() as u8 & 7,
            };
            for x in 0..64 {
                for line in &mut p.bg_line {
                    line[x] = px(2);
                }
                p.obj_line[x] = px(4);
            }
            let (enabled, window) = (r.next() as u8 & 31, r.next() as u8 & 31);
            let screen = p.ranked(&p.order(), enabled);
            for x in 0..64 {
                assert_eq!(
                    p.pick(&screen, window, x, x),
                    picked_in_order(&p, enabled, window, x)
                );
            }
        }
    }

    #[test]
    fn a_background_line_drawn_by_cells_is_the_one_drawn_pixel_by_pixel() {
        let mut r = Random(0x1234_5678_9ABC_DEF1);
        let mut p = Ppu::new();
        for w in p.vram.iter_mut() {
            *w = r.next() as u16;
        }
        for c in p.cgram.iter_mut() {
            *c = r.next() as u16 & 0x7FFF;
        }
        for n in 0..6000 {
            // every mode with backgrounds of tiles, every tile size, map size and scroll, with and without mosaic
            p.bgmode = r.next() as u8 & 0xF8 | (n % 7) as u8;
            p.mosaic = if n % 3 == 0 { r.next() as u8 } else { 0 };
            p.cgwsel = r.next() as u8;
            p.interlace = r.next() & 1 != 0;
            p.field = r.next() & 1 != 0;
            for bg in 0..4 {
                p.bgsc[bg] = r.next() as u8;
                p.bgnba[bg] = r.next() as u8 & 15;
                p.bg_hofs[bg] = r.next() as u16 & 0x3FF;
                p.bg_vofs[bg] = r.next() as u16 & 0x3FF;
            }
            // some empty tiles too
            let at = r.next() as usize & 0x7FF0;
            p.vram[at..at + 16].fill(0);
            let (bg, y) = (r.next() as usize & 3, 1 + r.next() as usize % 239);
            p.render_bg(bg, y);
            let fast = p.bg_line[bg];
            p.render_bg_reference(bg, y);
            assert!(
                fast == p.bg_line[bg],
                "case {n}: mode {} bg {bg} line {y}",
                n % 7
            );
        }
    }
}
