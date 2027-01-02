//! DivIDE and DivMMC: a boot ROM and banks of RAM that page themselves in at the Spectrum ROM's entry points, with an IDE
//! drive or an SD card behind them.
//!
//! Facts V1-V6 under "DivIDE and DivMMC" in `machines/sinclair/docs/disk-interface-facts.md`.

use super::{Access, Expansion, Lines};
use crate::ide::Ide;
use crate::mmc::SdCard;
use crate::save_state::Parts;
use crate::storage::BlockStore;

pub const ROM_SIZE: usize = 8192;
const BANK: usize = 8192;
const CONMEM: u8 = 0x80;
const MAPRAM: u8 = 0x40;

pub(crate) enum Drive {
    Ide(Box<Ide>),
    Card(Box<SdCard>),
}

pub(crate) struct Div {
    rom: Vec<u8>,
    ram: Vec<u8>,
    drive: Drive,
    control: u8,
    automap: bool,
    nmi: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    ram: Vec<u8>,
    control: u8,
    automap: bool,
    nmi: bool,
    ide: Option<crate::ide::IdeState>,
    card: Option<crate::mmc::SdState>,
}

impl Div {
    /// `mmc` chooses the DivMMC (128 KB of RAM and an SD card) over the DivIDE (32 KB and an IDE drive).
    pub(crate) fn new(mmc: bool, rom: Vec<u8>, store: Box<dyn BlockStore>) -> Result<Self, String> {
        if rom.len() != ROM_SIZE {
            return Err(format!(
                "a DivIDE or DivMMC ROM must be {ROM_SIZE} bytes, not {}",
                rom.len()
            ));
        }
        Ok(Self {
            rom,
            ram: vec![0; BANK * if mmc { 16 } else { 4 }],
            drive: if mmc {
                Drive::Card(Box::new(SdCard::new(store)))
            } else {
                Drive::Ide(Box::new(Ide::with_byte_latch(store)))
            },
            control: 0,
            automap: false,
            nmi: false,
        })
    }

    fn banks(&self) -> usize {
        self.ram.len() / BANK
    }

    /// Where an address goes in the RAM, and whether it can be written; `None` for the ROM.
    fn ram_at(&self, addr: u16) -> Option<(usize, bool)> {
        let at = usize::from(addr) % BANK;
        let conmem = self.control & CONMEM != 0;
        let mapram = self.control & MAPRAM != 0;
        if addr < 0x2000 {
            return (mapram && !conmem).then_some((3 * BANK + at, false));
        }
        let bank = usize::from(self.control & 0x3F) % self.banks();
        Some((bank * BANK + at, conmem || !mapram || bank != 3))
    }

    fn paged(&self) -> bool {
        self.automap || self.control & CONMEM != 0
    }
}

