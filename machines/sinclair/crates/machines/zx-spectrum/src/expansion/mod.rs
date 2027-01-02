//! Devices on the expansion connector that page their own memory over the ROM or answer on ports: disk interfaces, the
//! Interface 1, DivIDE and DivMMC, the Multifaces, the Currah uSpeech and the ZX Printer.
//!
//! Each device implements [`Expansion`]; the bus asks them in the order they were fitted, and the first that answers wins.
//! Facts and sources are in `machines/sinclair/docs/` (`disk-interface-facts.md`, `expansions.md`).

pub(crate) mod disk;
pub(crate) mod div;
mod floppy;
pub(crate) mod interface1;
pub(crate) mod multiface;
pub(crate) mod printer;
pub(crate) mod uspeech;

use crate::save_state::Parts;

/// What the CPU does with an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// An opcode fetch (M1).
    Fetch,
    Read,
    Write,
}

/// What a device sees besides the address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lines {
    /// The 48K BASIC ROM is the one paged in (always on a 48K).
    pub(crate) basic48: bool,
    /// The last bytes written to ports 0x7FFD and 0x1FFD.
    pub(crate) paging: (u8, u8),
}

pub(crate) trait Expansion: Send {
    /// The option's name for it, and its name in a save state.
    fn name(&self) -> &'static str;

    /// The machine's reset line.
    fn reset(&mut self);

    /// The CPU is about to access memory at `addr` (any address): paging that happens before the access.
    fn before_access(&mut self, _addr: u16, _access: Access, _lines: Lines) {}

    /// An opcode was fetched from `addr`: paging that takes effect after it.
    fn after_fetch(&mut self, _addr: u16) {}

    /// The byte the device puts over the ROM at `addr` (below 0x4000), if it is paged in there.
    fn read(&mut self, addr: u16) -> Option<u8> {
        self.peek(addr)
    }

    /// The same without side effects.
    fn peek(&self, _addr: u16) -> Option<u8> {
        None
    }

    /// A write below 0x4000; true when the device took it.
    fn write(&mut self, _addr: u16, _value: u8) -> bool {
        false
    }

    fn io_read(&mut self, _port: u16) -> Option<u8> {
        None
    }

    fn io_write(&mut self, _port: u16, _value: u8) {}

    fn tick(&mut self, _tstates: u32) {}

    /// T-states the device held the CPU for since the last call.
    fn take_stall(&mut self) -> u32 {
        0
    }

    /// The device pulls the NMI line (once a press).
    fn take_nmi(&mut self) -> bool {
        false
    }

    /// The device's button.
    fn press_button(&mut self) -> bool {
        false
    }

    /// Its sound, -1 to 1.
    fn audio(&self) -> f32 {
        0.0
    }

    /// What a printer has printed, a byte a dot.
    fn paper(&self) -> Option<&[u8]> {
        None
    }

    fn save(&self, _parts: &mut Parts) {}

    fn restore(&mut self, _parts: &Parts) -> Result<(), String> {
        Ok(())
    }

    /// The device's drives or tape slots, when it takes media.
    fn media(&mut self) -> Option<&mut dyn Media> {
        None
    }

    fn media_ref(&self) -> Option<&dyn Media> {
        None
    }

    /// Its chips for the debugger's dumps.
    fn chip_dumps(&self) -> Vec<crate::ChipDump> {
        Vec::new()
    }

    /// Its own memory, for the debugger: the space's name and the bytes.
    fn debug_memory(&self) -> Option<(&'static str, &[u8])> {
        None
    }

    /// The sector buffer of a drive behind it, likewise.
    fn drive_buffer(&self) -> Option<(&'static str, &[u8])> {
        None
    }

    /// The chip (a `LOG_*` number of the bus) whose register a write to `port` is for.
    #[cfg(feature = "debug")]
    fn logged_port(&self, _port: u16) -> Option<u8> {
        None
    }

    /// The same for a write to memory below 0x4000 while the device is paged in.
    #[cfg(feature = "debug")]
    fn logged_address(&self, _addr: u16) -> Option<u8> {
        None
    }
}

/// Removable media of a device.
pub(crate) trait Media {
    fn drives(&self) -> usize;

    /// Whether files with this extension (lower case) are for this device.
    fn takes(&self, extension: &str) -> bool;

    fn insert(&mut self, drive: usize, extension: &str, bytes: &[u8]) -> Result<(), String>;

    fn eject(&mut self, drive: usize);

    /// The media as a file of the kind it was inserted from.
    fn image(&self, drive: usize) -> Option<Vec<u8>>;

    fn modified(&self, drive: usize) -> bool;

    fn mark_saved(&mut self, drive: usize);
}
