//! 2600 cartridges. The console gives a cartridge 13 address lines and no write line, so a board switches banks when
//! an address is touched and writes its RAM by an address range.
//! Sources: the usual descriptions of the boards (Kevin Horton, "Cart Information" 6.0; AtariAge's bank-switching
//! threads), recalled, and checked against the games.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mapper {
    /// 2 and 4 KiB, no switching.
    Plain,
    F8,
    F6,
    F4,
    /// CBS: 12 KiB and 256 bytes of RAM.
    Fa,
    /// Activision: the bank is in the high byte that follows an access to `$01FE`.
    Fe,
    /// Parker Bros: 8 KiB in three switched 1 KiB windows.
    E0,
    /// Tigervision: a write to `$3F` or below selects the 2 KiB bank.
    ThreeF,
    /// M Network: 16 KiB and 2 KiB of RAM.
    E7,
    /// Megaboy: 64 KiB, `$1FF0` steps to the next bank.
    F0,
    /// UA Ltd: `$220` and `$240`.
    Ua,
    /// Commavid: 2 KiB of ROM and 1 KiB of RAM.
    Cv,
}

pub const MAPPERS: &[(&str, Mapper)] = &[
    ("plain", Mapper::Plain),
    ("f8", Mapper::F8),
    ("f6", Mapper::F6),
    ("f4", Mapper::F4),
    ("fa", Mapper::Fa),
    ("fe", Mapper::Fe),
    ("e0", Mapper::E0),
    ("3f", Mapper::ThreeF),
    ("e7", Mapper::E7),
    ("f0", Mapper::F0),
    ("ua", Mapper::Ua),
    ("cv", Mapper::Cv),
];

#[derive(Clone, Serialize, Deserialize)]
pub struct Cartridge {
    #[serde(skip)]
    pub rom: Vec<u8>,
    pub mapper: Mapper,
    /// Superchip: 128 bytes of RAM written at `$1000` and read at `$1080`, on F8, F6 and F4 boards.
    pub superchip: bool,
    pub bank: [u8; 3],
    pub ram: Vec<u8>,
    /// FE: the next data access carries the bank.
    armed: bool,
}

fn count(rom: &[u8], pattern: &[u8]) -> usize {
    rom.windows(pattern.len()).filter(|w| *w == pattern).count()
}

/// The board of a dump, by its size and the code that drives its switches.
pub fn detect(rom: &[u8]) -> (Mapper, bool) {
    // A RAM window hides the ROM under it: dumps of such boards repeat the first 128 bytes of every 4 KiB bank in
    // the next 128.
    let superchip = rom.len() >= 0x2000
        && rom
            .as_chunks::<0x1000>()
            .0
            .iter()
            .all(|bank| bank[..0x80] == bank[0x80..0x100]);
    // STA $xxxx / LDA $xxxx of an address whose high byte is $1F, $3F... (the cartridge's mirrors)
    let touches = |low: u8| {
        rom.windows(3)
            .filter(|w| {
                matches!(w[0], 0x8d | 0xad | 0x2c | 0x0c) && w[1] == low && w[2] & 0x1f == 0x1f
            })
            .count()
    };
    let tigervision = count(rom, &[0x85, 0x3f]) >= 2;
    match rom.len() {
        0..=0x1000 => (Mapper::Plain, false),
        0x2000 => {
            let e0 = (0xe0..=0xf7).map(touches).sum::<usize>();
            let f8 = touches(0xf8) + touches(0xf9);
            let fe = [
                &[0x20, 0x00, 0xd0, 0xc6, 0xc5][..],
                &[0x20, 0xc3, 0xf8, 0xa5, 0x82],
                &[0xd0, 0xfb, 0x20, 0x73, 0xfe],
                &[0x20, 0x00, 0xf0, 0x84, 0xd6],
            ]
            .iter()
            .any(|p| count(rom, p) > 0);
            let ua = count(rom, &[0x8d, 0x40, 0x02]) + count(rom, &[0xad, 0x40, 0x02]) > 0;
            if fe {
                (Mapper::Fe, false)
            } else if f8 >= 2 {
                (Mapper::F8, superchip)
            } else if e0 >= 3 {
                (Mapper::E0, false)
            } else if tigervision {
                (Mapper::ThreeF, false)
            } else if ua && f8 == 0 {
                (Mapper::Ua, false)
            } else {
                (Mapper::F8, superchip)
            }
        }
        0x3000 => (Mapper::Fa, false),
        0x4000 => {
            let e7 = (0xe0..=0xeb).map(touches).sum::<usize>();
            let f6 = (0xf6..=0xf9).map(touches).sum::<usize>();
            if e7 >= 3 && e7 > f6 {
                (Mapper::E7, false)
            } else {
                (Mapper::F6, superchip)
            }
        }
        0x8000 if tigervision && (0xf4..=0xfb).map(touches).sum::<usize>() < 2 => {
            (Mapper::ThreeF, false)
        }
        0x8000 => (Mapper::F4, superchip),
        0x10000 => (Mapper::F0, false),
        _ => (Mapper::ThreeF, false),
    }
}

