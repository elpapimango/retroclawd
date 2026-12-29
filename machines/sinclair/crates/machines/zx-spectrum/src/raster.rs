//! The picture as the beam draws it: what a program changes while a frame is being shown (border, palette, screen
//! memory, the shown screen, the Timex mode) shows from that point of the frame on.
//!
//! The frame is drawn lazily, in steps of one character cell (4 T-states, 8 pixels): [`Raster::run_to`] draws up to a
//! T-state and is called just before a change. A frame nothing changed in is not drawn here at all; `render_frame`
//! decodes the memory as it stands, with the same code. Facts and decisions: `machines/sinclair/docs/raster.md`.

use crate::bus::ZxSpectrumBus;
use crate::ulaplus::UlaPlus;
use crate::video::{self, BORDER_PX, SCREEN_HEIGHT, SCREEN_WIDTH};

const BORDER_CELLS: u32 = BORDER_PX / 8;
const CELLS: u32 = SCREEN_WIDTH / 8 + 2 * BORDER_CELLS;
const LINES: u32 = SCREEN_HEIGHT + 2 * BORDER_PX;
pub(crate) const SLOTS: u32 = CELLS * LINES;
const WIDTH: usize = (SCREEN_WIDTH + 2 * BORDER_PX) as usize;

/// Where the picture is in the frame, in T-states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timing {
    /// The first contended T-state of the first screen line (`ContentionProfile::start`).
    pub(crate) start: u32,
    pub(crate) line: u32,
}

/// From the first contended T-state to the moment the border colour of the cell left of the picture's first pixel plus one
/// is taken, i.e. how far the picture's output trails the fetch window (R3 in `docs/raster.md`).
const BORDER_DELAY: u32 = 8;

impl Timing {
    /// The T-state at which cell `slot` takes its colour or its screen bytes.
    fn slot_time(self, slot: u32) -> u32 {
        let (row, cell) = (slot / CELLS, slot % CELLS);
        let line = self.start - BORDER_PX * self.line + row * self.line;
        let in_picture = (BORDER_PX..BORDER_PX + SCREEN_HEIGHT).contains(&row);
        if in_picture && (BORDER_CELLS..CELLS - BORDER_CELLS).contains(&cell) {
            // The ULA fetches two cells in every eight T-states (the floating bus shows them at 3, 4 and 5, 6).
            let col = cell - BORDER_CELLS;
            line + col / 2 * 8 + if col & 1 == 0 { 4 } else { 6 }
        } else {
            line + cell * 4 + BORDER_DELAY - BORDER_CELLS * 4
        }
    }
}

/// How one cell comes out: 8 pixels, or 16 half-width ones in the Timex hi-res mode.
struct Cell {
    bits: u16,
    wide: bool,
    ink: [u8; 3],
    paper: [u8; 3],
}

pub(crate) struct Raster {
    rgb: Vec<u8>,
    /// Pixels per normal pixel, both ways: 2 once a hi-res cell was drawn in this frame.
    scale: usize,
    next_slot: u32,
    /// The last whole frame something changed in, until the next frame ends.
    shown: Option<(usize, Vec<u8>)>,
    finished: bool,
}

impl Default for Raster {
    fn default() -> Self {
        Self {
            rgb: Vec::new(),
            scale: 1,
            next_slot: 0,
            shown: None,
            finished: false,
        }
    }
}

impl Raster {
    /// Whether a change at `tstate` can show in this frame. The next frame's picture is not concerned: it starts anew.
    #[inline]
    pub(crate) fn concerned(&self, timing: Timing, tstate: u32) -> bool {
        !self.finished && tstate > timing.start - BORDER_PX * timing.line - BORDER_CELLS * 4
    }

    /// Draws every cell taken before `tstate`, from the state as it is now.
    pub(crate) fn run_to(&mut self, bus: &ZxSpectrumBus, timing: Timing, tstate: u32) {
        while self.next_slot < SLOTS && timing.slot_time(self.next_slot) < tstate {
            self.draw_slot(bus);
        }
    }

    /// The picture is over (or the frame is): a frame with changes in it is completed and shown, else nothing is kept.
    pub(crate) fn finish(&mut self, bus: &ZxSpectrumBus) {
        if self.finished {
            return;
        }
        self.finished = true;
        if self.next_slot == 0 {
            self.shown = None;
            return;
        }
        while self.next_slot < SLOTS {
            self.draw_slot(bus);
        }
        let old = self.shown.take().map(|(_, rgb)| rgb).unwrap_or_default();
        self.shown = Some((self.scale, std::mem::replace(&mut self.rgb, old)));
    }

