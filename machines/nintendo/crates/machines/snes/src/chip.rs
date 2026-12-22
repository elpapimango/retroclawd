//! The coprocessor on the cartridge, and where each one answers on the SNES bus.

use crate::{gsu, gsu::Gsu, sa1, sa1::Sa1, upd7725::Dsp};
use serde::{Deserialize, Serialize};
use sfc::{Coprocessor, Mapping, Sfc};

#[derive(Clone, Serialize, Deserialize)]
pub enum Chip {
    None,
    Gsu(Box<Gsu>),
    Sa1(Box<Sa1>),
    /// A DSP-1 cartridge; the processor is there once its firmware has been given.
    Dsp(Option<Box<Dsp>>),
}

/// The cartridge RAM a Super FX board has: `$FFBD` of the extended header, else 64 KB (the oldest games have none).
fn gsu_ram(sfc: &Sfc) -> usize {
    match sfc.rom.get(0x7FBD) {
        Some(&n @ 5..=7) if sfc.header.developer == 0x33 => 1024 << n,
        _ => 0x10000,
    }
}

impl Chip {
    /// The chip the header asks for, and the size of the cartridge RAM.
    pub fn of(sfc: &Sfc) -> (Chip, usize) {
        let ram = sfc.header.ram_bytes().min(0x40000);
        match sfc.header.coprocessor() {
            Coprocessor::SuperFx => (Chip::Gsu(Box::default()), gsu_ram(sfc)),
            Coprocessor::Sa1 => (Chip::Sa1(Box::default()), ram),
            Coprocessor::Dsp => (Chip::Dsp(None), ram.min(0x20000)),
            _ => (Chip::None, ram.min(0x20000)),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Chip::None => "",
            Chip::Gsu(_) => "Super FX",
            Chip::Sa1(_) => "SA-1",
            Chip::Dsp(_) => "DSP-1",
        }
    }

    pub fn run(&mut self, clocks: u64, rom: &[u8], ram: &mut [u8]) {
        match self {
            Chip::Gsu(g) => g.run(clocks, &mut gsu::Mem { rom, ram }),
            Chip::Sa1(s) => s.run(clocks, &mut sa1::Mem { rom, bw: ram }),
            Chip::Dsp(Some(d)) => d.run(clocks),
            _ => {}
        }
    }

    pub fn irq(&self) -> bool {
        match self {
            Chip::Gsu(g) => g.irq(),
            Chip::Sa1(s) => s.irq(),
            _ => false,
        }
    }

    /// The DSP's data (`Some(false)`) or status (`Some(true)`) register at this address.
    fn dsp_port(mapping: Mapping, rom: usize, ram: usize, bank: u8, addr: u16) -> Option<bool> {
        let bank = bank & 0x7F;
        match mapping {
            Mapping::LoRom if rom > 0x10_0000 => match bank {
                0x60..=0x6F if addr < 0x8000 => Some(addr >= 0x4000),
                _ => None,
            },
            Mapping::LoRom => {
                let first = if ram == 0 { 0x30 } else { 0x20 };
                ((first..=0x3F).contains(&bank) && addr >= 0x8000).then_some(addr >= 0xC000)
            }
            _ => (bank <= 0x1F && (0x6000..0x8000).contains(&addr)).then_some(addr >= 0x7000),
        }
    }

