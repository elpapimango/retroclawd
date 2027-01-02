//! The command state machine of AMD's flash chips on Commodore cartridges: the 29F040B (EasyFlash, Final Expansion),
//! 29F010 (Retro Replay), 29F032B (Vic Flash Plugin) and S29GL064 (UltiMem). Follows the command set in the
//! datasheet as VICE's `flash040core.c` models it (read as a reference, see
//! `CREDITS.md`): unlock cycles `$AA`/`$55` at `$555`/`$2AA`, autoselect,
//! byte program (bits only go 1 -> 0), sector and chip erase with their
//! timeouts, and the DQ6 toggle / DQ7 status bits while busy.
//!
//! The chip holds no data of its own: the caller passes the 512 KB array so
//! it stays in the cartridge's ROM vectors.

use serde::{Deserialize, Serialize};

pub const FLASH_SIZE: usize = 0x80000;
/// Cycles the erase command waits for another sector before it starts.
const ERASE_TIMEOUT_CYCLES: u32 = 50;

/// Which chip it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Model {
    #[default]
    Am29F040B,
    Am29F010,
    /// With the address lines A0 and A1 swapped, as on the Vic Flash Plugin.
    Am29F032BSwapped,
    S29GL064N,
}

struct Facts {
    size: usize,
    sector: usize,
    /// The unlock addresses and the lines that are compared.
    unlock: [usize; 2],
    lines: usize,
    device: u8,
    /// The address the device code is read at.
    device_at: usize,
    toggle: u8,
    erase_sector: u32,
    erase_chip: u32,
}

