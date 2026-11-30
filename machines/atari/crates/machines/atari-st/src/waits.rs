//! Wait states of the bus cycles (`accurate` mode). Every rule here is an observation of Hatari 2.6.1 made with the
//! timing probes (`docs/hardware-facts.md`, "Timing (Phase 3)"), not a datasheet fact.

use crate::bus::{Region, StBus};
use crate::io::{self, Decode, Device};
use mc68000::Size;

/// A RAM cycle starts on a multiple of 4 clocks: the MMU and the Shifter share the RAM in 4-clock slots, so a cycle that
/// would start between two of them waits for the next (probe P02: every instruction of a program in RAM takes a multiple of 4
/// clocks). [O] Only RAM: Hatari 2.6.1 runs EmuTOS's ROM and reaches the I/O registers with no such wait (its
/// `cpu_video_cycles` trace of the boot, 2026-11-30: `bra.w` 10 clocks, `cmp.b #n,$FF8001` 16, a write to the MFP 4 more than
/// the data sheet's; the delay loop `subq.l`/`bpl` in ROM 18 clocks a turn, and EmuTOS's calibration of it counts the same 167
/// timer D interrupts as Hatari's only so). With these our boot follows Hatari's instruction by instruction, within 60 clocks over
/// 35 frames.
pub(crate) fn align4(t: u64) -> u32 {
    ((4 - (t & 3)) & 3) as u32
}

/// Extra clocks of a cycle to the MFP, the YM2149 or an ACIA: they sit on the slow bus (probe P02, variants 13, 16, 17:
/// an access to them costs 4 clocks more than one to RAM).
pub(crate) const PERIPHERAL_EXTRA: u32 = 4;

/// [O] Clocks a bus cycle that ends in a bus error takes beyond its 4: Hatari 2.6.1 takes 68 clocks for EmuTOS's `tst.w $FFFF8006`
/// (no register there on an ST) and 64 for `tst.b (a0)` at `$FFFF8A3C` (no Blitter), the next instruction included as here;
/// 6 to 8 give the same, 8 is two bus cycles (the GLUE's time-out, [H?]).
pub(crate) const BUS_ERROR_EXTRA: u32 = 8;

/// The 68000's E clock is a tenth of the CPU clock; the acknowledge of an autovectored interrupt waits for it.
pub(crate) const E_PERIOD: u64 = 10;

/// Clocks the acknowledge of an interrupt takes beyond the 4 of the cycle itself, once it has found the E clock (probe
/// P02: the mean number of loop runs a line fits Hatari's to 0.01 with this value).
pub(crate) const IACK_EXTRA: u32 = 8;

/// Clocks an ACIA access takes beyond the E clock edge it waits for. [O] P18: values 6 to 8 fit Hatari's loop lengths for five
/// alignments of the access (an ACIA read in a counted loop takes 50 clocks, 60 with one NOP more); 8, the same as the
/// interrupt acknowledge's, the other access that waits for the E clock.
pub(crate) const ACIA_EXTRA: u32 = 8;

/// [O] The E clock runs freely from power-on: its edges fall `E_OFFSET` clocks before each multiple of 10. A frame of 160 256
/// clocks is no multiple of 10, so its phase against the picture moves on each frame; Hatari 2.6.1 starts it at another
/// phase each run (its dumps of P02 fall into five classes over 30 runs), and with this offset each of our P02 and P18
/// numbers lies within Hatari's range. Before 2026-11-29 the phase restarted at every frame (6 clocks past its start).
pub(crate) const E_OFFSET: u64 = 2;

/// Clocks between the end of a frame (the line-0 HBL) and the VBL request: the GLUE raises the VBL a little into the
/// first line, so the HBL of the line boundary is served first and an HBL counted from the VBL numbers the lines as
/// Hatari does (probes P02 and P04: with no delay HBL number n came one line early).
pub(crate) const VBL_DELAY: u64 = 64;

/// [O] The same on the monochrome monitor: probe P14 (the line interrupts counted between two VBLs on the 224-clock lines)
/// lies within Hatari's range over 30 runs from 82 to 84 clocks, with the free-running E clock.
pub(crate) const MONO_VBL_DELAY: u64 = 84;

/// Clocks a 16-byte floppy DMA burst holds the CPU off the bus: 8 words at 4 clocks. [O] Hatari 2.6.1, probe P16: a counted
/// loop loses 1060 clocks in a frame in which the DMA moved 528 bytes (33 bursts), 32 clocks a burst.
pub(crate) const DMA_BURST_STALL: u64 = 32;

/// The clocks into a line at which the Shifter starts fetching the picture: a fit to probe P04 (Hatari's range over 30
/// runs), with the free-running E clock (56 before it).
pub(crate) const WINDOW_START: u64 = 60;

/// The clock of a line at which the first pixel of the picture is on the screen. A palette write at clock `c` reaches the
/// pixel `c - PIXEL_START`. [O] Hatari 2.6.1, probe P07 (scenarios S12, S13, S21): in each of the five E-clock phases the
/// strips start and end on the pixels of one of Hatari's runs; fitted on its own, apart from the fetch window.
pub(crate) const PIXEL_START: i32 = 79;

