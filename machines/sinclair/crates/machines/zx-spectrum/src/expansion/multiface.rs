//! Romantic Robot's Multifaces: a button that stops the program, 8 KB of ROM and 8 KB of RAM over the Spectrum's ROM.
//!
//! Facts B1-B6 under "Multiface" in `machines/sinclair/docs/disk-interface-facts.md`, read from the three ROMs.

use super::{Access, Expansion, Lines};
use crate::save_state::Parts;

pub const ROM_SIZE: usize = 8192;
const RAM_SIZE: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultifaceKind {
    /// For the 48K.
    One,
    /// For the 48K and the 128K.
    M128,
    /// For the +2A and +3.
    Three,
}

impl MultifaceKind {
    pub const ALL: [(&'static str, Self); 3] =
        [("1", Self::One), ("128", Self::M128), ("3", Self::Three)];

    /// The low bytes of the ports that page the device in and out.
    fn ports(self) -> (u8, u8) {
        match self {
            Self::One => (0x9F, 0x1F),
            Self::M128 => (0xBF, 0x3F),
            Self::Three => (0x3F, 0xBF),
        }
    }
}

pub(crate) struct Multiface {
    kind: MultifaceKind,
    rom: Vec<u8>,
    ram: Vec<u8>,
    paged: bool,
    /// The button was pressed and the program has not been given back yet.
    pressed: bool,
    /// The 128 and 3 can be hidden from programs until the next press.
    hidden: bool,
    nmi: bool,
    paging: (u8, u8),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    ram: Vec<u8>,
    paged: bool,
    pressed: bool,
    hidden: bool,
    nmi: bool,
}

impl Multiface {
    pub(crate) fn new(kind: MultifaceKind, rom: Vec<u8>) -> Result<Self, String> {
        if rom.len() != ROM_SIZE {
            return Err(format!(
                "a Multiface ROM must be {ROM_SIZE} bytes, not {}",
                rom.len()
            ));
        }
        Ok(Self {
            kind,
            rom,
            ram: vec![0; RAM_SIZE],
            paged: false,
            pressed: false,
            hidden: kind != MultifaceKind::One,
            nmi: false,
            paging: (0, 0),
        })
    }
}

impl Expansion for Multiface {
    fn name(&self) -> &'static str {
        "multiface"
    }

    fn reset(&mut self) {
        self.paged = false;
        self.pressed = false;
        self.hidden = self.kind != MultifaceKind::One;
        self.nmi = false;
    }

    fn before_access(&mut self, addr: u16, access: Access, lines: Lines) {
        self.paging = lines.paging;
        if access == Access::Fetch && addr == 0x0066 && self.pressed {
            self.paged = true;
        }
    }

    fn peek(&self, addr: u16) -> Option<u8> {
        let at = usize::from(addr);
        match addr {
            _ if !self.paged => None,
            0..=0x1FFF => Some(self.rom[at]),
            _ => Some(self.ram[at % RAM_SIZE]),
        }
    }

    fn write(&mut self, addr: u16, value: u8) -> bool {
        if self.paged && addr >= 0x2000 {
            self.ram[usize::from(addr) % RAM_SIZE] = value;
        }
        self.paged
    }

    fn io_read(&mut self, port: u16) -> Option<u8> {
        let (page_in, page_out) = self.kind.ports();
        let low = port as u8;
        if low == page_out {
            self.paged = false;
            // The Multiface 1's port is the Kempston joystick's.
            return (self.kind != MultifaceKind::One && !self.hidden).then_some(0xFF);
        }
        if low != page_in || self.hidden {
            return None;
        }
        self.paged = true;
        Some(match (self.kind, port >> 8) {
            // Bit 7: which screen the 128K shows.
            (MultifaceKind::M128, _) => 0x7F | (self.paging.0 & 0x08) << 4,
            (MultifaceKind::Three, 0x7F) => self.paging.0,
            (MultifaceKind::Three, 0x1F) => self.paging.1,
            _ => 0xFF,
        })
    }

    /// Any write gives the button back; on the 128 and 3 the port says whether programs see the device from now on.
    fn io_write(&mut self, port: u16, _value: u8) {
        let low = port as u8;
        match (self.kind, low) {
            (MultifaceKind::One, 0x1F | 0x9F) => {}
            (MultifaceKind::M128 | MultifaceKind::Three, 0x3F | 0xBF) => self.hidden = low == 0x3F,
            _ => return,
        }
        self.pressed = false;
    }

    fn take_nmi(&mut self) -> bool {
        std::mem::take(&mut self.nmi)
    }

    fn press_button(&mut self) -> bool {
        if !self.pressed {
            self.pressed = true;
            self.hidden = false;
            self.nmi = true;
        }
        true
    }

    fn save(&self, parts: &mut Parts) {
        parts.put(
            self.name(),
            &State {
                ram: self.ram.clone(),
                paged: self.paged,
                pressed: self.pressed,
                hidden: self.hidden,
                nmi: self.nmi,
            },
        );
    }

    fn restore(&mut self, parts: &Parts) -> Result<(), String> {
        let Some(state) = parts.get::<State>(self.name())? else {
            self.reset();
            return Ok(());
        };
        if state.ram.len() != RAM_SIZE {
            return Err("the state's Multiface memory has the wrong size".to_string());
        }
        self.ram = state.ram;
        self.paged = state.paged;
        self.pressed = state.pressed;
        self.hidden = state.hidden;
        self.nmi = state.nmi;
        Ok(())
    }

    fn chip_dumps(&self) -> Vec<crate::ChipDump> {
        vec![(
            "multiface",
            vec![
                ("paged", self.paged.into()),
                ("pressed", self.pressed.into()),
                ("hidden", self.hidden.into()),
                ("nmi", self.nmi.into()),
            ],
            Vec::new(),
        )]
    }

    fn debug_memory(&self) -> Option<(&'static str, &[u8])> {
        Some(("multiface-ram", &self.ram))
    }

    #[cfg(feature = "debug")]
    fn logged_port(&self, port: u16) -> Option<u8> {
        let (page_in, page_out) = self.kind.ports();
        [page_in, page_out]
            .contains(&(port as u8))
            .then_some(crate::bus::LOG_MULTIFACE)
    }
}
