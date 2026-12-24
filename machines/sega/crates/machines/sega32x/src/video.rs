//! The 32X's video: two frame buffers of 128 KB, a palette of 256 colours, the registers, the fill, and the lines
//! (facts X20-X35 in `docs/hardware-facts.md`). Times are SH-2 clocks.

use serde::{Deserialize, Serialize};

pub const FRAME_SIZE: usize = 0x2_0000;
pub const WIDTH: usize = 320;
pub const MAX_LINES: usize = 240;

const PRI: u16 = 0x80;
const LINES_240: u16 = 0x40;

/// The mode bits of the bitmap mode register.
const BLANK: u16 = 0;
const PACKED: u16 = 1;
const DIRECT: u16 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Video {
    frames: [Vec<u8>; 2],
    pub palette: Vec<u16>,
    pal: bool,
    /// The bitmap mode register (without the television bit) and the shift register, as written and as the line uses them.
    mode: u16,
    shift: u16,
    line_mode: u16,
    line_shift: u16,
    fill_len: u16,
    fill_addr: u16,
    fill_data: u16,
    /// The fill is over at this clock.
    fill_end: u64,
    /// The frame buffer on the screen, and the one asked for.
    shown: u8,
    wanted: u8,
    pub in_vblank: bool,
    pub in_hblank: bool,
    /// The palette is free within a line's blank.
    pub palette_open: bool,
    /// The clock at which the queue of frame buffer writes is empty.
    queue_end: u64,
    /// The picture being drawn, and the last complete one: colours, with their priority bit already resolved.
    drawn: Picture,
    complete: Picture,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Picture {
    colors: Vec<u16>,
    /// Whether the 32X shows anything on the line.
    on: Vec<bool>,
}

impl Picture {
    fn new() -> Self {
        Self {
            colors: vec![0; WIDTH * MAX_LINES],
            on: vec![false; MAX_LINES],
        }
    }
}

impl Video {
    pub fn new(pal: bool) -> Self {
        Self {
            frames: [vec![0; FRAME_SIZE], vec![0; FRAME_SIZE]],
            palette: vec![0; 256],
            pal,
            mode: 0,
            shift: 0,
            line_mode: 0,
            line_shift: 0,
            fill_len: 0,
            fill_addr: 0,
            fill_data: 0,
            fill_end: 0,
            shown: 0,
            wanted: 0,
            in_vblank: true,
            in_hblank: false,
            palette_open: true,
            queue_end: 0,
            drawn: Picture::new(),
            complete: Picture::new(),
        }
    }

    /// Whether the values of a loaded state are ones the chip can have.
    pub fn is_consistent(&self) -> bool {
        let picture = |p: &Picture| p.colors.len() == WIDTH * MAX_LINES && p.on.len() == MAX_LINES;
        self.frames.iter().all(|f| f.len() == FRAME_SIZE)
            && self.palette.len() == 256
            && self.shown < 2
            && self.wanted < 2
            && picture(&self.drawn)
            && picture(&self.complete)
    }

    pub fn active_lines(&self) -> u32 {
        if self.pal && self.mode & LINES_240 != 0 {
            240
        } else {
            224
        }
    }

    /// Whether the palette can be used now (fact X24): in the blanks, and whenever the display does not need it.
    pub fn palette_free(&self) -> bool {
        self.in_vblank || self.palette_open || matches!(self.line_mode & 3, BLANK | DIRECT)
    }

    fn fill_busy(&self, now: u64) -> bool {
        now < self.fill_end
    }

    /// A register, by its offset from the first (bitmap mode).
    pub fn read_register(&self, offset: u32, now: u64) -> Option<u16> {
        Some(match offset & !1 {
            0x0 => self.mode | u16::from(!self.pal) << 15,
            0x2 => self.shift,
            0x4 => self.fill_len,
            0x6 => self.fill_addr,
            0x8 => self.fill_data,
            0xA => {
                u16::from(self.in_vblank) << 15
                    | u16::from(self.in_hblank) << 14
                    | u16::from(self.palette_free()) << 13
                    | u16::from(self.fill_busy(now)) << 1
                    | u16::from(self.shown)
            }
            0xC | 0xE => 0,
            _ => return None,
        })
    }

    /// Writes the bits of `mask` of a register.
    pub fn write_register(&mut self, offset: u32, value: u16, mask: u16, now: u64) -> bool {
        let put = |old: u16, keep: u16| (old & !mask | value & mask) & keep;
        match offset & !1 {
            0x0 => self.mode = put(self.mode, 0x00C3),
            0x2 => self.shift = put(self.shift, 1),
            0x4 => self.fill_len = put(self.fill_len, 0xFF),
            0x6 => self.fill_addr = put(self.fill_addr, 0xFFFF),
            0x8 => {
                self.fill_data = put(self.fill_data, 0xFFFF);
                self.fill(now);
            }
            0xA => {
                if mask & 1 != 0 {
                    self.wanted = (value & 1) as u8;
                    if self.in_vblank || self.mode & 3 == BLANK {
                        self.shown = self.wanted;
                    }
                }
            }
            0xC | 0xE => {}
            _ => return false,
        }
        true
    }

    /// Fills words of the frame buffer the processors see; the address stays in its page of 256 words (fact X28).
    fn fill(&mut self, now: u64) {
        let data = self.fill_data.to_be_bytes();
        let frame = &mut self.frames[usize::from(self.shown ^ 1)];
        for _ in 0..=self.fill_len {
            let at = usize::from(self.fill_addr) * 2;
            frame[at..at + 2].copy_from_slice(&data);
            self.fill_addr = self.fill_addr & 0xFF00 | self.fill_addr.wrapping_add(1) & 0xFF;
        }
        self.fill_end = now + 7 + 3 * (u64::from(self.fill_len) + 1);
    }

    /// The clock from which the processors can use the frame buffer: a fill has it until it is over.
    pub fn frame_free_at(&self, now: u64) -> u64 {
        now.max(self.fill_end)
    }

    /// The clock at which a word written by an SH-2 at `now` is in the queue of four (fact X27).
    pub fn queue_write(&mut self, now: u64) -> u64 {
        const DRAIN: u64 = 5;
        self.queue_end = self.queue_end.max(now) + DRAIN;
        (now + 3).max(self.queue_end.saturating_sub(4 * DRAIN))
    }

    /// The word at an offset of the frame buffer the processors see (the overwrite image reads the same).
    pub fn read_frame(&self, offset: u32) -> u16 {
        let at = offset as usize & (FRAME_SIZE - 2);
        let f = &self.frames[usize::from(self.shown ^ 1)];
        u16::from_be_bytes([f[at], f[at + 1]])
    }

    /// Writes a word (`mask` $FFFF) or one byte of it. A byte of 0 is not written, nor are the zero bytes of a word in the
    /// overwrite image (fact X26).
    pub fn write_frame(&mut self, offset: u32, value: u16, mask: u16) {
        let at = offset as usize & (FRAME_SIZE - 2);
        let keep_zero = mask != 0xFFFF || offset & FRAME_SIZE as u32 != 0;
        let f = &mut self.frames[usize::from(self.shown ^ 1)];
        for (i, (v, m)) in value
            .to_be_bytes()
            .into_iter()
            .zip(mask.to_be_bytes())
            .enumerate()
        {
            if m != 0 && !(keep_zero && v == 0) {
                f[at + i] = v;
            }
        }
    }

    /// Writes a byte of the frame buffer the processors see, whatever it is, for the debugger.
    pub fn poke_frame(&mut self, at: usize, value: u8) {
        self.frames[usize::from(self.shown ^ 1)][at] = value;
    }

    /// The vertical blank begins: the frame buffers change places when they were asked to.
    pub fn start_vblank(&mut self) {
        self.in_vblank = true;
        self.shown = self.wanted;
    }

    /// The picture is complete.
    pub fn finish_picture(&mut self) {
        std::mem::swap(&mut self.drawn, &mut self.complete);
    }

    /// The registers a line is drawn with (fact X22).
    pub fn latch(&mut self) {
        self.line_mode = self.mode;
        self.line_shift = self.shift;
    }

    pub fn draw_line(&mut self, line: usize) {
        if line >= MAX_LINES {
            return;
        }
        let out = &mut self.drawn.colors[line * WIDTH..(line + 1) * WIDTH];
        let f = &self.frames[usize::from(self.shown)];
        let word = |at: usize| {
            let at = (at * 2) & (FRAME_SIZE - 2);
            u16::from_be_bytes([f[at], f[at + 1]])
        };
        self.drawn.on[line] = self.line_mode & 3 != BLANK;
        let start = usize::from(word(line));
        match self.line_mode & 3 {
            BLANK => return,
            PACKED => {
                let first = start * 2 + usize::from(self.line_shift & 1);
                for (x, c) in out.iter_mut().enumerate() {
                    *c = self.palette[usize::from(f[(first + x) & (FRAME_SIZE - 1)])];
                }
            }
            DIRECT => {
                for (x, c) in out.iter_mut().enumerate() {
                    *c = word(start + x);
                }
            }
            _ => {
                let (mut x, mut at) = (0, start);
                while x < WIDTH {
                    let [len, index] = word(at).to_be_bytes();
                    let end = (x + usize::from(len) + 1).min(WIDTH);
                    out[x..end].fill(self.palette[usize::from(index)]);
                    x = end;
                    at += 1;
                }
            }
        }
        // the priority bit of the register turns that of every colour round (fact X30)
        if self.line_mode & PRI != 0 {
            for c in out {
                *c ^= 0x8000;
            }
        }
    }

    /// Whether any line of the last picture shows the 32X.
    pub fn any_on(&self) -> bool {
        self.complete.on.iter().any(|&on| on)
    }

    /// The 32X's colours of a line of the last picture, bit 15 set where they are in front of the console's; `None` where the
    /// 32X shows nothing.
    pub fn line(&self, y: usize) -> Option<&[u16]> {
        self.complete
            .on
            .get(y)
            .is_some_and(|&on| on)
            .then(|| &self.complete.colors[y * WIDTH..(y + 1) * WIDTH])
    }

    pub fn frames(&self) -> &[Vec<u8>; 2] {
        &self.frames
    }

    /// The registers for the debugger.
    pub fn fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("mode", self.mode.into()),
            ("shift", self.shift.into()),
            ("fill_len", self.fill_len.into()),
            ("fill_addr", self.fill_addr.into()),
            ("fill_data", self.fill_data.into()),
            ("shown", self.shown.into()),
            ("wanted", self.wanted.into()),
            ("vblank", self.in_vblank.into()),
            ("hblank", self.in_hblank.into()),
        ]
    }
}
