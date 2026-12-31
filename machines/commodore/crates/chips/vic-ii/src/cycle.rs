//! Cycle-accurate VIC-II engine (PAL 6569, 63 cycles x 312 lines; NTSC 6567R8, 65 x 263, and
//! 6567R56A, 64 x 262).
//!
//! The default model (`Vic::tick`) is line accurate: it advances a raster
//! counter by whole instructions and charges a flat 40-cycle steal per bad
//! line. This module is the alternative: [`Vic::cycle`] runs *one clock
//! cycle* of the chip's real schedule, so a host that calls it once per CPU
//! bus cycle sees the chip as the 6510 does -- bad lines, sprite DMA, the
//! BA/AEC bus arbitration that stalls the CPU, and the internal VC/VCBASE/
//! RC/VMLI counters, all evolving cycle by cycle (which is what makes FLD,
//! mid-line register changes and sprite multiplexing behave).
//!
//! Everything here follows Christian Bauer's "The MOS 6567/6569 video
//! controller (VIC-II) and its application in the Commodore 64" (sections
//! 3.6 cycle table, 3.7 display state/bad lines, 3.8 sprites; see
//! `CREDITS.md`): the per-cycle schedule below is that article's PAL table.
//!
//! Two halves: the *bus side* -- every c-, g-, p- and s-access is performed
//! on its real cycle against a [`VicMemory`], the counters and display/idle
//! state follow the article's rules, and BA is reported per cycle -- and the
//! *pixel side*: each cycle also emits its eight pixels (graphics sequencer
//! for all five modes with XSCROLL, the eight sprite shifters with priority
//! and expansion, and the border unit's two flip flops with CSEL/RSEL
//! comparisons) into a 384x264 frame ([`Vic::cycle_frame`]), so a register
//! write in the middle of a line changes the picture where it does on the chip
//! (`Pixels`) -- border opening, split screens, FLD and sprite
//! multiplexing show up as they do on a monitor.
//!
//! Known simplifications, stated so they are not mistaken for hardware
//! facts: a sprite whose X expansion changes while it is drawn is not shifted out as
//! the chip does it. The collision registers follow the pixels, and the first three c-accesses of a line that turns bad
//! after cycle 12 read `$FF` and the CPU's data bus (both compared with VICE 3.10, `scenarios/c64/vic_limits.py`). Sprite crunch falls out of the real flip flop rules: MCBASE is a
//! 6-bit counter, the Y-expansion flip flop is held set while MxYE is clear and
//! a write that clears MxYE sets it for good (`Vic::write`), so clearing the
//! bit around cycles 15/16 advances a row that should have repeated. Only the comparisons change the vertical
//! border flip flop, so a bottom border that was opened leaves the top of the next frame open as well.

use super::{
    BMM_BIT, DEN_BIT, ECM_BIT, FIRST_DMA_LINE, IRQ_RASTER, IRQ_SPRITE_BACKGROUND,
    IRQ_SPRITE_SPRITE, LAST_DMA_LINE, MCM_BIT, PALETTE, REG_BACKGROUND_COLOR0, REG_BORDER_COLOR,
    REG_CONTROL1, REG_CONTROL2, REG_SPRITE_COLOR_BASE, REG_SPRITE_ENABLE,
    REG_SPRITE_MULTICOLOR_ENABLE, REG_SPRITE_MULTICOLOR0, REG_SPRITE_MULTICOLOR1,
    REG_SPRITE_PRIORITY, REG_SPRITE_X_EXPAND, REG_SPRITE_X_MSB, REG_SPRITE_Y_EXPAND, Raster,
    SPRITE_COUNT, SPRITE_POINTER_OFFSET, Vic,
};

/// What differs between the chips: everything after the display window of a line, and the number of lines. The numbers
/// below count cycles as Bauer does, from 1.
struct Schedule {
    line_cycles: u32,
    lines: u32,
    /// The first of the two cycles that check whether a sprite's DMA starts.
    sprite_dma_check: u32,
    /// Sprite MC <- MCBASE and display-on check.
    sprite_display_check: u32,
    /// The cycle in which each sprite's pointer is fetched (p-access); the
    /// three data bytes follow in phi2 of that cycle and both phases of the next.
    sprite_p: [u32; SPRITE_COUNT],
    /// Sprite X positions in a line.
    line_pixels: u32,
}

const PAL: Schedule = Schedule {
    line_cycles: 63,
    lines: 312,
    sprite_dma_check: 55,
    sprite_display_check: 58,
    sprite_p: [58, 60, 62, 1, 3, 5, 7, 9],
    line_pixels: 504,
};

/// One of the two extra cycles comes before sprite 0's fetch and one after sprite 7's. The raster X counter repeats eight positions in the blanked part, so a
/// line of 520 pixels has 512 positions.
const NTSC: Schedule = Schedule {
    line_cycles: 65,
    lines: 263,
    sprite_dma_check: 56,
    sprite_display_check: 59,
    sprite_p: [59, 61, 63, 65, 2, 4, 6, 8],
    line_pixels: 512,
};

/// The first NTSC chip has the first of the R8's two extra cycles only.
const NTSC_R56A: Schedule = Schedule {
    line_cycles: 64,
    lines: 262,
    sprite_dma_check: 56,
    sprite_display_check: 59,
    sprite_p: [59, 61, 63, 1, 3, 5, 7, 9],
    line_pixels: 512,
};

/// BA goes low for a bad line no earlier than this cycle...
const BA_CHAR_FIRST: u32 = 12;
/// ...the first c-access can be done in this cycle (BA + 3, never earlier)...
const C_ACCESS_FIRST: u32 = 15;
/// ...and the last c-access is done in this cycle.
const C_ACCESS_LAST: u32 = 54;
/// g-accesses run in the first phase of cycles 16-55.
const G_ACCESS_FIRST: u32 = 16;
const G_ACCESS_LAST: u32 = 55;
/// The cycle that displays column 39.
const LAST_COLUMN_CYCLE: u32 = 56;
/// VC <- VCBASE, VMLI <- 0 (and RC <- 0 on a bad line).
const VC_LOAD_CYCLE: u32 = 14;
/// RC == 7 check / VCBASE <- VC.
const RC_CHECK_CYCLE: u32 = 58;
/// MCBASE += 2 / += 1 (Y-expansion flip flop set).
/// The Y-expansion flip flops toggle here on both chips (a cycle after the first DMA check on PAL).
const SPRITE_EXPANSION_TOGGLE: u32 = 56;
const MCBASE_ADVANCE_A: u32 = 15;
const MCBASE_ADVANCE_B: u32 = 16;
/// Cycles of BA warning before a sprite's first s-access.
const BA_WARNING: i32 = 3;
const CHAR_COLUMNS: usize = 40;
/// The picture the engine produces: the 320x200 window with a 32-pixel
/// border on every side, in the same shape the line-accurate path hands out.
pub const FRAME_WIDTH: usize = 384;
pub const FRAME_HEIGHT: usize = 264;
/// Raster line shown in the frame's first row (display starts at line 51).
const FRAME_FIRST_LINE: u32 = 19;
/// Cycles that cover the frame's columns (x = 496..503 then 0..375).
const VISIBLE_FIRST_CYCLE: u32 = 13;
const VISIBLE_LAST_CYCLE: u32 = 60;
/// Idle-state g-access address (and its ECM variant).
const IDLE_ADDRESS: u16 = 0x3FFF;
const IDLE_ADDRESS_ECM: u16 = 0x39FF;

/// What the chip can see: the 16K it addresses (RAM, the character ROM
/// shadow, a cartridge's Ultimax window -- all resolved by the host) and the
/// 4-bit colour RAM. Implemented by the machine around the chip.
pub trait VicMemory {
    /// The byte at a 14-bit VIC address (`addr & 0x3FFF`).
    fn vic_read(&self, addr: u16) -> u8;
    /// Colour RAM nibble `index` (`0..1000`).
    fn color_ram(&self, index: u16) -> u8;
    /// What is on the CPU's data bus: the byte in RAM at the address the CPU holds. The c-accesses of a line that turns bad
    /// late take their colour from it, because the CPU still has the bus.
    fn cpu_data(&self) -> u8;
}

/// One character cell as the sequencer sees it: the graphics byte a g-access
/// fetched plus the c-access data (matrix byte, colour nibble) that goes with
/// it. The idle state's cell has zero c-data.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Cell {
    g: u8,
    m: u8,
    c: u8,
}

/// The registers `$D020-$D02E`, the colours.
const COLOR_REGISTERS: usize = 15;

/// A sprite's 24 bits and two zeros: a multicolor pair that begins at the last bit shows its second pixel after it.
const SPRITE_SHIFTS: u8 = 26;

/// The shift register of one sprite, as it goes through a raster line.
#[derive(Debug, Clone, Copy, Default)]
struct SpriteShifter {
    /// Bits shifted out. The register stays empty after its 24 bits, so a sprite does not show twice in a line.
    shifted: u8,
    /// X expansion: the next pixel repeats this one.
    hold: bool,
    /// The pixel put out last, two bits (one-bit sprites: 2 or 0).
    pair: u8,
    /// The next multicolor bit repeats `pair`.
    pair_shown: bool,
}

/// A colour: fixed by the cell, or that of a colour register (an index into `$D020-$D02E`).
#[derive(Debug, Clone, Copy)]
enum Color {
    Fixed(u8),
    Register(u8),
}

/// What the sprites show in a pixel.
struct SpritePixel {
    /// Of the first sprite that is not transparent, and whether it is behind the foreground (`$D01B`).
    color: Color,
    behind: bool,
    /// All that are not transparent, bit n = sprite n.
    opaque: u8,
}

/// The eight pixels of the cycle just run. They are drawn when the next one starts, because a register the CPU writes in a
/// cycle still changes that cycle's own pixels: a colour from pixel 1; ECM and BMM from pixel 4 when set and
/// from pixel 6 when cleared; MCM from pixel 4, but the graphics are taken two bits at a time until pixel 6 when it is cleared
/// (a pair begun is finished) and from pixel 7 when it is set; CSEL at the 38-column border's edges, which are at pixel 7. a sprite's X expansion and
/// priority from pixel 6 and its multicolor bit from pixel 7. XSCROLL and the sprite positions count from the next cycle. Measured in VICE 3.10 (x64sc, 6569) as a black box, with a program that
/// writes each register in 25 successive cycles.
#[derive(Debug, Clone, Copy, Default)]
struct Pixels {
    /// There are pixels to draw.
    waiting: bool,
    /// Only the sprites move on: the cycle is left of the picture.
    hidden: bool,
    line: u32,
    /// Raster position of pixel 0.
    x: u32,
    /// Where pixel 0 goes in the frame; `None` if the line is not visible.
    row: Option<usize>,
    column: usize,
    /// The cell in the graphics shift register at pixel 0 and how many of its pixels are out; from 8 on zeros follow.
    cell_before: Cell,
    shifted_before: u8,
    /// The cell loaded at pixel `xscroll`.
    cell: Cell,
    xscroll: u8,
    /// The sprites whose X position each pixel is, bit n = sprite n.
    sprite_starts: [u8; 8],
    /// `$D011`, `$D016` and the colour registers before the write.
    control1: u8,
    control2: u8,
    colors: [u8; COLOR_REGISTERS],
    /// The same for `$D01B`, `$D01C` and `$D01D`.
    sprite_priority: u8,
    sprite_multicolor: u8,
    sprite_x_expand: u8,
}

impl Pixels {
    /// The cell pixel `i` comes from, and which of its pixels it is.
    fn graphics(&self, i: usize) -> (Cell, u8) {
        let i = i as u8;
        if i < self.xscroll {
            (self.cell_before, self.shifted_before.saturating_add(i))
        } else {
            (self.cell, i - self.xscroll)
        }
    }
}

