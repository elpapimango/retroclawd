//! The disk interfaces with a Western Digital controller: Beta 128 (TR-DOS), +D, DISCiPLE, Opus Discovery, Didaktik D40/D80.
//!
//! Facts W1-W20 in `machines/sinclair/docs/disk-interface-facts.md`; most were read from the interfaces' own ROMs.

use super::floppy::{Drives, DrivesState, Image};
use super::{Access, Expansion, Lines, Media};
use crate::save_state::Parts;
use pia_6520::{Pia, PiaControlState, Side};
use wd1770::{Wd1770, Wd1770State};

/// The interface that is fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskInterface {
    /// Technology Research's Beta 128, TR-DOS (`.trd`, `.scl`).
    Beta128,
    /// Miles Gordon Technology's +D (`.mgt`, `.img`).
    PlusD,
    /// Miles Gordon Technology's DISCiPLE (`.mgt`, `.img`).
    Disciple,
    /// The Opus Discovery (`.opd`, `.opu`).
    Opus,
    /// The Didaktik D40 and D80 with MDOS 1 (`.d40`, `.d80`).
    Didaktik,
}

impl DiskInterface {
    pub const ALL: [(&'static str, Self); 5] = [
        ("beta128", Self::Beta128),
        ("plusd", Self::PlusD),
        ("disciple", Self::Disciple),
        ("opus", Self::Opus),
        ("didaktik", Self::Didaktik),
    ];

    /// The option value for it.
    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, kind)| *kind == self)
            .map_or("", |(name, _)| name)
    }

    pub fn rom_size(self) -> usize {
        match self {
            Self::Beta128 | Self::Didaktik => 0x4000,
            Self::PlusD | Self::Disciple | Self::Opus => 0x2000,
        }
    }

    /// The file extensions of its disks.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Beta128 => &["trd", "scl"],
            Self::PlusD | Self::Disciple => &["mgt", "img"],
            Self::Opus => &["opd", "opu"],
            Self::Didaktik => &["d40", "d80"],
        }
    }
}

pub(crate) struct Disk {
    kind: DiskInterface,
    rom: Vec<u8>,
    ram: Vec<u8>,
    paged: bool,
    /// DISCiPLE: the ROM and the RAM have changed places.
    swapped: bool,
    fdc: Wd1770<Drives>,
    /// The last value of the control port.
    control: u8,
    /// Opus: its 6821.
    pia: Pia,
    /// The data request as the NMI logic last saw it.
    request: bool,
    nmi: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    ram: Vec<u8>,
    paged: bool,
    swapped: bool,
    control: u8,
    pia: Pia,
    pia_control: PiaControlState,
    request: bool,
    nmi: bool,
    fdc: Wd1770State,
    drives: DrivesState,
}

impl Disk {
    pub(crate) fn new(kind: DiskInterface, mut rom: Vec<u8>) -> Result<Self, String> {
        // A Didaktik's EPROM may be dumped without the part its RAM covers.
        if kind == DiskInterface::Didaktik && rom.len() == 0x3800 {
            rom.resize(0x4000, 0xFF);
        }
        if rom.len() != kind.rom_size() {
            return Err(format!(
                "the {} ROM must be {} bytes, not {}",
                kind.name(),
                kind.rom_size(),
                rom.len()
            ));
        }
        // The CPU's clock is 3.5 MHz (3.5469 on the 128K); the controller counts at 7 MHz, two for every T-state.
        let fdc = match kind {
            DiskInterface::Beta128 => Wd1770::new_179x(Drives::new(4), 7),
            DiskInterface::Didaktik => Wd1770::new_179x(Drives::new(2), 7),
            DiskInterface::PlusD | DiskInterface::Disciple => {
                let mut fdc = Wd1770::new(Drives::new(2), 7, true);
                // The ROM sends a Force Interrupt to a stopped drive and waits for index pulses.
                fdc.set_force_interrupt_motor(true);
                fdc
            }
            DiskInterface::Opus => Wd1770::new(Drives::new(2), 7, false),
        };
        let ram = match kind {
            DiskInterface::Beta128 => 0,
            DiskInterface::PlusD | DiskInterface::Disciple => 0x2000,
            DiskInterface::Opus | DiskInterface::Didaktik => 0x0800,
        };
        let mut disk = Self {
            kind,
            rom,
            ram: vec![0; ram],
            paged: false,
            swapped: false,
            fdc,
            control: 0,
            pia: Pia::new(),
            request: false,
            nmi: false,
        };
        disk.set_control(0);
        Ok(disk)
    }

