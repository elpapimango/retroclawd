//! Cartridges with registers: Mega-Cart, Behr Bonz, Vic Flash Plugin, UltiMem and Final Expansion 3, as VICE 3.10's `vic20/cart` sources
//! describe them (reference only, see CREDITS.md). `None` from a read means that nothing on the cartridge answers.

use flash_040::{Flash040, Model};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use vic20_cartridge::crt::{self, Kind};

const FLASH_ROM: u8 = 1;
const RAM_READ_ONLY: u8 = 2;
const RAM: u8 = 3;

pub(crate) struct Board {
    kind: Kind,
    image: Vec<u8>,
    /// The image as attached, kept once a program may change it.
    original: Option<Vec<u8>>,
    /// Of the image as it was attached.
    id: [u8; 20],
    state: State,
}

/// All that changes, but for the image.
#[derive(Clone, Serialize, Deserialize)]
struct State {
    ram: Vec<u8>,
    /// The Mega-Cart's battery-backed 8K.
    nvram: Vec<u8>,
    /// By board: see each board's functions.
    registers: [u8; 16],
    /// Mega-Cart: the NvRAM answers. Behr Bonz: the register takes no more writes. Final Expansion: the registers are locked.
    flag: bool,
    /// Mega-Cart: the bank registers count (not in the first run after the button).
    outputs: bool,
    /// UltiMem: how much of the sequence that brings the registers back has been seen.
    unlocking: u8,
    /// The register that asked for a reset has it: the next one is not the button's.
    software_reset: bool,
    flash: Flash040,
    /// Where the chip that took the last command starts (an UltiMem of 16M has two).
    chip: usize,
    changed: bool,
    nvram_changed: bool,
}

/// Where an address leads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Nothing,
    Rom(usize),
    Flash(usize),
    /// Offset, and whether it can be written.
    Ram(usize, bool),
    Nvram(usize),
}

/// What a state holds.
#[derive(Serialize, Deserialize)]
pub(crate) struct Saved {
    id: [u8; 20],
    state: State,
    /// Only when the flash has been programmed.
    image: Option<Vec<u8>>,
}

fn block(address: u16) -> Option<usize> {
    match address {
        0x2000..=0x3fff => Some(0),
        0x4000..=0x5fff => Some(1),
        0x6000..=0x7fff => Some(2),
        0xa000..=0xbfff => Some(3),
        _ => None,
    }
}

impl Board {
    pub fn new(kind: Kind, image: Vec<u8>) -> Self {
        let (ram, nvram, model) = match kind {
            Kind::MegaCart => (0x8000, 0x2000, Model::default()),
            Kind::BehrBonz => (0, 0, Model::default()),
            Kind::FlashPlugin => (0x8000, 0, Model::Am29F032BSwapped),
            Kind::FinalExpansion => (0x8_0000, 0, Model::Am29F040B),
            Kind::UltiMem if image.len() == 0x8_0000 => (0x8_0000, 0, Model::Am29F040B),
            Kind::UltiMem => (0x10_0000, 0, Model::S29GL064N),
        };
        let mut board = Self {
            kind,
            id: Sha1::digest(&image).into(),
            image,
            original: None,
            state: State {
                ram: vec![0xff; ram],
                nvram: vec![0xff; nvram],
                registers: [0; 16],
                flag: true,
                outputs: false,
                unlocking: 0,
                software_reset: false,
                flash: Flash040::of(model),
                chip: 0,
                changed: false,
                nvram_changed: false,
            },
        };
        board.reset();
        board
    }