impl Expansion for Div {
    fn name(&self) -> &'static str {
        match self.drive {
            Drive::Ide(_) => "divide",
            Drive::Card(_) => "divmmc",
        }
    }

    /// MAPRAM stays until the power goes (V3).
    fn reset(&mut self) {
        self.control &= MAPRAM;
        self.automap = false;
        self.nmi = false;
        match &mut self.drive {
            Drive::Ide(ide) => ide.reset(),
            Drive::Card(card) => card.select(false),
        }
    }

    fn before_access(&mut self, addr: u16, access: Access, _lines: Lines) {
        if access == Access::Fetch && addr >> 8 == 0x3D {
            self.automap = true;
        }
    }

    fn after_fetch(&mut self, addr: u16) {
        match addr {
            0x0000 | 0x0008 | 0x0038 | 0x0066 | 0x04C6 | 0x0562 => self.automap = true,
            0x1FF8..=0x1FFF => self.automap = false,
            _ => {}
        }
    }

    fn peek(&self, addr: u16) -> Option<u8> {
        self.paged().then(|| match self.ram_at(addr) {
            Some((at, _)) => self.ram[at],
            None => self.rom[usize::from(addr)],
        })
    }

    fn write(&mut self, addr: u16, value: u8) -> bool {
        if !self.paged() {
            return false;
        }
        if let Some((at, true)) = self.ram_at(addr) {
            self.ram[at] = value;
        }
        true
    }

    fn io_read(&mut self, port: u16) -> Option<u8> {
        let low = port as u8;
        match &mut self.drive {
            Drive::Ide(ide) if low & 0xE3 == 0xA3 => Some(ide.read(low >> 2 & 7)),
            Drive::Card(card) if low == 0xEB => Some(card.exchange(0xFF)),
            _ => None,
        }
    }

    fn io_write(&mut self, port: u16, value: u8) {
        let low = port as u8;
        if low == 0xE3 {
            self.control = value | self.control & MAPRAM;
            return;
        }
        match &mut self.drive {
            Drive::Ide(ide) if low & 0xE3 == 0xA3 => ide.write(low >> 2 & 7, value),
            // Active low; bit 0 is the first card.
            Drive::Card(card) if low == 0xE7 => card.select(value & 1 == 0),
            Drive::Card(card) if low == 0xEB => {
                card.exchange(value);
            }
            _ => {}
        }
    }

    fn take_nmi(&mut self) -> bool {
        std::mem::take(&mut self.nmi)
    }

    /// The NMI finds the device by itself at 0x0066.
    fn press_button(&mut self) -> bool {
        self.nmi = true;
        true
    }

    fn save(&self, parts: &mut Parts) {
        let (ide, card) = match &self.drive {
            Drive::Ide(ide) => (Some(ide.dump_state()), None),
            Drive::Card(card) => (None, Some(card.dump_state())),
        };
        parts.put(
            self.name(),
            &State {
                ram: self.ram.clone(),
                control: self.control,
                automap: self.automap,
                nmi: self.nmi,
                ide,
                card,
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
        match (&mut self.drive, state.ide, state.card) {
            (Drive::Ide(ide), Some(s), _) => ide.restore_state(s)?,
            (Drive::Card(card), _, Some(s)) => card.restore_state(s)?,
            _ => return Err(format!("the state has no {} drive", self.name())),
        }
        self.ram = state.ram;
        self.control = state.control;
        self.automap = state.automap;
        self.nmi = state.nmi;
        Ok(())
    }

    fn chip_dumps(&self) -> Vec<crate::ChipDump> {
        let fields = vec![
            ("control", self.control.into()),
            ("automap", self.automap.into()),
            ("paged", self.paged().into()),
            (
                "bank",
                (usize::from(self.control & 0x3F) % self.banks()) as u64,
            ),
            ("nmi", self.nmi.into()),
        ];
        vec![
            ("div", fields, Vec::new()),
            match &self.drive {
                Drive::Ide(ide) => ide.chip_dump(),
                Drive::Card(card) => card.chip_dump(),
            },
        ]
    }

    fn debug_memory(&self) -> Option<(&'static str, &[u8])> {
        Some(("div-ram", &self.ram))
    }

    fn drive_buffer(&self) -> Option<(&'static str, &[u8])> {
        Some(match &self.drive {
            Drive::Ide(ide) => ("ide-buffer", ide.buffer()),
            Drive::Card(card) => ("sd-buffer", card.buffer()),
        })
    }

    #[cfg(feature = "debug")]
    fn logged_port(&self, port: u16) -> Option<u8> {
        match (&self.drive, port as u8) {
            (_, 0xE3) => Some(crate::bus::LOG_DIV),
            (Drive::Ide(_), low) if low & 0xE3 == 0xA3 => Some(crate::bus::LOG_IDE),
            (Drive::Card(_), 0xE7 | 0xEB) => Some(crate::bus::LOG_SD_CARD),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::MemStore;

    fn device(mmc: bool) -> Div {
        let store = MemStore::new((0..1024).map(|i| i as u8).collect(), false);
        Div::new(mmc, vec![0xAA; ROM_SIZE], Box::new(store)).unwrap()
    }

    #[test]
    fn it_pages_in_at_the_entry_points_and_out_at_the_end_of_its_rom() {
        let lines = Lines {
            basic48: true,
            paging: (0, 0),
        };
        let mut d = device(true);
        d.before_access(0x0008, Access::Fetch, lines);
        assert_eq!(d.peek(0), None);
        d.after_fetch(0x0008);
        assert_eq!(d.peek(0), Some(0xAA));
        d.after_fetch(0x1FFA);
        assert_eq!(d.peek(0), None);
        d.before_access(0x3D00, Access::Fetch, lines);
        assert_eq!(d.peek(0), Some(0xAA));
    }

    #[test]
    fn mapram_makes_bank_three_the_rom_for_good() {
        let mut d = device(false);
        d.io_write(0xE3, CONMEM | 3);
        assert!(d.write(0x2000, 0x55));
        d.io_write(0xE3, MAPRAM);
        d.io_write(0xE3, 3);
        d.after_fetch(0);
        assert_eq!(d.peek(0), Some(0x55));
        assert!(d.write(0x2000, 0x66));
        assert_eq!(d.peek(0x2000), Some(0x55));
        d.reset();
        assert_eq!(d.control, MAPRAM);
    }

    #[test]
    fn a_divide_reads_both_bytes_of_each_word() {
        let mut d = device(false);
        for (register, value) in [(2, 1), (3, 1), (4, 0), (5, 0), (6, 0xE0), (7, 0x20)] {
            d.io_write(0xA3 | register << 2, value);
        }
        let bytes: Vec<u8> = (0..4).map(|_| d.io_read(0xA3).unwrap()).collect();
        assert_eq!(bytes, [0, 1, 2, 3]);
    }
}
