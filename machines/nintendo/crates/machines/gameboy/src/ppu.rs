//! The picture: 154 lines of 456 dots, each pixel drawn at its dot with the registers as they are then (facts GP1-GP12).

use serde::{Deserialize, Serialize};

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 144;
const LINE_DOTS: u16 = 456;
const LINES: u8 = 154;
/// Dots of a line in which the sprites are looked for, and those before the first pixel comes out.
const SEARCH: u16 = 80;
const LEAD: u8 = 12;
/// The four shades of the older machine, light to dark.
pub const SHADES: [u16; 4] = [0x7FFF, 0x56B5, 0x294A, 0x0000];

pub const LAYERS: [&str; 3] = ["background", "window", "sprites"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Sprite {
    x: u8,
    /// The two bit planes of its row, mirrored already.
    low: u8,
    high: u8,
    flags: u8,
    index: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ppu {
    pub vram: Vec<u8>,
    pub oam: Vec<u8>,
    pub lcdc: u8,
    /// Bits 3-6: what raises the interrupt.
    stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub wy: u8,
    pub wx: u8,
    pub bgp: u8,
    pub obp: [u8; 2],
    /// The Color's registers: VRAM bank, palette indexes, palette RAM (8 x 4 colours for each kind), sprite order.
    pub vbk: u8,
    pub bg_index: u8,
    pub obj_index: u8,
    pub bg_palette: Vec<u8>,
    pub obj_palette: Vec<u8>,
    pub order_by_x: bool,
    color: bool,
    /// A Color running a game of the older machine: its palettes choose among the first colours of the palette RAM.
    pub compat: bool,

    dot: u16,
    mode: u8,
    x: u8,
    stall: u8,
    /// The window's own line counter, whether it has begun in this frame, and in this line.
    window_line: u8,
    window_seen: bool,
    in_window: bool,
    sprites: [Sprite; 10],
    sprite_count: u8,
    /// Sprites of this line that have cost their dots.
    fetched: u16,
    stat_line: bool,
    /// The interrupts raised since they were last taken: bit 0 the vertical blank, bit 1 the status.
    pub irq: u8,
    /// Set at the start of a horizontal blank, for the Color's DMA.
    pub hblank: bool,
    pub frame_done: bool,
    /// The first picture after the screen is turned on is not shown.
    skip: bool,
    off_dots: u32,
    drawing: Vec<u16>,
    shown: Vec<u16>,
    #[serde(skip)]
    pub hidden_layers: u32,
}

impl Ppu {
    pub fn new(color: bool) -> Self {
        Self {
            vram: vec![0; if color { 0x4000 } else { 0x2000 }],
            oam: vec![0; 160],
            lcdc: 0,
            stat: 0,
            scy: 0,
            scx: 0,
            ly: 0,
            lyc: 0,
            wy: 0,
            wx: 0,
            bgp: 0,
            obp: [0; 2],
            vbk: 0,
            bg_index: 0,
            obj_index: 0,
            bg_palette: vec![0xFF; 64],
            obj_palette: vec![0xFF; 64],
            order_by_x: !color,
            color,
            compat: false,
            dot: 0,
            mode: 0,
            x: 0,
            stall: 0,
            window_line: 0,
            window_seen: false,
            in_window: false,
            sprites: [Sprite::default(); 10],
            sprite_count: 0,
            fetched: 0,
            stat_line: false,
            irq: 0,
            hblank: false,
            frame_done: false,
            skip: false,
            off_dots: 0,
            drawing: vec![SHADES[0]; WIDTH * HEIGHT],
            shown: vec![SHADES[0]; WIDTH * HEIGHT],
            hidden_layers: 0,
        }
    }

    pub fn on(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    pub fn mode(&self) -> u8 {
        self.mode
    }

    /// The screen as RGB.
    pub fn picture(&self) -> Vec<u8> {
        self.shown
            .iter()
            .flat_map(|c| [c & 31, c >> 5 & 31, c >> 10 & 31])
            .map(|v| (v << 3 | v >> 2) as u8)
            .collect()
    }

    pub fn stat(&self) -> u8 {
        0x80 | self.stat | u8::from(self.ly == self.lyc) << 2 | self.mode
    }

    pub fn write_stat(&mut self, value: u8) {
        self.stat = value & 0x78;
        self.update_stat();
    }

    pub fn write_lcdc(&mut self, value: u8) {
        let was = self.on();
        self.lcdc = value;
        if was && !self.on() {
            (self.ly, self.dot, self.mode, self.off_dots) = (0, 0, 0, 0);
            self.stat_line = false;
            self.shown.fill(SHADES[0]);
        } else if !was && self.on() {
            // the first line has no sprite search; its status says 0 until the pixels begin
            (self.dot, self.mode, self.skip) = (4, 0, true);
            (self.window_line, self.window_seen, self.sprite_count) = (0, false, 0);
            self.update_stat();
        }
    }

    /// The status interrupt is the rise of one line that all its sources share.
    pub fn update_stat(&mut self) {
        let line = self.on()
            && (self.stat & 0x08 != 0 && self.mode == 0
                || self.stat & 0x10 != 0 && self.mode == 1
                || self.stat & 0x20 != 0 && self.mode == 2
                || self.stat & 0x40 != 0 && self.ly == self.lyc);
        if line && !self.stat_line {
            self.irq |= 2;
        }
        self.stat_line = line;
    }

    /// Whether the processor reaches the video memory and the sprite table now.
    pub fn vram_open(&self) -> bool {
        self.mode != 3
    }

    pub fn oam_open(&self) -> bool {
        self.mode < 2
    }

    pub fn vram_index(&self, address: u16) -> usize {
        usize::from(self.vbk & 1) << 13 | usize::from(address & 0x1FFF)
    }

    pub fn run(&mut self, dots: u32) {
        if !self.on() {
            self.off_dots += dots;
            if self.off_dots >= u32::from(LINE_DOTS) * u32::from(LINES) {
                self.off_dots = 0;
                self.frame_done = true;
            }
            return;
        }
        for _ in 0..dots {
            self.dot();
        }
    }

    fn set_mode(&mut self, mode: u8) {
        self.mode = mode;
        self.update_stat();
    }

    fn dot(&mut self) {
        self.dot += 1;
        if self.dot == LINE_DOTS {
            self.dot = 0;
            self.next_line();
        } else if self.ly == LINES - 1 && self.dot == 4 {
            // the last line shows its number for four dots only
            self.ly = 0;
            self.update_stat();
        } else if self.mode == 3 {
            self.pixel();
        } else if self.dot == SEARCH && self.ly < HEIGHT as u8 && self.mode != 1 {
            self.start_pixels();
        }
    }

    fn next_line(&mut self) {
        if self.in_window {
            self.window_line += 1;
            self.in_window = false;
        }
        if self.mode == 1 && self.ly == 0 {
            // out of the last line, whose number was already 0
            (self.window_line, self.window_seen) = (0, false);
        } else {
            self.ly += 1;
        }
        if self.ly < HEIGHT as u8 {
            self.set_mode(2);
        } else if self.ly == HEIGHT as u8 {
            // the sprite search's interrupt comes in the first line of the blank as well
            self.set_mode(2);
            self.set_mode(1);
            self.irq |= 1;
            self.frame_done = true;
            if !std::mem::take(&mut self.skip) {
                self.shown.copy_from_slice(&self.drawing);
            }
        } else {
            self.update_stat();
        }
    }

    fn start_pixels(&mut self) {
        self.window_seen |= self.ly == self.wy;
        self.x = 0;
        self.fetched = 0;
        self.stall = LEAD + (self.scx & 7);
        self.search();
        self.set_mode(3);
    }

    /// The first ten sprites of the table that touch the line, in the order they win.
    fn search(&mut self) {
        let height = if self.lcdc & 4 != 0 { 16 } else { 8 };
        self.sprite_count = 0;
        for i in 0..40u8 {
            let at = usize::from(i) * 4;
            let [y, x, tile, flags] = [
                self.oam[at],
                self.oam[at + 1],
                self.oam[at + 2],
                self.oam[at + 3],
            ];
            let row = (self.ly + 16).wrapping_sub(y);
            if row >= height {
                continue;
            }
            let row = if flags & 0x40 != 0 {
                height - 1 - row
            } else {
                row
            };
            let tile = if height == 16 { tile & 0xFE } else { tile };
            let bank = if self.color && !self.compat {
                usize::from(flags >> 3 & 1) << 13
            } else {
                0
            };
            let data = bank + usize::from(tile) * 16 + usize::from(row) * 2;
            let [mut low, mut high] = [self.vram[data], self.vram[data + 1]];
            if flags & 0x20 != 0 {
                (low, high) = (low.reverse_bits(), high.reverse_bits());
            }
            self.sprites[usize::from(self.sprite_count)] = Sprite {
                x,
                low,
                high,
                flags,
                index: i,
            };
            self.sprite_count += 1;
            if self.sprite_count == 10 {
                break;
            }
        }
        if self.order_by_x {
            self.sprites[..usize::from(self.sprite_count)].sort_by_key(|s| (s.x, s.index));
        }
    }

    fn pixel(&mut self) {
        if self.stall > 0 {
            self.stall -= 1;
            return;
        }
        let x = self.x;
        if !self.in_window
            && self.window_seen
            && self.lcdc & 0x20 != 0
            && x + 7 >= self.wx
            && self.wx < 167
        {
            self.in_window = true;
            self.stall = 5;
            return;
        }
        if self.lcdc & 2 != 0 && self.sprite_count != 0 {
            let due = |s: &Sprite| s.x <= x + 8 && s.x < 168;
            let next = (0..usize::from(self.sprite_count))
                .find(|i| self.fetched >> i & 1 == 0 && due(&self.sprites[*i]));
            if let Some(i) = next {
                self.fetched |= 1 << i;
                // it waits for the background tile under it to be read, then takes six dots
                let start = if self.in_window {
                    self.sprites[i].x.wrapping_add(7).wrapping_sub(self.wx)
                } else {
                    self.sprites[i].x.wrapping_add(self.scx)
                };
                self.stall = 5 + 5u8.saturating_sub(start & 7);
                return;
            }
        }
        self.draw(x);
        self.x += 1;
        if usize::from(self.x) == WIDTH {
            self.hblank = true;
            self.set_mode(0);
        }
    }

    /// The background's or window's pixel: its colour number, and the tile's attributes on the Color.
    fn background(&self, x: u8) -> (u8, u8) {
        let (map, px, py) = if self.in_window {
            (
                self.lcdc & 0x40,
                x.wrapping_add(7).wrapping_sub(self.wx),
                self.window_line,
            )
        } else {
            (
                self.lcdc & 0x08,
                x.wrapping_add(self.scx),
                self.ly.wrapping_add(self.scy),
            )
        };
        let cell =
            if map != 0 { 0x1C00 } else { 0x1800 } + usize::from(py / 8) * 32 + usize::from(px / 8);
        let tile = self.vram[cell];
        let attributes = if self.color && !self.compat {
            self.vram[0x2000 + cell]
        } else {
            0
        };
        let row = if attributes & 0x40 != 0 {
            7 - (py & 7)
        } else {
            py & 7
        };
        let base = if self.lcdc & 0x10 != 0 || tile >= 0x80 {
            usize::from(tile) * 16
        } else {
            0x1000 + usize::from(tile) * 16
        };
        let at = usize::from(attributes >> 3 & 1) << 13 | base | (usize::from(row) * 2);
        let bit = if attributes & 0x20 != 0 {
            px & 7
        } else {
            7 - (px & 7)
        };
        (
            self.vram[at] >> bit & 1 | (self.vram[at + 1] >> bit & 1) << 1,
            attributes,
        )
    }

    /// The first sprite in order with a pixel here that is not clear.
    fn sprite(&self, x: u8) -> Option<(u8, u8)> {
        self.sprites[..usize::from(self.sprite_count)]
            .iter()
            .find_map(|s| {
                let column = (x + 8).wrapping_sub(s.x);
                if column > 7 {
                    return None;
                }
                let bit = 7 - column;
                let color = s.low >> bit & 1 | (s.high >> bit & 1) << 1;
                (color != 0).then_some((color, s.flags))
            })
    }

    fn draw(&mut self, x: u8) {
        let color_mode = self.color && !self.compat;
        let hidden = |layer: u32| self.hidden_layers >> layer & 1 != 0;
        // on the older machine bit 0 turns the background off, on the Color it only takes its priority away
        let shown = (self.lcdc & 1 != 0 || color_mode) && !hidden(u32::from(self.in_window));
        let (bg, attributes) = if shown { self.background(x) } else { (0, 0) };
        let sprite = if self.lcdc & 2 != 0 && !hidden(2) {
            self.sprite(x)
        } else {
            None
        };
        let front = |flags: u8| {
            let behind = flags & 0x80 != 0 || color_mode && attributes & 0x80 != 0;
            bg == 0 || !behind || color_mode && self.lcdc & 1 == 0
        };
        let from = |palette: &[u8], which: u8, color: u8| {
            let at = usize::from(which & 7) * 8 + usize::from(color) * 2;
            u16::from_le_bytes([palette[at], palette[at + 1]]) & 0x7FFF
        };
        let shade = |palette: u8, color: u8| palette >> (color * 2) & 3;
        let out = match sprite {
            Some((color, flags)) if front(flags) => {
                let which = flags >> 4 & 1;
                let value = shade(self.obp[usize::from(which)], color);
                match (color_mode, self.color) {
                    (true, _) => from(&self.obj_palette, flags, color),
                    (_, true) => from(&self.obj_palette, which, value),
                    _ => SHADES[usize::from(value)],
                }
            }
            _ => match (color_mode, self.color) {
                (true, _) => from(&self.bg_palette, attributes, bg),
                _ if !shown => SHADES[0],
                (_, true) => from(&self.bg_palette, 0, shade(self.bgp, bg)),
                _ => SHADES[usize::from(shade(self.bgp, bg))],
            },
        };
        self.drawing[usize::from(self.ly) * WIDTH + usize::from(x)] = out;
    }

    /// Every index a loaded state brings is in range.
    pub fn check_state(&self, now: &Ppu) -> Result<(), String> {
        let sizes = |p: &Ppu| {
            (
                p.vram.len(),
                p.oam.len(),
                p.bg_palette.len(),
                p.obj_palette.len(),
                p.drawing.len(),
                p.shown.len(),
                p.color,
            )
        };
        if sizes(self) != sizes(now)
            || self.dot >= LINE_DOTS
            || self.ly >= LINES
            || self.mode > 3
            || self.mode == 3 && (usize::from(self.x) >= WIDTH || usize::from(self.ly) >= HEIGHT)
            || self.sprite_count > 10
        {
            return Err("the video chip's state is out of range".to_string());
        }
        Ok(())
    }
}