    /// A read the cartridge's chip answers; `None` leaves the address to the plain mapping.
    pub fn read(
        &mut self,
        mapping: Mapping,
        rom: &[u8],
        ram: &mut [u8],
        bank: u8,
        addr: u16,
        open: u8,
    ) -> Option<u8> {
        let system = bank & 0x7F < 0x40;
        match self {
            Chip::None => None,
            Chip::Gsu(g) => match bank & 0x7F {
                0x00..=0x3F => match addr {
                    0x3000..=0x34FF => Some(g.read(addr, open)),
                    0x6000..=0x7FFF if g.owns_ram() => Some(open),
                    0x6000..=0x7FFF => ram.get(addr as usize & 0x1FFF).copied(),
                    0x8000.. if g.owns_rom() => Some(Gsu::vector_byte(addr)),
                    _ => None,
                },
                0x40..=0x5F if g.owns_rom() => Some(Gsu::vector_byte(addr)),
                0x40..=0x5F => {
                    let at = (bank as usize & 0x1F) << 16 | addr as usize;
                    rom.get(at % rom.len().max(1)).copied()
                }
                0x70..=0x71 if g.owns_ram() => Some(open),
                0x70..=0x71 => {
                    let at = (bank as usize & 1) << 16 | addr as usize;
                    ram.get(at % ram.len().max(1)).copied()
                }
                _ => None,
            },
            Chip::Sa1(s) => {
                let claimed = if system {
                    matches!(addr, 0x2200..=0x23FF | 0x3000..=0x37FF | 0x6000..=0xFFFF)
                } else {
                    matches!(bank, 0x40..=0x4F | 0xC0..=0xFF)
                };
                if !claimed {
                    return None;
                }
                s.snes_read(&mut sa1::Mem { rom, bw: ram }, bank, addr, open)
            }
            Chip::Dsp(Some(d)) => Some(
                if Self::dsp_port(mapping, rom.len(), ram.len(), bank, addr)? {
                    d.read_status()
                } else {
                    d.read_data()
                },
            ),
            Chip::Dsp(None) => None,
        }
    }

    /// Whether the chip took the write.
    pub fn write(
        &mut self,
        mapping: Mapping,
        rom: &[u8],
        ram: &mut [u8],
        bank: u8,
        addr: u16,
        v: u8,
    ) -> bool {
        let system = bank & 0x7F < 0x40;
        match self {
            Chip::None => false,
            Chip::Gsu(g) => {
                let at = match bank & 0x7F {
                    0x00..=0x3F if (0x3000..=0x34FF).contains(&addr) => {
                        g.write(addr, v);
                        return true;
                    }
                    0x00..=0x3F if (0x6000..0x8000).contains(&addr) => addr as usize & 0x1FFF,
                    0x70..=0x71 => (bank as usize & 1) << 16 | addr as usize,
                    _ => return false,
                };
                if !g.owns_ram() && !ram.is_empty() {
                    let n = ram.len();
                    ram[at % n] = v;
                }
                true
            }
            Chip::Sa1(s) => {
                let claimed = if system {
                    matches!(addr, 0x2200..=0x23FF | 0x3000..=0x37FF | 0x6000..=0x7FFF)
                } else {
                    matches!(bank, 0x40..=0x4F)
                };
                if claimed {
                    s.snes_write(&mut sa1::Mem { rom, bw: ram }, bank, addr, v);
                }
                claimed
            }
            Chip::Dsp(Some(d)) => {
                let port = Self::dsp_port(mapping, rom.len(), ram.len(), bank, addr);
                if port == Some(false) {
                    d.write_data(v);
                }
                port.is_some()
            }
            Chip::Dsp(None) => false,
        }
    }

    /// Whether a loaded chip fits this cartridge and its fields are in range.
    pub fn check_state(&self, s: &Chip) -> Result<(), String> {
        if std::mem::discriminant(self) != std::mem::discriminant(s) {
            return Err("the state has another coprocessor".to_string());
        }
        match (self, s) {
            (_, Chip::Gsu(g)) => g.check_state(),
            (_, Chip::Sa1(s)) => s.check_state(),
            (Chip::Dsp(Some(_)), Chip::Dsp(Some(d))) => d.check_state(),
            (Chip::Dsp(a), Chip::Dsp(b)) if a.is_some() != b.is_some() => {
                Err("the state was saved without the same DSP firmware".to_string())
            }
            _ => Ok(()),
        }
    }
}