/// The engine's internal state (serialised with the chip).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct CycleEngine {
    pub(crate) enabled: bool,
    /// Video counter (10 bits), its line-start copy, row counter (3 bits)
    /// and the video-matrix line index (0-39).
    vc: u16,
    vcbase: u16,
    rc: u8,
    vmli: u8,
    /// Display state (true) or idle state (false).
    display: bool,
    /// c-accesses of this line are under way / when the CPU has let go of the bus, so that they read what they ask for.
    char_dma: bool,
    char_dma_from: u32,
    /// The video matrix line the c-accesses fill (character codes) and its
    /// colour nibbles, and what the g-accesses read for each column.
    matrix: Vec<u8>,
    colors: Vec<u8>,
    graphics: Vec<u8>,
    /// Sprite state, bit n = sprite n.
    sprite_dma: u8,
    sprite_display: u8,
    expansion_ff: u8,
    mcbase: [u8; SPRITE_COUNT],
    mc: [u8; SPRITE_COUNT],
    pointer: [u8; SPRITE_COUNT],
    /// The three bytes each sprite's s-accesses fetched this line.
    sprite_data: Vec<u8>,
    /// BA as of the cycle just run.
    ba: bool,

    /// Graphics sequencer: the cell fetched in the cycle just run (displayed
    /// from the next cycle), the one that is loaded in this cycle at pixel
    /// XSCROLL, and the one in the shift register.
    cell_pending: Cell,
    cell_cur: Cell,
    cell_shift: Cell,
    /// Border unit flip flops.
    border_main: bool,
    border_vertical: bool,
    /// Sprites displaying in this raster line and their three data bytes,
    /// latched in cycle 1 (sprites 0-2) or as their s-accesses finish.
    line_sprite_display: u8,
    sprite_row: Vec<u8>,
    /// The picture being drawn and the last complete one (palette indices);
    /// transient, so not part of a save state.
    #[serde(skip)]
    frame_building: Vec<u8>,
    /// Pixels shifted out since the shift register was loaded.
    #[serde(skip)]
    shifted: u8,
    /// The two bits the shift register put out last.
    #[serde(skip)]
    pair: u8,
    /// The next multicolor pixel repeats `pair`.
    #[serde(skip)]
    pair_shown: bool,
    #[serde(skip)]
    pixels: Pixels,
    #[serde(skip)]
    sprite_shifters: [SpriteShifter; SPRITE_COUNT],
    /// The sprites being shifted out: their X position was reached and their register is not empty yet.
    #[serde(skip)]
    sprites_shifting: u8,
    /// Those that started in the line before, and what sprites 0-2 showed in it.
    #[serde(skip)]
    sprites_carried: u8,
    #[serde(skip)]
    carried_rows: [u8; 9],
    /// Draw every cycle pixel by pixel, to check `draw_quiet_pixels` against.
    #[cfg(test)]
    #[serde(skip)]
    no_quiet_pixels: bool,
    /// `$D011` before the CPU write of the previous cycle: a g-access still sees a BMM bit that was just cleared.
    #[serde(skip)]
    control1_before: u8,
    #[serde(skip)]
    frame_complete: Vec<u8>,
}

impl CycleEngine {
    /// Forces the Y-expansion flip flop of the sprites in `mask` to set (a
    /// write that clears their MxYE bit does this on the chip).
    pub(crate) fn set_expansion_ff(&mut self, mask: u8) {
        self.expansion_ff |= mask;
    }

    fn reset_buffers(&mut self) {
        self.matrix = vec![0; CHAR_COLUMNS];
        self.colors = vec![0; CHAR_COLUMNS];
        self.graphics = vec![0; CHAR_COLUMNS];
        self.sprite_data = vec![0; SPRITE_COUNT * 3];
        self.sprite_row = vec![0; SPRITE_COUNT * 3];
        // The unit starts with both flip flops set: a closed border.
        self.border_main = true;
        self.border_vertical = true;
    }
}

/// The colour and the foreground flag (does a sprite behind the background
/// hide here?) of a graphics pixel in the display mode of `ctl1` / `ctl2`
/// (Bauer 3.7.3). `pair`: the two bits of a multicolor pixel; a hires pixel is 2 or 0.
fn graphics_pixel(ctl1: u8, ctl2: u8, cell: Cell, pair: u8) -> (Color, bool) {
    let one = pair & 2 != 0;
    let multicolor = ctl2 & MCM_BIT != 0;
    let bg = |n: usize| Color::Register((REG_BACKGROUND_COLOR0 - REG_BORDER_COLOR + n) as u8);
    match (ctl1 & ECM_BIT != 0, ctl1 & BMM_BIT != 0, multicolor) {
        (false, false, false) => {
            if one {
                (Color::Fixed(cell.c), true)
            } else {
                (bg(0), false)
            }
        }
        (false, false, true) => {
            if cell.c & 8 == 0 {
                if one {
                    (Color::Fixed(cell.c), true)
                } else {
                    (bg(0), false)
                }
            } else {
                match pair {
                    0 => (bg(0), false),
                    1 => (bg(1), false),
                    2 => (bg(2), true),
                    _ => (Color::Fixed(cell.c & 7), true),
                }
            }
        }
        (true, false, false) => {
            if one {
                (Color::Fixed(cell.c), true)
            } else {
                (bg(usize::from(cell.m >> 6)), false)
            }
        }
        (false, true, false) => {
            if one {
                (Color::Fixed(cell.m >> 4), true)
            } else {
                (Color::Fixed(cell.m & 0x0F), false)
            }
        }
        (false, true, true) => match pair {
            0 => (bg(0), false),
            1 => (Color::Fixed(cell.m >> 4), false),
            2 => (Color::Fixed(cell.m & 0x0F), true),
            _ => (Color::Fixed(cell.c), true),
        },
        // ECM together with BMM: the chip shows black.
        _ => (Color::Fixed(0), one),
    }
}

/// The picture row a raster line is drawn in.
fn frame_row(schedule: &Schedule, line: u32) -> Option<usize> {
    let row = ((line + schedule.lines - FRAME_FIRST_LINE) % schedule.lines) as usize;
    (row < FRAME_HEIGHT).then_some(row)
}

/// What one [`Vic::cycle`] call reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CycleResult {
    /// A raster-compare match was latched in this cycle and the raster
    /// source is enabled in `$D01A` (edge, as `TickResult::raster_irq`).
    pub raster_irq: bool,
    /// The raster line this cycle began (cycle 1 of a line).
    pub entered_line: Option<u32>,
    /// BA is low in this cycle: the CPU stalls on a read until it rises.
    pub ba_low: bool,
}

impl Vic {
    /// Switches the chip to the cycle engine. The next [`Vic::cycle`] runs the cycle
    /// the raster position currently points at.
    pub fn enable_cycle_engine(&mut self) {
        if !self.engine.enabled {
            self.engine.enabled = true;
            self.engine.reset_buffers();
            // `cycle` advances before it runs, so step back one to make the
            // first call execute the cycle we are standing on.
            let frame = self.cycles_per_frame();
            self.frame_cycle = (self.frame_cycle + frame - 1) % frame;
        }
    }

