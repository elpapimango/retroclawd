//! Lynx cartridges. The console has no address bus to them: an 8-bit shift register picks a block and a counter,
//! which every read advances, the byte in it. Source: <http://www.monlynx.de/lynx/lynx9.html> ("ROM Cart").
use serde::{Deserialize, Serialize};

const HEADER: usize = 64;

/// How the game wants the console held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rotation {
    #[default]
    None,
    Left,
    Right,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Cartridge {
    #[serde(skip)]
    pub(crate) rom: Vec<u8>,
    /// Bytes in one of the 256 blocks.
    pub(crate) page: usize,
    pub rotation: Rotation,
    pub block: u8,
    pub(crate) counter: u16,
}

impl Cartridge {
    /// No cartridge in the slot, for a program loaded straight into RAM.
    pub(crate) fn empty() -> Self {
        Self {
            rom: Vec::new(),
            page: 256,
            rotation: Rotation::None,
            block: 0,
            counter: 0,
        }
    }

    /// An `.lnx` file (a 64-byte header), or a bare image of 256 blocks.
    pub fn new(mut rom: Vec<u8>) -> Result<Self, String> {
        let mut rotation = Rotation::None;
        let mut page = None;
        if rom.len() > HEADER && &rom[..4] == b"LYNX" {
            page = Some(usize::from(u16::from_le_bytes([rom[4], rom[5]])));
            rotation = match rom[58] {
                1 => Rotation::Left,
                2 => Rotation::Right,
                _ => Rotation::None,
            };
            rom.drain(..HEADER);
        }
        if rom.is_empty() || rom.len() > 256 * 2048 {
            return Err(format!(
                "a Lynx cartridge of {} bytes is not possible",
                rom.len()
            ));
        }
        let page = page.unwrap_or_else(|| (rom.len().div_ceil(256)).next_power_of_two().max(256));
        if !matches!(page, 256 | 512 | 1024 | 2048) {
            return Err(format!("a Lynx cartridge has no blocks of {page} bytes"));
        }
        Ok(Self {
            rom,
            page,
            rotation,
            block: 0,
            counter: 0,
        })
    }

    pub(crate) fn read(&mut self) -> u8 {
        let at = usize::from(self.block) * self.page + usize::from(self.counter) % self.page;
        self.counter = (self.counter + 1) & 0x7ff;
        self.rom.get(at).copied().unwrap_or(0xff)
    }
}
