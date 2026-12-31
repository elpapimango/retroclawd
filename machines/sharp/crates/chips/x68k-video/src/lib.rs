//! The X68000's picture: the CRTC (VINAS/VICON), the graphics and text memory behind it, the sprite and background controller
//! (CYNTHIA) and the video controller (VSOP) with its palettes and priorities.
//!
//! The machine owns time. It asks [`Video::timing`] how long a line is, tells the chips when a line starts and has
//! [`Video::render_line`] draw each line of the display period with the registers as they are then. A line comes out as the 16-bit
//! colour words of the palette (GGGGG RRRRR BBBBB I); contrast and the conversion to RGB belong to the machine.
//!
//! Facts and their sources: `machines/sharp/docs/hardware-facts.md`, rows V1 and up.
#![forbid(unsafe_code)]

mod render;

use serde::{Deserialize, Serialize};

/// The widest and tallest picture kept.
pub const MAX_WIDTH: usize = 1024;
pub const MAX_HEIGHT: usize = 1024;

/// The two crystals (fact V2).
const OSC_31K: u32 = 69_551_990;
const OSC_15K: u32 = 38_863_630;

/// CRTC registers by number.
pub mod reg {
    pub const H_TOTAL: usize = 0;
    pub const H_SYNC_END: usize = 1;
    pub const H_DISP_START: usize = 2;
    pub const H_DISP_END: usize = 3;
    pub const V_TOTAL: usize = 4;
    pub const V_SYNC_END: usize = 5;
    pub const V_DISP_START: usize = 6;
    pub const V_DISP_END: usize = 7;
    pub const RASTER: usize = 9;
    pub const TEXT_X: usize = 10;
    pub const TEXT_Y: usize = 11;
    pub const GRAPHIC_X0: usize = 12;
    pub const MODE: usize = 20;
    pub const TEXT_ACCESS: usize = 21;
    pub const RASTER_COPY: usize = 22;
    pub const TEXT_MASK: usize = 23;
}

/// Bits of the CRTC operation port ($E80481).
pub const OP_FAST_CLEAR: u8 = 2;
pub const OP_RASTER_COPY: u8 = 8;

/// One line's length and the frame's shape, from the registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Line length: `line_num / line_den` seconds.
    pub line_num: u32,
    pub line_den: u32,
    /// Characters of a line, and where sync ends and the picture starts and ends.
    pub chars: u32,
    pub sync_end: u32,
    pub disp_start: u32,
    pub disp_end: u32,
    /// Lines of a frame (of a field in the interlaced modes), and the lines the picture lies between.
    pub lines: u32,
    pub first: u32,
    pub last: u32,
}

/// How the display lines come from memory lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scan {
    /// Each raster line is one line of memory.
    Single,
    /// 256 lines at 31 kHz: each memory line is shown twice.
    Double,
    /// 512 lines at 15 kHz: two fields.
    Interlaced,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Video {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub hidden_layers: u32,
    crtc: [u16; 24],
    op: u8,
    /// A fast clear asked for, waiting for the next display period, or running.
    clear_waits: bool,
    clearing: bool,
    /// $E82400, $E82500, $E82600.
    control: [u16; 3],
    /// Graphics palette, then text and sprite palette.
    palette: Vec<u16>,
    gvram: Vec<u16>,
    tvram: Vec<u16>,
    sprites: Vec<u16>,
    pcg: Vec<u16>,
    bg: [u16; 16],
    field: bool,
    /// The system port's HRL bit: slower dot clocks at 31 kHz.
    hrl: bool,
    #[serde(skip, default = "blank_frame")]
    frame: Vec<u16>,
    #[serde(skip)]
    size: (usize, usize),
    #[serde(skip)]
    rows: render::Rows,
}

fn blank_frame() -> Vec<u16> {
    vec![0; MAX_WIDTH * MAX_HEIGHT]
}

/// Merges a write with the byte lanes in `lanes` into `old`.
fn merge(old: u16, v: u16, lanes: u16) -> u16 {
    old & !lanes | v & lanes
}

impl Default for Video {
    fn default() -> Self {
        Self::new()
    }
}

impl Video {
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

