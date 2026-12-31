//! MOS 6560/6561 VIC-I video and sound, independent of CPU and Machine wiring.
//!
//! Sources: Commodore's VIC-20 Programmer's Reference Guide, pp. 174-177,
//! 212-216; VICE 3.10.0 `vic-mem.c`, `vic20.h`, and `vic20sound.c`.
//! See the Adapter CREDITS.md for pinned revisions.
//!
//! One tick is one CPU clock, or four video dots. The display is the chip's own
//! machine: a vertical and a horizontal flip-flop opened by comparisons with
//! `$9001` and `$9000`, two fetches a column (screen code, glyph), counters for
//! the line in the row, the row and the video matrix, and dots that leave eight
//! cycles behind ([`Display`]). How it behaves was read from VICE 3.10's
//! `vic-cycle.c`, `vic-draw.c` and `vic-mem.c` (a reference, not copied) and
//! compared with its pictures: `scenarios/vic20/vic_probe.py`.
//! Sound uses the documented divider/shift-register circuits, VICE's measured
//! nonlinear output-voltage calibration and RC filters.

use serde::{Deserialize, Serialize};

pub const SAMPLE_RATE: u32 = 44_100;

// Breakpoints of VICE 3.10.0's VIC-I voltage calibration (GPL-2.0-or-later;
// Rami Rasanen and Ville-Matias Heikkila). Linear interpolation reproduces
// all 436 published entries within 0.02 PCM16 units. See CREDITS.md.
const MIXER_CURVE: [(f32, f32); 39] = [
    (0.0, 0.0),
    (2.0, 296.55),
    (3.0, 735.97),
    (4.0, 914.88),
    (5.0, 1126.89),
    (6.0, 1321.86),
    (7.0, 1503.07),
    (8.0, 1603.50),
    (9.0, 1758.00),
    (10.0, 1913.98),
    (11.0, 2070.94),
    (12.0, 2220.36),
    (13.0, 2342.91),
    (14.0, 2488.07),
    (15.0, 3188.98),
    (24.0, 4059.96),
    (30.0, 5188.81),
    (32.0, 5197.00),
    (40.0, 6329.14),
    (45.0, 7729.97),
    (56.0, 8603.24),
    (60.0, 9814.02),
    (72.0, 10040.12),
    (75.0, 12281.45),
    (88.0, 12327.32),
    (90.0, 13898.78),
    (104.0, 14064.03),
    (105.0, 16926.31),
    (120.0, 17837.26),
    (132.0, 20288.31),
    (135.0, 20676.61),
    (150.0, 22141.34),
    (165.0, 23_206.3),
    (174.0, 23648.67),
    (180.0, 24369.56),
    (195.0, 25604.92),
    (210.0, 26414.28),
    (225.0, 27718.45),
    (435.0, 29_491.2),
];

fn mixer_voltage(position: f32) -> f32 {
    let upper = MIXER_CURVE.partition_point(|&(index, _)| index < position);
    if upper == 0 {
        return 0.0;
    }
    let (left, low) = MIXER_CURVE[upper - 1];
    let (right, high) = MIXER_CURVE[upper];
    low + (high - low) * (position - left) / (right - left)
}

/// VICE's original VIC-I RGB calibration, not the C64 VIC-II palette.
pub const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0xff, 0xff, 0xff],
    [0xf0, 0x00, 0x00],
    [0x00, 0xf0, 0xf0],
    [0x60, 0x00, 0x60],
    [0x00, 0xa0, 0x00],
    [0x00, 0x00, 0xf0],
    [0xd0, 0xd0, 0x00],
    [0xc0, 0xa0, 0x00],
    [0xff, 0xa0, 0x00],
    [0xf0, 0x80, 0x80],
    [0x00, 0xff, 0xff],
    [0xff, 0x00, 0xff],
    [0x00, 0xff, 0x00],
    [0x00, 0xa0, 0xff],
    [0xff, 0xff, 0x00],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standard {
    Pal,
    Ntsc,
}

impl Standard {
    pub fn clock_hz(self) -> u32 {
        match self {
            Self::Pal => 1_108_405,
            Self::Ntsc => 1_022_727,
        }
    }

    pub fn cycles_per_line(self) -> u16 {
        match self {
            Self::Pal => 71,
            Self::Ntsc => 65,
        }
    }

