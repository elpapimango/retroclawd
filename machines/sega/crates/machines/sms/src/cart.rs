//! The cartridge: ROM in 16 KB pages, up to 32 KB of RAM, and the two mappers games use (facts M1-M4).
//!
//! The Sega mapper has three bank registers at `$FFFD-$FFFF` (slot 0 from `$0400`, slot 1, slot 2) and a control register at
//! `$FFFC` that puts cartridge RAM in slot 2. The first 1 KB of ROM is never banked. The Codemasters mapper takes the bank
//! numbers from writes to `$0000`, `$4000` and `$8000` and banks all of slot 0; a write to `$4000` with bit 7 set also puts 8 KB
//! of cartridge RAM at `$A000` (Ernie Els Golf, fact M6). Four Korean mappers (facts M7-M10) are chosen by the `mapper` option:
//! nothing in a ROM tells them apart from the Sega mapper.

use crate::eeprom::Eeprom;
use serde::{Deserialize, Serialize};

pub const PAGE: usize = 0x4000;

/// Game Gear cartridges that put the console into Master System mode (fact V11), by the CRC-32 of the ROM without a copier
/// header. Nothing in the header tells. Only dumps that were checked are listed.
const GG_SMS_MODE: [u32; 9] = [
    0x8813_514B, // Excellent Dizzy Collection
    0xC888_222B, // Fantastic Dizzy
    0x5984_0FD6, // Mickey Mouse - Castle of Illusion
    0xA2F9_C7AF, // Olympic Gold - Barcelona '92
    0xF037_EC00, // Out Run Europa
    0xE5F7_89B9, // Predator 2
    0x311D_2863, // Prince of Persia
    0x5620_1996, // R.C. Grand Prix
    0xDA8E_95A9, // WWF - Steel Cage Challenge
];

/// Game Gear cartridges with a serial EEPROM instead of battery RAM (fact E5), by CRC-32. Only dumps that were checked.
const EEPROM: [u32; 3] = [
    0x3D8D_0DD6, // World Series Baseball
    0x578A_8A38, // World Series Baseball '95
    0x36EB_CD6D, // Majors Pro Baseball
];

/// Cartridges for 50 Hz consoles only (fact V14), by the CRC-32 of the ROM without a copier header: the reference runs these as
/// PAL. Nothing in the header tells.
const PAL: [u32; 14] = [
    0x7242_0F38, // The Addams Family
    0x2D48_C1D3, // Back to the Future Part III
    0x1B10_A951, // Bram Stoker's Dracula
    0x2982_2980, // Cosmic Spacehead
    0xB966_4AE1, // Fantastic Dizzy
    0xC9DB_F936, // Home Alone
    0xA577_CE46, // Micro Machines
    0x0047_B615, // Predator 2
    0x9F95_1756, // RoboCop 3
    0xF817_6918, // Sensible Soccer
    0x1575_581D, // Shadow of the Beast
    0x5B3B_922C, // Sonic the Hedgehog 2
    0x85CF_C9C9, // Taito Chase H.Q.
    0x8813_514B, // Excellent Dizzy Collection (Game Gear)
];

/// Whether this cartridge is known to need a PAL console.
pub fn cart_needs_pal(rom: &[u8]) -> bool {
    let start = if rom.len() % PAGE == 512 { 512 } else { 0 };
    PAL.contains(&crc32fast::hash(&rom[start..]))
}

pub fn sms_mode_crc(crc: u32) -> bool {
    GG_SMS_MODE.contains(&crc)
}