    /// A new frame starts.
    pub(crate) fn restart(&mut self) {
        self.next_slot = 0;
        self.scale = 1;
        self.finished = false;
    }

    /// Forgets the frame drawn so far and the one shown (the machine's state was replaced).
    pub(crate) fn clear(&mut self) {
        self.shown = None;
        // Until the next frame starts, the picture is what the memory holds.
        self.next_slot = 0;
        self.finished = true;
    }

    pub(crate) fn finished(&self) -> bool {
        self.finished
    }

    /// The whole picture with its border: the last frame with changes in it, or the state as it is now.
    pub(crate) fn picture(&self, bus: &ZxSpectrumBus) -> (usize, Vec<u8>) {
        if let Some((scale, rgb)) = &self.shown {
            return (*scale, rgb.clone());
        }
        let mut now = Self::default();
        while now.next_slot < SLOTS {
            now.draw_slot(bus);
        }
        (now.scale, now.rgb)
    }

    fn draw_slot(&mut self, bus: &ZxSpectrumBus) {
        if self.next_slot == 0 {
            self.rgb.clear();
            self.rgb.resize(WIDTH * LINES as usize * 3, 0);
        }
        let (row, cell) = (self.next_slot / CELLS, self.next_slot % CELLS);
        self.next_slot += 1;
        let in_picture = (BORDER_PX..BORDER_PX + SCREEN_HEIGHT).contains(&row)
            && (BORDER_CELLS..CELLS - BORDER_CELLS).contains(&cell);
        let out = if in_picture {
            screen_cell(bus, (row - BORDER_PX) as u16, (cell - BORDER_CELLS) as u16)
        } else {
            let colour = border_rgb(bus);
            Cell {
                bits: 0,
                wide: false,
                ink: colour,
                paper: colour,
            }
        };
        if out.wide && self.scale == 1 {
            self.widen();
        }
        self.put(row as usize, cell as usize, &out);
    }

    fn put(&mut self, row: usize, cell: usize, out: &Cell) {
        let s = self.scale;
        let stride = WIDTH * s * 3;
        let start = row * s * stride + cell * 8 * s * 3;
        let pixels = 8 * s;
        for x in 0..pixels {
            let ink = if out.wide {
                out.bits >> (15 - x) & 1 != 0
            } else {
                out.bits >> (7 - x / s) & 1 != 0
            };
            let at = start + x * 3;
            self.rgb[at..at + 3].copy_from_slice(if ink { &out.ink } else { &out.paper });
        }
        for line in 1..s {
            self.rgb
                .copy_within(start..start + pixels * 3, start + line * stride);
        }
    }

    /// A hi-res cell came up: the frame drawn so far goes to twice the pixels each way.
    fn widen(&mut self) {
        let mut wide = Vec::with_capacity(self.rgb.len() * 4);
        for line in self.rgb.as_chunks::<{ WIDTH * 3 }>().0 {
            let at = wide.len();
            for pixel in line.as_chunks::<3>().0 {
                wide.extend_from_slice(pixel);
                wide.extend_from_slice(pixel);
            }
            wide.extend_from_within(at..);
        }
        self.rgb = wide;
        self.scale = 2;
    }
}

fn border_rgb(bus: &ZxSpectrumBus) -> [u8; 3] {
    // In hi-res the border has the paper colour (Timex reference).
    if let Some(attr) = bus.timex_mode().hires_attr() {
        return colours(bus, attr).1;
    }
    match bus.ulaplus() {
        Some(u) if u.is_on() => u.rgb(UlaPlus::border_entry(bus.border_color())),
        Some(u) if u.is_gray() => video::gray(video::color_rgb(bus.border_color(), false)),
        _ => video::color_rgb(bus.border_color(), false),
    }
}

/// The ink and paper an attribute byte gives now.
fn colours(bus: &ZxSpectrumBus, attr: u8) -> ([u8; 3], [u8; 3]) {
    // ULAplus on: the attribute picks palette entries, FLASH is a table bit and does not swap (U8 in docs/ulaplus.md).
    if let Some(u) = bus.ulaplus().filter(|u| u.is_on()) {
        return (
            u.rgb(UlaPlus::ink_entry(attr)),
            u.rgb(UlaPlus::paper_entry(attr)),
        );
    }
    let bright = attr & 0x40 != 0;
    let (mut ink, mut paper) = (attr & 7, attr >> 3 & 7);
    if attr & 0x80 != 0 && bus.flash_phase {
        std::mem::swap(&mut ink, &mut paper);
    }
    let pair = (
        video::color_rgb(ink, bright),
        video::color_rgb(paper, bright),
    );
    if bus.ulaplus().is_some_and(UlaPlus::is_gray) {
        (video::gray(pair.0), video::gray(pair.1))
    } else {
        pair
    }
}