impl Model {
    const fn facts(self) -> Facts {
        const F040: Facts = Facts {
            size: FLASH_SIZE,
            sector: 0x10000,
            unlock: [0x555, 0x2AA],
            lines: 0x7FF,
            device: 0xA4,
            device_at: 1,
            toggle: 0x40,
            erase_sector: 1_000_000,
            erase_chip: 8_000_000,
        };
        match self {
            Model::Am29F040B => F040,
            Model::Am29F010 => Facts {
                size: 0x20000,
                sector: 0x4000,
                unlock: [0x5555, 0x2AAA],
                lines: 0x7FFF,
                device: 0x20,
                erase_chip: 1_000_000,
                ..F040
            },
            Model::Am29F032BSwapped => Facts {
                size: 0x40_0000,
                unlock: [0x556, 0x2A9],
                device: 0x41,
                device_at: 2,
                toggle: 0x44,
                erase_chip: 64_000_000,
                ..F040
            },
            Model::S29GL064N => Facts {
                size: 0x80_0000,
                unlock: [0xAAA, 0x555],
                lines: 0xFFF,
                device: 0x7E,
                device_at: 2,
                erase_sector: 500_000,
                erase_chip: 64_000_000,
                ..F040
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum State {
    Read,
    Magic1,
    Magic2,
    Autoselect,
    ByteProgram,
    ByteProgramError,
    EraseMagic1,
    EraseMagic2,
    EraseSelect,
    ChipErase,
    SectorEraseTimeout,
    SectorErase,
    SectorEraseSuspend,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flash040 {
    state: State,
    base_state: State,
    program_byte: u8,
    last_read: u8,
    /// One bit per sector queued for erase.
    erase_mask: u128,
    /// Cycles until the pending erase step happens.
    countdown: Option<u32>,
    /// Flips on every status read (DQ6 while programming).
    toggle: bool,
    #[serde(skip)]
    model: Model,
}

impl Default for Flash040 {
    fn default() -> Self {
        Self::new()
    }
}

impl Flash040 {
    /// The command state for the debugger's dump: 0 reading, 1-2 unlocking, 3 autoselect, 4-5 programming a byte, 6-7
    /// unlocking an erase, 8 choosing what to erase, 9 erasing the chip, 10-12 erasing sectors.
    pub fn state_number(&self) -> u8 {
        self.state as u8
    }

    pub fn new() -> Self {
        Self {
            state: State::Read,
            base_state: State::Read,
            program_byte: 0,
            last_read: 0,
            erase_mask: 0,
            countdown: None,
            toggle: false,
            model: Model::Am29F040B,
        }
    }

    /// The 29F010 of a Retro Replay.
    pub fn new_010() -> Self {
        Self::of(Model::Am29F010)
    }

    pub fn of(model: Model) -> Self {
        Self {
            model,
            ..Self::new()
        }
    }

    /// The state does not say which chip it is of.
    pub fn restored_as_010(&mut self) {
        self.restored_as(Model::Am29F010);
    }

    pub fn restored_as(&mut self, model: Model) {
        self.model = model;
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn size(&self) -> usize {
        self.model.facts().size
    }

    fn sector_size(&self) -> usize {
        self.model.facts().sector
    }

    /// The reset line / `$F0` command: back to array-read mode.
    pub fn reset(&mut self) {
        *self = Self {
            model: self.model,
            ..Self::new()
        };
    }

    /// True while a command sequence or erase is in progress.
    pub fn busy(&self) -> bool {
        self.state != State::Read && self.state != State::Autoselect
    }

    fn magic_1(&self, addr: usize) -> bool {
        let facts = self.model.facts();
        addr & facts.lines == facts.unlock[0]
    }

    fn magic_2(&self, addr: usize) -> bool {
        let facts = self.model.facts();
        addr & facts.lines == facts.unlock[1]
    }

    /// A bus read. Reads during a command show chip status instead of data.
    pub fn read(&mut self, data: &[u8], addr: usize) -> u8 {
        let addr = addr % self.size();
        let value = match self.state {
            State::Autoselect => match addr & 0xFF {
                0 => 0x01, // manufacturer: AMD
                at if at == self.model.facts().device_at => self.model.facts().device,
                1 | 2 if self.model != Model::S29GL064N => 0, // sector protection
                _ => data[addr],
            },
            State::ByteProgramError => {
                self.toggle = !self.toggle;
                // DQ7 = inverse of the data, DQ6 toggles, DQ5 = timeout.
                ((self.program_byte ^ 0x80) & 0x80) | (u8::from(self.toggle) << 6) | (1 << 5)
            }
            State::SectorEraseSuspend
            | State::ChipErase
            | State::SectorErase
            | State::SectorEraseTimeout => {
                let mut v = self.program_byte;
                self.program_byte ^= self.model.facts().toggle;
                if self.state != State::SectorEraseTimeout {
                    v |= 0x08; // DQ3: the erase timer has expired
                }
                v
            }
            _ => data[addr],
        };
        self.last_read = value;
        value
    }

    /// A bus write. Returns `true` when the array changed.
    pub fn store(&mut self, data: &mut [u8], addr: usize, byte: u8) -> bool {
        let addr = addr % self.size();
        let mut changed = false;
        match self.state {
            State::Read => {
                if self.magic_1(addr) && byte == 0xAA {
                    self.state = State::Magic1;
                }
            }
            State::Magic1 => {
                self.state = if self.magic_2(addr) && byte == 0x55 {
                    State::Magic2
                } else {
                    self.base_state
                };
            }
            State::Magic2 => {
                self.state = if self.magic_1(addr) {
                    match byte {
                        0x90 => {
                            self.base_state = State::Autoselect;
                            State::Autoselect
                        }
                        0xF0 => {
                            self.base_state = State::Read;
                            State::Read
                        }
                        0xA0 => State::ByteProgram,
                        0x80 => State::EraseMagic1,
                        _ => self.base_state,
                    }
                } else {
                    self.base_state
                };
            }
            State::ByteProgram => {
                let old = data[addr];
                let new = old & byte;
                self.program_byte = byte;
                data[addr] = new;
                changed = true;
                self.state = if new == byte {
                    self.base_state
                } else {
                    State::ByteProgramError
                };
            }
            State::EraseMagic1 => {
                self.state = if self.magic_1(addr) && byte == 0xAA {
                    State::EraseMagic2
                } else {
                    self.base_state
                };
            }
            State::EraseMagic2 => {
                self.state = if self.magic_2(addr) && byte == 0x55 {
                    State::EraseSelect
                } else {
                    self.base_state
                };
            }
            State::EraseSelect => {
                if self.magic_1(addr) && byte == 0x10 {
                    self.state = State::ChipErase;
                    self.program_byte = 0;
                    self.countdown = Some(self.model.facts().erase_chip);
                } else if byte == 0x30 {
                    self.erase_mask |= 1 << (addr / self.sector_size());
                    self.program_byte = 0;
                    self.state = State::SectorEraseTimeout;
                    self.countdown = Some(ERASE_TIMEOUT_CYCLES);
                } else {
                    self.state = self.base_state;
                }
            }
            State::SectorEraseTimeout => {
                if byte == 0x30 {
                    self.erase_mask |= 1 << (addr / self.sector_size());
                } else {
                    self.state = self.base_state;
                    self.erase_mask = 0;
                    self.countdown = None;
                }
            }
            State::SectorErase => {
                if byte == 0xB0 {
                    self.state = State::SectorEraseSuspend;
                    self.countdown = None;
                }
            }
            State::SectorEraseSuspend => {
                if byte == 0x30 {
                    self.state = State::SectorErase;
                    self.countdown = Some(self.model.facts().erase_sector);
                }
            }
            State::ByteProgramError | State::Autoselect => {
                if self.magic_1(addr) && byte == 0xAA {
                    self.state = State::Magic1;
                }
                if byte == 0xF0 {
                    self.state = State::Read;
                    self.base_state = State::Read;
                }
            }
            State::ChipErase => {}
        }
        changed
    }

    /// Advances an erase in progress. Returns `true` when the array changed.
    pub fn tick(&mut self, data: &mut [u8], cycles: u32) -> bool {
        let Some(left) = self.countdown else {
            return false;
        };
        if cycles < left {
            self.countdown = Some(left - cycles);
            return false;
        }
        self.countdown = None;
        match self.state {
            State::SectorEraseTimeout => {
                self.state = State::SectorErase;
                self.countdown = Some(self.model.facts().erase_sector);
                false
            }
            State::SectorErase => {
                let sector =
                    (0..self.size() / self.sector_size()).find(|s| self.erase_mask & (1 << s) != 0);
                let mut changed = false;
                if let Some(s) = sector {
                    data[s * self.sector_size()..(s + 1) * self.sector_size()].fill(0xFF);
                    self.erase_mask &= !(1 << s);
                    changed = true;
                }
                if self.erase_mask != 0 {
                    self.countdown = Some(self.model.facts().erase_sector);
                } else {
                    self.state = self.base_state;
                }
                changed
            }
            State::ChipErase => {
                data[..self.size()].fill(0xFF);
                self.state = self.base_state;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip() -> (Flash040, Vec<u8>) {
        (Flash040::new(), vec![0xFF; FLASH_SIZE])
    }

    fn unlock(f: &mut Flash040, d: &mut [u8]) {
        f.store(d, 0x555, 0xAA);
        f.store(d, 0x2AA, 0x55);
    }

    fn program(f: &mut Flash040, d: &mut [u8], addr: usize, byte: u8) {
        unlock(f, d);
        f.store(d, 0x555, 0xA0);
        f.store(d, addr, byte);
    }

    fn programming_clears_bits_and_returns_to_read_mode() {
        let (mut f, mut d) = chip();
        program(&mut f, &mut d, 0x1234, 0x5A);
        assert_eq!(f.read(&d, 0x1234), 0x5A);
        // Programming can only clear bits: 0x5A & 0xF0 = 0x50, not 0xF0 -> error state.
        program(&mut f, &mut d, 0x1234, 0xF0);
        assert_eq!(d[0x1234], 0x50);
        assert!(f.busy(), "a failed program leaves the error status up");
        let status = f.read(&d, 0x1234);
        assert_eq!(status & 0x20, 0x20, "DQ5 timeout flag");
        f.store(&mut d, 0, 0xF0); // reset command
        assert_eq!(f.read(&d, 0x1234), 0x50);
    }

    #[test]
    fn autoselect_reports_amd_and_the_device_code_until_reset() {
        let (mut f, mut d) = chip();
        unlock(&mut f, &mut d);
        f.store(&mut d, 0x555, 0x90);
        assert_eq!((f.read(&d, 0), f.read(&d, 1)), (0x01, 0xA4));
        f.store(&mut d, 0, 0xF0);
        assert_eq!(f.read(&d, 0), 0xFF);
    }

    fn a_wrong_unlock_sequence_does_nothing() {
        let (mut f, mut d) = chip();
        f.store(&mut d, 0x555, 0xAA);
        f.store(&mut d, 0x2AA, 0x54);
        f.store(&mut d, 0x555, 0xA0);
        f.store(&mut d, 0x10, 0x00);
        assert_eq!(d[0x10], 0xFF);
    }
    /// Merged (every check kept): `a_wrong_unlock_sequence_does_nothing`, `programming_clears_bits_and_returns_to_read_mode`.
    #[test]
    fn programming_cases() {
        a_wrong_unlock_sequence_does_nothing();
        programming_clears_bits_and_returns_to_read_mode();
    }

    #[test]
    fn sector_erase_waits_then_clears_only_that_sector() {
        let (mut f, mut d) = chip();
        d[0x0005] = 0x00;
        d[0x10005] = 0x00;
        unlock(&mut f, &mut d);
        f.store(&mut d, 0x555, 0x80);
        unlock(&mut f, &mut d);
        f.store(&mut d, 0x10000, 0x30); // sector 1
        assert!(f.busy());
        assert_eq!(d[0x10005], 0x00, "nothing is erased immediately");
        // DQ3 clear while the timeout window is open.
        assert_eq!(f.read(&d, 0x10000) & 0x08, 0);
        assert!(!f.tick(&mut d, ERASE_TIMEOUT_CYCLES));
        assert_eq!(f.read(&d, 0x10000) & 0x08, 0x08);
        assert!(f.tick(&mut d, 1_000_000));
        assert_eq!(d[0x10005], 0xFF);
        assert_eq!(d[0x0005], 0x00, "other sectors are untouched");
        assert!(!f.busy());
    }

    #[test]
    fn chip_erase_clears_everything_after_its_delay() {
        let (mut f, mut d) = chip();
        d[0x7FFFF] = 0;
        unlock(&mut f, &mut d);
        f.store(&mut d, 0x555, 0x80);
        unlock(&mut f, &mut d);
        f.store(&mut d, 0x555, 0x10);
        assert!(f.tick(&mut d, 8_000_000));
        assert_eq!(d[0x7FFFF], 0xFF);
    }

    #[test]
    fn the_larger_chips_have_their_own_unlock_addresses_codes_and_sectors() {
        for (model, unlock, id) in [
            (Model::Am29F032BSwapped, [0x556, 0x2A9], 0x41),
            (Model::S29GL064N, [0xAAA, 0x555], 0x7E),
        ] {
            let mut f = Flash040::of(model);
            let mut d = vec![0; f.size()];
            let command = |f: &mut Flash040, d: &mut [u8], byte| {
                f.store(d, unlock[0], 0xAA);
                f.store(d, unlock[1], 0x55);
                f.store(d, unlock[0], byte);
            };
            command(&mut f, &mut d, 0x90);
            assert_eq!((f.read(&d, 0), f.read(&d, 2)), (1, id));
            f.store(&mut d, 0, 0xF0);
            command(&mut f, &mut d, 0x80);
            f.store(&mut d, unlock[0], 0xAA);
            f.store(&mut d, unlock[1], 0x55);
            let last = d.len() - 1;
            f.store(&mut d, last, 0x30);
            f.tick(&mut d, ERASE_TIMEOUT_CYCLES);
            f.tick(&mut d, 1_000_000);
            assert_eq!(
                (d[last], d[last - 0xFFFF], d[last - 0x10000]),
                (0xFF, 0xFF, 0)
            );
            command(&mut f, &mut d, 0xA0);
            f.store(&mut d, last, 0x42);
            assert_eq!(f.read(&d, last), 0x42);
        }
    }
}