/// Whether this Game Gear cartridge is known to run in Master System mode.
pub fn gg_cart_runs_in_sms_mode(rom: &[u8]) -> bool {
    let start = if rom.len() % PAGE == 512 { 512 } else { 0 };
    sms_mode_crc(crc32fast::hash(&rom[start..]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mapper {
    Sega,
    Codemasters,
    /// One register at `$A000` banks slot 2; slots 0 and 1 are fixed (Run! Dodgeball King).
    Korean,
    /// Four 8 KB bank registers at `$0000-$0003`; the first 16 KB are fixed (Korean ports of MSX games).
    Msx,
    /// As `Msx`, but the last 8 KB bank of the ROM sits at `$0000` (Nemesis).
    Nemesis,
    /// 8 KB bank registers at `$4000`, `$6000`, `$8000`, `$A000`, 16 KB ones at `$FFFE`/`$FFFF`, and a flag that reads a bank
    /// with its bits reversed (Janggun-ui Adeul).
    Janggun,
}

impl Mapper {
    /// The mapper a `mapper` option names.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "sega" => Self::Sega,
            "codemasters" => Self::Codemasters,
            "korean" => Self::Korean,
            "msx" => Self::Msx,
            "nemesis" => Self::Nemesis,
            "janggun" => Self::Janggun,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Cart {
    rom: Vec<u8>,
    pages: usize,
    mapper: Mapper,
    crc: u32,
    pub ram: Vec<u8>,
    eeprom: Option<Eeprom>,
    banks: [u8; 3],
    control: u8,
    /// The registers of the other mappers: Codemasters RAM on (`ext[0]` bit 0), the Korean bank (`ext[0]`), the four 8 KB banks
    /// of the MSX, Nemesis and Janggun mappers (`ext[0..4]`).
    ext: [u8; 4],
    /// The game has switched cartridge RAM into slot 2 at least once: only then does it get a save file.
    ram_used: bool,
}

/// What a cartridge needs of a saved state.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CartState {
    pub ram: Vec<u8>,
    pub banks: [u8; 3],
    pub control: u8,
    pub ram_used: bool,
}

impl Cart {
    pub fn new(mut rom: Vec<u8>) -> Result<Self, String> {
        // A 512-byte copier header in front of whole pages is dropped (fact M5).
        if rom.len() % PAGE == 512 {
            rom.drain(..512);
        }
        if rom.is_empty() {
            return Err("the cartridge ROM is empty".to_string());
        }
        // A ROM that is not a whole number of pages is padded with the last page's worth of $FF.
        let padded = rom.len().div_ceil(PAGE) * PAGE;
        rom.resize(padded, 0xFF);
        let crc = crc32fast::hash(&rom);
        let mapper = if is_codemasters(&rom) {
            Mapper::Codemasters
        } else {
            Mapper::Sega
        };
        let pages = rom.len() / PAGE;
        Ok(Self {
            rom,
            pages,
            mapper,
            crc,
            ram: vec![0; 2 * PAGE],
            eeprom: EEPROM.contains(&crc).then(Eeprom::new),
            banks: [0, 1, 2],
            control: 0,
            ext: [0; 4],
            ram_used: false,
        })
    }

    /// Uses a mapper chosen by the user instead of the one found, with that mapper's registers as at power on.
    pub fn set_mapper(&mut self, mapper: Mapper) {
        self.mapper = mapper;
        self.banks = [0, 1, 2];
        self.control = 0;
        // 8 KB banks: `$8000`, `$A000`, `$4000`, `$6000` for the MSX mappers; `$4000`, `$6000`, `$8000`, `$A000` for Janggun
        self.ext = match mapper {
            Mapper::Msx | Mapper::Nemesis => [4, 5, 2, 3],
            Mapper::Janggun => [2, 3, 4, 5],
            Mapper::Korean => [2, 0, 0, 0],
            _ => [0; 4],
        };
    }

    /// The registers a state needs besides the common ones: `None` for the Sega mapper (nothing more to keep).
    pub fn ext_state(&self) -> Option<[u8; 4]> {
        (self.mapper != Mapper::Sega).then_some(self.ext)
    }

    /// Whether a state without these registers can still be loaded (an old Codemasters state has none: RAM off).
    pub fn ext_optional(&self) -> bool {
        self.mapper == Mapper::Codemasters
    }

    pub fn load_ext(&mut self, ext: [u8; 4]) {
        self.ext = ext;
    }

    /// A byte of the ROM in 8 KB banks (banks past the end wrap as the 16 KB ones do).
    fn rom8(&self, bank: u8, offset: usize) -> u8 {
        let banks = self.pages * 2;
        let mask = banks.next_power_of_two() - 1;
        self.rom[(usize::from(bank) & mask) % banks * 0x2000 + offset]
    }

    /// A read through one of the four Korean mappers.
    fn read_korean(&self, addr: u16) -> u8 {
        let a = usize::from(addr);
        match self.mapper {
            Mapper::Korean => match addr {
                0..=0x3FFF => self.rom[a],
                0x4000..=0x7FFF => self.rom[self.page(1) * PAGE + a - 0x4000],
                _ => self.rom[self.page(self.ext[0]) * PAGE + a - 0x8000],
            },
            Mapper::Msx | Mapper::Nemesis => match addr {
                0..=0x1FFF if self.mapper == Mapper::Nemesis => {
                    self.rom8(u8::MAX, a) // the last bank
                }
                0..=0x3FFF => self.rom8((a >> 13) as u8, a & 0x1FFF),
                0x4000..=0x5FFF => self.rom8(self.ext[2], a & 0x1FFF),
                0x6000..=0x7FFF => self.rom8(self.ext[3], a & 0x1FFF),
                0x8000..=0x9FFF => self.rom8(self.ext[0], a & 0x1FFF),
                _ => self.rom8(self.ext[1], a & 0x1FFF),
            },
            _ => match addr {
                0..=0x3FFF => self.rom[a],
                _ => {
                    // Janggun: bits 0-5 pick the bank, bit 6 reverses the bits of what is read
                    let reg = self.ext[(a - 0x4000) >> 13];
                    let byte = self.rom8(reg & 0x3F, a & 0x1FFF);
                    if reg & 0x40 != 0 {
                        byte.reverse_bits()
                    } else {
                        byte
                    }
                }
            },
        }
    }

    pub fn eeprom(&self) -> Option<&Eeprom> {
        self.eeprom.as_ref()
    }

    /// Restores a saved chip; the cartridge must have one.
    pub(crate) fn set_eeprom(&mut self, chip: Eeprom) {
        self.eeprom = Some(chip);
    }

    #[cfg(test)]
    pub(crate) fn fit_eeprom(&mut self) {
        self.eeprom = Some(Eeprom::new());
    }

    /// The bank registers, for the debugger's dumps.
    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("bank0", self.banks[0].into()),
            ("bank1", self.banks[1].into()),
            ("bank2", self.banks[2].into()),
            ("control", self.control.into()),
            ("pages", self.pages as u64),
        ]
    }

    pub fn mapper(&self) -> Mapper {
        self.mapper
    }

    pub fn identity(&self) -> u32 {
        self.crc
    }

    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// Cartridge RAM, when the game has used it (the file worth saving).
    pub fn battery_ram(&self) -> Option<&[u8]> {
        if let Some(e) = &self.eeprom {
            return e.written().then_some(e.data());
        }
        self.ram_used.then_some(self.ram.as_slice())
    }

    /// Restores RAM saved earlier (a shorter or longer file fills what fits).
    pub fn set_battery_ram(&mut self, data: &[u8]) {
        if let Some(e) = &mut self.eeprom {
            e.set_data(data);
            return;
        }
        let n = self.ram.len().min(data.len());
        self.ram[..n].copy_from_slice(&data[..n]);
        self.ram_used = true;
    }

    fn page(&self, bank: u8) -> usize {
        // banks past the end wrap on the power of two above the page count, then on the real size (fact M3)
        let mask = self.pages.next_power_of_two() - 1;
        (usize::from(bank) & mask) % self.pages
    }

    pub fn read(&self, addr: u16) -> u8 {
        let a = usize::from(addr);
        if addr == 0x8000
            && self.control & 8 != 0
            && let Some(e) = &self.eeprom
        {
            return u8::from(e.sda());
        }
        if matches!(
            self.mapper,
            Mapper::Korean | Mapper::Msx | Mapper::Nemesis | Mapper::Janggun
        ) {
            return self.read_korean(addr);
        }
        if self.mapper == Mapper::Codemasters
            && self.ext[0] & 1 != 0
            && (0xA000..0xC000).contains(&addr)
        {
            return self.ram[a - 0xA000];
        }
        match addr {
            0..=0x03FF if self.mapper == Mapper::Sega => self.rom[a],
            0..=0x3FFF => self.rom[self.page(self.banks[0]) * PAGE + a],
            0x4000..=0x7FFF => self.rom[self.page(self.banks[1]) * PAGE + a - 0x4000],
            _ => {
                if self.control & 8 != 0 && self.mapper == Mapper::Sega {
                    self.ram[usize::from(self.control & 4 != 0) * PAGE + a - 0x8000]
                } else {
                    self.rom[self.page(self.banks[2]) * PAGE + a - 0x8000]
                }
            }
        }
    }

    /// A write into `$0000-$BFFF`.
    pub fn write(&mut self, addr: u16, value: u8) {
        if let Some(e) = &mut self.eeprom {
            // bit 0 is the data line, bit 1 the clock (fact E5)
            if addr == 0x8000 && self.control & 8 != 0 {
                e.set_lines(value & 2 != 0, value & 1 != 0);
            }
            if self.mapper == Mapper::Sega {
                return;
            }
        }
        match self.mapper {
            Mapper::Codemasters => {
                if self.ext[0] & 1 != 0 && (0xA000..0xC000).contains(&addr) {
                    self.ram[usize::from(addr) - 0xA000] = value;
                    return;
                }
                match addr {
                    0x0000 => self.banks[0] = value,
                    0x4000 => {
                        self.banks[1] = value;
                        // bit 7 maps 8 KB of cartridge RAM over `$A000-$BFFF` (fact M6)
                        self.ext[0] = value >> 7;
                    }
                    0x8000 => self.banks[2] = value,
                    _ => {}
                }
            }
            Mapper::Korean => {
                if addr == 0xA000 {
                    self.ext[0] = value;
                }
            }
            Mapper::Msx | Mapper::Nemesis => {
                if addr < 4 {
                    self.ext[usize::from(addr)] = value;
                }
            }
            Mapper::Janggun => {
                if matches!(addr, 0x4000 | 0x6000 | 0x8000 | 0xA000) {
                    self.ext[(usize::from(addr) - 0x4000) >> 13] = value;
                }
            }
            Mapper::Sega => {
                if addr >= 0x8000 && self.control & 8 != 0 {
                    let i = usize::from(self.control & 4 != 0) * PAGE + usize::from(addr) - 0x8000;
                    self.ram[i] = value;
                    self.ram_used = true;
                }
            }
        }
    }

    /// A write into the mirror of work RAM at `$FFFC-$FFFF`, which the Sega mapper also sees.
    pub fn write_register(&mut self, addr: u16, value: u8) {
        if self.mapper == Mapper::Janggun {
            // 16 KB bank registers: the same banks as two 8 KB ones each (fact M10)
            let pair = value.wrapping_mul(2) & 0x3E;
            match addr {
                0xFFFE => self.ext[..2].copy_from_slice(&[pair, pair + 1]),
                0xFFFF => self.ext[2..].copy_from_slice(&[pair, pair + 1]),
                _ => {}
            }
        }
        if self.mapper != Mapper::Sega {
            return;
        }
        match addr {
            0xFFFC => self.control = value,
            0xFFFD => self.banks[0] = value,
            0xFFFE => self.banks[1] = value,
            0xFFFF => self.banks[2] = value,
            _ => {}
        }
    }

    pub fn save_state(&self) -> CartState {
        CartState {
            ram: self.ram.clone(),
            banks: self.banks,
            control: self.control,
            ram_used: self.ram_used,
        }
    }

    pub fn check_state(&self, s: &CartState) -> Result<(), String> {
        if s.ram.len() != self.ram.len() {
            return Err("the state's cartridge RAM has the wrong size".to_string());
        }
        Ok(())
    }

    pub fn load_state(&mut self, s: CartState) {
        self.ram = s.ram;
        self.banks = s.banks;
        self.control = s.control;
        self.ram_used = s.ram_used;
    }
}

/// Codemasters cartridges carry a checksum word at `$7FE6` and its complement at `$7FE8` next to a date (fact M4).
fn is_codemasters(rom: &[u8]) -> bool {
    if rom.len() < 0x8000 {
        return false;
    }
    let word = |a: usize| u16::from(rom[a]) | u16::from(rom[a + 1]) << 8;
    let (sum, complement) = (word(0x7FE6), word(0x7FE8));
    sum != 0 && sum.wrapping_add(complement) == 0 && rom[0x7FE3] != 0xFF
}

/// The model and region the header says (the `TMR SEGA` signature and the region nibble at its end), when it has one.
pub fn header_region(rom: &[u8]) -> Option<(crate::Model, crate::Region)> {
    let rom = if rom.len() % PAGE == 512 {
        &rom[512..]
    } else {
        rom
    };
    for at in [0x7FF0usize, 0x3FF0, 0x1FF0] {
        if rom.len() >= at + 16 && &rom[at..at + 8] == b"TMR SEGA" {
            use crate::{Model::*, Region::*};
            return match rom[at + 15] >> 4 {
                3 => Some((MasterSystem, Japan)),
                4 => Some((MasterSystem, Export)),
                5 => Some((GameGear, Japan)),
                6 | 7 => Some((GameGear, Export)),
                _ => None,
            };
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ROM of `pages` pages whose every byte is its page number.
    fn rom(pages: usize) -> Vec<u8> {
        (0..pages).flat_map(|p| vec![p as u8; PAGE]).collect()
    }

    #[test]
    fn the_sega_mapper_banks_three_slots_and_keeps_the_first_kilobyte() {
        let mut c = Cart::new(rom(8)).unwrap();
        assert_eq!([c.read(0), c.read(0x4000), c.read(0x8000)], [0, 1, 2]);
        c.write_register(0xFFFD, 5);
        c.write_register(0xFFFE, 6);
        c.write_register(0xFFFF, 7);
        assert_eq!(
            [
                c.read(0x0100),
                c.read(0x0500),
                c.read(0x4000),
                c.read(0x8000)
            ],
            [0, 5, 6, 7]
        );
    }

    #[test]
    fn banks_past_the_end_wrap() {
        let mut c = Cart::new(rom(3)).unwrap();
        c.write_register(0xFFFF, 7);
        assert_eq!(
            c.read(0x8000),
            0,
            "7 & 3 = 3, and page 3 of 3 pages wraps to page 0"
        );
    }

    #[test]
    fn cartridge_ram_replaces_slot_two_and_has_two_banks() {
        let mut c = Cart::new(rom(4)).unwrap();
        c.write_register(0xFFFC, 0x08);
        c.write(0x8000, 0x11);
        c.write_register(0xFFFC, 0x0C);
        c.write(0x8000, 0x22);
        assert_eq!(c.read(0x8000), 0x22);
        c.write_register(0xFFFC, 0x08);
        assert_eq!(c.read(0x8000), 0x11);
        c.write_register(0xFFFC, 0x00);
        assert_eq!(c.read(0x8000), 2, "ROM again");
        assert_eq!(c.battery_ram().map(|r| r[0]), Some(0x11));
    }

    #[test]
    fn a_rom_that_never_used_ram_has_nothing_to_save() {
        let c = Cart::new(rom(2)).unwrap();
        assert!(c.battery_ram().is_none());
    }

    /// Start, a write of `value` to word address 5, stop: bit 0 is the data line, bit 1 the clock.
    fn store(c: &mut Cart, value: u8) {
        for v in [3, 2, 0] {
            c.write(0x8000, v);
        }
        for byte in [5 << 1, value] {
            for i in (0..9).rev() {
                let bit = if i == 0 { 1 } else { byte >> (i - 1) & 1 };
                for v in [bit, bit | 2, bit] {
                    c.write(0x8000, v);
                }
            }
        }
        for v in [0, 2, 3] {
            c.write(0x8000, v);
        }
    }

    #[test]
    fn an_eeprom_sits_at_8000_while_cartridge_ram_is_switched_in() {
        let mut c = Cart::new(rom(4)).unwrap();
        c.fit_eeprom();
        store(&mut c, 0x42);
        assert!(
            c.battery_ram().is_none(),
            "not switched in: the ROM is there"
        );
        c.write_register(0xFFFC, 0x08);
        store(&mut c, 0x42);
        assert_eq!(c.battery_ram().map(|d| (d.len(), d[5])), Some((128, 0x42)));
        c.write(0x8000, 3);
        assert_eq!(c.read(0x8000), 1, "bit 0 is the data line");
        c.write(0x8000, 2);
        assert_eq!(c.read(0x8000), 0);
        let mut d = Cart::new(rom(4)).unwrap();
        d.fit_eeprom();
        d.set_battery_ram(c.battery_ram().unwrap());
        assert_eq!(d.eeprom().unwrap().data()[5], 0x42);
    }

    #[test]
    fn a_copier_header_is_dropped() {
        let mut r = vec![0xAA; 512];
        r.extend(rom(2));
        let c = Cart::new(r).unwrap();
        assert_eq!(c.rom().len(), 2 * PAGE);
        assert_eq!(c.read(0), 0);
    }

    #[test]
    fn the_codemasters_mapper_is_found_by_its_checksum_and_banks_by_writes_to_the_slots() {
        let mut r = rom(8);
        // checksum 0x1234 at $7FE6, its complement at $7FE8, a date byte at $7FE3
        r[0x7FE6] = 0x34;
        r[0x7FE7] = 0x12;
        r[0x7FE8] = 0xCC;
        r[0x7FE9] = 0xED;
        r[0x7FE3] = 0x07;
        let mut c = Cart::new(r).unwrap();
        assert_eq!(c.mapper(), Mapper::Codemasters);
        c.write(0x0000, 3);
        c.write(0x4000, 4);
        c.write(0x8000, 5);
        assert_eq!([c.read(0x0100), c.read(0x4000), c.read(0x8000)], [3, 4, 5]);
    }

    #[test]
    fn the_header_names_model_and_region() {
        let mut r = rom(2);
        r[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
        r[0x7FFF] = 0x4C;
        assert_eq!(
            header_region(&r),
            Some((crate::Model::MasterSystem, crate::Region::Export))
        );
        r[0x7FFF] = 0x6C;
        assert_eq!(
            header_region(&r),
            Some((crate::Model::GameGear, crate::Region::Export))
        );
        assert_eq!(header_region(&rom(2)), None);
    }

    /// A ROM of `banks` 8 KB banks whose every byte is its bank number.
    fn rom8k(banks: usize) -> Vec<u8> {
        (0..banks).flat_map(|b| vec![b as u8; 0x2000]).collect()
    }

    fn codemasters(pages: usize) -> Cart {
        let mut r = rom(pages);
        r[0x7FE6] = 0x34;
        r[0x7FE7] = 0x12;
        r[0x7FE8] = 0xCC;
        r[0x7FE9] = 0xED;
        r[0x7FE3] = 0x07;
        Cart::new(r).unwrap()
    }

    #[test]
    fn a_write_to_4000_with_bit_7_puts_cartridge_ram_at_a000_on_the_codemasters_mapper() {
        let mut c = codemasters(8);
        assert_eq!(c.read(0xA000), 2, "ROM at power on");
        c.write(0x4000, 0x80 | 3);
        assert_eq!(c.read(0x4000), 3, "the low bits still bank slot 1");
        assert_eq!(c.read(0x8000), 2, "$8000-$9FFF stays ROM");
        c.write(0xA000, 0x5A);
        c.write(0xBFFF, 0xA5);
        assert_eq!((c.read(0xA000), c.read(0xBFFF)), (0x5A, 0xA5));
        c.write(0x4000, 3);
        assert_eq!(c.read(0xA000), 2, "bit 7 clear: the ROM is back");
        c.write(0x4000, 0x83);
        assert_eq!(c.read(0xA000), 0x5A, "and the RAM kept what it held");
        assert!(c.battery_ram().is_none(), "the cartridge has no battery");
    }

    #[test]
    fn the_korean_single_register_mapper_banks_slot_2_through_a000() {
        let mut c = Cart::new(rom(8)).unwrap();
        c.set_mapper(Mapper::Korean);
        assert_eq!([c.read(0x0100), c.read(0x4000), c.read(0x8000)], [0, 1, 2]);
        c.write(0xA000, 6);
        assert_eq!(
            [
                c.read(0x0100),
                c.read(0x4000),
                c.read(0x8000),
                c.read(0xBFFF)
            ],
            [0, 1, 6, 6]
        );
        c.write_register(0xFFFF, 3);
        assert_eq!(c.read(0x8000), 6, "the Sega registers do nothing here");
    }

    #[test]
    fn the_msx_mapper_has_four_8k_registers_at_0_to_3_and_a_fixed_first_16k() {
        let mut c = Cart::new(rom8k(16)).unwrap();
        c.set_mapper(Mapper::Msx);
        assert_eq!([c.read(0x0000), c.read(0x2000), c.read(0x3FFF)], [0, 1, 1]);
        for (reg, bank) in [(0u16, 9u8), (1, 10), (2, 11), (3, 12)] {
            c.write(reg, bank);
        }
        // register 0 banks $8000, 1 banks $A000, 2 banks $4000, 3 banks $6000
        assert_eq!(
            [
                c.read(0x8000),
                c.read(0xA000),
                c.read(0x4000),
                c.read(0x6000)
            ],
            [9, 10, 11, 12]
        );
        assert_eq!([c.read(0x0000), c.read(0x2000)], [0, 1], "still fixed");
    }

    #[test]
    fn nemesis_has_the_last_8k_bank_at_0000() {
        let mut c = Cart::new(rom8k(16)).unwrap();
        c.set_mapper(Mapper::Nemesis);
        assert_eq!([c.read(0x0000), c.read(0x1FFF)], [15, 15]);
        assert_eq!(c.read(0x2000), 1);
        c.write(2, 7);
        assert_eq!(c.read(0x4000), 7);
    }

    #[test]
    fn janggun_banks_8k_at_a_time_and_reads_a_flagged_bank_bit_reversed() {
        let mut r = rom8k(16);
        r[3 * 0x2000] = 0b1100_0000;
        let mut c = Cart::new(r).unwrap();
        c.set_mapper(Mapper::Janggun);
        assert_eq!(c.read(0x4000), 2, "bank 2 at $4000 at power on");
        c.write(0x6000, 3);
        assert_eq!(c.read(0x6000), 0b1100_0000);
        c.write(0x6000, 3 | 0x40);
        assert_eq!(c.read(0x6000), 0b0000_0011, "bit 6: the bits come reversed");
        c.write(0xA000, 9);
        assert_eq!(c.read(0xA000), 9);
        // the 16 KB registers bank two 8 KB banks each
        c.write_register(0xFFFE, 4);
        assert_eq!([c.read(0x4000), c.read(0x6000)], [8, 9]);
        c.write_register(0xFFFF, 5);
        assert_eq!([c.read(0x8000), c.read(0xA000)], [10, 11]);
    }

    #[test]
    fn a_mapper_is_named_by_its_option_value() {
        for n in ["sega", "codemasters", "korean", "msx", "nemesis", "janggun"] {
            assert!(Mapper::named(n).is_some(), "{n}");
        }
        assert_eq!(Mapper::named("auto"), None);
    }
}