fn screen_cell(bus: &ZxSpectrumBus, row: u16, col: u16) -> Cell {
    let mode = bus.timex_mode();
    let bitmap = video::pixel_address(row, col) - 0x4000;
    if let Some(attr) = mode.hires_attr() {
        let (ink, paper) = colours(bus, attr);
        return Cell {
            bits: u16::from(bus.video_byte(bitmap)) << 8
                | u16::from(bus.video_byte(bitmap | 0x2000)),
            wide: true,
            ink,
            paper,
        };
    }
    let (bits, attr) = if mode.hicolour() {
        (bitmap, bitmap | 0x2000)
    } else {
        let screen = if mode.second_screen() { 0x2000 } else { 0 };
        (
            bitmap | screen,
            (video::attr_address(row / 8, col) - 0x4000) | screen,
        )
    };
    let (ink, paper) = colours(bus, bus.video_byte(attr));
    Cell {
        bits: u16::from(bus.video_byte(bits)),
        wide: false,
        ink,
        paper,
    }
}

/// The Timex video chip's mode register (port 0xFF, or the ULAplus mode group's sub-group).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TimexMode(pub(crate) u8);

impl TimexMode {
    fn hires(self) -> bool {
        matches!(self.0 & 7, 0b110 | 0b111)
    }
    /// Hi-res draws in one ink and paper: the attribute byte with those colours, BRIGHT.
    fn hires_attr(self) -> Option<u8> {
        let ink = self.0 >> 3 & 7;
        self.hires().then_some(0x40 | (7 - ink) << 3 | ink)
    }
    /// An attribute byte for every eight pixels, from the second screen.
    fn hicolour(self) -> bool {
        matches!(self.0 & 7, 0b010 | 0b011)
    }
    fn second_screen(self) -> bool {
        matches!(self.0 & 7, 0b001 | 0b101)
    }
    /// The modes that show RAM bank 7 on a machine that has one (ULAplus 1.1).
    pub(crate) fn bank7(self) -> bool {
        matches!(self.0 & 7, 0b100 | 0b101 | 0b011 | 0b111)
    }
    pub(crate) fn interrupt_off(self) -> bool {
        self.0 & 0x40 != 0
    }
}

#[cfg(test)]
mod tests {
    use crate::{Model, Region, ZxSpectrum};
    use machine::Machine;

    /// Runs `code` once a frame (after a HALT) for a few frames and returns the picture.
    fn shown(setup: impl Fn(&mut ZxSpectrum), code: &[u8]) -> (u32, u32, Vec<u8>) {
        let mut m = ZxSpectrum::new(vec![0xC9; crate::ROM_SIZE], Region::Pal, Model::Spectrum48);
        setup(&mut m);
        // EI; HALT; <code>; JP 8000h
        let mut program = vec![0xFB, 0x76];
        program.extend_from_slice(code);
        program.extend_from_slice(&[0xC3, 0x00, 0x80]);
        m.load(0x8000, &program);
        m.set_pc(0x8000);
        for _ in 0..4 {
            m.request_interrupt();
            while !m.take_frame_end() {
                m.step();
            }
        }
        m.request_interrupt();
        m.render_frame().unwrap()
    }

    /// LD BC,n; then 26 T a turn until BC is 0.
    fn wait(turns: u16) -> Vec<u8> {
        let [low, high] = turns.to_le_bytes();
        vec![0x01, low, high, 0x0B, 0x78, 0xB1, 0x20, 0xFB]
    }

    fn pixel(picture: &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 3] {
        let at = ((y * picture.0 + x) * 3) as usize;
        picture.2[at..at + 3].try_into().unwrap()
    }

    #[test]
    fn a_border_change_shows_from_its_line_on() {
        let mut code = vec![0x3E, 2, 0xD3, 0xFE];
        code.extend(wait(1400)); // about 36 400 T: line 98 of the picture
        code.extend([0x3E, 1, 0xD3, 0xFE]);
        let picture = shown(|_| {}, &code);
        assert_eq!(pixel(&picture, 4, 10), crate::video::color_rgb(2, false));
        assert_eq!(pixel(&picture, 4, 120), crate::video::color_rgb(2, false));
        assert_eq!(pixel(&picture, 4, 140), crate::video::color_rgb(1, false));
        assert_eq!(pixel(&picture, 4, 250), crate::video::color_rgb(1, false));
    }

