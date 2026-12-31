//! Cartridges: plain ROMs and the four bank chips most games use (facts CA1-CA5).

use konami_scc::Scc;
use serde::{Deserialize, Serialize};

const BANK: usize = 0x2000;
/// The largest cartridge: 512 banks of 8 KB would not fit the bank registers' eight bits.
const MAX_ROM: usize = 256 * 2 * BANK;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapper {
    /// No bank chip: the ROM starts at this address.
    Plain(u16),
    /// Konami's own: 8 KB banks, the first fixed, registers at `$6000`, `$8000`, `$A000`.
    Konami,
    /// Konami's with the SCC: 8 KB banks, registers at `$5000`, `$7000`, `$9000`, `$B000`.
    KonamiScc,
    /// ASCII's 8 KB banks: registers at `$6000`, `$6800`, `$7000`, `$7800`.
    Ascii8,
    /// ASCII's 16 KB banks: registers at `$6000` and `$7000`.
    Ascii16,
}

impl Mapper {
    /// The mapper an option names; `None` for `auto` and unknown names.
    pub fn named(name: &str, rom: &[u8]) -> Option<Self> {
        Some(match name {
            "plain" => Mapper::Plain(plain_start(rom)),
            "konami" => Mapper::Konami,
            "konami-scc" => Mapper::KonamiScc,
            "ascii8" => Mapper::Ascii8,
            "ascii16" => Mapper::Ascii16,
            _ => return None,
        })
    }

    /// Up to 48 KB a cartridge needs no bank chip. For a larger one the program itself tells: it stores to its chip's registers
    /// (`LD (nn),A`), and each chip has registers at addresses of its own.
    pub fn guess(rom: &[u8]) -> Self {
        if rom.len() <= 0xC000 || rom.len() == 0x10000 && !rom.starts_with(b"AB") {
            return Mapper::Plain(plain_start(rom));
        }
        let mut votes = [
            (Mapper::Konami, 0),
            (Mapper::KonamiScc, 0),
            (Mapper::Ascii8, 0),
            (Mapper::Ascii16, 0),
        ];
        for w in rom.windows(3).filter(|w| w[0] == 0x32) {
            let who: &[usize] = match u16::from_le_bytes([w[1], w[2]]) {
                0x5000 | 0x9000 | 0xB000 => &[1],
                0x4000 | 0x8000 | 0xA000 => &[0],
                0x6800 | 0x7800 => &[2],
                0x6000 => &[0, 2, 3],
                0x7000 => &[1, 2, 3],
                0x77FF => &[3],
                _ => &[],
            };
            for i in who {
                votes[*i].1 += 1;
            }
        }
        // on a tie the 16 KB chip: the registers it has are a part of the 8 KB one's
        votes
            .iter()
            .rev()
            .fold(
                (Mapper::Ascii16, 0),
                |best, v| if v.1 > best.1 { *v } else { best },
            )
            .0
    }
}

/// Where a ROM without a bank chip belongs: its header says where its program starts.
fn plain_start(rom: &[u8]) -> u16 {
    let word = |at: usize| {
        rom.get(at..at + 2)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
    };
    if rom.len() > 0x8000 {
        0x0000
    } else if !rom.starts_with(b"AB") {
        // the header may sit in the second page of a ROM that starts at 0
        if rom.get(0x4000..0x4002) == Some(b"AB") {
            0x0000
        } else {
            0x4000
        }
    } else if rom.len() <= 0x4000 && (word(2) >= 0x8000 || word(2) == 0 && word(8) >= 0x8000) {
        0x8000
    } else {
        0x4000
    }
}

#[derive(Clone)]
pub struct Cart {
    rom: Vec<u8>,
    mapper: Mapper,
    pub state: CartState,
}

/// What of a cartridge changes: the bank of each 8 KB from `$4000`, and the SCC.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CartState {
    banks: [u8; 4],
    scc: Option<Scc>,
}