    /// What the RAM holds at power-up is anything.
    pub fn fill_ram(&mut self, value: u8) {
        self.state.ram.fill(value);
        self.state.nvram.fill(value);
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The registers' values, for the debugger.
    pub fn registers(&self) -> [u8; 16] {
        self.state.registers
    }

    /// The reset line: the button, or a register of the board's own.
    pub fn reset(&mut self) {
        let state = &mut self.state;
        let button = !std::mem::take(&mut state.software_reset);
        state.flash.reset();
        match self.kind {
            Kind::MegaCart => state.outputs = !button && !state.outputs,
            Kind::BehrBonz => {
                if button {
                    state.registers = [0; 16];
                    state.flag = false;
                }
            }
            Kind::FlashPlugin => {
                state.registers = [0, 0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
            }
            Kind::FinalExpansion => {
                state.registers = [0; 16];
                state.flag = true;
            }
            Kind::UltiMem => {
                if state.registers[0] & 0x40 != 0 {
                    state.registers[0] &= !0x40;
                } else {
                    let id = if self.image.len() == 0x8_0000 {
                        0x12
                    } else {
                        0x11
                    };
                    // Flash in BLK5 and nothing else; the banks are the first six.
                    state.registers = [6, 0, 0x40, id, 1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 0, 0];
                    state.unlocking = 0;
                }
            }
        }
    }

    /// True once after a register has pulled the reset line.
    pub fn wants_reset(&self) -> bool {
        self.state.software_reset
    }

    fn decode(&self, address: u16) -> At {
        let low = usize::from(address & 0x1fff);
        let state = &self.state;
        let r = &state.registers;
        let nvram = |offset: usize| {
            if state.flag {
                At::Nvram(offset)
            } else {
                At::Nothing
            }
        };
        match self.kind {
            Kind::MegaCart => {
                let [bank_low, bank_high] = if state.outputs {
                    [r[0], r[1]]
                } else {
                    [0x7f; 2]
                };
                let writable = bank_low & 0x80 != 0 && bank_high & 0xc0 == 0xc0;
                let low_rom = At::Rom(low + usize::from(bank_low & 0x7f) * 0x2000);
                match address {
                    0x0400..=0x0fff => nvram(low),
                    0x9800..=0x9bff => nvram(0x1800 + (low & 0x3ff)),
                    0x9c00..=0x9fff => nvram(0x1c00 + (low & 0x3ff)),
                    0x2000..=0x7fff if bank_low & 0x80 == 0 => low_rom,
                    0x2000..=0x7fff if bank_high & 0x80 == 0 => At::Nothing,
                    0x2000..=0x7fff => At::Ram(address.into(), writable),
                    0xa000..=0xbfff if bank_high & 0x80 == 0 => {
                        At::Rom(0x10_0000 + low + usize::from(bank_high) * 0x2000 % 0x10_0000)
                    }
                    0xa000..=0xbfff if bank_low & 0x80 == 0 => low_rom,
                    0xa000..=0xbfff => At::Ram(low, writable),
                    _ => At::Nothing,
                }
            }
            Kind::BehrBonz => {
                let bank = usize::from(r[0] & 0x7f) * 0x4000;
                match block(address) {
                    Some(0 | 2) => At::Rom(bank + 0x2000 + low),
                    Some(_) => At::Rom(bank + low),
                    None => At::Nothing,
                }
            }
            Kind::FlashPlugin => match address {
                0x0400..=0x0fff if r[1] & 0x18 == 0x08 => At::Ram(0x2000 + low, true),
                0x2000..=0x3fff if r[1] & 0x18 == 0x18 => At::Ram(address.into(), true),
                0x4000..=0x7fff => At::Ram(address.into(), true),
                0xa000..=0xbfff if r[1] & 0x20 != 0 => At::Ram(low, r[1] & 0x40 == 0),
                0xa000..=0xbfff => {
                    let bank = usize::from(r[1] & 1) << 8 | usize::from(r[0]);
                    At::Flash(bank * 0x2000 + low)
                }
                _ => At::Nothing,
            },
            Kind::FinalExpansion => unreachable!("reads and writes lead to different places"),
            Kind::UltiMem => {
                // Which two bits say what is there, and which bank.
                let (setting, bank, offset) = match address {
                    0x0400..=0x0fff => (r[1], 4, low),
                    0x9800..=0x9bff => (r[1] >> 2, 6, 0x1800 + (low & 0x3ff)),
                    0x9c00..=0x9fff => (r[1] >> 4, 6, 0x1c00 + (low & 0x3ff)),
                    _ => match block(address) {
                        Some(block) => (r[2] >> (2 * block), 8 + 2 * block, low),
                        None => return At::Nothing,
                    },
                };
                let at = (usize::from(r[bank + 1]) << 21 | usize::from(r[bank]) << 13) + offset;
                match setting & 3 {
                    FLASH_ROM => At::Flash(at % self.image.len()),
                    RAM_READ_ONLY => At::Ram(at % state.ram.len(), false),
                    RAM => At::Ram(at % state.ram.len(), true),
                    _ => At::Nothing,
                }
            }
        }
    }

    /// The Final Expansion's map. Register A holds the mode and a bank or a switch by block, B switches blocks off and turns address lines.
    fn expansion(&self, address: u16, write: bool) -> At {
        let [a, b] = [self.state.registers[2], self.state.registers[3]];
        let low = usize::from(address & 0x1fff);
        let turn = (usize::from(b & 0x20 != 0) * 0x2000) ^ (usize::from(b & 0x40 != 0) * 0x4000);
        let mode = a >> 5;
        let Some(block) = block(address) else {
            let shown = matches!(address, 0x0400..=0x0fff) && matches!(mode, 2..=6) && b & 1 == 0;
            let writable = matches!(mode, 2 | 5) || a & 1 == 0;
            return if shown {
                At::Ram(low ^ turn, writable)
            } else {
                At::Nothing
            };
        };
        if b & (2 << block) != 0 {
            return At::Nothing;
        }
        let at = |bank: u8| usize::from(bank) * 0x8000 + ((block * 0x2000 + low) ^ turn);
        let bank = a & 0x0f;
        let selected = a & (2 << block) != 0;
        let other = if selected { 2 } else { 1 };
        match (mode, write) {
            (0, false) if block == 3 => At::Flash(at(0)),
            (0, false) => At::Nothing,
            (1, _) => At::Flash(at(bank)),
            (2, false) => At::Rom(at(bank)),
            (3, false) if selected => At::Rom(at(0)),
            (0 | 2, true) | (3 | 4, false) | (6, true) => At::Ram(at(1), true),
            (3 | 4, true) | (6, false) => At::Ram(at(other), true),
            (5, _) => At::Ram(at(bank), true),
            _ => At::Nothing,
        }
    }

    fn place(&self, address: u16, write: bool) -> At {
        match self.kind {
            Kind::FinalExpansion => self.expansion(address, write),
            _ => self.decode(address),
        }
    }

    fn locked(&self) -> bool {
        let r = &self.state.registers;
        r[3] & 0x80 != 0 || (r[2] >> 5 == 0 && self.state.flag)
    }

    /// The register at an address, when it answers a read.
    fn register(&self, address: u16) -> Option<u8> {
        let r = &self.state.registers;
        match (self.kind, address) {
            (Kind::FlashPlugin, 0x9800..=0x9bff) if r[1] & 0x80 == 0 => {
                Some(r[usize::from(address & 1)])
            }
            (Kind::FinalExpansion, 0x9c00..=0x9fff) if address & 2 != 0 && !self.locked() => {
                Some(r[usize::from(address & 3)])
            }
            (Kind::UltiMem, 0x9ff0..=0x9fff) if r[0] & 0x80 == 0 => {
                Some(r[usize::from(address & 15)])
            }
            _ => None,
        }
    }

    /// The UltiMem's registers once switched off leave no window.
    fn hidden(&self, address: u16) -> bool {
        self.kind == Kind::UltiMem && (0x9ff0..=0x9fff).contains(&address)
    }

    /// What a read would give, without its effects.
    pub fn peek(&self, address: u16) -> Option<u8> {
        if let Some(value) = self.register(address) {
            return Some(value);
        }
        if self.hidden(address) {
            return None;
        }
        match self.place(address, false) {
            At::Nothing => None,
            At::Rom(at) | At::Flash(at) => Some(self.image[at]),
            At::Ram(at, _) => Some(self.state.ram[at]),
            At::Nvram(at) => Some(self.state.nvram[at]),
        }
    }

    pub fn read(&mut self, address: u16) -> Option<u8> {
        let value = match self.place(address, false) {
            At::Flash(at) if !self.hidden(address) => {
                let chip = at % self.state.flash.size();
                let base = at - chip;
                let data = &self.image[base..base + self.state.flash.size()];
                Some(self.state.flash.read(data, chip))
            }
            _ => self.peek(address),
        };
        self.watch(address);
        value
    }

    /// What an access does whichever way it goes.
    fn watch(&mut self, address: u16) {
        let state = &mut self.state;
        match self.kind {
            Kind::FinalExpansion if block(address) == Some(3) => state.flag = true,
            Kind::UltiMem
                if matches!(address, 0x9f00..=0x9fff) && state.registers[0] & 0x80 != 0 =>
            {
                state.unlocking = match (address, state.unlocking) {
                    (0x9f55, 0) => 1,
                    (0x9faa, 1) => 2,
                    (0x9f01, 2) => {
                        state.registers[0] &= 0x7f;
                        0
                    }
                    _ => 0,
                };
            }
            _ => {}
        }
    }

    pub fn write(&mut self, address: u16, value: u8) {
        if !self.hidden(address) {
            match self.place(address, true) {
                At::Ram(at, true) => self.state.ram[at] = value,
                At::Nvram(at) => {
                    self.state.nvram_changed |= self.state.nvram[at] != value;
                    self.state.nvram[at] = value;
                }
                At::Flash(at) if self.flash_writable() => {
                    let chip = at % self.state.flash.size();
                    self.state.chip = at - chip;
                    let data = &mut self.image[at - chip..][..self.state.flash.size()];
                    self.state.changed |= self.state.flash.store(data, chip, value);
                    if self.state.flash.busy() && self.original.is_none() {
                        self.original = Some(self.image.clone());
                    }
                }
                _ => {}
            }
        }
        let was_locked = self.locked();
        let state = &mut self.state;
        let r = &mut state.registers;
        match (self.kind, address) {
            (Kind::MegaCart, 0x9c00..=0x9fff) => {
                if address & 0x80 != 0 {
                    r[1] = value;
                }
                if address & 0x100 != 0 {
                    r[0] = value;
                }
                if address & 0x180 == 0x180 {
                    state.flag = value & 1 == 0;
                }
                state.software_reset |= address & 0x200 != 0;
            }
            (Kind::BehrBonz, 0x9c00..=0x9fff) if !state.flag => {
                r[0] = value & 0x7f;
                state.flag = true;
                state.software_reset = true;
            }
            (Kind::FlashPlugin, 0x9800..=0x9bff) if r[1] & 0x80 == 0 => {
                r[usize::from(address & 1)] = if address & 1 == 0 {
                    value
                } else {
                    value & 0xf9
                };
            }
            (Kind::FinalExpansion, 0x9c00..=0x9fff) if address & 2 != 0 && !was_locked => {
                r[usize::from(address & 3)] = value;
            }
            (Kind::FinalExpansion, 0xa000..=0xbfff) => {
                state.flag = false;
                return;
            }
            (Kind::UltiMem, 0x9ff0..=0x9fff) if r[0] & 0x80 == 0 => {
                let small = r[3] == 0x12;
                let index = usize::from(address & 15);
                match index {
                    0 => {
                        r[0] = value & 0xc7 | 6;
                        state.software_reset |= value & 0x40 != 0;
                    }
                    1 => r[1] = value & 0x3f,
                    2 => r[2] = value,
                    3 => {}
                    _ if index & 1 == 0 => r[index] = if small { value & 0x3f } else { value },
                    _ => r[index] = if small { 0 } else { value & 7 },
                }
                return;
            }
            _ => {}
        }
        self.watch(address);
    }

    fn flash_writable(&self) -> bool {
        match self.kind {
            Kind::FlashPlugin => self.state.registers[1] & 0x40 == 0,
            Kind::FinalExpansion => self.state.registers[2] >> 5 == 1,
            _ => true,
        }
    }

    pub fn tick(&mut self) {
        if self.state.flash.busy() {
            let data = &mut self.image[self.state.chip..][..self.state.flash.size()];
            self.state.changed |= self.state.flash.tick(data, 1);
        }
    }

    pub fn changed_crt(&self) -> Option<Vec<u8>> {
        self.state
            .changed
            .then(|| crt::write(self.kind, &self.image))
    }

    pub fn set_nvram(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.state.nvram.is_empty() || bytes.len() != self.state.nvram.len() {
            return Err(format!(
                "a {} has {} bytes of battery-backed RAM, not {}",
                self.kind.name(),
                self.state.nvram.len(),
                bytes.len()
            ));
        }
        self.state.nvram.copy_from_slice(bytes);
        Ok(())
    }

    /// The battery-backed RAM when the program has written to it.
    pub fn changed_nvram(&self) -> Option<&[u8]> {
        self.state.nvram_changed.then_some(&self.state.nvram)
    }

    pub fn has_nvram(&self) -> bool {
        !self.state.nvram.is_empty()
    }

    pub fn save(&self) -> Saved {
        Saved {
            id: self.id,
            state: self.state.clone(),
            image: self.state.changed.then(|| self.image.clone()),
        }
    }

    pub fn accepts(&self, saved: &Saved) -> Result<(), String> {
        let (old, new) = (&self.state, &saved.state);
        if saved.id != self.id {
            return Err("VIC-20 state cartridge attachment or ROM differs".to_string());
        }
        let image = saved
            .image
            .as_ref()
            .is_none_or(|image| image.len() == self.image.len());
        if !image
            || new.changed != saved.image.is_some()
            || old.ram.len() != new.ram.len()
            || old.nvram.len() != new.nvram.len()
            || new.software_reset
            || (new.chip != 0 && new.chip + self.state.flash.size() != self.image.len())
        {
            return Err("invalid VIC-20 cartridge state".to_string());
        }
        Ok(())
    }

    pub fn restore(&mut self, saved: Saved) {
        let mut flash = saved.state.flash.clone();
        flash.restored_as(self.state.flash.model());
        self.state = State {
            flash,
            // What the battery keeps has to reach its file again.
            nvram_changed: self.state.nvram_changed || self.state.nvram != saved.state.nvram,
            ..saved.state
        };
        match (saved.image, &self.original) {
            (Some(image), original) => {
                if original.is_none() {
                    self.original = Some(std::mem::replace(&mut self.image, image));
                } else {
                    self.image = image;
                }
            }
            (None, Some(original)) => self.image.clone_from(original),
            (None, None) => {}
        }
    }
}