impl Cartridge {
    pub fn new(rom: Vec<u8>, mapper: Option<Mapper>) -> Result<Self, String> {
        if rom.is_empty() || rom.len() > 0x80000 {
            return Err(format!(
                "a 2600 cartridge of {} bytes is not possible",
                rom.len()
            ));
        }
        // Small dumps repeat to fill the 4 KiB window.
        let mut rom = rom;
        if rom.len() < 0x1000 {
            if !rom.len().is_power_of_two() {
                return Err(format!("unsupported 2600 cartridge size {}", rom.len()));
            }
            while rom.len() < 0x800 {
                rom.extend_from_within(..);
            }
        }
        let (found, superchip) = detect(&rom);
        let mapper = mapper.unwrap_or(found);
        // Pitfall II and other dumps with bytes past the program: keep the boards' sizes.
        let needed = match mapper {
            Mapper::F8 | Mapper::E0 | Mapper::Fe | Mapper::Ua => 0x2000,
            Mapper::Fa => 0x3000,
            Mapper::F6 | Mapper::E7 => 0x4000,
            Mapper::F4 => 0x8000,
            Mapper::F0 => 0x10000,
            Mapper::Plain | Mapper::ThreeF | Mapper::Cv => 0x800,
        };
        if rom.len() < needed {
            return Err(format!(
                "this cartridge board needs {needed} bytes, the file has {}",
                rom.len()
            ));
        }
        let ram = match mapper {
            Mapper::Fa => 256,
            Mapper::E7 => 2048,
            Mapper::Cv => 1024,
            _ if superchip => 128,
            _ => 0,
        };
        let bank = match mapper {
            // F8 games expect to start in either bank; the last one is the safe choice.
            Mapper::F8 => [1, 0, 0],
            Mapper::E0 => [4, 5, 6],
            _ => [0; 3],
        };
        Ok(Self {
            rom,
            mapper,
            superchip,
            bank,
            ram: vec![0; ram],
            armed: false,
        })
    }

    fn banked(&self, bank: usize, size: usize, offset: u16) -> u8 {
        let at = (bank * size + usize::from(offset) % size) % self.rom.len();
        self.rom[at]
    }

    /// The byte at `address` (13 bits, in the cartridge's half) without side effects.
    pub fn peek(&self, address: u16) -> u8 {
        let a = address & 0x0fff;
        let at = usize::from(a);
        if self.superchip && (0x80..0x100).contains(&a) {
            return self.ram[at - 0x80];
        }
        match self.mapper {
            Mapper::Plain => self.rom[at % self.rom.len()],
            Mapper::F8 | Mapper::F6 | Mapper::F4 | Mapper::F0 | Mapper::Ua | Mapper::Fe => {
                self.banked(usize::from(self.bank[0]), 0x1000, a)
            }
            Mapper::Fa if (0x100..0x200).contains(&a) => self.ram[at - 0x100],
            Mapper::Fa => self.banked(usize::from(self.bank[0]), 0x1000, a),
            Mapper::E0 => {
                let bank = if a >= 0xc00 {
                    7
                } else {
                    usize::from(self.bank[at >> 10])
                };
                self.banked(bank, 0x400, a)
            }
            Mapper::ThreeF => {
                let last = self.rom.len() / 0x800 - 1;
                let bank = if a >= 0x800 {
                    last
                } else {
                    usize::from(self.bank[0])
                };
                self.banked(bank, 0x800, a)
            }
            Mapper::E7 => match a {
                0x000..=0x7ff if self.bank[0] == 7 => match a {
                    0x400..=0x7ff => self.ram[at - 0x400],
                    _ => 0xff,
                },
                0x000..=0x7ff => self.banked(usize::from(self.bank[0]), 0x800, a),
                0x900..=0x9ff => self.ram[1024 + usize::from(self.bank[1]) * 256 + at - 0x900],
                _ => self.banked(7, 0x800, a),
            },
            Mapper::Cv => match a {
                0x000..=0x3ff => self.ram[at],
                _ => self.rom[at % 0x800],
            },
        }
    }

