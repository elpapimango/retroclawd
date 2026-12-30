//! 7800 cartridges: the `.a78` header and the flat and SuperGame layouts.
//! Source: <https://7800.8bitdev.org/index.php/A78_Header_Specification>.
use serde::{Deserialize, Serialize};

const HEADER: usize = 128;
const BANK: usize = 0x4000;
const RAM: usize = 0x4000;

/// Whether the file has the `.a78` header.
#[must_use]
pub fn header(rom: &[u8]) -> bool {
    rom.len() > HEADER && &rom[1..10] == b"ATARI7800"
}

/// Whether the file is a 7800 cartridge and not a 2600 one: a header, or the bytes below the vectors that the
/// console's start-up asks for (`$FFF8` = `$FF`, `$FFF9` = the signed area's first page and 3 or 7).
#[must_use]
pub fn is_7800(rom: &[u8]) -> bool {
    header(rom)
        || (rom.len() >= 0x1000 && {
            let [region, start] = [rom[rom.len() - 8], rom[rom.len() - 7]];
            region == 0xff && matches!(start & 15, 3 | 7) && start >> 4 >= 4
        })
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Cartridge {
    #[serde(skip)]
    rom: Vec<u8>,
    /// `$8000-$BFFF` switches and `$C000` holds the last bank.
    pub supergame: bool,
    pub bank: u8,
    /// The bank fixed at `$4000`, if ROM is there.
    low: Option<u8>,
    /// 16 KiB at `$4000`.
    pub ram: Vec<u8>,
    /// Where a POKEY answers.
    pub pokey: Option<u16>,
    /// The header says the game is for PAL.
    pub pal: bool,
}

impl Cartridge {
    /// `pokey` overrides what the header says.
    pub fn new(mut rom: Vec<u8>, pokey: Option<Option<u16>>) -> Result<Self, String> {
        let mut bits = None;
        let mut pal = false;
        if header(&rom) {
            bits = Some(u16::from_be_bytes([rom[53], rom[54]]));
            pal = rom[57] & 1 != 0;
            rom.drain(..HEADER);
        }
        if rom.len() < 0x1000 || rom.len() > 0x10_0000 {
            return Err(format!(
                "a 7800 cartridge of {} bytes is not possible",
                rom.len()
            ));
        }
        let supergame = bits.map_or(rom.len() > 0xc000, |b| b & 2 != 0);
        let header_bits = bits;
        let bits = bits.unwrap_or(0);
        // banked RAM, the Activision and Absolute boards, the YM2151, Souper and banksets
        if bits & 0x3b20 != 0 {
            return Err(format!(
                "this cartridge board is not emulated (type ${bits:04x})"
            ));
        }
        let banks = rom.len() / BANK;
        if supergame && (!rom.len().is_multiple_of(BANK) || !(2..=33).contains(&banks)) {
            return Err(format!(
                "a SuperGame cartridge of {} bytes is not possible",
                rom.len()
            ));
        }
        if !supergame && rom.len() > 0xc000 {
            return Err("a cartridge over 48 KiB needs banking".to_string());
        }
        let low = if !supergame {
            None
        } else if bits & 8 != 0 || banks % 2 == 1 {
            Some(0)
        } else if bits & 0x10 != 0 || (header_bits.is_none() && banks >= 4) {
            // a dump without a header: the common board shows the last bank but one there
            Some(banks.saturating_sub(2) as u8)
        } else {
            None
        };
        let found = if bits & 1 != 0 {
            Some(0x4000)
        } else if bits & 0x40 != 0 {
            Some(0x450)
        } else if bits & 0x400 != 0 {
            Some(0x440)
        } else if bits & 0x8000 != 0 {
            Some(0x800)
        } else {
            None
        };
        Ok(Self {
            rom,
            supergame,
            bank: 0,
            low,
            ram: if bits & 0x84 != 0 {
                vec![0; RAM]
            } else {
                Vec::new()
            },
            pokey: pokey.unwrap_or(found),
            pal,
        })
    }

    pub(crate) fn take_rom(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.rom)
    }
    pub(crate) fn set_rom(&mut self, rom: Vec<u8>) {
        self.rom = rom;
    }

    /// The banks of the switched window: a 9-bank cartridge keeps its first one at `$4000`.
    fn first_switched(&self) -> usize {
        self.rom.len() / BANK % 2
    }
    fn banked(&self, bank: usize, address: u16) -> u8 {
        self.rom[bank * BANK + usize::from(address) % BANK]
    }

    /// A read of `$4000-$FFFF`.
    pub fn read(&self, address: u16) -> u8 {
        if !self.ram.is_empty() && (0x4000..0x8000).contains(&address) {
            return self.ram[usize::from(address - 0x4000)];
        }
        if !self.supergame {
            let start = 0x1_0000 - self.rom.len();
            return usize::from(address)
                .checked_sub(start)
                .map_or(0xff, |i| self.rom[i]);
        }
        let banks = self.rom.len() / BANK;
        match address >> 14 {
            1 => self
                .low
                .map_or(0xff, |b| self.banked(usize::from(b), address)),
            2 => {
                let first = self.first_switched();
                let bank = first + usize::from(self.bank) % (banks - first);
                self.banked(bank, address)
            }
            _ => self.banked(banks - 1, address),
        }
    }

    pub fn write(&mut self, address: u16, value: u8) {
        if !self.ram.is_empty() && (0x4000..0x8000).contains(&address) {
            self.ram[usize::from(address - 0x4000)] = value;
        } else if self.supergame && (0x8000..0xc000).contains(&address) {
            self.bank = value;
        }
    }

    /// Whether `state`, loaded from a file, has the board of this cartridge.
    pub(crate) fn matches(&self, state: &Self) -> bool {
        (state.supergame, state.low, state.pokey, state.ram.len())
            == (self.supergame, self.low, self.pokey, self.ram.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(banks: usize) -> Vec<u8> {
        (0..banks * BANK).map(|i| (i / BANK) as u8).collect()
    }

    #[test]
    fn a_flat_cartridge_ends_at_the_top_and_supergame_switches_the_middle() {
        let cart = Cartridge::new(numbered(2), None).unwrap();
        assert_eq!(
            (cart.read(0x7fff), cart.read(0x8000), cart.read(0xffff)),
            (0xff, 0, 1)
        );
        let mut cart = Cartridge::new(numbered(8), None).unwrap();
        cart.write(0x8000, 5);
        assert_eq!(
            (cart.read(0x8000), cart.read(0xc000), cart.read(0x4000)),
            (5, 7, 6)
        );
        let mut cart = Cartridge::new(numbered(9), None).unwrap();
        cart.write(0x8000, 0);
        assert_eq!(
            (cart.read(0x4000), cart.read(0x8000), cart.read(0xc000)),
            (0, 1, 8)
        );
    }

    #[test]
    fn the_header_chooses_the_board_and_is_not_part_of_the_rom() {
        let mut file = vec![0; HEADER];
        file[1..10].copy_from_slice(b"ATARI7800");
        file[54] = 0x40;
        file[57] = 1;
        file.extend(numbered(2));
        assert!(is_7800(&file));
        let cart = Cartridge::new(file.clone(), None).unwrap();
        assert_eq!(
            (cart.pokey, cart.pal, cart.read(0x8000)),
            (Some(0x450), true, 0)
        );
        file[53] = 1;
        assert!(Cartridge::new(file, None).is_err());
        assert!(!is_7800(&[0xea; 4096]));
    }
}