    #[must_use]
    pub fn new() -> Self {
        Self {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            crtc: [0; 24],
            op: 0,
            clear_waits: false,
            clearing: false,
            control: [0; 3],
            palette: vec![0; 512],
            gvram: vec![0; 0x4_0000],
            tvram: vec![0; 0x4_0000],
            sprites: vec![0; 0x200],
            pcg: vec![0; 0x4000],
            bg: [0; 16],
            field: false,
            hrl: false,
            frame: blank_frame(),
            size: (768, 512),
            rows: render::Rows::default(),
        }
    }

    /// The RESET line. The memories and palettes keep their contents.
    pub fn reset(&mut self) {
        self.crtc = [0; 24];
        self.op = 0;
        self.clear_waits = false;
        self.clearing = false;
        self.control = [0; 3];
        self.hrl = false;
        self.bg = [0; 16];
    }

    /// Checks a deserialized state's memories, whose sizes the code relies on.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.palette.len() == 512
            && self.gvram.len() == 0x4_0000
            && self.tvram.len() == 0x4_0000
            && self.sprites.len() == 0x200
            && self.pcg.len() == 0x4000
    }

    /// Takes over the picture of `old`, which a state does not hold.
    pub fn keep_picture(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.frame, &mut old.frame);
        self.size = old.size;
    }

    // ---- registers ----

    #[must_use]
    pub fn crtc(&self, n: usize) -> u16 {
        self.crtc[n]
    }

    /// The CRTC's registers read as 0 but for R20 and R21 (fact V4).
    #[must_use]
    pub fn read_crtc(&self, n: usize) -> u16 {
        match n {
            reg::MODE | reg::TEXT_ACCESS => self.crtc[n],
            _ => 0,
        }
    }

    pub fn write_crtc(&mut self, n: usize, v: u16, lanes: u16) {
        const WIDTH: [u16; 24] = [
            0xFF, 0xFF, 0xFF, 0xFF, 0x3FF, 0x3FF, 0x3FF, 0x3FF, 0xFF, 0x3FF, 0x3FF, 0x3FF, 0x3FF,
            0x3FF, 0x1FF, 0x1FF, 0x1FF, 0x1FF, 0x1FF, 0x1FF, 0x1F1F, 0x3FF, 0xFFFF, 0xFFFF,
        ];
        if let Some(r) = self.crtc.get_mut(n) {
            *r = merge(*r, v, lanes) & WIDTH[n];
        }
    }

    #[must_use]
    pub fn operation(&self) -> u8 {
        self.op & OP_RASTER_COPY
            | if self.clear_waits || self.clearing {
                OP_FAST_CLEAR
            } else {
                0
            }
    }

    pub fn write_operation(&mut self, v: u8) {
        self.op = v;
        if v & OP_FAST_CLEAR != 0 {
            self.clear_waits = true;
        }
    }

    #[must_use]
    pub fn control(&self, n: usize) -> u16 {
        self.control[n]
    }

    pub fn write_control(&mut self, n: usize, v: u16, lanes: u16) {
        self.control[n] = merge(self.control[n], v, lanes) & [0x0007, 0x3FFF, 0xFFFF][n];
    }

    #[must_use]
    pub fn read_palette(&self, n: usize) -> u16 {
        self.palette[n & 511]
    }

    pub fn write_palette(&mut self, n: usize, v: u16, lanes: u16) {
        let p = &mut self.palette[n & 511];
        *p = merge(*p, v, lanes);
    }

    /// The sprite controller's 64 KiB window, by word: attributes, control registers and patterns. `None`: nothing there.
    #[must_use]
    pub fn read_sprite(&self, word: usize) -> Option<u16> {
        match word {
            0..0x200 => Some(self.sprites[word]),
            0x400..0x409 => Some(self.bg[word - 0x400]),
            0x4000..0x8000 => Some(self.pcg[word - 0x4000]),
            _ => None,
        }
    }

    pub fn write_sprite(&mut self, word: usize, v: u16, lanes: u16) {
        let (r, width) = match word {
            0..0x200 => (
                &mut self.sprites[word],
                [0x3FF, 0x3FF, 0xCFFF, 0x0003][word & 3],
            ),
            0x400..0x404 => (&mut self.bg[word - 0x400], 0x3FF),
            0x404..0x409 => (&mut self.bg[word - 0x400], 0x3FF),
            0x4000..0x8000 => (&mut self.pcg[word - 0x4000], 0xFFFF),
            _ => return,
        };
        *r = merge(*r, v, lanes) & width;
    }

    // ---- memories ----

    /// Where an address of graphics memory lands: the word and the bits of it (fact V5).
    fn graphic_place(&self, word: usize) -> Option<(usize, u32, u16)> {
        let mode = self.crtc[reg::MODE] >> 8;
        if mode & 0x08 != 0 || mode & 2 != 0 {
            (word < 0x4_0000).then_some((word, 0, 0xFFFF))
        } else if mode & 1 != 0 {
            (word < 0x8_0000).then_some((word & 0x3_FFFF, 8 * (word >> 18) as u32, 0xFF))
        } else if mode & 4 != 0 {
            let (x, y) = (word & 1023, word >> 10 & 1023);
            let page = (x >> 9 | (y >> 9) << 1) as u32;
            Some(((y & 511) << 9 | x & 511, 4 * page, 0xF))
        } else {
            Some((word & 0x3_FFFF, 4 * (word >> 18 & 3) as u32, 0xF))
        }
    }

    /// Reads word `word` of the 2 MiB graphics window.
    #[must_use]
    pub fn read_graphic(&self, word: usize) -> u16 {
        self.graphic_place(word)
            .map_or(0, |(at, shift, bits)| self.gvram[at] >> shift & bits)
    }

    pub fn write_graphic(&mut self, word: usize, v: u16, lanes: u16) {
        if let Some((at, shift, bits)) = self.graphic_place(word) {
            let lanes = (lanes & bits) << shift;
            self.gvram[at] = merge(self.gvram[at], v << shift, lanes);
        }
    }

    #[must_use]
    pub fn read_text(&self, word: usize) -> u16 {
        self.tvram[word & 0x3_FFFF]
    }

    /// A write to text memory, with the bit mask and the write to several planes of R21 and R23 (fact V6).
    pub fn write_text(&mut self, word: usize, v: u16, lanes: u16) {
        let access = self.crtc[reg::TEXT_ACCESS];
        let lanes = if access & 0x200 != 0 {
            lanes & !self.crtc[reg::TEXT_MASK]
        } else {
            lanes
        };
        if access & 0x100 != 0 {
            for plane in 0..4 {
                if access & 0x10 << plane != 0 {
                    let w = &mut self.tvram[plane << 16 | word & 0xFFFF];
                    *w = merge(*w, v, lanes);
                }
            }
        } else {
            let w = &mut self.tvram[word & 0x3_FFFF];
            *w = merge(*w, v, lanes);
        }
    }

    /// The memories for a debugger: graphics, text, sprite patterns.
    #[must_use]
    pub fn memories(&self) -> [&[u16]; 3] {
        [&self.gvram, &self.tvram, &self.pcg]
    }

    // ---- time ----

    pub fn set_hrl(&mut self, on: bool) {
        self.hrl = on;
    }

    #[must_use]
    pub fn scan(&self) -> Scan {
        let mode = self.crtc[reg::MODE];
        match (mode & 0x10 != 0, mode & 0x0C != 0) {
            (true, false) => Scan::Double,
            (false, true) => Scan::Interlaced,
            _ => Scan::Single,
        }
    }

    #[must_use]
    pub fn timing(&self) -> Timing {
        // until a program sets it up (all zero after a reset) the CRTC runs the standard frame
        const STANDARD: [u16; 8] = [137, 14, 28, 124, 567, 5, 40, 552];
        let set_up = self.crtc[reg::H_TOTAL] >= 8 && self.crtc[reg::V_TOTAL] >= 64;
        let c = |n: usize| u32::from(if set_up { self.crtc[n] } else { STANDARD[n] });
        let mode = if set_up { self.crtc[reg::MODE] } else { 0x16 };
        let (osc, div) = match (mode & 0x10 != 0, mode & 3) {
            (true, 0) => (OSC_31K, if self.hrl { 8 } else { 6 }),
            (true, 1) => (OSC_31K, if self.hrl { 4 } else { 3 }),
            (true, _) => (OSC_31K, 2),
            (false, 0) => (OSC_15K, 8),
            (false, 1) => (OSC_15K, 4),
            (false, _) => (OSC_15K, 2),
        };
        let chars = c(reg::H_TOTAL) + 1;
        let lines = c(reg::V_TOTAL) + 1;
        Timing {
            line_num: chars * 8 * div,
            line_den: osc,
            chars,
            sync_end: (c(reg::H_SYNC_END) + 1).min(chars),
            disp_start: (c(reg::H_DISP_START) + 5).min(chars),
            disp_end: (c(reg::H_DISP_END) + 5).min(chars),
            lines,
            first: (c(reg::V_DISP_START) + 1).min(lines),
            last: (c(reg::V_DISP_END) + 1).min(lines),
        }
    }

    /// The horizontal retrace: a raster copy moves its four lines of text memory (fact V7).
    pub fn line_start(&mut self) {
        if self.op & OP_RASTER_COPY != 0 {
            let r = self.crtc[reg::RASTER_COPY];
            let (from, to) = (usize::from(r >> 8) << 8, usize::from(r & 0xFF) << 8);
            for plane in 0..4usize {
                if self.crtc[reg::TEXT_ACCESS] >> plane & 1 != 0 {
                    let base = plane << 16;
                    self.tvram
                        .copy_within(base + from..base + from + 256, base + to);
                }
            }
        }
    }

    /// The display period starts.
    pub fn frame_start(&mut self) {
        self.clearing = std::mem::take(&mut self.clear_waits);
        self.field = !self.field;
    }

    /// The display period is over: the picture is complete and a fast clear is done.
    pub fn frame_end(&mut self) {
        self.clearing = false;
        let t = self.timing();
        let lines = t.last.saturating_sub(t.first) as usize;
        let lines = if self.scan() == Scan::Interlaced {
            2 * lines
        } else {
            lines
        };
        self.size = (self.width(), lines.clamp(1, MAX_HEIGHT));
    }

    fn width(&self) -> usize {
        let t = self.timing();
        (8 * t.disp_end.saturating_sub(t.disp_start) as usize).clamp(8, MAX_WIDTH)
    }

    /// The last complete picture's size.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// Line `y` of the picture, as palette colour words.
    #[must_use]
    pub fn line(&self, y: usize) -> &[u16] {
        &self.frame[y * MAX_WIDTH..y * MAX_WIDTH + self.size.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u16 = 0xFFFF;

    /// 768 x 512 at 31 kHz as the IPL sets it.
    fn high() -> Video {
        let mut v = Video::new();
        for (n, r) in [137, 14, 28, 124, 567, 5, 40, 552].into_iter().enumerate() {
            v.write_crtc(n, r, ALL);
        }
        v.write_crtc(reg::MODE, 0x0016, ALL);
        v
    }

    #[test]
    fn the_standard_mode_has_31_khz_lines_and_55_frames() {
        let t = high().timing();
        let line = f64::from(t.line_num) / f64::from(t.line_den);
        assert!((1.0 / line - 31_500.0).abs() < 10.0);
        assert!((1.0 / line / f64::from(t.lines) - 55.46).abs() < 0.01);
        assert_eq!((t.disp_end - t.disp_start, t.last - t.first), (96, 512));
    }

    #[test]
    fn graphics_memory_folds_by_colour_mode() {
        let mut v = Video::new();
        v.write_graphic(0, 0xABC5, ALL);
        v.write_graphic(0x4_0000, 0x6, ALL);
        assert_eq!((v.read_graphic(0), v.read_graphic(0x4_0000)), (5, 6));
        v.write_crtc(reg::MODE, 0x0300, ALL);
        assert_eq!(v.read_graphic(0), 0x0065);
        v.write_crtc(reg::MODE, 0x0100, ALL);
        v.write_graphic(0x4_0000, 0x12, ALL);
        v.write_crtc(reg::MODE, 0x0300, ALL);
        assert_eq!(v.read_graphic(0), 0x1265);
        v.write_crtc(reg::MODE, 0x0400, ALL);
        assert_eq!(v.read_graphic(512), 6, "page 1 is right of page 0");
        assert_eq!(v.read_graphic(512 * 1024), 2, "page 2 is below it");
    }

    #[test]
    fn text_writes_go_through_the_mask_and_to_the_chosen_planes() {
        let mut v = Video::new();
        v.write_crtc(reg::TEXT_ACCESS, 0x0350, ALL);
        v.write_crtc(reg::TEXT_MASK, 0xFF00, ALL);
        v.write_text(3, 0x1234, ALL);
        let planes: Vec<u16> = (0..4).map(|p| v.read_text(p << 16 | 3)).collect();
        assert_eq!(planes, [0x34, 0, 0x34, 0]);
    }

    #[test]
    fn a_raster_copy_moves_four_lines_on_each_line() {
        let mut v = Video::new();
        v.write_text(0x100, 0xBEEF, ALL);
        v.write_crtc(reg::TEXT_ACCESS, 1, ALL);
        v.write_crtc(reg::RASTER_COPY, 0x0102, ALL);
        v.line_start();
        assert_eq!(v.read_text(0x200), 0);
        v.write_operation(OP_RASTER_COPY);
        v.line_start();
        assert_eq!(v.read_text(0x200), 0xBEEF);
    }

    #[test]
    fn a_fast_clear_takes_one_display_period() {
        let mut v = high();
        v.write_crtc(reg::MODE, 0x0316, ALL);
        v.write_graphic(5, 0xFFFF, ALL);
        v.write_crtc(reg::TEXT_ACCESS, 0x3, ALL);
        v.write_operation(OP_FAST_CLEAR);
        assert_eq!(v.operation(), OP_FAST_CLEAR);
        v.frame_start();
        v.render_line(0);
        assert_eq!(v.operation(), OP_FAST_CLEAR);
        v.frame_end();
        assert_eq!(v.operation(), 0);
        assert_eq!(v.read_graphic(5), 0xFF00);
    }

    #[test]
    fn the_codes_lowest_bit_chooses_the_area_and_is_not_part_of_the_colour() {
        let mut v = high();
        for c in 0..16 {
            v.write_palette(c, 0x1000 + 2 * c as u16, ALL);
        }
        // page 0 has codes 1, 2 and 3, page 1 below it code 6
        for x in 0..4 {
            v.write_graphic(x, x as u16, ALL);
            v.write_graphic(0x4_0000 + x, 6, ALL);
        }
        v.write_control(1, 0x06E4, ALL);
        let mut dots = |shown: u16| {
            v.write_control(2, shown, ALL);
            v.render_line(0);
            v.line(0)[..4].to_vec()
        };
        assert_eq!(dots(0x000F), [0x100C, 0x1002, 0x1004, 0x1006]);
        assert_eq!(dots(0x140F), [0x100C, 0x100C, 0x1004, 0x1004]);
        // by the palette colour's lowest bit: none is set
        assert_eq!(dots(0x100F), [0x100C, 0x1002, 0x1004, 0x1006]);
        // translucent with the second page
        assert_eq!(dots(0x1E0F), [0x100C, 0x100C, 0x1004, 0x1008]);
    }

    #[test]
    fn a_sprite_behind_the_background_still_hides_the_sprites_after_it() {
        let mut v = high();
        v.write_crtc(reg::MODE, 0x0015, ALL);
        for w in 0..3 * 64 {
            v.write_sprite(0x4000 + 64 + w, 0x1111 * (1 + w as u16 / 64), ALL);
        }
        for c in 1..4 {
            v.write_palette(256 + 16 + c, 0x100 * c as u16, ALL);
        }
        // a background of pattern 3 everywhere, sprites 1 and 2 on the same place
        for w in 0..4096 {
            v.write_sprite(0x6000 + w, 0x0103, ALL);
        }
        v.write_sprite(0x408, 1, ALL);
        v.write_sprite(0x404, 0x0201, ALL);
        v.write_control(1, 0x06E4, ALL);
        v.write_control(2, 0x0040, ALL);
        let left = 16 + 8 * (28 + 4);
        let mut dot = |first: u16, second: u16| {
            for (n, level) in [first, second].into_iter().enumerate() {
                for (w, x) in [left, 16 + 40, 0x0101 + n as u16, level]
                    .into_iter()
                    .enumerate()
                {
                    v.write_sprite(4 * n + w, x, ALL);
                }
            }
            v.render_line(0);
            v.line(0)[0]
        };
        assert_eq!(dot(3, 3), 0x100);
        assert_eq!(dot(0, 3), 0x200);
        assert_eq!(
            dot(1, 3),
            0x300,
            "the first sprite is behind the background and hides the second"
        );
    }
}
