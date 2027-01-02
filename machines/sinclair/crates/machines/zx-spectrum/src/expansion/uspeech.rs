//! The Currah uSpeech: a 2 KB ROM and an SP0256-AL2 speech chip, both reached through the memory map.
//!
//! Facts P1-P7 in `machines/sinclair/docs/expansions.md`, from measurements on the real device
//! (https://maziac.github.io/currah_uspeech_tests/).

use super::{Access, Expansion, Lines};
use crate::save_state::Parts;
use sp0256::{CLOCKS_PER_SAMPLE, Sp0256};

pub const ROM_SIZE: usize = 2048;
pub const SPEECH_ROM_SIZE: usize = 2048;
/// The oscillator at the normal pitch, and 7% higher (P6).
const CLOCK_HZ: u64 = 3_050_000;
const CLOCK_HIGH_HZ: u64 = 3_263_500;
/// The chip's full scale in the mix (a decision, like the AY's weight).
const WEIGHT: f32 = 0.5;

pub(crate) struct Uspeech {
    rom: Vec<u8>,
    chip: Sp0256,
    on: bool,
    high: bool,
    /// Clocks owed to the chip, times the CPU clock.
    debt: u64,
    cpu_hz: u64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    on: bool,
    high: bool,
    debt: u64,
    chip: sp0256::State,
}

impl Uspeech {
    pub(crate) fn new(rom: Vec<u8>, speech_rom: Vec<u8>, cpu_hz: u64) -> Result<Self, String> {
        if rom.len() != ROM_SIZE || speech_rom.len() != SPEECH_ROM_SIZE {
            return Err(format!(
                "the uSpeech needs its {ROM_SIZE}-byte ROM and the {SPEECH_ROM_SIZE}-byte SP0256-AL2 ROM, not {} and {} bytes",
                rom.len(),
                speech_rom.len()
            ));
        }
        Ok(Self {
            rom,
            chip: Sp0256::new(speech_rom),
            on: false,
            high: false,
            debt: 0,
            cpu_hz,
        })
    }

    /// Writes and `OUT`s are the same to the device (P2, P4).
    fn store(&mut self, addr: u16, value: u8) {
        if !self.on {
            return;
        }
        match addr >> 12 {
            1 => self.chip.write(value & 0x3F),
            3 => self.high = addr & 1 != 0,
            _ => {}
        }
    }

    fn busy_byte(&self) -> u8 {
        // Bits 1-7 are not known to mean anything (P4); low here.
        u8::from(self.chip.busy())
    }
}

impl Expansion for Uspeech {
    fn name(&self) -> &'static str {
        "uspeech"
    }

    fn reset(&mut self) {
        self.on = false;
        self.high = false;
        self.debt = 0;
        self.chip.reset();
    }

    fn before_access(&mut self, addr: u16, _access: Access, _lines: Lines) {
        if addr == 0x0038 {
            self.on = !self.on;
        }
    }

    fn peek(&self, addr: u16) -> Option<u8> {
        if !self.on {
            return None;
        }
        Some(match addr >> 12 {
            1 => self.busy_byte(),
            _ => self.rom[usize::from(addr) % ROM_SIZE],
        })
    }

    fn write(&mut self, addr: u16, value: u8) -> bool {
        self.store(addr, value);
        self.on
    }

    fn io_read(&mut self, port: u16) -> Option<u8> {
        if port == 0x0038 {
            self.on = !self.on;
        }
        (self.on && port >> 12 == 1).then(|| self.busy_byte())
    }

    fn io_write(&mut self, port: u16, value: u8) {
        if port == 0x0038 {
            self.on = !self.on;
        }
        self.store(port, value);
    }

    fn tick(&mut self, tstates: u32) {
        self.debt += u64::from(tstates) * if self.high { CLOCK_HIGH_HZ } else { CLOCK_HZ };
        let sample = u64::from(CLOCKS_PER_SAMPLE) * self.cpu_hz;
        while self.debt >= sample {
            self.debt -= sample;
            self.chip.sample();
        }
    }

    fn audio(&self) -> f32 {
        self.chip.output() * WEIGHT
    }

    fn save(&self, parts: &mut Parts) {
        parts.put(
            self.name(),
            &State {
                on: self.on,
                high: self.high,
                debt: self.debt,
                chip: self.chip.state().clone(),
            },
        );
    }

    fn restore(&mut self, parts: &Parts) -> Result<(), String> {
        let Some(state) = parts.get::<State>(self.name())? else {
            self.reset();
            return Ok(());
        };
        self.on = state.on;
        self.high = state.high;
        self.debt = state.debt.min(u64::from(CLOCKS_PER_SAMPLE) * self.cpu_hz);
        self.chip.restore(state.chip);
        Ok(())
    }

    fn chip_dumps(&self) -> Vec<crate::ChipDump> {
        let mut fields = vec![("paged", self.on.into()), ("high_pitch", self.high.into())];
        fields.extend(self.chip.debug_fields());
        vec![("uspeech", fields, Vec::new())]
    }

    #[cfg(feature = "debug")]
    fn logged_port(&self, port: u16) -> Option<u8> {
        self.logged_address(port)
    }

    #[cfg(feature = "debug")]
    fn logged_address(&self, addr: u16) -> Option<u8> {
        (self.on && matches!(addr >> 12, 1 | 3)).then_some(crate::bus::LOG_USPEECH)
    }
}
