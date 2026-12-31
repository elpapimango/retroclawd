//! The Arcade Card (facts A1-A4): 2 MB of RAM that four ports with counting addresses reach, and a 32-bit shifter.
//! The registers are at `$1A00-$1AFF` of the hardware page; each of the banks `$40-$43` is one port's data register all over.

use serde::{Deserialize, Serialize};

pub const ARCADE_RAM: usize = 0x20_0000;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Port {
    /// 24 bits.
    base: u32,
    offset: u16,
    increment: u16,
    /// Bit 0 counts after an access, 1 adds the offset, 3 makes it negative, 4 counts the base instead of the offset, 5-6 say
    /// which write adds the offset to the base (the offset's low byte, its high byte, or register 10).
    control: u8,
}

impl Port {
    fn address(&self) -> usize {
        let mut at = self.base;
        if self.control & 0x02 != 0 {
            at = at.wrapping_add(self.signed_offset());
        }
        at as usize & (ARCADE_RAM - 1)
    }

    fn signed_offset(&self) -> u32 {
        u32::from(self.offset)
            + if self.control & 0x08 != 0 {
                0xFF_0000
            } else {
                0
            }
    }

    fn count(&mut self) {
        if self.control & 0x01 != 0 {
            if self.control & 0x10 != 0 {
                self.base = (self.base + u32::from(self.increment)) & 0xFF_FFFF;
            } else {
                self.offset = self.offset.wrapping_add(self.increment);
            }
        }
    }

    /// The write the control register's bits 5-6 name as `trigger` moves the base by the offset.
    fn add_offset(&mut self, trigger: u8) {
        if self.control >> 5 & 3 == trigger {
            self.base = (self.base + self.signed_offset()) & 0xFF_FFFF;
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ArcadeCard {
    ram: Vec<u8>,
    ports: [Port; 4],
    shifter: u32,
    shift: u8,
    rotate: u8,
}

impl Default for ArcadeCard {
    fn default() -> Self {
        Self {
            ram: vec![0; ARCADE_RAM],
            ports: Default::default(),
            shifter: 0,
            shift: 0,
            rotate: 0,
        }
    }
}

impl ArcadeCard {
    pub fn validate(&self) -> Result<(), String> {
        if self.ram.len() != ARCADE_RAM || self.ports.iter().any(|p| p.base > 0xFF_FFFF) {
            return Err("the Arcade Card in the save state is damaged".to_string());
        }
        Ok(())
    }

    /// A read of port `n`'s data register.
    pub fn read_data(&mut self, n: usize) -> u8 {
        let port = &mut self.ports[n];
        let v = self.ram[port.address()];
        port.count();
        v
    }

    pub fn write_data(&mut self, n: usize, v: u8) {
        let port = &mut self.ports[n];
        self.ram[port.address()] = v;
        port.count();
    }

    /// A read of register `$1A00 + r`.
    pub fn read(&mut self, r: u8) -> u8 {
        if r < 0x80 {
            let n = usize::from(r >> 4 & 3);
            let p = &self.ports[n];
            return match r & 0x0F {
                0 | 1 => self.read_data(n),
                2..=4 => p.base.to_le_bytes()[usize::from(r & 0x0F) - 2],
                5 | 6 => p.offset.to_le_bytes()[usize::from(r & 0x0F) - 5],
                7 | 8 => p.increment.to_le_bytes()[usize::from(r & 0x0F) - 7],
                9 => p.control,
                _ => 0xFF,
            };
        }
        match r {
            0xE0..=0xE3 => self.shifter.to_le_bytes()[usize::from(r & 3)],
            0xE4 => self.shift,
            0xE5 => self.rotate,
            0xFC | 0xFD => 0x00,
            // the version and the card's mark, by which programs find it
            0xFE => 0x10,
            0xFF => 0x51,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, r: u8, v: u8) {
        fn set<const N: usize>(mut bytes: [u8; N], i: u8, v: u8) -> [u8; N] {
            bytes[usize::from(i)] = v;
            bytes
        }
        if r < 0x80 {
            let n = usize::from(r >> 4 & 3);
            let r = r & 0x0F;
            let p = &mut self.ports[n];
            match r {
                0 | 1 => self.write_data(n, v),
                2..=4 => p.base = u32::from_le_bytes(set(p.base.to_le_bytes(), r - 2, v)),
                5 | 6 => {
                    p.offset = u16::from_le_bytes(set(p.offset.to_le_bytes(), r - 5, v));
                    p.add_offset(r - 4);
                }
                7 | 8 => {
                    p.increment = u16::from_le_bytes(set(p.increment.to_le_bytes(), r - 7, v));
                }
                9 => p.control = v & 0x7F,
                10 => p.add_offset(3),
                _ => {}
            }
            return;
        }
        match r {
            0xE0..=0xE3 => {
                self.shifter = u32::from_le_bytes(set(self.shifter.to_le_bytes(), r & 3, v));
            }
            // 1-7 to the left, 8-15 as 8-1 to the right
            0xE4 => {
                self.shift = v & 0x0F;
                if self.shift & 8 != 0 {
                    self.shifter >>= 16 - self.shift;
                } else {
                    self.shifter <<= self.shift;
                }
            }
            0xE5 => {
                self.rotate = v & 0x0F;
                self.shifter = if self.rotate & 8 != 0 {
                    self.shifter.rotate_right(u32::from(16 - self.rotate))
                } else {
                    self.shifter.rotate_left(u32::from(self.rotate))
                };
            }
            _ => {}
        }
    }
}
