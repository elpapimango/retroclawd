//! The 5200's controller ports (Altirra Hardware Reference 13.3): the keypad and top button of the controller that
//! CONSOL bits 0-1 select go through POKEY's keyboard scan, the bottom buttons through GTIA's triggers, the analog
//! sticks through POKEY's pots, which CONSOL bit 2 powers.
use crate::{Atari800, Hardware, Profile};

/// The keypad codes on `KBCODE` bits 1-4, by the key's name.
pub const KEYPAD: &[(&str, u8)] = &[
    ("1", 0xf),
    ("2", 0xe),
    ("3", 0xd),
    ("Start", 0xc),
    ("4", 0xb),
    ("5", 0xa),
    ("6", 0x9),
    ("Pause", 0x8),
    ("7", 0x7),
    ("8", 0x6),
    ("9", 0x5),
    ("Reset", 0x4),
    ("Star", 0x3),
    ("0", 0x2),
    ("Hash", 0x1),
];

/// Stick positions of a digital input: the ends and the middle of a pot's 1..=228.
pub const STICK_LOW: u8 = 6;
pub const STICK_CENTRE: u8 = 114;
pub const STICK_HIGH: u8 = 220;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConsolePorts {
    /// One bit per keypad code.
    pub keypad: [u16; 4],
    pub top: [bool; 4],
    /// Horizontal and vertical.
    pub stick: [[u8; 2]; 4],
}

impl Default for ConsolePorts {
    fn default() -> Self {
        Self {
            keypad: [0; 4],
            top: [false; 4],
            stick: [[STICK_CENTRE; 2]; 4],
        }
    }
}

impl Hardware {
    /// Puts the selected controller on POKEY's inputs.
    pub(crate) fn apply_ports(&mut self) {
        let consol = self.gtia.register(31);
        let selected = usize::from(consol & 3);
        // The matrix leaves K0 and K5 unconnected, so POKEY's scan finds a held key at two adjacent codes, twice
        // ($04, $05, $24, $25 for "0"). With debounce off (the only way it works) two adjacent codes make a press.
        let keys = (0..16).fold(0u64, |keys, code| {
            let held = u64::from((self.ports.keypad[selected] >> code) & 1);
            keys | ((held * 0b11) << (code << 1)) | ((held * 0b11) << (0x20 + (code << 1)))
        });
        let top = self.ports.top[selected];
        self.pokey.set_keys(keys, top, top, top);
        let mut pots = [228; 8];
        if consol & 4 != 0 {
            for (pot, value) in pots.iter_mut().zip(self.ports.stick.as_flattened()) {
                *pot = *value;
            }
        }
        self.pokey.set_pots(pots);
    }
}

impl Atari800 {
    /// Sets the 5200's controllers and their bottom buttons.
    pub fn set_console_ports(
        &mut self,
        ports: ConsolePorts,
        fire: [bool; 4],
    ) -> Result<(), String> {
        if self.profile() != Profile::Atari5200 {
            return Err("only the 5200 has these controller ports".to_string());
        }
        for (port, pressed) in fire.into_iter().enumerate() {
            self.bus.hardware.gtia.set_trigger(port, pressed)?;
        }
        self.bus.hardware.ports = ports;
        self.bus.hardware.apply_ports();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Roms, Timing};

    #[test]
    fn a_held_keypad_key_and_the_pots_reach_pokey() {
        let mut os = vec![0xea; 2048];
        os[2044..2046].copy_from_slice(&[0, 0xf8]);
        let mut machine = Atari800::with_profile(
            Profile::Atari5200,
            Roms { os, basic: None },
            false,
            Timing::Fast,
        )
        .unwrap();
        // SKCTL: scan without debounce; CONSOL: controller 1, pots on
        machine.write_bus(0xe80f, 2);
        machine.write_bus(0xc01f, 4);
        let mut ports = ConsolePorts::default();
        ports.keypad[0] = 1 << 0xc;
        ports.stick[0] = [STICK_LOW, STICK_HIGH];
        machine.set_console_ports(ports, [false; 4]).unwrap();
        machine.write_bus(0xe80b, 0);
        for _ in 0..40_000 {
            machine::Machine::step(&mut machine);
        }
        let read = |a| machine::Machine::read_memory(&machine, a);
        assert_eq!(read(0xe809) & 0x1e, 0xc << 1, "Start in KBCODE");
        assert_eq!((read(0xe800), read(0xe801)), (STICK_LOW, STICK_HIGH));
    }
}