    fn set_control(&mut self, value: u8) {
        self.control = value;
        let (drive, side) = match self.kind {
            // Bits 0-1 the drive, 2 the controller's reset (low), 4 the side (low: side 1).
            DiskInterface::Beta128 => {
                if value & 0x04 == 0 {
                    self.fdc.reset();
                }
                (Some(usize::from(value & 3)), u8::from(value & 0x10 == 0))
            }
            DiskInterface::PlusD => (one_of(value), value >> 7),
            DiskInterface::Disciple => (Some(usize::from(value & 1 == 0)), value >> 1 & 1),
            DiskInterface::Opus => (one_of(value), value >> 4 & 1),
            // Bits 0-1 the drive, 2-3 the motors, 6 the data request as an NMI. The side comes with the command.
            DiskInterface::Didaktik => {
                let drive = one_of(value);
                self.fdc.floppy.set_motor(value & 0x0C != 0);
                self.fdc.with_floppy_now(|f, _| f.select_drive(drive));
                return;
            }
        };
        self.fdc.with_floppy_now(|f, _| f.select(drive, side));
    }

    fn fdc_write(&mut self, register: u8, value: u8) {
        // The WD2797's side output follows bit 1 of a type II or III command (W18).
        if self.kind == DiskInterface::Didaktik
            && register == 0
            && value >= 0x80
            && value & 0xF0 != 0xD0
        {
            self.fdc.with_floppy_now(|f, _| f.set_side(value >> 1 & 1));
        }
        self.fdc.write(register, value);
    }

    /// The controller register at a port, for the interfaces that have it on the port bus.
    fn register(&self, port: u16) -> Option<u8> {
        let ports: [u8; 4] = match self.kind {
            DiskInterface::Beta128 if self.paged => [0x1F, 0x3F, 0x5F, 0x7F],
            DiskInterface::PlusD => [0xE3, 0xEB, 0xF3, 0xFB],
            DiskInterface::Disciple => [0x1B, 0x5B, 0x9B, 0xDB],
            DiskInterface::Didaktik => [0x81, 0x83, 0x85, 0x87],
            _ => return None,
        };
        ports.iter().position(|&p| p == port as u8).map(|r| r as u8)
    }

    /// Where the DISCiPLE's and the +D's RAM is: 0x2000, or 0 when swapped. `Some(offset)` in the RAM.
    fn ram_at(&self, addr: u16) -> Option<usize> {
        let addr = usize::from(addr);
        match self.kind {
            DiskInterface::Beta128 => None,
            DiskInterface::PlusD | DiskInterface::Disciple => {
                ((addr >= 0x2000) ^ self.swapped).then_some(addr & 0x1FFF)
            }
            DiskInterface::Opus => (0x2000..0x2800).contains(&addr).then_some(addr & 0x07FF),
            DiskInterface::Didaktik => (addr >= 0x3800).then_some(addr & 0x07FF),
        }
    }

    fn read_overlay(&self, addr: u16) -> u8 {
        if let Some(at) = self.ram_at(addr) {
            return self.ram[at];
        }
        let at = match self.kind {
            DiskInterface::PlusD | DiskInterface::Disciple => usize::from(addr & 0x1FFF),
            _ => usize::from(addr),
        };
        self.rom.get(at).copied().unwrap_or(0xFF)
    }
}

/// Two select lines: the first drive when only bit 0 is set, the second when only bit 1 is.
fn one_of(value: u8) -> Option<usize> {
    match value & 3 {
        1 => Some(0),
        2 => Some(1),
        _ => None,
    }
}