    fn schedule(&self) -> &'static Schedule {
        match self.raster {
            Raster::Pal => &PAL,
            Raster::Ntsc => &NTSC,
            Raster::NtscR56a => &NTSC_R56A,
        }
    }

    /// Back to the per-instruction model.
    pub fn disable_cycle_engine(&mut self) {
        if self.engine.enabled {
            self.engine.enabled = false;
            let frame = self.cycles_per_frame();
            self.frame_cycle = (self.frame_cycle + 1) % frame;
        }
    }

    /// The last complete picture as `(width, height, RGB)`, `None` until the
    /// raster has passed the bottom of the first frame after enabling.
    pub fn cycle_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        let frame = &self.engine.frame_complete;
        if frame.len() != FRAME_WIDTH * FRAME_HEIGHT {
            return None;
        }
        let mut rgb = Vec::with_capacity(frame.len() * 3);
        for &index in frame {
            let (r, g, b) = PALETTE[usize::from(index & 0x0F)];
            rgb.extend_from_slice(&[r, g, b]);
        }
        Some((FRAME_WIDTH as u32, FRAME_HEIGHT as u32, rgb))
    }

    pub fn cycle_engine_enabled(&self) -> bool {
        self.engine.enabled
    }

    /// BA as of the cycle last run: low while the chip needs the bus.
    pub fn ba_low(&self) -> bool {
        self.engine.ba
    }

    /// The cycle (from 1) of the line the chip is in.
    pub fn line_cycle(&self) -> u32 {
        self.frame_cycle % self.schedule().line_cycles + 1
    }

    /// The 40 character codes and colour nibbles of the current video matrix
    /// line, as filled by the c-accesses.
    pub fn line_matrix(&self) -> (&[u8], &[u8]) {
        (&self.engine.matrix, &self.engine.colors)
    }

    /// The byte each of the 40 columns' g-access fetched in the current line.
    pub fn line_graphics(&self) -> &[u8] {
        &self.engine.graphics
    }

    /// The three bytes sprite `n`'s s-accesses fetched in the current line.
    pub fn sprite_bytes(&self, n: usize) -> [u8; 3] {
        let e = &self.engine;
        [
            e.sprite_data[n * 3],
            e.sprite_data[n * 3 + 1],
            e.sprite_data[n * 3 + 2],
        ]
    }

    /// `(VC, VCBASE, RC, VMLI, display state)`.
    pub fn video_counters(&self) -> (u16, u16, u8, u8, bool) {
        let e = &self.engine;
        (e.vc, e.vcbase, e.rc, e.vmli, e.display)
    }

    /// Bit n set = sprite n's DMA is on / its display is on.
    pub fn sprite_dma_mask(&self) -> u8 {
        self.engine.sprite_dma
    }

    pub fn sprite_display_mask(&self) -> u8 {
        self.engine.sprite_display
    }

    /// MCBASE and MC of sprite `n`.
    pub fn sprite_counters(&self, n: usize) -> (u8, u8) {
        (self.engine.mcbase[n], self.engine.mc[n])
    }

    /// The bad-line condition for the cycle being run (Bauer 3.5): the line
    /// is in `$30-$F7`, its low three bits equal YSCROLL, and DEN was set
    /// somewhere in line `$30` of this frame.
    fn bad_line_now(&self, line: u32) -> bool {
        self.allow_bad_lines
            && (FIRST_DMA_LINE..=LAST_DMA_LINE).contains(&line)
            && (line & 7) == u32::from(self.registers[REG_CONTROL1] & 0x07)
    }

    /// Runs one clock cycle. See the module documentation; the host calls
    /// this once per CPU bus cycle (plus once per stalled cycle) and then
    /// reads [`Vic::ba_low`].
    pub fn cycle<M: VicMemory>(&mut self, mem: &M) -> CycleResult {
        debug_assert!(self.engine.enabled, "enable_cycle_engine first");
        let frame = self.cycles_per_frame();
        self.frame_cycle = (self.frame_cycle + 1) % frame;
        let line_cycles = self.schedule().line_cycles;
        let line = self.frame_cycle / line_cycles;
        let cyc = self.frame_cycle % line_cycles + 1;

        let mut result = CycleResult::default();

        if self.frame_cycle == 0 {
            self.light_pen_latched = false;
        }
        if cyc == 1 {
            result.entered_line = Some(line);
            // Every line starts with the c-accesses not yet begun.
            self.engine.char_dma = false;
            self.engine.char_dma_from = 0;
            if line == 0 {
                // VCBASE is cleared somewhere in the blanked top lines.
                self.engine.vcbase = 0;
                self.allow_bad_lines = false;
            }
        }
        // The raster interrupt: cycle 1 of the line (cycle 2 of line 0).
        if (line != 0 && cyc == 1) || (line == 0 && cyc == 2) {
            // Compare against the programmed line, as `tick` does.
            let compare = self.raster_compare_line();
            if line == compare {
                self.irq_status |= IRQ_RASTER;
                result.raster_irq = self.irq_enable() & IRQ_RASTER != 0;
            }
        }
        // The DEN latch: seen set anywhere in line $30 enables bad lines.
        if line == FIRST_DMA_LINE && self.registers[REG_CONTROL1] & DEN_BIT != 0 {
            self.allow_bad_lines = true;
        }

        // Pixels first: they show what earlier cycles fetched, and a CPU
        // write in this cycle takes effect from the next one.
        self.run_sequencer(cyc, line);

        let bad = self.bad_line_now(line);
        self.run_video_logic(mem, cyc, bad);
        self.run_sprite_logic(mem, cyc, line);
        self.finish_cycle(mem, cyc, line);

        self.engine.ba = self.compute_ba(cyc);
        result.ba_low = self.engine.ba;
        result
    }

    /// Display/idle state, the counters, and the c- and g-accesses.
    fn run_video_logic<M: VicMemory>(&mut self, mem: &M, cyc: u32, bad: bool) {
        // A bad line condition in cycles 12-54 puts BA low, starts the
        // c-accesses (no earlier than three cycles later, never before 15)
        // and turns the display state on.
        if bad && (BA_CHAR_FIRST..=C_ACCESS_LAST).contains(&cyc) && !self.engine.char_dma {
            self.engine.char_dma = true;
            self.engine.char_dma_from = (cyc + BA_WARNING as u32).max(C_ACCESS_FIRST);
        }
        if bad && (BA_CHAR_FIRST..=C_ACCESS_LAST).contains(&cyc) {
            self.engine.display = true;
        }

        if cyc == VC_LOAD_CYCLE {
            self.engine.vc = self.engine.vcbase;
            self.engine.vmli = 0;
            if bad {
                self.engine.rc = 0;
            }
        }

        let vm = self.video_matrix_base() as u16;

        // g-access (first phase of 16-55).
        if (G_ACCESS_FIRST..=G_ACCESS_LAST).contains(&cyc) {
            let ecm = self.registers[REG_CONTROL1] & ECM_BIT != 0;
            if self.engine.display {
                let column = usize::from(self.engine.vmli).min(CHAR_COLUMNS - 1);
                let addr = if (self.registers[REG_CONTROL1] | self.engine.control1_before) & BMM_BIT
                    != 0
                {
                    let a = self.bitmap_base() as u16
                        | ((self.engine.vc & 0x3FF) << 3)
                        | u16::from(self.engine.rc);
                    if ecm { a & !0x0600 } else { a }
                } else {
                    let code = u16::from(self.engine.matrix[column]);
                    let code = if ecm { code & 0x3F } else { code };
                    self.character_base() as u16 | (code << 3) | u16::from(self.engine.rc)
                };
                let g = mem.vic_read(addr & 0x3FFF);
                self.engine.graphics[column] = g;
                self.engine.cell_pending = Cell {
                    g,
                    m: self.engine.matrix[column],
                    c: self.engine.colors[column],
                };
                self.engine.vc = (self.engine.vc + 1) & 0x3FF;
                self.engine.vmli = self.engine.vmli.saturating_add(1);
            } else {
                let column = usize::from(self.engine.vmli).min(CHAR_COLUMNS - 1);
                let addr = if ecm { IDLE_ADDRESS_ECM } else { IDLE_ADDRESS };
                let g = mem.vic_read(addr);
                self.engine.graphics[column] = g;
                self.engine.cell_pending = Cell { g, m: 0, c: 0 };
            }
        }

        // c-access (second phase of 15-54 once started).
        if self.engine.char_dma && (C_ACCESS_FIRST..=C_ACCESS_LAST).contains(&cyc) {
            let column = usize::from(self.engine.vmli).min(CHAR_COLUMNS - 1);
            (self.engine.matrix[column], self.engine.colors[column]) =
                if cyc >= self.engine.char_dma_from {
                    (
                        mem.vic_read((vm | (self.engine.vc & 0x3FF)) & 0x3FFF),
                        mem.color_ram(self.engine.vc & 0x3FF) & 0x0F,
                    )
                } else {
                    (0xFF, mem.cpu_data() & 0x0F)
                };
        }

        if cyc == RC_CHECK_CYCLE {
            if self.engine.rc == 7 {
                self.engine.display = false;
                self.engine.vcbase = self.engine.vc;
            }
            if bad {
                self.engine.display = true;
            }
            if self.engine.display {
                self.engine.rc = (self.engine.rc + 1) & 7;
            }
        }
    }

    /// Sprite DMA state machine and the p-/s-accesses (Bauer 3.8.1).
    fn run_sprite_logic<M: VicMemory>(&mut self, mem: &M, cyc: u32, line: u32) {
        let enabled = self.registers[REG_SPRITE_ENABLE];
        let y_expand = self.registers[REG_SPRITE_Y_EXPAND];
        let line_low = (line & 0xFF) as u8;
        let schedule = self.schedule();

        // The flip flop reads as set for any sprite that is not Y-expanded.
        let ff = self.engine.expansion_ff | !y_expand;
        if cyc == MCBASE_ADVANCE_A {
            for (n, base) in self.engine.mcbase.iter_mut().enumerate().take(SPRITE_COUNT) {
                if ff & (1 << n) != 0 {
                    *base = base.wrapping_add(2) & 0x3F;
                }
            }
        }
        if cyc == MCBASE_ADVANCE_B {
            for n in 0..SPRITE_COUNT {
                if ff & (1 << n) != 0 {
                    self.engine.mcbase[n] = self.engine.mcbase[n].wrapping_add(1) & 0x3F;
                    if self.engine.mcbase[n] == 63 {
                        self.engine.sprite_dma &= !(1 << n);
                        self.engine.sprite_display &= !(1 << n);
                    }
                }
            }
        }
        if cyc == schedule.sprite_dma_check || cyc == schedule.sprite_dma_check + 1 {
            for n in 0..SPRITE_COUNT {
                let bit = 1u8 << n;
                if enabled & bit != 0
                    && self.registers[n * 2 + 1] == line_low
                    && self.engine.sprite_dma & bit == 0
                {
                    self.engine.sprite_dma |= bit;
                    self.engine.mcbase[n] = 0;
                    self.engine.expansion_ff |= bit;
                }
            }
        }
        if cyc == SPRITE_EXPANSION_TOGGLE {
            // The flip flop is held set for sprites that are not Y-expanded and toggles for those that are; a sprite that
            // has just started has it set, so its first row shows twice.
            self.engine.expansion_ff = (self.engine.expansion_ff ^ y_expand) | !y_expand;
        }
        if cyc == schedule.sprite_display_check {
            for n in 0..SPRITE_COUNT {
                let bit = 1u8 << n;
                self.engine.mc[n] = self.engine.mcbase[n];
                if self.engine.sprite_dma & bit != 0
                    && enabled & bit != 0
                    && self.registers[n * 2 + 1] == line_low
                {
                    self.engine.sprite_display |= bit;
                }
            }
        }

        let vm = self.video_matrix_base() as u16;
        for (n, &p) in schedule.sprite_p.iter().enumerate() {
            let next = p % schedule.line_cycles + 1;
            if cyc == p {
                // p-access: always done, DMA or not.
                self.engine.pointer[n] =
                    mem.vic_read((vm + SPRITE_POINTER_OFFSET as u16 + n as u16) & 0x3FFF);
                if self.engine.sprite_dma & (1 << n) != 0 {
                    self.sprite_fetch(mem, n, 0);
                }
            } else if cyc == next {
                let bit = 1u8 << n;
                if self.engine.sprite_dma & bit != 0 {
                    self.sprite_fetch(mem, n, 1);
                    self.sprite_fetch(mem, n, 2);
                }
                let e = &mut self.engine;
                if n < 3 {
                    // Sprites 0-2 show the new row from here on, or in the next line if they are being shown now.
                    let row = n * 3..n * 3 + 3;
                    e.line_sprite_display = e.line_sprite_display & !bit | e.sprite_display & bit;
                    e.carried_rows[row.clone()].copy_from_slice(&e.sprite_row[row.clone()]);
                    e.sprite_row[row.clone()].copy_from_slice(&e.sprite_data[row]);
                    if e.sprites_shifting & bit != 0 {
                        e.sprites_carried |= bit;
                    } else {
                        e.sprites_carried &= !bit;
                        e.sprite_shifters[n] = SpriteShifter::default();
                    }
                } else if e.sprite_dma & bit != 0 {
                    // Sprites 3-7 fetch in the line they are displayed in.
                    let base = n * 3;
                    let row: [u8; 3] = [
                        self.engine.sprite_data[base],
                        self.engine.sprite_data[base + 1],
                        self.engine.sprite_data[base + 2],
                    ];
                    self.engine.sprite_row[base..base + 3].copy_from_slice(&row);
                    // The fetch fills an empty register: the sprite can start again in this line.
                    if self.engine.sprite_shifters[n].shifted >= 24 {
                        self.engine.sprite_shifters[n] = SpriteShifter::default();
                        self.engine.sprites_shifting &= !(1 << n);
                    }
                }
            }
        }
    }

    /// One s-access: byte `slot` of sprite `n`'s row, then MC++.
    fn sprite_fetch<M: VicMemory>(&mut self, mem: &M, n: usize, slot: usize) {
        let addr = (u16::from(self.engine.pointer[n]) << 6) | u16::from(self.engine.mc[n] & 0x3F);
        self.engine.sprite_data[n * 3 + slot] = mem.vic_read(addr & 0x3FFF);
        self.engine.mc[n] = self.engine.mc[n].wrapping_add(1);
    }

    /// End-of-cycle housekeeping on the pixel side: outside the g-access
    /// window the chip does idle accesses, which is what shows when the side
    /// border is opened; at the end of a line the vertical border flip flop
    /// is checked against the line that is about to start; and when the last
    /// visible line is done the finished picture is published.
    fn finish_cycle<M: VicMemory>(&mut self, mem: &M, cyc: u32, line: u32) {
        if !(G_ACCESS_FIRST..=G_ACCESS_LAST).contains(&cyc) {
            let ecm = self.registers[REG_CONTROL1] & ECM_BIT != 0;
            let g = mem.vic_read(if ecm { IDLE_ADDRESS_ECM } else { IDLE_ADDRESS });
            self.engine.cell_pending = if cyc == G_ACCESS_FIRST - 1 && self.engine.display {
                // XSCROLL shows some of this one before column 0: empty, with the colors last fetched.
                Cell {
                    g: 0,
                    m: self.engine.matrix[CHAR_COLUMNS - 1],
                    c: self.engine.colors[CHAR_COLUMNS - 1],
                }
            } else {
                Cell { g, m: 0, c: 0 }
            };
        }
        let schedule = self.schedule();
        if cyc == schedule.line_cycles {
            let next = line + 1;
            let rsel = self.registers[REG_CONTROL1] & 0x08 != 0;
            let (top, bottom) = if rsel { (51, 251) } else { (55, 247) };
            // Nothing closes the border when the frame wraps: a bottom border that was opened leaves the next frame's top
            // open too, until a comparison with the bottom line succeeds (checked against VICE 3.10).
            if next == bottom {
                self.engine.border_vertical = true;
            }
            if next == top && self.registers[REG_CONTROL1] & DEN_BIT != 0 {
                self.engine.border_vertical = false;
            }
            // The picture's last line; an NTSC picture runs on into the first lines of the next frame, and the one or
            // two rows left over repeat the one above.
            let rows = FRAME_HEIGHT.min(schedule.lines as usize);
            if frame_row(schedule, line) == Some(rows - 1) {
                let e = &mut self.engine;
                if e.frame_building.len() == FRAME_WIDTH * FRAME_HEIGHT {
                    let last = (rows - 1) * FRAME_WIDTH;
                    for row in rows..FRAME_HEIGHT {
                        e.frame_building
                            .copy_within(last..last + FRAME_WIDTH, row * FRAME_WIDTH);
                    }
                    std::mem::swap(&mut e.frame_building, &mut e.frame_complete);
                }
            }
        }
    }

    /// The eight pixels of this cycle: graphics and sprites (`draw_pixels` adds the border).
    fn run_sequencer(&mut self, cyc: u32, line: u32) {
        self.draw_pixels();
        {
            let e = &mut self.engine;
            e.cell_cur = e.cell_pending;
            if e.border_vertical {
                // The vertical border turns the graphics off, not only their colours.
                e.cell_cur.g = 0;
            }
            if cyc == 1 {
                // Sprites 3-7 fetch their row in cycles 1-10; sprites 0-2 had theirs at the end of the previous line. A sprite
                // that started near the end of the line goes on.
                e.line_sprite_display = e.line_sprite_display & 7 | e.sprite_display & !7;
                e.sprites_carried = e.sprites_carried & 7 | e.sprites_shifting & !7;
                for (n, shifter) in e.sprite_shifters.iter_mut().enumerate().skip(3) {
                    if e.sprites_carried & (1 << n) == 0 {
                        *shifter = SpriteShifter::default();
                    }
                }
            }
            if e.frame_building.len() != FRAME_WIDTH * FRAME_HEIGHT {
                e.frame_building = vec![0; FRAME_WIDTH * FRAME_HEIGHT];
            }
        }
        // Cycle 14 starts at X = 0.
        let schedule = self.schedule();
        let x_start = if cyc < 14 {
            schedule.line_pixels - 8 * (14 - cyc)
        } else {
            (cyc - 14) * 8
        };
        let sprites = self.engine.line_sprite_display;
        let hidden = !(VISIBLE_FIRST_CYCLE..=VISIBLE_LAST_CYCLE).contains(&cyc);
        if hidden && sprites == 0 {
            return;
        }
        let mut pixels = Pixels {
            waiting: true,
            hidden,
            line,
            x: x_start,
            sprite_priority: self.registers[REG_SPRITE_PRIORITY],
            sprite_multicolor: self.registers[REG_SPRITE_MULTICOLOR_ENABLE],
            sprite_x_expand: self.registers[REG_SPRITE_X_EXPAND],
            ..Pixels::default()
        };
        if sprites != 0 {
            for n in (0..SPRITE_COUNT).filter(|n| sprites & (1 << n) != 0) {
                let msb = u32::from((self.registers[REG_SPRITE_X_MSB] >> n) & 1);
                let sprite_x = u32::from(self.registers[n * 2]) | (msb << 8);
                // Sprites 0-2 do not start while their data is fetched.
                let fetching = n < 3 && cyc == schedule.sprite_p[n] + 1;
                if (x_start..x_start + 8).contains(&sprite_x) && !fetching {
                    pixels.sprite_starts[(sprite_x - x_start) as usize] |= 1 << n;
                }
            }
        }
        if hidden {
            self.engine.pixels = pixels;
            return;
        }

        let ctl1 = self.registers[REG_CONTROL1];
        let ctl2 = self.registers[REG_CONTROL2];
        self.engine.control1_before = self.engine.pixels.control1;
        // The last column still takes the XSCROLL of the column before it.
        let xscroll = 7 & if cyc == LAST_COLUMN_CYCLE {
            self.engine.pixels.control2
        } else {
            ctl2
        };

        pixels.row = frame_row(schedule, line);
        pixels.column = (cyc - VISIBLE_FIRST_CYCLE) as usize * 8;
        pixels.control1 = ctl1;
        pixels.control2 = ctl2;
        pixels
            .colors
            .copy_from_slice(&self.registers[REG_BORDER_COLOR..REG_BORDER_COLOR + COLOR_REGISTERS]);

        let e = &mut self.engine;
        pixels.cell_before = e.cell_shift;
        pixels.shifted_before = e.shifted;
        pixels.cell = e.cell_cur;
        pixels.xscroll = xscroll;
        e.cell_shift = e.cell_cur;
        e.shifted = 8 - xscroll;
        self.engine.pixels = pixels;
    }

    /// Draws the pixels of the cycle before this one, now that its CPU write is done. A save state calls this too: the
    /// waiting pixels are not part of it, but the border flip flops they may change are.
    pub fn draw_pixels(&mut self) {
        if !std::mem::take(&mut self.engine.pixels.waiting) {
            return;
        }
        let p = self.engine.pixels;
        if p.hidden {
            if self.engine.sprites_shifting != 0 || p.sprite_starts != [0; 8] {
                for i in 0..8 {
                    if let Some(sprite) = self.shift_sprites(&p, i) {
                        self.collide(sprite.opaque, false);
                    }
                }
            }
            return;
        }
        if self.is_quiet(&p) {
            self.draw_quiet_pixels(&p);
            return;
        }
        let (now1, now2) = (self.registers[REG_CONTROL1], self.registers[REG_CONTROL2]);
        let mut colors = p.colors;
        let (mut control1, mut control2) = (p.control1, p.control2);
        let rsel = p.control1 & 0x08 != 0;
        let (top, bottom) = if rsel { (51, 251) } else { (55, 247) };
        for i in 0..8 {
            match i {
                1 => colors.copy_from_slice(
                    &self.registers[REG_BORDER_COLOR..REG_BORDER_COLOR + COLOR_REGISTERS],
                ),
                4 => (control1, control2) = (control1 | now1, now2),
                6 => control1 = now1,
                _ => {}
            }
            let sprite = self.shift_sprites(&p, i);
            let (cell, bit) = p.graphics(i);
            // The shift register's output: two bits every other pixel in multicolor, else one bit.
            if bit == 0 {
                self.engine.pair_shown = false;
            }
            let second_half = self.engine.pair_shown;
            let mcm = match i {
                0..=5 => p.control2 & MCM_BIT != 0,
                6 => p.control2 & MCM_BIT != 0 && (now2 & MCM_BIT != 0 || second_half),
                _ => now2 & MCM_BIT != 0,
            };
            let multicolor = mcm && (control1 & BMM_BIT != 0 || cell.c & 8 != 0);
            let bits = cell.g.checked_shl(bit.into()).unwrap_or(0) >> 6;
            if !multicolor {
                self.engine.pair = bits & 2;
            } else if !second_half {
                self.engine.pair = bits;
            }
            // The pairs go on being counted under a hires cell; with MCM off they stand still, so multicolor starts by
            // repeating a pixel.
            self.engine.pair_shown = !mcm || !second_half;
            // Border unit (Bauer 3.9, items 1, 4, 5, 6).
            let csel = if i == 0 { p.control2 } else { now2 } & 0x08 != 0;
            let (left, right) = if csel { (24, 344) } else { (31, 335) };
            let x = p.x + i as u32;
            if x == right {
                self.engine.border_main = true;
            }
            if x == left {
                if p.line == bottom {
                    self.engine.border_vertical = true;
                } else if p.line == top && p.control1 & DEN_BIT != 0 {
                    self.engine.border_vertical = false;
                }
                if !self.engine.border_vertical {
                    self.engine.border_main = false;
                }
            }
            let (graphics, foreground) = graphics_pixel(control1, control2, cell, self.engine.pair);
            if let Some(sprite) = &sprite {
                self.collide(sprite.opaque, foreground);
            }
            let Some(row) = p.row else {
                continue;
            };
            // the background colour's register is the second of the colour registers
            let (graphics, foreground) = if self.hides(0) {
                (Color::Register(1), false)
            } else {
                (graphics, foreground)
            };
            let color = if self.engine.border_main && !self.hides(2) {
                Color::Register(0)
            } else {
                match sprite {
                    Some(sprite) if !(sprite.behind && foreground || self.hides(1)) => sprite.color,
                    _ => graphics,
                }
            };
            let column = p.column + i;
            if column < FRAME_WIDTH {
                self.engine.frame_building[row * FRAME_WIDTH + column] = match color {
                    Color::Fixed(c) => c,
                    Color::Register(r) => colors[usize::from(r)] & 0x0F,
                };
            }
        }
    }

    /// Whether the cycle `p` wrote no register that its pixels depend on and the side border does not change in it.
    fn is_quiet(&self, p: &Pixels) -> bool {
        #[cfg(test)]
        if self.engine.no_quiet_pixels {
            return false;
        }
        let r = &self.registers;
        // `draw_quiet_pixels` knows nothing of hidden layers.
        #[cfg(feature = "debug")]
        if self.hidden_layers != 0 {
            return false;
        }
        // The groups of eight pixels that hold a border comparison: 24 and 31, 335, 344.
        !matches!(p.x, 24 | 328 | 344)
            && r[REG_CONTROL1] == p.control1
            && r[REG_CONTROL2] == p.control2
            && r[REG_BORDER_COLOR..REG_BORDER_COLOR + COLOR_REGISTERS] == p.colors
            && (self.engine.line_sprite_display == 0
                || (r[REG_SPRITE_PRIORITY] == p.sprite_priority
                    && r[REG_SPRITE_X_EXPAND] == p.sprite_x_expand
                    && r[REG_SPRITE_MULTICOLOR_ENABLE] == p.sprite_multicolor))
    }

    /// `draw_pixels` for a cycle in which nothing changes (`is_quiet`), as most are: the same pixels, with the display mode
    /// and the colours worked out once.
    fn draw_quiet_pixels(&mut self, p: &Pixels) {
        let palette = |color| match color {
            Color::Fixed(c) => c,
            Color::Register(r) => p.colors[usize::from(r)] & 0x0F,
        };
        let border = self.engine.border_main;
        let sprites = self.engine.sprites_shifting != 0 || p.sprite_starts != [0; 8];
        // Sprites collide with the graphics under the border too.
        let hidden = border && !sprites;
        let mut out = [p.colors[0] & 0x0F; 8];
        let mut foreground = [false; 8];
        let mcm = p.control2 & MCM_BIT != 0;
        let xscroll = usize::from(p.xscroll);
        for (cell, from, to, first_bit) in [
            (p.cell_before, 0, xscroll, u32::from(p.shifted_before)),
            (p.cell, xscroll, 8, 0),
        ] {
            if from == to {
                continue;
            }
            let data = cell.g.checked_shl(first_bit).unwrap_or(0);
            let show = |pair| {
                let (color, foreground) = graphics_pixel(p.control1, p.control2, cell, pair);
                (palette(color), foreground)
            };
            if !mcm {
                self.engine.pair = (data << (to - from - 1)) >> 6 & 2;
                self.engine.pair_shown = true;
                if !hidden {
                    let colors = [show(0), show(2)];
                    for (n, i) in (from..to).enumerate() {
                        (out[i], foreground[i]) = colors[usize::from((data << n) >> 7)];
                    }
                }
                continue;
            }
            let multicolor = p.control1 & BMM_BIT != 0 || cell.c & 8 != 0;
            let colors = if hidden {
                [(0, false); 4]
            } else {
                [show(0), show(1), show(2), show(3)]
            };
            if first_bit == 0 {
                self.engine.pair_shown = false;
            }
            for (n, i) in (from..to).enumerate() {
                let bits = (data << n) >> 6;
                if !multicolor {
                    self.engine.pair = bits & 2;
                } else if !self.engine.pair_shown {
                    self.engine.pair = bits;
                }
                self.engine.pair_shown = !self.engine.pair_shown;
                if !hidden {
                    (out[i], foreground[i]) = colors[usize::from(self.engine.pair)];
                }
            }
        }
        if sprites {
            for i in 0..8 {
                if let Some(sprite) = self.shift_sprites(p, i) {
                    self.collide(sprite.opaque, foreground[i]);
                    if !(sprite.behind && foreground[i]) {
                        out[i] = palette(sprite.color);
                    }
                }
            }
        }
        if border {
            out = [p.colors[0] & 0x0F; 8];
        }
        if let Some(row) = p.row {
            let width = FRAME_WIDTH.saturating_sub(p.column).min(8);
            let start = row * FRAME_WIDTH + p.column;
            self.engine.frame_building[start..start + width].copy_from_slice(&out[..width]);
        }
    }

    /// Records what the sprites in `opaque` hit in one pixel: each other, and the graphics if those are `foreground`. A register
    /// raises its interrupt when it stops being zero.
    fn collide(&mut self, opaque: u8, foreground: bool) {
        if opaque.count_ones() >= 2 {
            if self.collision_sprite_sprite == 0 {
                self.irq_status |= IRQ_SPRITE_SPRITE;
            }
            self.collision_sprite_sprite |= opaque;
        }
        if foreground {
            if self.collision_sprite_background == 0 {
                self.irq_status |= IRQ_SPRITE_BACKGROUND;
            }
            self.collision_sprite_background |= opaque;
        }
    }

    /// Moves the sprites' shift registers on by one pixel, the `i`th of `p`.
    fn shift_sprites(&mut self, p: &Pixels, i: usize) -> Option<SpritePixel> {
        self.engine.sprites_shifting |= p.sprite_starts[i];
        let mut shifting = self.engine.sprites_shifting;
        if shifting == 0 {
            return None;
        }
        let register = |r: usize| Color::Register((r - REG_BORDER_COLOR) as u8);
        let pick =
            |from: usize, before: u8, r: usize| if i >= from { self.registers[r] } else { before };
        let priority = pick(6, p.sprite_priority, REG_SPRITE_PRIORITY);
        let x_expand = pick(6, p.sprite_x_expand, REG_SPRITE_X_EXPAND);
        let multicolor = pick(7, p.sprite_multicolor, REG_SPRITE_MULTICOLOR_ENABLE);
        let mut top: Option<SpritePixel> = None;
        while shifting != 0 {
            let n = shifting.trailing_zeros() as usize;
            let bit = 1u8 << n;
            shifting &= !bit;
            let shifter = &mut self.engine.sprite_shifters[n];
            if !shifter.hold {
                if shifter.shifted == SPRITE_SHIFTS {
                    self.engine.sprites_shifting &= !bit;
                    if self.engine.sprites_carried & bit != 0 {
                        self.engine.sprites_carried &= !bit;
                        *shifter = SpriteShifter::default();
                    }
                    continue;
                }
                let row = if n < 3 && self.engine.sprites_carried & bit != 0 {
                    &self.engine.carried_rows[n * 3..n * 3 + 3]
                } else {
                    &self.engine.sprite_row[n * 3..n * 3 + 3]
                };
                let data = u32::from_be_bytes([row[0], row[1], row[2], 0]) << shifter.shifted;
                shifter.shifted += 1;
                if multicolor & bit == 0 {
                    // Multicolor starts by repeating a one-bit pixel.
                    shifter.pair = (data >> 30) as u8 & 2;
                    shifter.pair_shown = true;
                } else {
                    if !shifter.pair_shown {
                        shifter.pair = (data >> 30) as u8;
                    }
                    shifter.pair_shown = !shifter.pair_shown;
                }
            }
            shifter.hold = x_expand & bit != 0 && !shifter.hold;
            let color = match shifter.pair {
                0 => continue,
                1 => register(REG_SPRITE_MULTICOLOR0),
                2 => register(REG_SPRITE_COLOR_BASE + n),
                _ => register(REG_SPRITE_MULTICOLOR1),
            };
            top.get_or_insert(SpritePixel {
                color,
                behind: priority & bit != 0,
                opaque: 0,
            })
            .opaque |= bit;
        }
        top
    }

    /// BA for the cycle just run: low from the cycle a bad line is seen
    /// (12 earliest) through cycle 54, and for every DMA-active sprite from
    /// three cycles before its first s-access through the cycle after its p
    /// cycle.
    fn compute_ba(&self, cyc: u32) -> bool {
        if self.engine.char_dma && (BA_CHAR_FIRST..=C_ACCESS_LAST).contains(&cyc) {
            return true;
        }
        let schedule = self.schedule();
        let here = cyc as i32;
        (0..SPRITE_COUNT).any(|n| {
            if self.engine.sprite_dma & (1 << n) == 0 {
                return false;
            }
            let p = schedule.sprite_p[n] as i32;
            let (from, to) = (p - BA_WARNING, p + 1);
            let line = schedule.line_cycles as i32;
            [here - line, here, here + line]
                .iter()
                .any(|c| (from..=to).contains(c))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE_CYCLES: u32 = PAL.line_cycles;

    /// 16K of RAM plus 1000 colour nibbles.
    struct Mem {
        ram: Vec<u8>,
        color: Vec<u8>,
    }

    impl Mem {
        fn new() -> Self {
            Self {
                ram: vec![0; 0x4000],
                color: vec![0; 1000],
            }
        }
    }

    impl VicMemory for Mem {
        fn vic_read(&self, addr: u16) -> u8 {
            self.ram[addr as usize & 0x3FFF]
        }
        fn color_ram(&self, index: u16) -> u8 {
            self.color[index as usize]
        }
        fn cpu_data(&self) -> u8 {
            0xEA
        }
    }

    fn started() -> Vic {
        let mut vic = Vic::new();
        vic.enable_cycle_engine();
        vic
    }

    /// Runs cycles until the chip stands at `cycle` of `line` (the cycle
    /// has just been executed).
    fn run_to(vic: &mut Vic, mem: &Mem, line: u32, cycle: u32) {
        let target = line * LINE_CYCLES + cycle - 1;
        let frame = vic.cycles_per_frame();
        let mut guard = 0;
        loop {
            vic.cycle(mem);
            if vic.frame_cycle == target {
                return;
            }
            guard += 1;
            assert!(guard < 2 * frame, "never reached line {line} cycle {cycle}");
        }
    }

    /// The cycles (1-63) of the current line, from the one just run, in
    /// which BA is low, collected over one whole line.
    fn ba_profile(vic: &mut Vic, mem: &Mem) -> Vec<u32> {
        let mut low = Vec::new();
        for _ in 0..LINE_CYCLES {
            vic.cycle(mem);
            if vic.ba_low() {
                low.push(vic.line_cycle());
            }
        }
        low
    }

    #[test]
    fn the_engine_walks_the_raster_cycle_by_cycle_and_wraps_the_frame() {
        let mem = Mem::new();
        let mut vic = started();
        vic.cycle(&mem);
        assert_eq!((vic.raster_line(), vic.line_cycle()), (0, 1));
        run_to(&mut vic, &mem, 5, 1);
        assert_eq!((vic.raster_line(), vic.line_cycle()), (5, 1));
        assert_eq!(vic.read(0x12), 5);
        run_to(&mut vic, &mem, 311, 63);
        vic.cycle(&mem);
        assert_eq!((vic.raster_line(), vic.line_cycle()), (0, 1));
    }

    #[test]
    fn an_ntsc_frame_has_263_lines_of_65_cycles_and_publishes_a_picture() {
        let mem = Mem::new();
        let mut vic = Vic::new();
        vic.set_ntsc(true);
        vic.enable_cycle_engine();
        vic.write(0x20, 2);
        let mut lines = Vec::new();
        for i in 0..2 * 263 * 65 {
            if let Some(line) = vic.cycle(&mem).entered_line {
                assert_eq!(i % 65, 0);
                lines.push(line);
            }
        }
        assert_eq!(lines, (0..263).chain(0..263).collect::<Vec<u32>>());
        let frame = &vic.engine.frame_complete;
        assert_eq!(frame.len(), FRAME_WIDTH * FRAME_HEIGHT);
        assert!(
            frame.iter().all(|&p| p == 2),
            "all border, down to the last row"
        );
    }

    #[test]
    fn a_raster_irq_latches_in_cycle_one_of_the_compare_line() {
        let mem = Mem::new();
        let mut vic = started();
        vic.write(0x12, 100);
        vic.write(0x1A, 1);
        run_to(&mut vic, &mem, 99, 63);
        let r = vic.cycle(&mem);
        assert!(r.raster_irq);
        assert_eq!(r.entered_line, Some(100));
        assert_eq!(vic.read(0x19) & 1, 1);
        // Not again on the following cycles.
        assert!(!vic.cycle(&mem).raster_irq);
    }

    fn without_den_no_line_is_a_bad_line_and_ba_stays_high() {
        let mem = Mem::new();
        let mut vic = started();
        vic.write(0x11, 0x0B); // DEN off, YSCROLL 3
        run_to(&mut vic, &mem, 0x32, 63); // the next line, $33, would be bad
        assert!(ba_profile(&mut vic, &mem).is_empty());
    }

    fn a_bad_line_holds_ba_low_for_cycles_12_to_54_and_fetches_the_matrix() {
        let mut mem = Mem::new();
        // Video matrix at $0400 (default $D018 = 0 -> base 0; set it).
        let mut vic = started();
        vic.write(0x18, 0x10); // matrix $0400, chargen base 0
        for i in 0..40 {
            mem.ram[0x0400 + i] = 0x41 + i as u8;
            mem.color[i] = 0x10 | (i as u8 & 0x0F); // high nibble ignored
        }
        vic.write(0x11, 0x1B); // DEN on, YSCROLL 3
        // Line $33 is the first bad line (low three bits 3).
        run_to(&mut vic, &mem, 0x32, 63);
        let low = ba_profile(&mut vic, &mem);
        assert_eq!(low, (12..=54).collect::<Vec<u32>>());
        let (codes, colors) = vic.line_matrix();
        for i in 0..40 {
            assert_eq!(codes[i], 0x41 + i as u8, "column {i}");
            assert_eq!(colors[i], i as u8 & 0x0F, "colour {i}");
        }
    }

    #[test]
    fn the_g_accesses_fetch_glyph_rows_from_the_character_generator() {
        let mut mem = Mem::new();
        let mut vic = started();
        vic.write(0x18, 0x1A); // matrix $0400, chargen $2800
        mem.ram[0x0400] = 2;
        mem.ram[0x0401] = 3;
        // glyph 2 row 0, glyph 3 row 0 (bad line has RC = 0)
        mem.ram[0x2800 + 2 * 8] = 0xA5;
        mem.ram[0x2800 + 3 * 8] = 0x5A;
        vic.write(0x11, 0x1B);
        run_to(&mut vic, &mem, 0x32, 63);
        ba_profile(&mut vic, &mem);
        let g = vic.line_graphics();
        assert_eq!((g[0], g[1]), (0xA5, 0x5A));
    }

    #[test]
    fn counters_follow_the_display_state_rules_over_eight_lines() {
        let mem = Mem::new();
        let mut vic = started();
        vic.write(0x11, 0x1B);
        run_to(&mut vic, &mem, 0x33, 14);
        // Cycle 14 of the bad line: VC loaded, RC cleared.
        assert_eq!(vic.video_counters(), (0, 0, 0, 0, true));
        run_to(&mut vic, &mem, 0x33, 58);
        // After 40 g-accesses VC = 40; RC was incremented at cycle 58.
        let (vc, vcbase, rc, vmli, display) = vic.video_counters();
        assert_eq!((vc, vcbase, rc, vmli, display), (40, 0, 1, 40, true));
        // Eight lines in, RC is 7 at cycle 58: idle state, VCBASE takes VC
        // (and RC, no longer counting, stays at 7 until the next bad line).
        run_to(&mut vic, &mem, 0x3A, 58);
        let (vc, vcbase, rc, _, display) = vic.video_counters();
        assert_eq!((vc, vcbase, rc, display), (40, 40, 7, false));
        // The next bad line fetches the *next* row of the matrix.
        run_to(&mut vic, &mem, 0x3B, 15);
        let (vc, vcbase, _, _, display) = vic.video_counters();
        assert_eq!((vcbase, display), (40, true));
        assert_eq!(vc, 40, "VC restarts at VCBASE");
    }

    fn changing_yscroll_before_cycle_12_cancels_a_bad_line() {
        let mem = Mem::new();
        let mut vic = started();
        vic.write(0x11, 0x1B);
        // Line $33 would be bad; move YSCROLL away in cycle 11.
        run_to(&mut vic, &mem, 0x33, 11);
        vic.write(0x11, 0x1C);
        let mut low = Vec::new();
        for _ in 0..(LINE_CYCLES - 11) {
            vic.cycle(&mem);
            if vic.ba_low() {
                low.push(vic.line_cycle());
            }
        }
        assert!(low.is_empty(), "no bad line, no BA: {low:?}");
        assert!(!vic.video_counters().4, "the video logic stays idle");
    }

    fn making_the_next_line_bad_again_is_fld_the_row_does_not_advance() {
        let mut mem = Mem::new();
        let mut vic = started();
        vic.write(0x18, 0x10);
        mem.ram[0x0400] = 0x11;
        vic.write(0x11, 0x1B);
        run_to(&mut vic, &mem, 0x32, 63);
        ba_profile(&mut vic, &mem); // line $33: the real bad line
        assert_eq!(vic.video_counters().2, 1, "RC counted on to 1");

        // Line $34 is not bad (YSCROLL 3) -- but set YSCROLL to 4 in cycle
        // 11 and it is: the matrix is fetched again and RC restarts.
        run_to(&mut vic, &mem, 0x34, 11);
        vic.write(0x11, 0x1C);
        let mut low = Vec::new();
        for _ in 0..(LINE_CYCLES - 11) {
            vic.cycle(&mem);
            if vic.ba_low() {
                low.push(vic.line_cycle());
            }
        }
        assert_eq!(low, (12..=54).collect::<Vec<u32>>());
        let (vc, vcbase, rc, _, display) = vic.video_counters();
        assert_eq!((vc, vcbase, rc, display), (40, 0, 1, true));
    }

    fn a_bad_line_seen_late_starts_the_c_accesses_three_cycles_after_ba_low() {
        let mut mem = Mem::new();
        let mut vic = started();
        vic.write(0x18, 0x10);
        for i in 0..40 {
            mem.ram[0x0400 + i] = 0x80 + i as u8;
        }
        // DEN on in line $30, but YSCROLL is wrong until cycle 29 of line $33.
        vic.write(0x11, 0x18);
        run_to(&mut vic, &mem, 0x33, 28);
        vic.write(0x11, 0x1B);
        let mut low = Vec::new();
        for _ in 0..(LINE_CYCLES - 28) {
            vic.cycle(&mem);
            if vic.ba_low() {
                low.push(vic.line_cycle());
            }
        }
        assert_eq!(low, (29..=54).collect::<Vec<u32>>());
    }

    #[test]
    fn a_line_that_turns_bad_late_reads_three_columns_from_the_cpus_bus() {
        let mut mem = Mem::new();
        let mut vic = started();
        vic.write(0x18, 0x10);
        mem.ram[0x0400..0x0428].fill(0x20);
        mem.color[..40].fill(1);
        vic.write(0x11, 0x18);
        run_to(&mut vic, &mem, 0x33, 28);
        vic.write(0x11, 0x1B);
        run_to(&mut vic, &mem, 0x33, 63);
        let (matrix, colors) = vic.line_matrix();
        let late: Vec<usize> = (0..40).filter(|&i| matrix[i] == 0xFF).collect();
        assert_eq!(late.len(), 3, "{matrix:02x?}");
        assert!(late.iter().all(|&i| colors[i] == 0xEA & 0x0F));
    }

    #[test]
    fn collisions_show_in_the_cycle_the_pixels_are_drawn() {
        let mut mem = Mem::new();
        let mut vic = started();
        sprite_setup(&mut mem, &mut vic, 0, 100, 0x20);
        sprite_setup(&mut mem, &mut vic, 1, 100, 0x20);
        mem.ram[0x800..0x840].fill(0xFF);
        vic.write(0x15, 3);
        for register in [0x00, 0x02] {
            vic.write(register, 200);
        }
        // X = 200 is drawn in cycle 39 and shown when the next one starts.
        run_to(&mut vic, &mem, 101, 39);
        assert_eq!(vic.read(0x1E), 0);
        run_to(&mut vic, &mem, 101, 40);
        assert_eq!(vic.read(0x1E), 3);
        assert_eq!(vic.read(0x19) & 6, 4, "the sprite-sprite interrupt only");
    }

    /// Merged (every check kept): `without_den_no_line_is_a_bad_line_and_ba_stays_high`, `a_bad_line_holds_ba_low_for_cycles_12_to_54_and_fetches_the_matrix`, `a_bad_line_seen_late_starts_the_c_accesses_three_cycles_after_ba_low`.
    #[test]
    fn bad_line_ba_windows() {
        without_den_no_line_is_a_bad_line_and_ba_stays_high();
        a_bad_line_holds_ba_low_for_cycles_12_to_54_and_fetches_the_matrix();
        a_bad_line_seen_late_starts_the_c_accesses_three_cycles_after_ba_low();
    }

    // ---- sprites ----

    fn sprite_setup(mem: &mut Mem, vic: &mut Vic, n: usize, y: u8, pointer: u8) {
        vic.write(0x15, vic.read(0x15) | (1 << n));
        vic.write(n as u8 * 2 + 1, y);
        mem.ram[0x03F8 + n] = pointer;
        let base = pointer as usize * 64;
        for i in 0..63 {
            mem.ram[base + i] = (n as u8) << 5 | (i as u8 & 0x1F);
        }
    }

    fn a_lone_sprite_holds_ba_low_for_five_cycles_and_fetches_its_row() {
        let mut mem = Mem::new();
        let mut vic = started();
        vic.write(0x18, 0x00); // matrix at 0 so pointers sit at $03F8
        sprite_setup(&mut mem, &mut vic, 0, 100, 0x10);
        // DMA starts in cycle 55 of line 100 ...
        run_to(&mut vic, &mem, 100, 54);
        assert!(!vic.ba_low());
        let mut low = Vec::new();
        for _ in 0..(LINE_CYCLES - 54) {
            vic.cycle(&mem);
            if vic.ba_low() {
                low.push(vic.line_cycle());
            }
        }
        assert_eq!(low, vec![55, 56, 57, 58, 59]);
        assert_eq!(vic.sprite_dma_mask(), 1);
        assert_eq!(vic.sprite_bytes(0), [0x00, 0x01, 0x02]);
        // ... and display is switched on in cycle 58.
        assert_eq!(vic.sprite_display_mask(), 1);
        assert_eq!(vic.sprite_counters(0).1, 3);
    }

    fn consecutive_sprites_share_one_continuous_ba_window() {
        let mut mem = Mem::new();
        let mut vic = started();
        for n in 0..3 {
            sprite_setup(&mut mem, &mut vic, n, 80, 0x10 + n as u8);
        }
        run_to(&mut vic, &mem, 80, 54);
        let mut low = Vec::new();
        for _ in 0..(LINE_CYCLES - 54) {
            vic.cycle(&mem);
            if vic.ba_low() {
                low.push(vic.line_cycle());
            }
        }
        // Three sprites: 3 warning cycles + 3 x 2 = 9 cycles, 55..=63.
        assert_eq!(low, (55..=63).collect::<Vec<u32>>());
    }

    fn sprite_three_spans_the_end_and_the_start_of_the_line() {
        let mut mem = Mem::new();
        let mut vic = started();
        sprite_setup(&mut mem, &mut vic, 3, 60, 0x20);
        run_to(&mut vic, &mem, 60, 60);
        let mut low = Vec::new();
        for _ in 0..5 {
            vic.cycle(&mem);
            if vic.ba_low() {
                low.push((vic.raster_line(), vic.line_cycle()));
            }
        }
        // BA low in 61-63 of line 60 and 1-2 of line 61.
        assert_eq!(low, vec![(60, 61), (60, 62), (60, 63), (61, 1), (61, 2)]);
        assert_eq!(vic.sprite_bytes(3)[0], 3 << 5);
    }
    /// Merged (every check kept): `a_lone_sprite_holds_ba_low_for_five_cycles_and_fetches_its_row`, `consecutive_sprites_share_one_continuous_ba_window`, `sprite_three_spans_the_end_and_the_start_of_the_line`.
    #[test]
    fn sprite_ba_windows() {
        a_lone_sprite_holds_ba_low_for_five_cycles_and_fetches_its_row();
        consecutive_sprites_share_one_continuous_ba_window();
        sprite_three_spans_the_end_and_the_start_of_the_line();
    }

    fn a_sprite_advances_three_bytes_per_line_and_stops_after_21_rows() {
        let mut mem = Mem::new();
        let mut vic = started();
        sprite_setup(&mut mem, &mut vic, 0, 40, 0x10);
        for row in 0..21u32 {
            // DMA starts in line 40 and fetches row 0 there.
            run_to(&mut vic, &mem, 40 + row, 63);
            let bytes = vic.sprite_bytes(0);
            // Row r holds data bytes 3r..3r+2 of the 63-byte block.
            let expect = |i: u32| (i & 0x1F) as u8;
            assert_eq!(
                bytes,
                [expect(row * 3), expect(row * 3 + 1), expect(row * 3 + 2)],
                "row {row}"
            );
        }
        // Row 20 was fetched in line 60; MCBASE reaches 63 in cycle 16 of
        // line 61 and DMA and display go off.
        run_to(&mut vic, &mem, 61, 15);
        assert_eq!(vic.sprite_dma_mask(), 1);
        run_to(&mut vic, &mem, 61, 16);
        assert_eq!(vic.sprite_dma_mask(), 0);
        assert_eq!(vic.sprite_display_mask(), 0);
    }

    fn y_expansion_repeats_each_sprite_row_for_two_lines() {
        let mut mem = Mem::new();
        let mut vic = started();
        sprite_setup(&mut mem, &mut vic, 0, 40, 0x10);
        vic.write(0x17, 1);
        // Row 0 is fetched in line 40 (DMA start resets the flip flop), is
        // not advanced past in line 41, and row 1 follows in line 42.
        let mut rows = Vec::new();
        for line in 40..44 {
            run_to(&mut vic, &mem, line, 63);
            rows.push(vic.sprite_bytes(0));
        }
        assert_eq!(rows[0], rows[1], "doubled row");
        assert_ne!(rows[1], rows[2], "then the next row");
        assert_eq!(rows[2], rows[3], "doubled again");
        assert_eq!(rows[2], [3, 4, 5]);
    }
    /// Merged (every check kept): `a_sprite_advances_three_bytes_per_line_and_stops_after_21_rows`, `y_expansion_repeats_each_sprite_row_for_two_lines`.
    #[test]
    fn sprite_rows() {
        a_sprite_advances_three_bytes_per_line_and_stops_after_21_rows();
        y_expansion_repeats_each_sprite_row_for_two_lines();
    }

    fn clearing_mxye_before_the_mcbase_update_crunches_the_sprite() {
        // Without the write: rows repeat, as in the test above.
        let mut mem = Mem::new();
        let mut vic = started();
        sprite_setup(&mut mem, &mut vic, 0, 40, 0x10);
        vic.write(0x17, 1);
        run_to(&mut vic, &mem, 40, 63);
        let first = vic.sprite_bytes(0);
        run_to(&mut vic, &mem, 41, 63);
        assert_eq!(vic.sprite_bytes(0), first, "line 41 repeats row 0");

        // With MxYE cleared before cycle 15 of line 41 and set again before
        // cycle 55, the flip flop is forced set: MCBASE moves on a row early,
        // so line 41 already shows row 1 -- one row of the sprite is lost.
        let mut vic = started();
        sprite_setup(&mut mem, &mut vic, 0, 40, 0x10);
        vic.write(0x17, 1);
        run_to(&mut vic, &mem, 41, 10);
        vic.write(0x17, 0);
        run_to(&mut vic, &mem, 41, 30);
        vic.write(0x17, 1);
        run_to(&mut vic, &mem, 41, 63);
        assert_eq!(vic.sprite_bytes(0), [3, 4, 5], "crunched: row 1 in line 41");
        // The flip flop toggles back at cycle 55, so row 1 is then repeated.
        run_to(&mut vic, &mem, 42, 63);
        assert_eq!(vic.sprite_bytes(0), [3, 4, 5]);
    }

    fn mcbase_is_a_six_bit_counter_so_a_misaligned_sprite_does_not_stop_at_63() {
        let mut mem = Mem::new();
        let mut vic = started();
        sprite_setup(&mut mem, &mut vic, 0, 40, 0x10);
        // Clear MxYE between cycle 15 and 16 of line 41: only the "+1" half
        // of the update happens, MCBASE is 1 and no longer a multiple of 3.
        vic.write(0x17, 1);
        run_to(&mut vic, &mem, 40, 63);
        run_to(&mut vic, &mem, 41, 15);
        vic.write(0x17, 0);
        run_to(&mut vic, &mem, 41, 17);
        vic.write(0x17, 1);
        // MCBASE never hits 63 exactly now; DMA keeps running past the
        // normal 21 lines instead of stopping.
        run_to(&mut vic, &mem, 70, 63);
        assert_eq!(
            vic.sprite_dma_mask(),
            1,
            "still fetching long after line 61"
        );
    }
    /// Merged (every check kept): `clearing_mxye_before_the_mcbase_update_crunches_the_sprite`, `mcbase_is_a_six_bit_counter_so_a_misaligned_sprite_does_not_stop_at_63`.
    #[test]
    fn sprite_crunch() {
        clearing_mxye_before_the_mcbase_update_crunches_the_sprite();
        mcbase_is_a_six_bit_counter_so_a_misaligned_sprite_does_not_stop_at_63();
    }

    #[test]
    fn the_pointer_is_fetched_even_for_a_sprite_that_is_off() {
        let mut mem = Mem::new();
        let mut vic = started();
        mem.ram[0x03F8 + 5] = 0x77;
        run_to(&mut vic, &mem, 20, 20);
        assert_eq!(vic.engine.pointer[5], 0x77);
        assert!(!vic.ba_low());
    }

    // ---- the pixel side ----

    /// A tiny deterministic generator for test data.
    fn noise(seed: u32, len: usize) -> Vec<u8> {
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 11) as u8
            })
            .collect()
    }

    /// Runs the engine until `frames` complete pictures exist, calling `hook`
    /// after every cycle with the line and cycle that were just run.
    fn run_frames(vic: &mut Vic, mem: &Mem, frames: u32, hook: &mut dyn FnMut(&mut Vic, u32, u32)) {
        for _ in 0..frames * 312 * LINE_CYCLES {
            vic.cycle(mem);
            let (line, cyc) = (vic.raster_line(), vic.line_cycle());
            hook(vic, line, cyc);
        }
    }

    fn no_hook(_: &mut Vic, _: u32, _: u32) {}

    /// The 320x200 window of the engine's picture.
    fn window(vic: &Vic) -> Vec<u8> {
        let (w, _, rgb) = vic.cycle_frame().expect("a complete frame");
        let mut out = Vec::new();
        for row in 32..232 {
            let start = (row * w as usize + 32) * 3;
            out.extend_from_slice(&rgb[start..start + 320 * 3]);
        }
        out
    }

    /// RGB of the frame pixel at raster `line` and frame column `col`.
    fn pixel(vic: &Vic, line: u32, col: usize) -> (u8, u8, u8) {
        let (w, _, rgb) = vic.cycle_frame().unwrap();
        let at = ((line - FRAME_FIRST_LINE) as usize * w as usize + col) * 3;
        (rgb[at], rgb[at + 1], rgb[at + 2])
    }

    /// A display with random screen, colour and glyph/bitmap data.
    fn random_screen(ctl1: u8, ctl2: u8, d018: u8) -> (Vic, Mem) {
        let mut mem = Mem::new();
        let mut vic = started();
        vic.set_chargen_shadow(false);
        mem.ram[0x0400..0x0800].copy_from_slice(&noise(1, 0x400));
        mem.ram[0x2000..0x4000].copy_from_slice(&noise(2, 0x2000));
        // The byte idle accesses read: zero shows the background colour.
        mem.ram[0x3FFF] = 0;
        mem.color
            .copy_from_slice(&noise(3, 1000).iter().map(|b| b & 0x0F).collect::<Vec<_>>());
        vic.write(0x18, d018);
        vic.write(0x16, ctl2);
        vic.write(0x11, ctl1);
        vic.write(0x20, 14);
        vic.write(0x21, 6);
        vic.write(0x22, 1);
        vic.write(0x23, 5);
        vic.write(0x24, 8);
        (vic, mem)
    }

    fn static_window(vic: &Vic, mem: &Mem) -> Vec<u8> {
        let (w, h, rgb) = vic.render(&mem.ram, &[], &mem.color);
        assert_eq!((w, h), (320, 200));
        rgb
    }

    #[test]
    fn every_display_mode_matches_the_static_renderer_pixel_for_pixel() {
        // (name, $D011, $D016, $D018)
        let modes = [
            ("text", 0x1B, 0x08, 0x1A),
            ("multicolor text", 0x1B, 0x18, 0x1A),
            ("extended colour", 0x5B, 0x08, 0x1A),
            ("bitmap", 0x3B, 0x08, 0x18),
            ("multicolor bitmap", 0x3B, 0x18, 0x18),
        ];
        for (name, ctl1, ctl2, d018) in modes {
            let (mut vic, mem) = random_screen(ctl1, ctl2, d018);
            run_frames(&mut vic, &mem, 2, &mut no_hook);
            let expected = static_window(&vic, &mem);
            let got = window(&vic);
            let bad = expected
                .chunks(3)
                .zip(got.chunks(3))
                .position(|(a, b)| a != b);
            assert_eq!(bad, None, "{name}: first differing pixel (row-major index)");
        }
    }

    /// The palette indices of columns `from..from + N` of one line, with registers written at the end of the given cycles.
    fn line_with_writes<const N: usize>(
        setup: &[(u8, u8)],
        mem: &Mem,
        writes: &[(u32, u8, u8)],
        from: usize,
    ) -> [u8; N] {
        const LINE: u32 = 100;
        let mut vic = started();
        for &(reg, value) in setup {
            vic.write(reg, value);
        }
        run_frames(&mut vic, mem, 2, &mut |vic, line, cycle| {
            if line == LINE {
                for &(_, reg, value) in writes.iter().filter(|w| w.0 == cycle) {
                    vic.write(reg, value);
                }
            }
        });
        let row = (LINE - FRAME_FIRST_LINE) as usize * FRAME_WIDTH;
        std::array::from_fn(|i| vic.engine.frame_complete[row + from + i])
    }

    // Column 32 is the window's first pixel, drawn in cycle 17. The positions are VICE's (x64sc, 6569).
    #[test]
    fn a_register_write_changes_the_pixels_of_its_own_cycle() {
        let mut mem = Mem::new();
        mem.ram[0x3FFF] = 0;
        // Background colour, written in cycle 20 (columns 56-63): from pixel 1.
        let setup = [(0x11, 0x1B), (0x16, 0x08), (0x18, 0x1A), (0x21, 6)];
        let got = line_with_writes::<8>(&setup, &mem, &[(20, 0x21, 2), (30, 0x21, 6)], 56);
        assert_eq!(got, [6, 2, 2, 2, 2, 2, 2, 2]);
        // ECM is set from pixel 4 and cleared from pixel 6: matrix byte $40 selects $D022.
        mem.ram[0x0400..0x0800].fill(0x40);
        let setup = [
            (0x11, 0x1B),
            (0x16, 0x08),
            (0x18, 0x1A),
            (0x21, 6),
            (0x22, 5),
        ];
        let got = line_with_writes::<16>(&setup, &mem, &[(20, 0x11, 0x5B), (21, 0x11, 0x1B)], 56);
        assert_eq!(got, [6, 6, 6, 6, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6, 6]);
        // BMM set over one-bit text with MCM on: the pairs were counted all along, so whole ones follow from pixel 4.
        mem.ram[0x0400..0x0800].fill(0x21);
        mem.ram[0x2908..0x2910].fill(0b0000_0110);
        let setup = [(0x11, 0x1B), (0x16, 0x18), (0x18, 0x1A), (0x21, 6)];
        let got = line_with_writes::<8>(&setup, &mem, &[(20, 0x11, 0x3B), (60, 0x11, 0x1B)], 56);
        assert_eq!(got, [6, 6, 6, 6, 2, 2, 1, 1]);
        mem.ram[0x2908..0x2910].fill(0);
        // CSEL at the right edge: the 38-column border starts at column 343, pixel 7 of cycle 55.
        let setup = [
            (0x11, 0x1B),
            (0x16, 0x08),
            (0x18, 0x1A),
            (0x20, 14),
            (0x21, 6),
        ];
        let got = line_with_writes::<4>(&setup, &mem, &[(55, 0x16, 0), (60, 0x16, 8)], 341);
        assert_eq!(got, [6, 6, 14, 14]);
    }

    // The same for a sprite, solid black screen behind it: its 24 bits are $1B $1B $1B.
    #[test]
    fn a_sprite_register_write_changes_the_sprite_while_it_is_drawn() {
        let mut mem = Mem::new();
        mem.ram[0x3FFF] = 0;
        mem.ram[0x07F8] = 0x20;
        mem.ram[0x0800..0x0800 + 63].fill(0x1B);
        let setup = |x: u8| {
            [
                (0x11, 0x1B),
                (0x16, 0x08),
                (0x18, 0x1A),
                (0x21, 6),
                (0x15, 1),
                (0x00, x),
                (0x01, 90),
                (0x25, 1),
                (0x26, 2),
                (0x27, 7),
            ]
        };
        // It starts at column 56, the first pixel of cycle 20. X expansion counts from pixel 6.
        let got = line_with_writes::<12>(&setup(48), &mem, &[(20, 0x1D, 1), (40, 0x1D, 0)], 56);
        assert_eq!(got, [6, 6, 6, 7, 7, 6, 7, 7, 7, 7, 6, 6]);
        // Multicolor counts from pixel 7, which repeats the one before it.
        let got = line_with_writes::<12>(&setup(48), &mem, &[(20, 0x1C, 1), (40, 0x1C, 0)], 56);
        assert_eq!(got, [6, 6, 6, 7, 7, 6, 7, 7, 6, 6, 1, 1]);
        // A pair that begins at the last bit ends one pixel after the sprite.
        let got = line_with_writes::<4>(&setup(47), &mem, &[(21, 0x1C, 1), (40, 0x1C, 0)], 77);
        assert_eq!(got, [1, 7, 7, 6]);
        // Moved to the right once it is drawn, it does not show again in this line.
        let got = line_with_writes::<8>(&setup(48), &mem, &[(24, 0x00, 120), (40, 0x00, 48)], 128);
        assert_eq!(got, [6; 8]);
    }

    /// Two chips take the same random register writes; one draws every cycle pixel by pixel. About half the lines have writes.
    #[test]
    fn quiet_cycles_draw_the_same_pixels_as_the_general_path() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 24) as u32
        };
        let mut mem = Mem::new();
        mem.ram.iter_mut().for_each(|b| *b = random() as u8);
        let mut quiet = started();
        let mut general = started();
        general.engine.no_quiet_pixels = true;
        const WRITTEN: [u8; 24] = [
            0x11, 0x11, 0x16, 0x16, 0x16, 0x18, 0x15, 0x15, 0x17, 0x1B, 0x1C, 0x1D, 0x20, 0x21,
            0x22, 0x23, 0x24, 0x25, 0x27, 0x2E, 0x10, 0x00, 0x01, 0x03,
        ];
        let mut quiet_cycles = 0u32;
        let mut busy = false;
        for cycle in 0..60 * 312 * 63u32 {
            if cycle % 63 == 0 {
                busy = random() & 1 != 0;
            }
            if cycle % (312 * 63) == 0 {
                // Another scene: sprites over the picture, some of them starting left of it.
                for n in 0..8u8 {
                    quiet.write(n * 2, random() as u8);
                    quiet.write(n * 2 + 1, (50 + random() % 180) as u8);
                }
                for reg in 0..16u8 {
                    general.write(reg, quiet.registers[usize::from(reg)]);
                }
                for (reg, value) in [(0x11, 0x18 | random() as u8 & 0x67), (0x15, random() as u8)] {
                    quiet.write(reg, value);
                    general.write(reg, value);
                }
            }
            quiet.cycle(&mem);
            general.cycle(&mem);
            if busy && random() % 9 == 0 {
                let reg = WRITTEN[random() as usize % WRITTEN.len()];
                let value = random() as u8 | if reg == 0x11 { 0x10 } else { 0 };
                quiet.write(reg, value);
                general.write(reg, value);
            }
            if quiet.engine.pixels.waiting && !quiet.engine.pixels.hidden {
                quiet_cycles += u32::from(quiet.is_quiet(&quiet.engine.pixels));
            }
            let state = |vic: &Vic| {
                let e = &vic.engine;
                (
                    (e.pair, e.pair_shown, e.border_main, e.border_vertical),
                    (e.sprites_shifting, e.ba),
                )
            };
            assert_eq!(state(&quiet), state(&general), "cycle {cycle}");
            if cycle % (312 * 63) == 312 * 63 - 1 {
                assert!(
                    quiet.engine.frame_building == general.engine.frame_building
                        && quiet.engine.frame_complete == general.engine.frame_complete,
                    "frame {}",
                    cycle / (312 * 63)
                );
            }
        }
        assert!(quiet_cycles > 200_000, "only {quiet_cycles} quiet cycles");
    }

    /// The Y-expansion flip flop toggles in cycle 56, so a bit that is back by the end of cycle 55 counts.
    #[test]
    fn y_expansion_is_decided_in_cycle_56_of_a_sprites_first_line() {
        for (back, doubled) in [(55, true), (56, false)] {
            let mut mem = Mem::new();
            let mut vic = started();
            sprite_setup(&mut mem, &mut vic, 0, 40, 0x10);
            vic.write(0x17, 1);
            run_to(&mut vic, &mem, 40, 51);
            vic.write(0x17, 0);
            run_to(&mut vic, &mem, 40, back);
            vic.write(0x17, 1);
            run_to(&mut vic, &mem, 40, 63);
            let first = vic.sprite_bytes(0);
            run_to(&mut vic, &mem, 41, 63);
            assert_eq!(first == vic.sprite_bytes(0), doubled, "set in cycle {back}");
        }
    }

    #[test]
    fn moving_a_sprite_after_it_is_drawn_shows_it_a_second_time_multiplexing() {
        let (mut vic, mut mem) = random_screen(0x1B, 0x08, 0x1A);
        // Solid sprite 0: pointer in the matrix's last bytes, 63 bytes of $FF.
        mem.ram[0x07F8] = 0x20;
        mem.ram[0x0800..0x0800 + 63].fill(0xFF);
        // Blank the screen so the sprite stands out against the background.
        mem.ram[0x0400..0x0800 - 0x18].fill(0x20);
        mem.ram[0x2800 + 0x20 * 8..0x2800 + 0x21 * 8].fill(0);
        vic.write(0x15, 1);
        vic.write(0x00, 100);
        vic.write(0x01, 80);
        vic.write(0x27, 7);
        let mut hook = |v: &mut Vic, line: u32, cyc: u32| {
            // After the first appearance (lines 81-101) has been drawn, point
            // the same sprite further down.
            if line == 110 && cyc == 20 {
                v.write(0x01, 140);
            }
            // Restore for the next frame.
            if line == 200 && cyc == 20 {
                v.write(0x01, 80);
            }
        };
        run_frames(&mut vic, &mem, 2, &mut hook);
        let yellow = PALETTE[7];
        let lit = |line: u32| pixel(&vic, line, 100 + 8) == yellow;
        assert!(
            !lit(80) && lit(81) && lit(101) && !lit(102),
            "first appearance 81-101"
        );
        assert!(!lit(120), "gone in between");
        assert!(
            !lit(140) && lit(141) && lit(161) && !lit(162),
            "second appearance 141-161"
        );
    }

    #[test]
    fn xscroll_shifts_the_picture_right_and_the_idle_cell_fills_the_gap() {
        let (mut plain, mem) = random_screen(0x1B, 0x08, 0x1A);
        run_frames(&mut plain, &mem, 2, &mut no_hook);
        let (mut scrolled, mem2) = random_screen(0x1B, 0x08 | 3, 0x1A);
        run_frames(&mut scrolled, &mem2, 2, &mut no_hook);
        let (a, b) = (window(&plain), window(&scrolled));
        let px = |w: &[u8], row: usize, x: usize| {
            let i = (row * 320 + x) * 3;
            [w[i], w[i + 1], w[i + 2]]
        };
        let bg = [PALETTE[6].0, PALETTE[6].1, PALETTE[6].2];
        for row in [0usize, 7, 90, 199] {
            // Three pixels in, the scrolled picture is the plain one shifted.
            for x in 3..320 {
                assert_eq!(px(&b, row, x), px(&a, row, x - 3), "row {row} x {x}");
            }
            // The first three show the idle cell ($3FFF reads 0: background).
            for x in 0..3 {
                assert_eq!(px(&b, row, x), bg, "row {row} x {x}");
            }
        }
    }

    fn the_border_surrounds_the_window_in_the_border_colour() {
        let (mut vic, mem) = random_screen(0x1B, 0x08, 0x1A);
        run_frames(&mut vic, &mem, 2, &mut no_hook);
        let (w, h, rgb) = vic.cycle_frame().unwrap();
        assert_eq!((w, h), (384, 264));
        let border = PALETTE[14];
        let at = |row: usize, col: usize| {
            let i = (row * w as usize + col) * 3;
            (rgb[i], rgb[i + 1], rgb[i + 2])
        };
        for (row, col) in [
            (0, 0),
            (31, 200),
            (232, 5),
            (263, 383),
            (100, 31),
            (100, 352),
        ] {
            assert_eq!(at(row, col), border, "row {row} col {col}");
        }
        assert_ne!(at(100, 32), border, "the first window column is not border");
    }

    #[test]
    fn sprites_match_the_static_renderer_including_priority_and_expansion() {
        let (mut vic, mut mem) = random_screen(0x1B, 0x08, 0x1A);
        // Pointers sit in the video matrix's last eight bytes.
        for n in 0..4usize {
            mem.ram[0x07F8 + n] = 0x20 + n as u8;
            let at = (0x20 + n) * 64;
            mem.ram[at..at + 64].copy_from_slice(&noise(10 + n as u32, 64));
        }
        vic.write(0x15, 0x0F);
        for (n, (x, y)) in [(100u8, 80u8), (110, 84), (140, 100), (200, 120)]
            .into_iter()
            .enumerate()
        {
            vic.write(n as u8 * 2, x);
            vic.write(n as u8 * 2 + 1, y);
            vic.write(0x27 + n as u8, 2 + n as u8);
        }
        vic.write(0x25, 3);
        vic.write(0x26, 7);
        vic.write(0x1C, 0b0100); // sprite 2 multicolor
        vic.write(0x1D, 0b1000); // sprite 3 wide
        vic.write(0x17, 0b1000); // and tall
        vic.write(0x1B, 0b0010); // sprite 1 behind the background
        run_frames(&mut vic, &mem, 2, &mut no_hook);
        let expected = static_window(&vic, &mem);
        let got = window(&vic);
        let bad = expected
            .chunks(3)
            .zip(got.chunks(3))
            .position(|(a, b)| a != b);
        assert_eq!(
            bad,
            None,
            "first differing pixel (row-major index) -> row {:?}",
            bad.map(|i| i / 320)
        );
    }

    fn opening_the_side_border_shows_the_idle_pattern_on_that_line_only() {
        let (mut vic, mem) = random_screen(0x1B, 0x08, 0x1A);
        // Idle accesses read $3FFF; 0 shows the background colour (6).
        let mut hook = |v: &mut Vic, line: u32, cyc: u32| {
            if line == 100 && cyc == 56 {
                v.write(0x16, 0x00); // 38 columns: the right compare is x = 335
            }
            if line == 100 && cyc == 59 {
                v.write(0x16, 0x08);
            }
        };
        run_frames(&mut vic, &mem, 2, &mut hook);
        let border = PALETTE[14];
        // x = 344..375 are columns 352..383.
        assert_ne!(pixel(&vic, 100, 360), border, "line 100: border opened");
        assert_eq!(pixel(&vic, 99, 360), border, "line 99: closed");
        assert_eq!(pixel(&vic, 101, 360), border, "line 101: closed");
        // The opened area shows the idle byte at $3FFF: all zero -> background.
        assert_eq!(pixel(&vic, 100, 360), PALETTE[6]);
    }

    fn switching_to_24_rows_after_line_247_opens_the_bottom_border() {
        let (mut vic, mem) = random_screen(0x1B, 0x08, 0x1A);
        let mut hook = |v: &mut Vic, line: u32, cyc: u32| {
            // Line 247 itself would still catch the bottom compare at the left
            // edge (cycle 17), so the write goes in the line after.
            if line == 248 && cyc == 10 {
                v.write(0x11, 0x13); // RSEL off: bottom compare becomes 247
            }
            if line == 255 && cyc == 10 {
                v.write(0x11, 0x1B); // RSEL back on before the next frame
            }
        };
        run_frames(&mut vic, &mem, 2, &mut hook);
        let border = PALETTE[14];
        // Line 247 is the last text line before the trick; 251-254 lie in the
        // lower border normally but now show the idle pattern (background).
        for line in 251..=254 {
            assert_eq!(pixel(&vic, line, 200), PALETTE[6], "line {line} open");
            assert_eq!(pixel(&vic, line, 10), border, "side border stays");
        }
        // Only a comparison closes the border, so the top of the next frame is open as well.
        assert_eq!(pixel(&vic, 40, 200), PALETTE[6], "line 40 open");
        assert_eq!(pixel(&vic, 40, 10), border, "side border stays");
    }

    fn without_the_trick_the_lower_border_is_closed() {
        let (mut vic, mem) = random_screen(0x1B, 0x08, 0x1A);
        run_frames(&mut vic, &mem, 2, &mut no_hook);
        for line in 251..=254 {
            assert_eq!(pixel(&vic, line, 200), PALETTE[14], "line {line}");
        }
    }
    /// Merged (every check kept): `the_border_surrounds_the_window_in_the_border_colour`, `opening_the_side_border_shows_the_idle_pattern_on_that_line_only`, `switching_to_24_rows_after_line_247_opens_the_bottom_border`, `without_the_trick_the_lower_border_is_closed`.
    #[test]
    fn border_cases() {
        the_border_surrounds_the_window_in_the_border_colour();
        opening_the_side_border_shows_the_idle_pattern_on_that_line_only();
        switching_to_24_rows_after_line_247_opens_the_bottom_border();
        without_the_trick_the_lower_border_is_closed();
    }

    fn fld_repeats_the_first_scanline_of_the_character_row() {
        // Eight distinct glyph scanlines for character 1; every cell shows it.
        let mut mem = Mem::new();
        let mut vic = started();
        vic.set_chargen_shadow(false);
        vic.write(0x18, 0x1A);
        for i in 0..1000 {
            mem.ram[0x0400 + i] = 1;
        }
        for r in 0..8u8 {
            mem.ram[0x2800 + 8 + r as usize] = 1 << r; // scanline r: one bit set
        }
        vic.write(0x11, 0x1B);
        vic.write(0x16, 0x08);
        vic.write(0x20, 14);
        vic.write(0x21, 6);
        // Colour RAM 1 (white ink); the bit position tells the scanline.
        mem.color.iter_mut().for_each(|c| *c = 1);
        // Lines $34-$36: make the line bad by pointing YSCROLL at it before
        // cycle 12 -- the row is fetched again and RC restarts from 0.
        let mut hook = |v: &mut Vic, line: u32, cyc: u32| {
            if cyc == 10 && (0x34..=0x36).contains(&line) {
                v.write(0x11, 0x18 | (line as u8 & 7));
            }
            if cyc == 10 && line == 0x37 {
                v.write(0x11, 0x18 | 3); // back to normal: next bad line is $3B
            }
        };
        run_frames(&mut vic, &mem, 2, &mut hook);
        let white = PALETTE[1];
        // Which glyph bit is lit in the first cell of a line: pixel (7-r).
        let scanline = |line: u32| {
            (0..8)
                .find(|&bit| pixel(&vic, line, 32 + bit) == white)
                .unwrap()
        };
        // Lines $33-$36 all show scanline 0 (bit 0 -> pixel 7); then 1, 2, ...
        for line in 0x33..=0x36 {
            assert_eq!(scanline(line), 7, "line {line:#x}");
        }
        assert_eq!(scanline(0x37), 6);
        assert_eq!(scanline(0x38), 5);
    }
    /// Merged (every check kept): `changing_yscroll_before_cycle_12_cancels_a_bad_line`, `making_the_next_line_bad_again_is_fld_the_row_does_not_advance`, `fld_repeats_the_first_scanline_of_the_character_row`.
    #[test]
    fn fld_and_yscroll() {
        changing_yscroll_before_cycle_12_cancels_a_bad_line();
        making_the_next_line_bad_again_is_fld_the_row_does_not_advance();
        fld_repeats_the_first_scanline_of_the_character_row();
    }
}