    /// An access to any address of the bus: the boards watch outside their half too.
    /// `data` is the byte on the bus, `write` whether the CPU drives it.
    pub fn access(&mut self, address: u16, data: u8, write: bool) {
        let address = address & 0x1fff;
        match self.mapper {
            Mapper::Fe => {
                if self.armed {
                    // the high byte of the target: $Fx is bank 0, $Dx bank 1
                    self.bank[0] = u8::from(data & 0x20 == 0);
                }
                self.armed = address == 0x01fe;
                return;
            }
            Mapper::ThreeF => {
                if write && address <= 0x3f {
                    self.bank[0] = (usize::from(data) % (self.rom.len() / 0x800)) as u8;
                }
                return;
            }
            Mapper::Ua => {
                match address & 0x1260 {
                    0x0220 => self.bank[0] = 0,
                    0x0240 => self.bank[0] = 1,
                    _ => {}
                }
                return;
            }
            _ => {}
        }
        if address & 0x1000 == 0 {
            return;
        }
        let a = address & 0x0fff;
        if write {
            let at = usize::from(a);
            match self.mapper {
                _ if self.superchip && a < 0x80 => self.ram[at] = data,
                Mapper::Fa if a < 0x100 => self.ram[at] = data,
                Mapper::Cv if (0x400..0x800).contains(&a) => self.ram[at - 0x400] = data,
                Mapper::E7 if self.bank[0] == 7 && a < 0x400 => self.ram[at] = data,
                Mapper::E7 if (0x800..0x900).contains(&a) => {
                    self.ram[1024 + usize::from(self.bank[1]) * 256 + at - 0x800] = data;
                }
                _ => {}
            }
        }
        match self.mapper {
            Mapper::F8 if (0xff8..=0xff9).contains(&a) => self.bank[0] = (a - 0xff8) as u8,
            Mapper::F6 if (0xff6..=0xff9).contains(&a) => self.bank[0] = (a - 0xff6) as u8,
            Mapper::F4 if (0xff4..=0xffb).contains(&a) => self.bank[0] = (a - 0xff4) as u8,
            Mapper::Fa if (0xff8..=0xffa).contains(&a) => self.bank[0] = (a - 0xff8) as u8,
            Mapper::F0 if a == 0xff0 => self.bank[0] = (self.bank[0] + 1) & 15,
            Mapper::E0 if (0xfe0..=0xff7).contains(&a) => {
                let n = a - 0xfe0;
                self.bank[usize::from(n >> 3)] = (n & 7) as u8;
            }
            Mapper::E7 if (0xfe0..=0xfe7).contains(&a) => self.bank[0] = (a & 7) as u8,
            Mapper::E7 if (0xfe8..=0xfeb).contains(&a) => self.bank[1] = (a & 3) as u8,
            _ => {}
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let limit = match self.mapper {
            Mapper::F8 | Mapper::Fe | Mapper::Ua => 1,
            Mapper::Fa => 2,
            Mapper::F6 => 3,
            Mapper::F4 | Mapper::E7 | Mapper::E0 => 7,
            Mapper::F0 => 15,
            _ => u8::MAX,
        };
        let ram = match self.mapper {
            Mapper::Fa => 256,
            Mapper::E7 => 2048,
            Mapper::Cv => 1024,
            _ if self.superchip => 128,
            _ => 0,
        };
        if self.ram.len() != ram
            || self.bank[0] > limit
            || (self.mapper == Mapper::E7 && self.bank[1] > 3)
        {
            return Err("invalid 2600 cartridge state".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(banks: usize, size: usize) -> Vec<u8> {
        (0..banks * size).map(|i| (i / size) as u8).collect()
    }

    #[test]
    fn hotspots_switch_banks() {
        let mut cart = Cartridge::new(rom(4, 0x1000), Some(Mapper::F6)).unwrap();
        cart.access(0x1ff8, 0, false);
        assert_eq!(cart.peek(0x1200), 2);
        let mut cart = Cartridge::new(rom(8, 0x400), Some(Mapper::E0)).unwrap();
        cart.access(0x1fe3, 0, false);
        cart.access(0x1fe9, 0, false);
        assert_eq!(
            (cart.peek(0x1000), cart.peek(0x1400), cart.peek(0x1c00)),
            (3, 1, 7)
        );
        let mut cart = Cartridge::new(rom(4, 0x800), Some(Mapper::ThreeF)).unwrap();
        cart.access(0x3f, 2, true);
        assert_eq!((cart.peek(0x1000), cart.peek(0x1800)), (2, 3));
        let mut cart = Cartridge::new(rom(2, 0x1000), Some(Mapper::Fe)).unwrap();
        cart.access(0x01fe, 0, false);
        cart.access(0x01ff, 0xd0, false);
        assert_eq!(cart.peek(0x1000), 1);
    }

    #[test]
    fn sizes_are_checked_and_small_parts_repeat() {
        assert_eq!(
            Cartridge::new(vec![9; 0x800], None).unwrap().peek(0x1fff),
            9
        );
        assert!(Cartridge::new(vec![0; 0x1000], Some(Mapper::F8)).is_err());
        // 256 banks of 2 KiB: the bank number does not fit a byte
        let mut cart = Cartridge::new(vec![0; 0x80000], Some(Mapper::ThreeF)).unwrap();
        cart.access(0x3f, 0xff, true);
        assert!(Cartridge::new(Vec::new(), None).is_err());
    }
}
