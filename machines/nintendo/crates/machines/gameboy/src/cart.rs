//! Cartridges and their bank chips (facts GC1-GC6).

use serde::{Deserialize, Serialize};

const ROM_BANK: usize = 0x4000;
const RAM_BANK: usize = 0x2000;
/// Clocks of a second, which the calendar chip counts.
const SECOND: u32 = 4_194_304;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    None,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
}

#[derive(Clone)]
pub struct Cart {
    rom: Vec<u8>,
    chip: Chip,
    battery: bool,
    has_clock: bool,
    rumble: bool,
    pub state: State,
}

/// What of a cartridge changes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub ram: Vec<u8>,
    ram_on: bool,
    /// The bank register for `$4000-$7FFF`, and the second register (RAM bank, or the upper ROM bits).
    bank: u16,
    upper: u8,
    mode: bool,
    clock: Clock,
}

/// The MBC3's calendar: seconds, minutes, hours, days, flags.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Clock {
    now: [u8; 5],
    latched: [u8; 5],
    /// The last value written to the latch register.
    latch: u8,
    clocks: u32,
}

const HALTED: u8 = 0x40;
const DAY_CARRY: u8 = 0x80;

impl Clock {
    fn second(&mut self) {
        let [s, m, h, day, flags] = &mut self.now;
        // each counter has only its own bits, so one set above its limit runs on to its end without a carry
        *s = (*s + 1) & 63;
        if *s != 60 {
            return;
        }
        *s = 0;
        *m = (*m + 1) & 63;
        if *m != 60 {
            return;
        }
        *m = 0;
        *h = (*h + 1) & 31;
        if *h != 24 {
            return;
        }
        *h = 0;
        *day = day.wrapping_add(1);
        if *day == 0 {
            if *flags & 1 != 0 {
                *flags |= DAY_CARRY;
            }
            *flags ^= 1;
        }
    }

    fn write(&mut self, register: usize, value: u8) {
        self.now[register] = value & [63, 63, 31, 255, 0xC1][register];
        if register == 0 {
            self.clocks = 0;
        }
    }
}

impl Cart {
    pub fn new(rom: Vec<u8>) -> Result<Self, String> {
        if rom.len() < 2 * ROM_BANK || rom.len() > 512 * ROM_BANK {
            return Err(format!(
                "a Game Boy cartridge has 32 KB to 8 MB, this file has {} bytes",
                rom.len()
            ));
        }
        let kind = rom[0x147];
        let chip = match kind {
            0x00 | 0x08 | 0x09 => Chip::None,
            0x01..=0x03 => Chip::Mbc1,
            0x05 | 0x06 => Chip::Mbc2,
            0x0F..=0x13 => Chip::Mbc3,
            0x19..=0x1E => Chip::Mbc5,
            _ => {
                let name = match kind {
                    0x0B..=0x0D => "MMM01",
                    0x20 => "MBC6",
                    0x22 => "MBC7",
                    0xFC => "Game Boy Camera",
                    0xFD => "TAMA5",
                    0xFE => "HuC3",
                    0xFF => "HuC1",
                    _ => {
                        return Err(format!(
                            "this is no Game Boy cartridge: its header names the unknown type ${kind:02X}"
                        ));
                    }
                };
                return Err(format!("cartridges with the {name} chip are not supported"));
            }
        };
        let ram = match (chip, rom[0x149]) {
            (Chip::Mbc2, _) => 0x200,
            (_, 0x02) => RAM_BANK,
            (_, 0x03) => 4 * RAM_BANK,
            (_, 0x04) => 16 * RAM_BANK,
            (_, 0x05) => 8 * RAM_BANK,
            _ => 0,
        };
        Ok(Self {
            rom,
            chip,
            battery: matches!(kind, 0x03 | 0x06 | 0x09 | 0x0F | 0x10 | 0x13 | 0x1B | 0x1E),
            has_clock: matches!(kind, 0x0F | 0x10),
            rumble: matches!(kind, 0x1C..=0x1E),
            state: State {
                ram: vec![0; ram],
                bank: 1,
                ..State::default()
            },
        })
    }

    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    pub fn chip(&self) -> Chip {
        self.chip
    }

    /// Whether the header says the game knows the Game Boy Color.
    pub fn for_color(&self) -> bool {
        self.rom[0x143] & 0x80 != 0
    }

    pub fn title(&self) -> String {
        self.rom[0x134..0x143]
            .iter()
            .take_while(|b| (0x20..0x7F).contains(*b))
            .map(|b| char::from(*b))
            .collect()
    }

    /// The ROM bank at `$0000` and at `$4000`, and the RAM bank, before they are cut to what the cartridge has.
    pub fn banks(&self) -> (usize, usize, usize) {
        let s = &self.state;
        let (bank, upper) = (usize::from(s.bank), usize::from(s.upper));
        match self.chip {
            Chip::None => (0, 1, 0),
            Chip::Mbc1 => {
                let low = if s.mode { upper << 5 } else { 0 };
                (low, upper << 5 | bank, if s.mode { upper } else { 0 })
            }
            Chip::Mbc2 => (0, bank, 0),
            Chip::Mbc3 | Chip::Mbc5 => (0, bank, upper),
        }
    }

