//! The main CPU's address space (A6-A9, A12, A13).

use std::sync::Arc;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Bus {
    #[serde(skip)]
    pub(crate) rom: Arc<Vec<u8>>,
    #[serde(skip)]
    irq_prom: Arc<Vec<u8>>,
    pub ram: Vec<u8>,
    pub sprite_ram: Vec<u8>,
    /// Text codes and then attributes.
    pub fg_ram: Vec<u8>,
    pub bg_ram: Vec<u8>,
    /// System, player 1, player 2; active low.
    inputs: [u8; 3],
    pub dips: [u8; 2],
    pub scroll: u16,
    /// `C804`: bit 7 flips the screen, bit 4 holds the sound CPU, bit 0 counts coins.
    pub control: u8,
    pub palette_bank: u8,
    pub rom_bank: u8,
    irq: bool,
    vector: u8,
    /// The writes of this side to the chips; the board merges its two.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
    /// The clock at the start of the instruction that runs.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) log_at: u64,
    /// Empty between instructions, so never part of a state.
    #[serde(skip)]
    pub(crate) latch_writes: Vec<(usize, u8)>,
}

impl Bus {
    pub(crate) fn new(rom: Arc<Vec<u8>>, irq_prom: Arc<Vec<u8>>) -> Bus {
        Bus {
            rom,
            irq_prom,
            ram: vec![0; 0x1000],
            sprite_ram: vec![0; 0x80],
            fg_ram: vec![0; 0x800],
            bg_ram: vec![0; 0x400],
            inputs: [0xFF; 3],
            dips: [0xF7, 0xFF],
            scroll: 0,
            control: 0,
            palette_bank: 0,
            rom_bank: 0,
            irq: false,
            vector: 0xFF,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
            #[cfg(feature = "debug")]
            log_at: 0,
            latch_writes: Vec::new(),
        }
    }

    /// Takes the ROMs of `other`; a loaded state has none.
    pub(crate) fn attach(&mut self, other: &Bus) {
        self.rom = other.rom.clone();
        self.irq_prom = other.irq_prom.clone();
        // the cabinet's buttons and switches, not the game's
        self.inputs = other.inputs;
        self.dips = other.dips;
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
    }

    pub(crate) fn irq_prom(&self, line: u16) -> u8 {
        self.irq_prom[usize::from(line & 0xFF)]
    }

    pub(crate) fn raise_irq(&mut self, vector: u8) {
        self.irq = true;
        self.vector = vector;
    }

    pub(crate) fn irq_pending(&self) -> bool {
        self.irq
    }

    pub(crate) fn sound_held(&self) -> bool {
        self.control & 0x10 != 0
    }

    pub(crate) fn take_latch_writes(&mut self) -> std::vec::Drain<'_, (usize, u8)> {
        self.latch_writes.drain(..)
    }

    pub(crate) fn set_key(&mut self, key: &str, down: bool) -> bool {
        let (port, bit) = match key {
            "Start1" => (0, 0),
            "Start2" => (0, 1),
            "Service" => (0, 4),
            "Coin2" => (0, 6),
            "Coin1" => (0, 7),
            _ => {
                let (port, control) = match key.split_at_checked(4) {
                    Some(("Joy1", control)) => (1, control),
                    Some(("Joy2", control)) => (2, control),
                    _ => return false,
                };
                let bit = match control {
                    "Right" => 0,
                    "Left" => 1,
                    "Down" => 2,
                    "Up" => 3,
                    "A" => 4,
                    "B" => 5,
                    _ => return false,
                };
                (port, bit)
            }
        };
        if down {
            self.inputs[port] &= !(1 << bit);
        } else {
            self.inputs[port] |= 1 << bit;
        }
        true
    }

    pub(crate) fn peek(&self, addr: u16) -> u8 {
        let at = usize::from(addr);
        match addr {
            0x0000..=0x7FFF => self.rom[at],
            0x8000..=0xBFFF => {
                self.rom[0x10000 + usize::from(self.rom_bank) * 0x4000 + at - 0x8000]
            }
            0xC000..=0xC002 => self.inputs[at - 0xC000],
            0xC003..=0xC004 => self.dips[at - 0xC003],
            0xD000..=0xD7FF => self.fg_ram[at - 0xD000],
            0xD800..=0xDBFF => self.bg_ram[at - 0xD800],
            0xE000..=0xEFFF => self.ram[at - 0xE000],
            _ => 0xFF,
        }
    }

    pub(crate) fn poke(&mut self, addr: u16, value: u8) -> bool {
        let ram = matches!(addr, 0xCC00..=0xCC7F | 0xD000..=0xDBFF | 0xE000..=0xEFFF);
        if ram {
            machine::Bus::write(self, addr, value);
        }
        ram
    }
}

impl machine::Bus for Bus {
    fn read(&mut self, addr: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(addr.into(), 1, 0xFFFF);
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, val: u8) {
        let at = usize::from(addr);
        #[cfg(feature = "debug")]
        if let 0xC800..=0xC806 = addr {
            let chip = if addr < 0xC802 {
                crate::LOG_LATCH
            } else {
                crate::LOG_VIDEO
            };
            self.write_log
                .push(chip, self.log_at, addr.into(), val.into());
        }
        match addr {
            0xC800 | 0xC801 => self.latch_writes.push((at - 0xC800, val)),
            0xC802 => self.scroll = (self.scroll & 0xFF00) | u16::from(val),
            0xC803 => self.scroll = (self.scroll & 0x00FF) | (u16::from(val) << 8),
            0xC804 => self.control = val,
            0xC805 => self.palette_bank = val & 3,
            0xC806 => self.rom_bank = val & 3,
            0xCC00..=0xCC7F => self.sprite_ram[at - 0xCC00] = val,
            0xD000..=0xD7FF => self.fg_ram[at - 0xD000] = val,
            0xD800..=0xDBFF => self.bg_ram[at - 0xD800] = val,
            0xE000..=0xEFFF => self.ram[at - 0xE000] = val,
            _ => {}
        }
    }

    fn interrupt_vector_byte(&mut self) -> u8 {
        self.vector
    }

    fn interrupt_acknowledged(&mut self) {
        self.irq = false;
    }
}