    pub fn cycles_per_frame(self) -> u32 {
        match self {
            Self::Pal => 22_152,
            Self::Ntsc => 16_965,
        }
    }

    pub fn height(self) -> u16 {
        match self {
            Self::Pal => 312,
            Self::Ntsc => 262,
        }
    }

    pub fn width(self) -> u16 {
        self.cycles_per_line() * 4
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Voice {
    counter: u16,
    shift: u8,
    output: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vic {
    standard: Standard,
    registers: [u8; 16],
    cycle: u16,
    raster: u16,
    frames: u64,
    bus_value: u8,
    drawing: Vec<u8>,
    completed: Vec<u8>,
    voices: [Voice; 4],
    noise: u16,
    previous_noise_bit: bool,
    sample_phase: u32,
    sample_sum: u32,
    sample_clocks: u32,
    low_pass: f32,
    high_pass: f32,
    /// Kept apart so that states from before it still load ([`Vic::display`]).
    #[serde(skip)]
    display: Display,
}

/// Cycles from the comparison with `$9000` to the first dot it lets out, and so from a cycle to the dots it draws.
const DOT_DELAY: u16 = 8;
/// The cycle at which an NTSC frame's raster counter goes back to 0, in the middle of a line.
const NTSC_WRAP: u16 = 33;
/// The cycle of a line in which an NTSC chip's raster register steps.
const NTSC_STEP: u16 = 28;
const MAX_COLUMNS: usize = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Area {
    /// Above the window.
    #[default]
    Above,
    /// The vertical flip-flop is open, no line has opened the horizontal one yet.
    Open,
    Window,
    Below,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Fetch {
    /// Waits for the column in `$9000`.
    #[default]
    Idle,
    /// Counts down to the first fetch.
    Start(u8),
    Matrix,
    Glyph,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Field {
    Top,
    Bottom,
}

/// The display's counters and flip-flops, the light pen latch and the paddle registers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Display {
    area: Area,
    fetch: Fetch,
    /// `$9002`'s columns, sampled in each line's cycle 1, and those of the line being fetched.
    next_columns: u8,
    columns: u8,
    /// `$9003`'s rows, sampled once a frame.
    rows: u8,
    row: u8,
    row_line: u8,
    pointer: u16,
    pointer_step: u16,
    /// Nothing has been fetched in this line.
    blank: bool,
    code: u8,
    /// The line's glyphs and colours, as many as `fetched`.
    cells: Vec<(u8, u8)>,
    fetched: u8,
    /// The cycle the line opened in, and the same for the line whose dots are leaving.
    start: Option<u16>,
    drawn_start: Option<u16>,
    drawn_row: u16,
    /// `$900E` and `$900F` as they were one and two cycles ago.
    old_colors: [(u8, u8); 2],
    last_color: u8,
    /// Interlaced (NTSC only): which field this is.
    field: Option<Field>,
    /// Which one the frame before this one was.
    last_field: Option<Field>,
    /// Which one the picture being shown is, and the one shown before it when that is the other field.
    shown_field: Option<Field>,
    other: Vec<u8>,
    other_field: Option<Field>,
    pen: (u8, u8),
    pen_held: bool,
    pen_latched: bool,
    /// The held pen latches in the next cycle.
    pen_due: bool,
    paddles: [u8; 2],
}

impl Default for Display {
    fn default() -> Self {
        Self {
            area: Area::Above,
            fetch: Fetch::Idle,
            next_columns: 0,
            columns: 0,
            rows: 0,
            row: 0,
            row_line: 0,
            pointer: 0,
            pointer_step: 0,
            blank: true,
            code: 0,
            cells: vec![(0, 0); MAX_COLUMNS],
            fetched: 0,
            start: None,
            drawn_start: None,
            drawn_row: 0,
            old_colors: [(0, 0); 2],
            last_color: 0,
            field: None,
            last_field: None,
            shown_field: None,
            other: Vec::new(),
            other_field: None,
            // What VICE's power-on values are.
            pen: (87, 234),
            pen_held: false,
            pen_latched: false,
            pen_due: false,
            paddles: [255; 2],
        }
    }
}

impl Vic {
    pub fn new(standard: Standard) -> Self {
        let size = usize::from(standard.width()) * usize::from(standard.height());
        let mut registers = [0; 16];
        registers[8] = 0xff;
        registers[9] = 0xff;
        Self {
            standard,
            registers,
            cycle: if standard == Standard::Ntsc {
                NTSC_WRAP
            } else {
                0
            },
            raster: 0,
            frames: 0,
            bus_value: 0,
            drawing: vec![0; size],
            completed: vec![0; size],
            voices: std::array::from_fn(|_| Voice::default()),
            noise: 0,
            previous_noise_bit: false,
            sample_phase: 0,
            sample_sum: 0,
            sample_clocks: 0,
            low_pass: 0.0,
            high_pass: 0.0,
            display: Display::default(),
        }
    }

    pub fn reset(&mut self) {
        let paddles = self.display.paddles;
        *self = Self::new(self.standard);
        self.display.paddles = paddles;
    }

    /// The part of the state that older states do not have.
    pub fn display(&self) -> &Display {
        &self.display
    }

    /// Puts it back. Without one (an older state) the picture is whole again a frame later.
    pub fn set_display(&mut self, display: Option<Display>) -> Result<(), String> {
        let Some(display) = display else {
            if self.standard == Standard::Ntsc && self.raster == 0 {
                // Line 0's cycles were counted from 0.
                self.cycle += NTSC_WRAP;
            }
            self.display = Display::default();
            return Ok(());
        };
        let size = self.completed.len();
        if display.cells.len() != MAX_COLUMNS
            || display.cells.iter().any(|&(_, color)| color > 15)
            || usize::from(display.fetched)
                >= MAX_COLUMNS
                    + usize::from(display.fetch == Fetch::Done || display.fetch == Fetch::Idle)
            || matches!(display.fetch, Fetch::Start(left) if left > 4)
            || display.row_line > 15
            || [display.start, display.drawn_start]
                .iter()
                .flatten()
                .any(|&cycle| cycle >= self.standard.cycles_per_line())
            || (!display.other.is_empty() && display.other.len() != size)
            || display.other.iter().any(|&dot| dot > 15)
            || display.drawn_row >= self.standard.height()
            || (display.field.is_some() && self.standard == Standard::Pal)
        {
            return Err("invalid VIC-I display state".to_string());
        }
        self.display = display;
        Ok(())
    }

    /// The light pen's switch: the pen sees the beam while it is held.
    pub fn set_light_pen(&mut self, held: bool) {
        self.display.pen_due |= held && !self.display.pen_held;
        self.display.pen_held = held;
    }

    /// What `$9008` and `$9009` read.
    pub fn set_paddles(&mut self, values: [u8; 2]) {
        self.display.paddles = values;
    }

    /// The dot (x, y) of the picture that leaves the chip in this cycle, for a pen pointing at the screen.
    pub fn beam(&self) -> (u16, u16) {
        let line = self.standard.cycles_per_line();
        let cycle = (self.cycle + line - (DOT_DELAY - 1)) % line;
        (cycle * 4, self.display.drawn_row)
    }

    /// What the chip reads where nothing is connected: what was on its data and colour lines last.
    pub fn open_bus(&self) -> u8 {
        self.bus_value & (0xf0 | self.display.last_color)
    }

    pub fn standard(&self) -> Standard {
        self.standard
    }
    pub fn raster(&self) -> u16 {
        self.raster
    }
    pub fn cycle(&self) -> u16 {
        self.cycle
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    pub fn bus_value(&self) -> u8 {
        self.bus_value
    }
    pub fn drive_bus(&mut self, value: u8) {
        self.bus_value = value;
    }
    pub fn interlace_requested(&self) -> bool {
        self.registers[0] & 0x80 != 0
    }

    /// The raster counter as the CPU reads it: the 6560's steps 28 cycles into the line of dots.
    fn visible_raster(&self) -> u16 {
        if self.standard == Standard::Pal || self.cycle < NTSC_STEP {
            self.raster
        } else if self.wraps_in_this_line() {
            0
        } else {
            self.raster + 1
        }
    }

    pub fn read(&self, register: u8) -> u8 {
        match register & 15 {
            3 => (self.registers[3] & 0x7f) | ((self.visible_raster() as u8 & 1) << 7),
            4 => (self.visible_raster() >> 1) as u8,
            6 => self.display.pen.0,
            7 => self.display.pen.1,
            index @ 8..=9 => self.display.paddles[usize::from(index - 8)],
            index => self.registers[usize::from(index)],
        }
    }

    pub fn write(&mut self, register: u8, value: u8) {
        match register & 15 {
            4 | 6..=9 => {}
            index => self.registers[usize::from(index)] = value,
        }
    }

    /// `fetch` receives a VIC-side 14-bit address, never a CPU address.
    /// Return the eight data pins and four color pins for that address.
    /// The Machine owns the two address spaces' different wiring.
    pub fn tick(&mut self, mut fetch: impl FnMut(u16) -> (u8, u8)) -> Option<f32> {
        if self.display.area == Area::Above && u16::from(self.registers[1]) == self.line() >> 1 {
            self.display.area = if self.display.rows == 0 {
                Area::Below
            } else {
                Area::Open
            };
        }
        self.cycle += 1;
        if self.cycle == self.standard.cycles_per_line() {
            self.end_line();
        } else if self.cycle == NTSC_WRAP && self.wraps_in_this_line() {
            self.wrap();
        }
        let register = self.registers;
        let display = &mut self.display;
        if self.cycle == 1 {
            // A line has no room for more.
            let most = match self.standard {
                Standard::Pal => 32,
                Standard::Ntsc => 31,
            };
            display.next_columns = (register[2] & 0x7f).min(most);
        }
        if self.line() == 0 {
            let display = &mut self.display;
            match self.cycle {
                1 => {
                    display.pen_latched = false;
                    display.pen_due |= display.pen_held;
                }
                2 => display.rows = register[3] >> 1 & 0x3f,
                _ => {}
            }
        }
        if std::mem::take(&mut self.display.pen_due) && !self.display.pen_latched {
            let cycles = self.standard.cycles_per_line();
            self.display.pen_latched = true;
            self.display.pen = (
                ((self.cycle + 1) % cycles * 2) as u8 | 1,
                (self.raster >> 1) as u8,
            );
        }
        self.fetch(&mut fetch);
        self.draw();
        self.clock_sound()
    }

    /// The last raster line of an NTSC frame ends with its 33rd cycle, in the middle of the line of dots; an interlaced
    /// picture's top field is half a line longer, and ends with the line.
    fn wraps_in_this_line(&self) -> bool {
        self.standard == Standard::Ntsc
            && self.display.field != Some(Field::Top)
            && self.raster
                == match self.display.field {
                    None => 261,
                    Some(_) => 262,
                }
    }

    /// The line of the picture: that of the raster counter, but for the one it goes back to 0 in.
    fn line(&self) -> u16 {
        if self.wraps_in_this_line() {
            0
        } else {
            self.raster
        }
    }

    /// The raster counter goes back to 0.
    fn wrap(&mut self) {
        self.raster = 0;
        self.frames = self.frames.wrapping_add(1);
        let interlace = self.standard == Standard::Ntsc && self.interlace_requested();
        self.display.last_field = self.display.field;
        self.display.field = interlace.then_some(match self.display.field {
            Some(Field::Top) => Field::Bottom,
            _ => Field::Top,
        });
    }

    fn end_line(&mut self) {
        self.cycle = 0;
        self.raster += 1;
        let last = match (self.standard, self.display.field) {
            (Standard::Pal, _) => 312,
            _ => 263,
        };
        if self.raster == last {
            self.wrap();
        }
        let char_height = self.char_height() as u8;
        let first = self.line() == 0;
        let display = &mut self.display;
        if first {
            display.area = Area::Above;
            (display.row, display.row_line) = (0, 0);
            (display.pointer, display.pointer_step) = (0, 0);
        } else if display.area == Area::Window {
            display.row_line += 1;
            if display.row_line == char_height || display.row_line == 2 * char_height {
                display.row_line = 0;
                display.pointer_step = if display.blank {
                    0
                } else {
                    display.columns.into()
                };
                display.row = display.row.wrapping_add(1);
                if display.row == display.rows {
                    display.area = Area::Below;
                }
            }
            display.pointer = display.pointer.wrapping_add(display.pointer_step);
            display.pointer_step = 0;
        }
        display.fetch = Fetch::Idle;
        display.blank = true;
        display.start = None;
    }

    fn char_height(&self) -> u16 {
        if self.registers[3] & 1 == 0 { 8 } else { 16 }
    }

    fn fetch(&mut self, fetch: &mut impl FnMut(u16) -> (u8, u8)) {
        let register = self.registers;
        let char_height = self.char_height();
        let display = &mut self.display;
        if matches!(display.area, Area::Open | Area::Window)
            && display.fetch == Fetch::Idle
            && u16::from(register[0] & 0x7f) == self.cycle
        {
            display.area = Area::Window;
            display.fetch = Fetch::Start(4);
            display.columns = display.next_columns;
            display.fetched = 0;
            display.pointer_step = 0;
            display.start = Some(self.cycle);
            if self.cycle >= DOT_DELAY {
                display.drawn_start = display.start;
            }
            return;
        }
        if let Fetch::Start(left @ 1..) = display.fetch {
            display.fetch = Fetch::Start(left - 1);
            if left > 1 {
                return;
            }
            display.columns = display.next_columns;
            display.blank = display.columns == 0;
            display.fetch = if display.blank {
                Fetch::Done
            } else {
                Fetch::Matrix
            };
        }
        let index = u16::from(display.fetched);
        match display.fetch {
            Fetch::Matrix => {
                let base = u16::from(register[5] & 0xf0) << 6 | u16::from(register[2] & 0x80) << 2;
                let address = base.wrapping_add(display.pointer).wrapping_add(index) & 0x3fff;
                let (code, color) = fetch(address);
                display.code = code;
                display.last_color = color & 15;
                display.cells[usize::from(index)].1 = color & 15;
                display.fetch = Fetch::Glyph;
                self.bus_value = code;
            }
            Fetch::Glyph => {
                let line = u16::from(display.row_line) & (char_height >> 1 | 7);
                let address = (u16::from(register[5] & 15) << 10)
                    + u16::from(display.code) * char_height
                    + line;
                let (glyph, color) = fetch(address & 0x3fff);
                display.last_color = color & 15;
                display.cells[usize::from(index)].0 = glyph;
                display.fetched += 1;
                if u16::from(display.row_line) == char_height - 1 {
                    // The matrix moves on even when the characters' height changes before the row ends.
                    display.pointer_step = display.fetched.into();
                }
                display.fetch = if display.fetched >= display.columns
                    || usize::from(display.fetched) == MAX_COLUMNS
                {
                    Fetch::Done
                } else {
                    Fetch::Matrix
                };
                self.bus_value = glyph;
            }
            _ => {}
        }
    }

    /// Lets the four dots of this cycle out.
    fn draw(&mut self) {
        let line = self.standard.cycles_per_line();
        if self.cycle == DOT_DELAY {
            // The first dots of a line.
            let row = self.line();
            self.display.drawn_row = row;
            self.display.drawn_start = self.display.start;
            if row == 0 {
                self.show();
            }
        }
        let x = (self.cycle + line - DOT_DELAY) % line * 4;
        let at = usize::from(self.display.drawn_row) * usize::from(self.standard.width())
            + usize::from(x);
        let [now, old] = self.display.old_colors;
        for dot in 0..4 {
            // A new border, background or auxiliary colour is one dot late, the reverse bit three.
            let (auxiliary, colors) = if dot == 0 { old } else { now };
            let normal = if dot < 3 { old.1 } else { now.1 } & 8 != 0;
            let color = self.dot(x + dot, auxiliary >> 4, colors >> 4, colors & 7, normal);
            // An interlaced field has a line more than the picture.
            if let Some(pixel) = self.drawing.get_mut(at + usize::from(dot)) {
                *pixel = color;
            }
        }
        self.display.old_colors = [(self.registers[14], self.registers[15]), now];
    }

    fn dot(&self, x: u16, auxiliary: u8, background: u8, border: u8, normal: bool) -> u8 {
        let Some(from) = (self.display.drawn_start).and_then(|start| x.checked_sub(start * 4))
        else {
            return border;
        };
        if from / 8 >= u16::from(self.display.fetched.min(self.display.columns)) {
            return border;
        }
        let (glyph, color) = self.display.cells[usize::from(from / 8)];
        let bit = from & 7;
        if color & 8 == 0 {
            let set = glyph >> (7 - bit) & 1 != 0;
            if set == normal { color & 7 } else { background }
        } else {
            match glyph >> (6 - (bit & 6)) & 3 {
                0 => background,
                1 => border,
                2 => color & 7,
                _ => auxiliary,
            }
        }
    }

    /// The picture is complete.
    fn show(&mut self) {
        let field = if self.wraps_in_this_line() {
            self.display.field
        } else {
            self.display.last_field
        };
        std::mem::swap(&mut self.drawing, &mut self.completed);
        self.display.other_field = self.display.shown_field;
        self.display.shown_field = field;
        if field.is_some() {
            self.display.other.resize(self.drawing.len(), 0);
            std::mem::swap(&mut self.drawing, &mut self.display.other);
        } else {
            self.display.other.clear();
        }
        self.drawing.fill(self.registers[15] & 7);
    }

    fn clock_sound(&mut self) -> Option<f32> {
        for channel in 0..4 {
            let voice = &mut self.voices[channel];
            if voice.counter > 1 {
                voice.counter -= 1;
                continue;
            }
            let value = self.registers[10 + channel];
            let divider = u16::from((!value) & 0x7f);
            voice.counter = if divider == 0 { 128 } else { divider } << (4 - channel);
            let enabled = value & 0x80 != 0;
            let noise_bit = self.noise & 1 != 0;
            if channel < 3 || (noise_bit && !self.previous_noise_bit) {
                let input = enabled && voice.shift & 0x80 == 0;
                voice.shift = (voice.shift << 1) | u8::from(input);
            }
            if channel == 3 {
                let parity = ((self.noise >> 3)
                    ^ (self.noise >> 12)
                    ^ (self.noise >> 14)
                    ^ (self.noise >> 15))
                    & 1;
                let feedback = if enabled { parity } else { 1 };
                self.previous_noise_bit = noise_bit;
                self.noise = (self.noise << 1) | feedback;
            }
            voice.output = voice.shift & 1 != 0 && (channel < 3 || enabled);
        }
        self.sample_sum += self.voices.iter().filter(|v| v.output).count() as u32
            * u32::from(self.registers[14] & 15);
        self.sample_clocks += 1;
        self.sample_phase += SAMPLE_RATE;
        if self.sample_phase < self.standard.clock_hz() {
            return None;
        }
        self.sample_phase -= self.standard.clock_hz();
        let position = 7.0 * self.sample_sum as f32 / self.sample_clocks as f32
            + f32::from(self.registers[14] & 15);
        let level = mixer_voltage(position) / 32767.0;
        self.sample_sum = 0;
        self.sample_clocks = 0;
        let dt = 1.0 / SAMPLE_RATE as f32;
        let sample = self.low_pass - self.high_pass;
        self.high_pass += dt / (dt + 0.001) * (self.low_pass - self.high_pass);
        self.low_pass += dt / (dt + 0.0001) * (level - self.low_pass);
        Some(sample)
    }

    /// The last picture. An interlaced one has both fields' lines and so twice the dots each way.
    pub fn frame_rgb(&self) -> (u32, u32, Vec<u8>) {
        let (width, height) = (self.standard.width(), self.standard.height());
        let colors = |dots: &[u8], times: usize, out: &mut Vec<u8>| {
            for &dot in dots {
                for _ in 0..times {
                    out.extend(PALETTE[usize::from(dot)]);
                }
            }
        };
        let mut pixels = Vec::with_capacity(self.completed.len() * 3);
        if !self.interlaced() {
            colors(&self.completed, 1, &mut pixels);
            return (width.into(), height.into(), pixels);
        }
        let (top, bottom) = match self.display.shown_field {
            Some(Field::Top) => (&self.completed, &self.display.other),
            _ => (&self.display.other, &self.completed),
        };
        let width = usize::from(width);
        for (top, bottom) in top.chunks(width).zip(bottom.chunks(width)) {
            colors(top, 2, &mut pixels);
            colors(bottom, 2, &mut pixels);
        }
        (width as u32 * 2, u32::from(height) * 2, pixels)
    }

    /// Whether [`Self::frame_rgb`] is made of two fields.
    pub fn interlaced(&self) -> bool {
        let display = &self.display;
        display.shown_field.is_some()
            && display.other_field.is_some()
            && display.shown_field != display.other_field
            && display.other.len() == self.completed.len()
    }

    /// Validate deserialized state before it becomes live Chip state.
    pub fn validate(&self) -> Result<(), String> {
        let size = usize::from(self.standard.width()) * usize::from(self.standard.height());
        if self.raster > self.standard.height()
            || self.cycle >= self.standard.cycles_per_line()
            || self.drawing.len() != size
            || self.completed.len() != size
            || self.drawing.iter().chain(&self.completed).any(|&v| v > 15)
            || self.sample_phase >= self.standard.clock_hz()
            || self.sample_clocks > 26
            || self.sample_sum > self.sample_clocks * 60
            || self.voices.iter().any(|voice| voice.counter > 2048)
            || !self.low_pass.is_finite()
            || !self.high_pass.is_finite()
        {
            return Err("invalid VIC-I state".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(vic: &mut Vic, cycles: u32) -> Vec<f32> {
        (0..cycles).filter_map(|_| vic.tick(|_| (0, 0))).collect()
    }

    #[test]
    fn exact_frames_include_the_two_partial_ntsc_lines() {
        for standard in [Standard::Pal, Standard::Ntsc] {
            let mut vic = Vic::new(standard);
            let count = standard.cycles_per_frame();
            let samples = clock(&mut vic, count);
            // The NTSC counter goes back to 0 in the middle of a line.
            let start = if standard == Standard::Ntsc {
                NTSC_WRAP
            } else {
                0
            };
            assert_eq!((vic.raster(), vic.cycle(), vic.frames()), (0, start, 1));
            assert_eq!(
                samples.len(),
                (u64::from(count) * u64::from(SAMPLE_RATE) / u64::from(standard.clock_hz()))
                    as usize
            );
            vic.validate().unwrap();
        }
    }

    #[test]
    fn raster_registers_split_the_counter_and_ignore_writes() {
        let mut vic = Vic::new(Standard::Pal);
        vic.write(3, 0xa3);
        vic.write(4, 0xff);
        clock(&mut vic, 71 * 257);
        assert_eq!(vic.read(3), 0xa3);
        assert_eq!(vic.read(4), 128);
        clock(&mut vic, 71);
        assert_eq!(vic.read(3), 0x23);
        assert_eq!(vic.read(4), 129);
    }

    fn picture(color: u8, glyph: u8, reverse: bool) -> Vec<u8> {
        let mut vic = Vic::new(Standard::Pal);
        vic.write(0, 2);
        vic.write(1, 1);
        vic.write(2, 1);
        vic.write(3, 2);
        vic.write(5, 0x80);
        vic.write(14, 0xa0);
        vic.write(15, 0x13 | if reverse { 0 } else { 8 });
        for _ in 0..2 * 22_152 + 8 {
            vic.tick(|address| {
                if address == 0x2000 {
                    (1, color)
                } else {
                    (glyph, 0)
                }
            });
        }
        let at = 2 * usize::from(vic.standard.width()) + 8;
        vic.completed[at..at + 8].to_vec()
    }

    #[test]
    fn hires_reverse_and_all_four_multicolor_sources_render() {
        assert_eq!(picture(2, 0xa5, false), [2, 1, 2, 1, 1, 2, 1, 2]);
        assert_eq!(picture(2, 0xa5, true), [1, 2, 1, 2, 2, 1, 2, 1]);
        assert_eq!(picture(10, 0x1b, false), [1, 1, 3, 3, 2, 2, 10, 10]);
    }

    #[test]
    fn an_interlaced_ntsc_picture_has_525_lines_in_two_fields() {
        let mut vic = Vic::new(Standard::Ntsc);
        vic.write(0, 0x80);
        vic.write(15, 1);
        clock(&mut vic, 16_965);
        assert_eq!(vic.frame_rgb().1, 262);
        clock(&mut vic, 3 * 525 * 65);
        assert_eq!((vic.raster(), vic.cycle(), vic.frames()), (0, NTSC_WRAP, 7));
        let (width, height, rgb) = vic.frame_rgb();
        assert_eq!((width, height, rgb.len()), (520, 524, 520 * 524 * 3));
        vic.write(0, 0);
        clock(&mut vic, 4 * 16_965);
        assert_eq!(vic.frame_rgb().1, 262);
    }

    #[test]
    fn the_light_pen_latches_once_a_frame_and_again_while_held() {
        let mut vic = Vic::new(Standard::Pal);
        assert_eq!((vic.read(6), vic.read(7)), (87, 234));
        clock(&mut vic, 71 * 101 + 20);
        vic.set_light_pen(true);
        clock(&mut vic, 30);
        assert_eq!((vic.read(6), vic.read(7)), (45, 50));
        vic.set_light_pen(false);
        vic.set_light_pen(true);
        clock(&mut vic, 71);
        assert_eq!(vic.read(6), 45);
        clock(&mut vic, 71 * 312);
        assert_eq!((vic.read(6), vic.read(7)), (5, 0));
    }

    #[test]
    fn sound_and_picture_continue_identically_after_serialization() {
        let mut vic = Vic::new(Standard::Pal);
        vic.write(10, 0xe0);
        vic.write(11, 0xc3);
        vic.write(13, 0xb7);
        vic.write(14, 15);
        clock(&mut vic, 3911);
        let config = bincode::config::standard();
        let bytes = bincode::serde::encode_to_vec(&vic, config).unwrap();
        let (mut restored, _): (Vic, usize) =
            bincode::serde::decode_from_slice(&bytes, config).unwrap();
        restored.validate().unwrap();
        restored.set_display(Some(vic.display().clone())).unwrap();
        assert_eq!(clock(&mut vic, 30_000), clock(&mut restored, 30_000));
        assert_eq!(vic.frame_rgb(), restored.frame_rgb());
        vic.reset();
        assert_eq!(clock(&mut vic, 2000), vec![0.0; 79]);
    }

    #[test]
    fn invalid_frame_and_audio_state_is_rejected() {
        let mut vic = Vic::new(Standard::Pal);
        vic.completed.pop();
        assert!(vic.validate().is_err());
        let mut vic = Vic::new(Standard::Ntsc);
        vic.cycle = 65;
        assert!(vic.validate().is_err());
        let mut vic = Vic::new(Standard::Pal);
        vic.low_pass = f32::NAN;
        assert!(vic.validate().is_err());
    }

    #[test]
    fn tone_dividers_and_disabled_noise_keep_their_clock_phase() {
        let mut vic = Vic::new(Standard::Pal);
        vic.write(10, 0xfe);
        let outputs: Vec<bool> = (0..256)
            .map(|_| {
                vic.clock_sound();
                vic.voices[0].output
            })
            .collect();
        assert!(outputs[..128].iter().all(|&output| output));
        assert!(outputs[128..].iter().all(|&output| !output));
        assert_ne!(vic.noise, 0);
        vic.write(13, 0xfe);
        let before = vic.noise;
        clock(&mut vic, 2048);
        assert_ne!(vic.noise, before);
    }

    #[test]
    fn volume_writes_integrate_at_each_clock_not_at_sample_boundaries() {
        let mut vic = Vic::new(Standard::Pal);
        vic.voices[0].output = true;
        vic.voices[0].counter = 100;
        for _ in 0..10 {
            assert!(vic.clock_sound().is_none());
        }
        vic.write(14, 15);
        for _ in 0..10 {
            assert!(vic.clock_sound().is_none());
        }
        assert_eq!(vic.sample_sum, 150);
        vic.write(14, 0);
        let sample = (0..6).find_map(|_| vic.clock_sound()).unwrap();
        assert_eq!(sample, 0.0);
        let sample = (0..26).find_map(|_| vic.clock_sound()).unwrap();
        assert!(sample > 0.0);
    }

    #[test]
    fn tone_volume_curve_matches_reference_rms() {
        for (standard, volume, expected) in [
            (Standard::Pal, 15, 0.155869),
            (Standard::Ntsc, 15, 0.151126),
            (Standard::Pal, 7, 0.075602),
        ] {
            let mut vic = Vic::new(standard);
            vic.write(10, 0xe0);
            vic.write(14, volume);
            let samples = clock(&mut vic, standard.clock_hz() / 2);
            let settled = &samples[SAMPLE_RATE as usize / 10..];
            let mean = settled.iter().map(|&v| f64::from(v)).sum::<f64>() / settled.len() as f64;
            let rms = (settled
                .iter()
                .map(|&v| (f64::from(v) - mean).powi(2))
                .sum::<f64>()
                / settled.len() as f64)
                .sqrt();
            assert!((rms / expected - 1.0).abs() < 0.01, "{standard:?}: {rms}");
        }
    }

    #[test]
    fn a_state_whose_fetch_runs_past_the_line_is_refused() {
        let mut vic = Vic::new(Standard::Pal);
        for fetch in [Fetch::Matrix, Fetch::Glyph, Fetch::Start(5)] {
            let display = Display {
                fetch,
                fetched: MAX_COLUMNS as u8,
                ..Display::default()
            };
            assert!(vic.set_display(Some(display)).is_err());
        }
        assert!(vic.set_display(Some(Display::default())).is_ok());
    }
}