    pub fn read_rom(&self, address: u16) -> u8 {
        let (low, high, _) = self.banks();
        let bank = if address < 0x4000 { low } else { high };
        let at = bank * ROM_BANK + usize::from(address) % ROM_BANK;
        self.rom
            .get(at % self.rom.len().next_power_of_two())
            .copied()
            .unwrap_or(0xFF)
    }

    /// The register of the calendar the RAM window shows, if any.
    fn clock_register(&self) -> Option<usize> {
        (self.has_clock && (8..13).contains(&self.state.upper))
            .then(|| usize::from(self.state.upper) - 8)
    }

    fn ram_index(&self, address: u16) -> Option<usize> {
        if self.state.ram.is_empty() || self.chip == Chip::Mbc3 && self.state.upper > 7 {
            return None;
        }
        let at = self.banks().2 * RAM_BANK + usize::from(address) % RAM_BANK;
        Some(at % self.state.ram.len())
    }

    pub fn read_ram(&self, address: u16) -> u8 {
        if !self.state.ram_on && self.chip != Chip::None {
            return 0xFF;
        }
        if let Some(r) = self.clock_register() {
            return self.state.clock.latched[r];
        }
        let v = self.ram_index(address).map_or(0xFF, |i| self.state.ram[i]);
        if self.chip == Chip::Mbc2 { v | 0xF0 } else { v }
    }

    pub fn write_ram(&mut self, address: u16, value: u8) {
        if !self.state.ram_on && self.chip != Chip::None {
            return;
        }
        if let Some(r) = self.clock_register() {
            self.state.clock.write(r, value);
        } else if let Some(i) = self.ram_index(address) {
            self.state.ram[i] = value;
        }
    }

    pub fn write_rom(&mut self, address: u16, value: u8) {
        let s = &mut self.state;
        let on = value & 15 == 10;
        match (self.chip, address >> 12) {
            (Chip::None, _) => {}
            (Chip::Mbc2, 0..4) => {
                if address & 0x100 == 0 {
                    s.ram_on = on;
                } else {
                    s.bank = u16::from(value & 15).max(1);
                }
            }
            (Chip::Mbc2, _) => {}
            (Chip::Mbc5, 0 | 1) => s.ram_on = value == 10,
            (_, 0 | 1) => s.ram_on = on,
            (Chip::Mbc1, 2 | 3) => s.bank = u16::from(value & 31).max(1),
            (Chip::Mbc1, 4 | 5) => s.upper = value & 3,
            (Chip::Mbc1, _) => s.mode = value & 1 != 0,
            (Chip::Mbc3, 2 | 3) => s.bank = u16::from(value).max(1),
            (Chip::Mbc3, 4 | 5) => s.upper = value & 15,
            (Chip::Mbc3, _) => {
                if s.clock.latch == 0 && value == 1 {
                    s.clock.latched = s.clock.now;
                }
                s.clock.latch = value;
            }
            (Chip::Mbc5, 2) => s.bank = s.bank & 0x100 | u16::from(value),
            (Chip::Mbc5, 3) => s.bank = s.bank & 0xFF | u16::from(value & 1) << 8,
            // with a motor the fourth bit is its switch
            (Chip::Mbc5, 4 | 5) => s.upper = value & if self.rumble { 7 } else { 15 },
            (Chip::Mbc5, _) => {}
        }
    }

    pub fn tick(&mut self, clocks: u32) {
        if !self.has_clock || self.state.clock.now[4] & HALTED != 0 {
            return;
        }
        let c = &mut self.state.clock;
        c.clocks += clocks;
        while c.clocks >= SECOND {
            c.clocks -= SECOND;
            c.second();
        }
    }

    /// What the battery keeps: the RAM, then the calendar's five registers.
    pub fn saved(&self) -> Option<Vec<u8>> {
        let mut out = self.state.ram.clone();
        if self.has_clock {
            out.extend(self.state.clock.now);
        }
        (self.battery && !out.is_empty()).then_some(out)
    }

    /// Takes a battery file; a shorter or longer one fills what it can. Other emulators' files differ behind the RAM only.
    pub fn restore(&mut self, bytes: &[u8]) {
        let n = self.state.ram.len().min(bytes.len());
        self.state.ram[..n].copy_from_slice(&bytes[..n]);
        if self.has_clock && bytes.len() == self.state.ram.len() + 5 {
            for (i, v) in bytes[n..].iter().enumerate() {
                self.state.clock.write(i, *v);
            }
        }
    }

    pub fn check_state(&self, s: &State) -> Result<(), String> {
        if s.ram.len() != self.state.ram.len() || s.clock.clocks >= SECOND {
            return Err("the cartridge's state does not fit".to_string());
        }
        Ok(())
    }
}