impl Cart {
    pub fn new(rom: Vec<u8>, mapper: Mapper) -> Result<Self, String> {
        let limit = if matches!(mapper, Mapper::Plain(_)) {
            0x10000
        } else {
            MAX_ROM
        };
        if rom.is_empty() || rom.len() > limit {
            return Err(format!(
                "an MSX cartridge of this kind has 1 to {limit} bytes, this file has {}",
                rom.len()
            ));
        }
        let mut cart = Self {
            rom,
            mapper,
            state: CartState::default(),
        };
        cart.reset();
        Ok(cart)
    }

    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    pub fn mapper(&self) -> Mapper {
        self.mapper
    }

    pub fn scc(&self) -> Option<&Scc> {
        self.state.scc.as_ref()
    }

    pub fn banks(&self) -> [u8; 4] {
        self.state.banks
    }

    pub fn reset(&mut self) {
        self.state.banks = match self.mapper {
            Mapper::Konami | Mapper::KonamiScc => [0, 1, 2, 3],
            _ => [0; 4],
        };
        self.state.scc = (self.mapper == Mapper::KonamiScc).then(Scc::new);
    }

    /// The SCC takes the place of the ROM at `$9800-$9FFF` while the bank register there holds `$3F`.
    fn scc_at(&self, address: u16) -> bool {
        self.state.scc.is_some()
            && self.state.banks[2] & 0x3F == 0x3F
            && (0x9800..0xA000).contains(&address)
    }

    pub fn read(&self, address: u16) -> u8 {
        if self.scc_at(address) {
            return self
                .state
                .scc
                .as_ref()
                .map_or(0xFF, |s| s.read(address as u8));
        }
        let a = usize::from(address);
        let at = match self.mapper {
            Mapper::Plain(start) => {
                let Some(at) = a.checked_sub(usize::from(start)) else {
                    return 0xFF;
                };
                // a ROM smaller than a page repeats within it
                if self.rom.len() < 0x4000 && at < 0x4000 {
                    at % self.rom.len().next_power_of_two()
                } else {
                    at
                }
            }
            _ if !(0x4000..0xC000).contains(&address) => return 0xFF,
            Mapper::Ascii16 => {
                let bank = usize::from(self.state.banks[usize::from(address >= 0x8000)]);
                (bank * 2 * BANK + a % (2 * BANK)) % self.rom.len().next_power_of_two()
            }
            _ => {
                let bank = usize::from(self.state.banks[(a - 0x4000) / BANK]);
                (bank * BANK + a % BANK) % self.rom.len().next_power_of_two()
            }
        };
        self.rom.get(at).copied().unwrap_or(0xFF)
    }

    /// Whether the write went to a register.
    pub fn write(&mut self, address: u16, value: u8) -> bool {
        if self.scc_at(address) {
            if let Some(scc) = &mut self.state.scc {
                scc.write(address as u8, value);
            }
            return true;
        }
        let register = match (self.mapper, address) {
            (Mapper::Konami, 0x6000..0xC000) => (usize::from(address) - 0x4000) / BANK,
            (Mapper::KonamiScc, 0x4000..0xC000) if address & 0x1800 == 0x1000 => {
                (usize::from(address) - 0x4000) / BANK
            }
            (Mapper::Ascii8, 0x6000..0x8000) => usize::from(address >> 11 & 3),
            (Mapper::Ascii16, 0x6000..0x6800) => 0,
            (Mapper::Ascii16, 0x7000..0x7800) => 1,
            _ => return false,
        };
        self.state.banks[register] = value;
        true
    }

    pub fn tick(&mut self, clocks: u32) {
        if let Some(scc) = &mut self.state.scc {
            scc.tick(clocks);
        }
    }

    pub fn check_state(&self, state: &CartState) -> Result<(), String> {
        if state.scc.is_some() != self.state.scc.is_some() {
            return Err("the cartridge has another sound chip".to_string());
        }
        state.scc.as_ref().map_or(Ok(()), Scc::check_state)
    }
}