    #[test]
    fn a_palette_change_shows_from_its_line_on() {
        fn out(port: u16, value: u8) -> [u8; 7] {
            let [low, high] = port.to_le_bytes();
            [0x01, low, high, 0x3E, value, 0xED, 0x79]
        }
        let mut code = Vec::new();
        code.extend(out(0xBF3B, 0x40));
        code.extend(out(0xFF3B, 1)); // palette on
        code.extend(out(0xBF3B, 8)); // paper 0 of table 0
        code.extend(out(0xFF3B, 0b0001_1100));
        code.extend(wait(1400));
        code.extend(out(0xFF3B, 0b1110_0000));
        let picture = shown(|m| m.set_ulaplus(true), &code);
        assert_eq!(pixel(&picture, 100, 60), [255, 0, 0]);
        assert_eq!(pixel(&picture, 100, 180), [0, 255, 0]);
    }

    #[test]
    fn grayscale_makes_a_palette_entry_an_intensity() {
        let code = [
            0x01, 0x3B, 0xBF, 0x3E, 0x40, 0xED, 0x79, // the mode group
            0x06, 0xFF, 0x3E, 0x03, 0xED, 0x79, // palette and grayscale
            0x06, 0xBF, 0x3E, 0x08, 0xED, 0x79, // entry 8
            0x06, 0xFF, 0x3E, 0x9C, 0xED, 0x79,
        ];
        let picture = shown(|m| m.set_ulaplus(true), &code);
        assert_eq!(pixel(&picture, 100, 100), [0x9C; 3]);
    }

    #[test]
    fn a_hires_frame_is_twice_as_wide_and_its_border_is_the_paper() {
        let code = [0x3E, 0x06, 0xD3, 0xFF]; // hi-res, black on white
        let picture = shown(
            |m| {
                m.set_timex_video(true);
                m.load(0x6000, &[0x80]);
            },
            &code,
        );
        assert_eq!((picture.0, picture.1), (640, 512));
        assert_eq!(pixel(&picture, 0, 0), [255; 3]);
        // The second screen's byte is the right half of the first cell.
        assert_eq!(pixel(&picture, 64 + 8, 64), [0; 3]);
        assert_eq!(pixel(&picture, 64 + 9, 64), [255; 3]);
    }

    #[test]
    fn a_state_keeps_the_timex_mode_and_the_grayscale() {
        let make = || {
            let mut m = ZxSpectrum::new(vec![0; crate::ROM_SIZE], Region::Pal, Model::Spectrum48);
            m.set_timex_video(true);
            m.set_ulaplus(true);
            m
        };
        let mut m = make();
        // LD A,3; OUT (FF),A; LD BC,BF3B; LD A,40; OUT (C),A; LD B,FF; LD A,2; OUT (C),A
        m.load(
            0x8000,
            &[
                0x3E, 0x03, 0xD3, 0xFF, 0x01, 0x3B, 0xBF, 0x3E, 0x43, 0xED, 0x79, 0x06, 0xFF, 0x3E,
                0x02, 0xED, 0x79,
            ],
        );
        m.set_pc(0x8000);
        for _ in 0..8 {
            m.step();
        }
        let mut other = make();
        Machine::load_state(&mut other, &Machine::save_state(&m)).unwrap();
        assert_eq!(other.bus.timex_mode().0, 3);
        assert!(other.bus.ulaplus().unwrap().is_gray());
    }

    #[test]
    fn frames_are_exact_on_average() {
        let mut m = ZxSpectrum::new(vec![0; crate::ROM_SIZE], Region::Pal, Model::Spectrum48);
        // LD IX,(nn) is 20 T, so most frames end inside an instruction.
        m.load(
            0x8000,
            &[0xDD, 0x2A, 0, 0x90, 0xDD, 0x2A, 0, 0x90, 0xC3, 0, 0x80],
        );
        m.set_pc(0x8000);
        let mut total = 0u64;
        for _ in 0..50 {
            m.request_interrupt();
            while !m.take_frame_end() {
                total += u64::from(m.step());
            }
        }
        assert!((total as i64 - 50 * 69_888).abs() < 32, "{total}");
    }
}
