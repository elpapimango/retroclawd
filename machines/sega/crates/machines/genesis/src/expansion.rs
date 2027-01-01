//! Hardware that hangs on the cartridge port and takes over part of the 68000's address space: the Mega-CD and the 32X. The bus
//! offers every access it claims (`$000000-$3FFFFF` and `$A12000-$A120FF` unless it says otherwise) to it first (when one is
//! attached); an access it does not answer stops the machine with the usual report. The 32X sits between the console and the
//! cartridge, so the accesses carry the cartridge.

use crate::cart::Cart;
use m68k::Size;
use std::any::Any;

pub trait Expansion: Send {
    /// Whether the expansion answers (or stops on) this 24-bit address.
    fn claims(&self, addr: u32) -> bool {
        addr < 0x40_0000 || (0xA1_2000..=0xA1_20FF).contains(&addr)
    }

    /// A read at master clock `now`. `None`: no fact covers it.
    fn read(&mut self, addr: u32, size: Size, cart: &mut Cart, now: u64) -> Option<u32>;

    /// A write at master clock `now`. `false`: no fact covers it.
    fn write(&mut self, addr: u32, size: Size, value: u32, cart: &mut Cart, now: u64) -> bool;

    /// Master clocks the last access held the 68000 longer than a bus cycle.
    fn take_wait(&mut self) -> u64 {
        0
    }

    /// Whether the Z80's window onto the 68000's bus reaches the expansion.
    fn answers_z80(&self) -> bool {
        false
    }

    /// A word a VDP DMA reads from the expansion's part of the map. `None`: not readable by DMA.
    fn dma_read_word(&mut self, addr: u32, cart: &Cart) -> Option<u16>;

    /// A byte as the debugger sees it: no side effects.
    fn peek(&self, addr: u32, cart: &Cart) -> u8;

    /// Runs the expansion's own processors up to master clock `now`. It may stay behind while nobody can tell.
    fn advance(&mut self, now: u64, cart: &mut Cart);

    /// Runs them all the way to `now`.
    fn sync(&mut self, now: u64, cart: &mut Cart) {
        self.advance(now, cart);
    }

    /// The console's reset.
    fn reset(&mut self) {}

    /// Whether the expansion puts a picture of its own into the console's (`compose`).
    fn has_picture(&self) -> bool {
        false
    }

    /// Puts the expansion's picture into the console's last one: `width` x `height` RGB pixels and, for each, whether only the
    /// backdrop shows there. Returns the width of the result.
    fn compose(&self, width: u32, _height: u32, _rgb: &mut Vec<u8>, _backdrop: &[bool]) -> u32 {
        width
    }

    /// Adds the expansion's own sound to `out` (interleaved left and right samples, one pair every `frame_clocks` master clocks).
    fn mix_audio(&mut self, _out: &mut [f32], _frame_clocks: u64) {}

    /// The expansion's own state for a save state (`None`: it keeps none).
    fn save_state(&self) -> Option<Vec<u8>> {
        None
    }

    /// Applies what `save_state` made, at master clock `now`. Nothing changes on an error.
    fn load_state(&mut self, _bytes: &[u8], _now: u64) -> Result<(), String> {
        Err("this expansion cannot load a saved state".to_string())
    }

    /// The chips of the expansion whose register writes can be logged; in the log they are numbered on from the
    /// console's own (`LOG_CHIPS`).
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &[]
    }

    /// Their log, in master clocks.
    #[cfg(feature = "debug")]
    fn write_log_mut(&mut self) -> Option<&mut write_log::ClockLog> {
        None
    }

    /// The report of a stop inside the expansion (its own CPU met an unknown address), once it happened.
    fn stop_report(&self) -> Option<String>;

    /// A copy of the expansion and its running state, for run-ahead. `None`: it cannot be copied.
    fn clone_box(&self) -> Option<Box<dyn Expansion>> {
        None
    }

    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