impl Expansion for Disk {
    fn name(&self) -> &'static str {
        self.kind.name()
    }

    fn reset(&mut self) {
        self.paged = false;
        self.swapped = false;
        self.nmi = false;
        self.request = false;
        self.pia.reset();
        self.fdc.reset();
        self.set_control(0);
    }

    fn before_access(&mut self, addr: u16, access: Access, lines: Lines) {
        if access != Access::Fetch {
            return;
        }
        match self.kind {
            DiskInterface::Beta128 => {
                if addr >= 0x4000 {
                    self.paged = false;
                } else if addr >> 8 == 0x3D && lines.basic48 {
                    self.paged = true;
                }
            }
            DiskInterface::PlusD => {
                self.paged |= matches!(addr, 0x0000 | 0x0008 | 0x003A | 0x0066);
            }
            DiskInterface::Disciple => {
                self.paged |= matches!(addr, 0x0000 | 0x0008 | 0x0066 | 0x028E);
            }
            // After the fetch (`after_fetch`).
            DiskInterface::Opus => {}
            DiskInterface::Didaktik => self.paged |= matches!(addr, 0x0000 | 0x0008),
        }
    }

    fn after_fetch(&mut self, addr: u16) {
        match (self.kind, addr) {
            // The opcode is still the Spectrum's: the `LD HL,(nn)` at 0x0008 swallows the Opus ROM's `JP nn` there, which a
            // RST 8 from inside that ROM takes, and the Opus ROM undoes the `INC HL` at 0x1708 with a `DEC HL` (W14).
            (DiskInterface::Opus, 0x0008 | 0x0048 | 0x1708) => self.paged = true,
            (DiskInterface::Opus, 0x1748) | (DiskInterface::Didaktik, 0x1700) => self.paged = false,
            _ => {}
        }
    }

    fn read(&mut self, addr: u16) -> Option<u8> {
        if self.kind == DiskInterface::Opus && self.paged {
            match addr {
                0x2800..=0x2FFF => return Some(self.fdc.read(addr as u8 & 3)),
                0x3000..=0x37FF => return Some(self.pia.read(addr as u8 & 3)),
                _ => {}
            }
        }
        self.peek(addr)
    }

    fn peek(&self, addr: u16) -> Option<u8> {
        if !self.paged {
            return None;
        }
        if self.kind == DiskInterface::Opus {
            match addr {
                0x2800..=0x2FFF => return Some(self.fdc.peek(addr as u8 & 3)),
                0x3000..=0x37FF => return Some(self.pia.peek(addr as u8 & 3)),
                _ => {}
            }
        }
        Some(self.read_overlay(addr))
    }

    fn write(&mut self, addr: u16, value: u8) -> bool {
        if !self.paged {
            return false;
        }
        if let Some(at) = self.ram_at(addr) {
            self.ram[at] = value;
        } else if self.kind == DiskInterface::Opus {
            match addr {
                0x2800..=0x2FFF => self.fdc_write(addr as u8 & 3, value),
                0x3000..=0x37FF => {
                    self.pia.write(addr as u8 & 3, value);
                    let port = self.pia.drive(Side::A);
                    if port != self.control {
                        self.set_control(port);
                    }
                }
                _ => {}
            }
        }
        true
    }

    fn io_read(&mut self, port: u16) -> Option<u8> {
        if let Some(register) = self.register(port) {
            let v = self.fdc.read(register);
            return Some(v);
        }
        match (self.kind, port as u8) {
            (DiskInterface::Beta128, 0xFF) if self.paged => {
                Some(0x3F | u8::from(self.fdc.intrq()) << 7 | u8::from(self.fdc.drq()) << 6)
            }
            (DiskInterface::PlusD, 0xE7) | (DiskInterface::Disciple, 0xBB) => {
                self.paged = true;
                Some(0xFF)
            }
            (DiskInterface::Disciple, 0x7B) => {
                self.swapped = false;
                Some(0xFF)
            }
            _ => None,
        }
    }

    fn io_write(&mut self, port: u16, value: u8) {
        if let Some(register) = self.register(port) {
            self.fdc_write(register, value);
            return;
        }
        match (self.kind, port as u8) {
            (DiskInterface::Beta128, 0xFF) if self.paged => self.set_control(value),
            (DiskInterface::PlusD, 0xEF)
            | (DiskInterface::Disciple, 0x1F)
            | (DiskInterface::Didaktik, 0x89) => self.set_control(value),
            (DiskInterface::PlusD, 0xE7) | (DiskInterface::Disciple, 0xBB) => self.paged = false,
            (DiskInterface::Disciple, 0x7B) => self.swapped = true,
            _ => {}
        }
    }

    fn tick(&mut self, tstates: u32) {
        self.fdc.tick(tstates * 2);
        let wired = match self.kind {
            DiskInterface::Opus => true,
            DiskInterface::Didaktik => self.control & 0x40 != 0,
            _ => return,
        };
        let request = wired && self.fdc.drq();
        self.nmi |= request && !self.request;
        self.request = request;
    }

    fn take_nmi(&mut self) -> bool {
        std::mem::take(&mut self.nmi)
    }

    /// The Beta 128's "magic" button pages TR-DOS in for the NMI; the MGT interfaces page themselves in at 0x0066. The Opus and
    /// the Didaktik use the NMI for data.
    fn press_button(&mut self) -> bool {
        match self.kind {
            DiskInterface::Beta128 => self.paged = true,
            DiskInterface::PlusD | DiskInterface::Disciple => {}
            DiskInterface::Opus | DiskInterface::Didaktik => return false,
        }
        self.nmi = true;
        true
    }

    fn save(&self, parts: &mut Parts) {
        parts.put(
            self.name(),
            &State {
                ram: self.ram.clone(),
                paged: self.paged,
                swapped: self.swapped,
                control: self.control,
                pia: self.pia.clone(),
                pia_control: self.pia.save_control(),
                request: self.request,
                nmi: self.nmi,
                fdc: self.fdc.dump_state(),
                drives: self.fdc.floppy.state(),
            },
        );
    }

    fn restore(&mut self, parts: &Parts) -> Result<(), String> {
        let Some(state) = parts.get::<State>(self.name())? else {
            self.reset();
            return Ok(());
        };
        if state.ram.len() != self.ram.len() {
            return Err(format!(
                "the state's {} memory has the wrong size",
                self.name()
            ));
        }
        state.pia.validate()?;
        let mut pia = state.pia;
        pia.restore_control(&state.pia_control)?;
        self.fdc.floppy.restore(state.drives)?;
        self.fdc.restore_state(state.fdc);
        self.pia = pia;
        self.ram = state.ram;
        self.paged = state.paged;
        self.swapped = state.swapped;
        self.control = state.control;
        self.request = state.request;
        self.nmi = state.nmi;
        Ok(())
    }

    fn media(&mut self) -> Option<&mut dyn Media> {
        Some(self)
    }

    fn media_ref(&self) -> Option<&dyn Media> {
        Some(self)
    }

    fn chip_dumps(&self) -> Vec<crate::ChipDump> {
        let mut control = vec![
            ("control", self.control.into()),
            ("paged", self.paged.into()),
            ("swapped", self.swapped.into()),
            ("nmi", self.nmi.into()),
        ];
        control.extend(self.fdc.floppy.debug_fields());
        let registers = |read: &dyn Fn(u8) -> u8| (0..4).map(read).collect();
        let mut chips = vec![
            (
                "disk-fdc",
                self.fdc.debug_fields(),
                registers(&|r| self.fdc.peek(r)),
            ),
            ("disk-control", control, Vec::new()),
        ];
        if self.kind == DiskInterface::Opus {
            let fields = vec![
                ("port_a_out", self.pia.drive(Side::A).into()),
                ("port_b_out", self.pia.drive(Side::B).into()),
                ("port_a_pins", self.pia.pins(Side::A).into()),
                ("port_b_pins", self.pia.pins(Side::B).into()),
                ("irq_a", self.pia.irq(Side::A).into()),
                ("irq_b", self.pia.irq(Side::B).into()),
            ];
            chips.push(("disk-pia", fields, registers(&|r| self.pia.peek(r))));
        }
        chips
    }

    fn debug_memory(&self) -> Option<(&'static str, &[u8])> {
        (!self.ram.is_empty()).then_some(("disk-ram", &self.ram))
    }

    #[cfg(feature = "debug")]
    fn logged_port(&self, port: u16) -> Option<u8> {
        if self.register(port).is_some() {
            return Some(crate::bus::LOG_DISK_FDC);
        }
        let control = match self.kind {
            DiskInterface::Beta128 => self.paged && port as u8 == 0xFF,
            DiskInterface::PlusD => matches!(port as u8, 0xE7 | 0xEF),
            DiskInterface::Disciple => matches!(port as u8, 0x1F | 0x7B | 0xBB),
            DiskInterface::Didaktik => port as u8 == 0x89,
            DiskInterface::Opus => false,
        };
        control.then_some(crate::bus::LOG_DISK_CONTROL)
    }

    #[cfg(feature = "debug")]
    fn logged_address(&self, addr: u16) -> Option<u8> {
        match addr {
            _ if self.kind != DiskInterface::Opus || !self.paged => None,
            0x2800..=0x2FFF => Some(crate::bus::LOG_DISK_FDC),
            0x3000..=0x37FF => Some(crate::bus::LOG_DISK_PIA),
            _ => None,
        }
    }
}

impl Media for Disk {
    fn drives(&self) -> usize {
        self.fdc.floppy.count()
    }

    fn takes(&self, extension: &str) -> bool {
        self.kind.extensions().contains(&extension)
    }

    fn insert(&mut self, drive: usize, extension: &str, bytes: &[u8]) -> Result<(), String> {
        self.fdc.floppy.insert(drive, Image::new(extension, bytes)?)
    }

    fn eject(&mut self, drive: usize) {
        self.fdc.floppy.eject(drive);
    }

    fn image(&self, drive: usize) -> Option<Vec<u8>> {
        self.fdc.floppy.file(drive)
    }

    fn modified(&self, drive: usize) -> bool {
        self.fdc.floppy.modified(drive)
    }

    fn mark_saved(&mut self, drive: usize) {
        self.fdc.floppy.mark_saved(drive);
    }
}