/// The Shifter fetches one word of the picture every 4 clocks inside its window (160 bytes a line in the colour
/// resolutions).
pub(crate) const CLOCKS_PER_WORD: u64 = 4;
pub(crate) const WORDS_PER_LINE: u64 = 80;
/// The monochrome monitor's line: its fetch starts at this clock ([O] P15, fitted) and holds 40 words.
pub(crate) const MONO_WINDOW_START: u64 = 8;
pub(crate) const MONO_WORDS_PER_LINE: u64 = 40;

impl StBus {
    /// The video address counter at the current time: the address of the next word the Shifter reads. Before the first
    /// line of the picture it holds the frame's base address, inside a line it moves one word every 4 clocks from the
    /// start of the fetch window, after the last line it holds the end of the picture.
    pub(crate) fn video_counter(&self) -> u32 {
        self.video_counter_unadjusted()
            .wrapping_add(self.shifter.counter_adjust() as u32)
            & 0xFF_FFFF
    }

    /// A byte written to the video counter (STE): the counter takes it now and runs on from there until the frame loads it
    /// from the base. [O] P27: the high byte keeps six bits, the low byte's bit 0 reads 0.
    pub(crate) fn write_video_counter(&mut self, addr: u32, value: u8) {
        let now = self.video_counter();
        let shift = 8 * ((0xFF_8209 - addr) / 2);
        let mut new = (now & !(0xFF << shift)) | (u32::from(value) << shift);
        new &= 0x3F_FFFE;
        let run = self.video_counter_unadjusted();
        let adjust = (new.wrapping_sub(run) & 0xFF_FFFF) as i32;
        self.shifter.set_counter_adjust(adjust);
    }

    fn video_counter_unadjusted(&self) -> u32 {
        let base = self.shifter.video_base();
        let fetch = self.shifter.fetch();
        let line = self.line as u16;
        if !fetch.fetching(line) {
            if fetch.missed_picture_line(line, self.geometry.lines == 313) {
                let into = self.now.saturating_sub(self.shifter.line_start());
                let words =
                    (into.saturating_sub(WINDOW_START) / CLOCKS_PER_WORD).min(WORDS_PER_LINE);
                return base.wrapping_add(2 * words as u32);
            }
            // Before the picture: the base; after it: past its last line.
            return base.wrapping_add(self.shifter.bytes_before(u16::MAX));
        }
        let mono = self.monitor == st_shifter::Monitor::Mono;
        let flags = self.shifter.current_flags();
        let (left, right) = st_shifter::Fetch::split(flags);
        let (early_start, early_end) = if mono {
            (false, false)
        } else {
            st_shifter::Fetch::edges(flags)
        };
        let line_start = self.shifter.line_start();
        let into = self.now.saturating_sub(line_start);
        // A left border opened starts the fetch 52 clocks sooner, a right border runs it 88 clocks longer.
        let start = if mono {
            MONO_WINDOW_START
        } else {
            WINDOW_START
        } - if left { 52 } else { 0 }
            - if early_start { 4 } else { 0 };
        let line_words = if mono {
            MONO_WORDS_PER_LINE
        } else {
            WORDS_PER_LINE
        };
        let words = (into.saturating_sub(start) / CLOCKS_PER_WORD).min(
            line_words
                + if left { 13 } else { 0 }
                + if right { 22 } else { 0 }
                + u64::from(early_start)
                - u64::from(early_end),
        );
        base.wrapping_add(self.shifter.bytes_before(line) + 2 * words as u32)
    }

    /// The clocks a bus cycle that would start now at `addr` waits first (`write`: the CPU writes).
    pub(crate) fn wait_clocks(&self, addr: u32, size: Size, write: bool) -> u32 {
        let t = self.now;
        match self.region(addr) {
            Region::Io => match io::decode_for(self.chipset, addr & 0xFF_FFFF, size) {
                Decode::Device(Device::Mfp | Device::Psg) => PERIPHERAL_EXTRA,
                Decode::Device(Device::Acia) => self.e_clock_wait(t) + ACIA_EXTRA,
                // [O] P18: the FDC/sector count data register (`$FF8604`) and a write of the mode register (`$FF8606`)
                // take the extra 4 clocks; the status read, the address counter and the other registers do not.
                Decode::Device(Device::Dma)
                    if (addr & 0xFF) == 0x04 || (write && (addr & 0xFF) == 0x06) =>
                {
                    PERIPHERAL_EXTRA
                }
                _ => 0,
            },
            Region::Rom(_) => 0,
            _ => align4(t),
        }
    }

    /// Where clock `t` falls in the E clock's period (0 on an edge): the E clock runs freely, its edges `E_OFFSET` clocks
    /// before each multiple of 10 since power-on.
    fn e_phase_at(&self, t: u64) -> u64 {
        (t + E_OFFSET) % E_PERIOD
    }

    /// The clocks from `t` to the next edge of the E clock (0 when `t` is on one).
    fn e_clock_wait(&self, t: u64) -> u32 {
        let phase = self.e_phase_at(t);
        ((E_PERIOD - phase) % E_PERIOD) as u32
    }

    /// The clocks the interrupt acknowledge that would start now waits: for the next E clock edge, then `IACK_EXTRA`.
    pub(crate) fn iack_wait_clocks(&self) -> u32 {
        let phase = self.e_phase_at(self.now);
        ((E_PERIOD - phase) % E_PERIOD) as u32 + IACK_EXTRA
    }
}
