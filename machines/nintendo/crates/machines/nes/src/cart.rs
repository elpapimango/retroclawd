//! The cartridge: PRG and CHR memory and the mapper chips that bank them (mappers 0 NROM, 1 MMC1, 2 UxROM, 3 CNROM, 4 MMC3, 7 AxROM, 9 MMC2, 10 MMC4, 11 Color Dreams,
//! 34 BNROM and NINA-001, 66 GxROM, 69 FME-7, 71 Camerica, 79 NINA-003/006, 87, 5 MMC5 in `mmc5.rs`, 19 Namco 163 in `n163.rs`, and
//! Konami's VRC2, 4, 6 and 7, 21-26 and 85, in `vrc.rs`).
//! Written from the nesdev wiki's register descriptions; nothing here comes from another emulator's source.

pub(crate) use crate::mmc5::Fetch;
use crate::mmc5::{Bank, Mmc5};
use crate::n163::{self, N163, Target};
use crate::vrc::Vrc;
use ines::{Ines, Mirroring as InesMirroring};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mirror {
    Horizontal,
    Vertical,
    Single0,
    Single1,
    FourScreen,
}

/// A step of a VRC6 voice on the console mixer's scale: at full volume its pulse is as loud as the console's.
const VRC6_LEVEL: f64 = 0.1494 / 15.0;
/// A step of a 163 voice (sample times volume): as loud as in Mesen. Boards differed, by up to three times.
const N163_LEVEL: f64 = 0.1494 / 40.0;

/// The boards with one or two bank registers and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Discrete {
    /// Mapper 7: 32 KiB PRG bank, one-screen select in bit 4.
    Axrom,
    /// Mapper 11: PRG in bits 0-1, CHR in bits 4-7.
    ColorDreams,
    /// Mapper 66: PRG in bits 4-5, CHR in bits 0-1.
    Gxrom,
    /// Mapper 34 without CHR ROM: 32 KiB PRG bank.
    Bnrom,
    /// Mapper 71: 16 KiB PRG bank at `$8000`, last bank fixed; bit 4 of `$9000-$9FFF` picks the screen.
    Camerica,
    /// Mapper 79: registers at `$4100-$5FFF`, PRG in bit 3, CHR in bits 0-2.
    Nina3,
    /// Mapper 87: register at `$6000-$7FFF`, CHR in bits 0-1 swapped.
    Jaleco87,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Chip {
    Nrom,
    Mmc1 {
        shift: u8,
        count: u8,
        control: u8,
        chr0: u8,
        chr1: u8,
        prg: u8,
        last_write: u64,
    },
    Uxrom {
        bank: u8,
    },
    Cnrom {
        bank: u8,
    },
    Mmc3 {
        select: u8,
        regs: [u8; 8],
        mirror_h: bool,
        ram_protect: u8,
        latch: u8,
        counter: u8,
        reload: bool,
        irq_enable: bool,
        irq: bool,
        a12_high: bool,
        a12_low_since: u64,
    },
    Discrete {
        kind: Discrete,
        prg: u8,
        chr: u8,
    },
    /// Mapper 34 with CHR ROM: registers at `$7FFD-$7FFF`.
    Nina001 {
        prg: u8,
        chr: [u8; 2],
    },
    /// Mappers 9 (MMC2) and 10 (MMC4): CHR banks chosen by latches that the PPU's tile fetches flip.
    Mmc2 {
        four: bool,
        prg: u8,
        chr: [u8; 4],
        latch: [u8; 2],
        pending: Option<(u8, u8)>,
    },
    /// Mapper 69, Sunsoft FME-7 / 5A.
    Fme7 {
        cmd: u8,
        chr: [u8; 8],
        prg: [u8; 4],
        irq_ctl: u8,
        counter: u16,
        irq: bool,
    },
    Mmc5(Box<Mmc5>),
    /// Mappers 21-26 and 85.
    Vrc(Box<Vrc>),
    /// Mapper 19.
    N163(Box<N163>),
}

#[derive(Clone, Debug)]
pub struct Cart {
    prg: Vec<u8>,
    chr: Vec<u8>,
    chr_ram: bool,
    wram: Vec<u8>,
    chip: Chip,
    mirror: Mirror,
    pub mapper: u16,
    pub battery: bool,
}

#[derive(Debug)]
pub struct Unsupported(pub u16);

/// What a cartridge holds that changes while it runs: the mapper chip, the mirroring, battery or work RAM and CHR RAM. The
/// PRG and CHR ROM are not part of it (a state carries a CRC of them instead).
#[derive(Serialize, Deserialize)]
pub struct CartState {
    chip: Chip,
    mirror: Mirror,
    wram: Vec<u8>,
    /// The CHR memory when it is RAM, else empty.
    chr_ram: Vec<u8>,
}

impl Cart {
    /// A checksum of the ROM contents and the board: the machine a state belongs to.
    pub fn identity(&self) -> u32 {
        let mut h = crc32fast::Hasher::new();
        h.update(&self.mapper.to_le_bytes());
        h.update(&self.prg);
        if !self.chr_ram {
            h.update(&self.chr);
        }
        h.finalize()
    }

    pub fn save_state(&self) -> CartState {
        CartState {
            chip: self.chip.clone(),
            mirror: self.mirror,
            wram: self.wram.clone(),
            chr_ram: if self.chr_ram {
                self.chr.clone()
            } else {
                Vec::new()
            },
        }
    }

    /// Takes a saved cartridge state; refuses one from another board (the mapper chip, the memory sizes).
    pub fn check_state(&self, s: &CartState) -> Result<(), String> {
        if std::mem::discriminant(&s.chip) != std::mem::discriminant(&self.chip) {
            return Err("the state has another mapper chip".to_string());
        }
        if let Chip::Mmc5(m) = &s.chip
            && !m.state_ok()
        {
            return Err("the state's MMC5 is out of range".to_string());
        }
        if s.wram.len() != self.wram.len() {
            return Err("the state has another size of work RAM".to_string());
        }
        let ram = if self.chr_ram { self.chr.len() } else { 0 };
        if s.chr_ram.len() != ram {
            return Err("the state has another size of CHR RAM".to_string());
        }
        Ok(())
    }

    /// Replaces the changing part; call `check_state` first.
    pub fn load_state(&mut self, s: CartState) {
        self.chip = s.chip;
        self.mirror = s.mirror;
        self.wram = s.wram;
        if self.chr_ram {
            self.chr = s.chr_ram;
        }
    }

    pub fn from_ines(n: &Ines) -> Result<Cart, Unsupported> {
        let chip = match n.mapper {
            0 => Chip::Nrom,
            1 => Chip::Mmc1 {
                shift: 0,
                count: 0,
                control: 0x0C,
                chr0: 0,
                chr1: 0,
                prg: 0,
                last_write: 0,
            },
            2 => Chip::Uxrom { bank: 0 },
            7 => Chip::Discrete {
                kind: Discrete::Axrom,
                prg: 0,
                chr: 0,
            },
            11 => Chip::Discrete {
                kind: Discrete::ColorDreams,
                prg: 0,
                chr: 0,
            },
            66 => Chip::Discrete {
                kind: Discrete::Gxrom,
                prg: 0,
                chr: 0,
            },
            71 => Chip::Discrete {
                kind: Discrete::Camerica,
                prg: 0,
                chr: 0,
            },
            79 => Chip::Discrete {
                kind: Discrete::Nina3,
                prg: 0,
                chr: 0,
            },
            87 => Chip::Discrete {
                kind: Discrete::Jaleco87,
                prg: 0,
                chr: 0,
            },
            34 if n.chr_rom.is_empty() => Chip::Discrete {
                kind: Discrete::Bnrom,
                prg: 0,
                chr: 0,
            },
            34 => Chip::Nina001 {
                prg: 0,
                chr: [0, 1],
            },
            9 | 10 => Chip::Mmc2 {
                four: n.mapper == 10,
                prg: 0,
                chr: [0; 4],
                latch: [1, 1],
                pending: None,
            },
            69 => Chip::Fme7 {
                cmd: 0,
                chr: [0; 8],
                prg: [0; 4],
                irq_ctl: 0,
                counter: 0,
                irq: false,
            },
            3 => Chip::Cnrom { bank: 0 },
            4 => Chip::Mmc3 {
                select: 0,
                regs: [0, 2, 4, 5, 6, 7, 0, 1],
                mirror_h: false,
                ram_protect: 0x80,
                latch: 0,
                counter: 0,
                reload: false,
                irq_enable: false,
                irq: false,
                a12_high: false,
                a12_low_since: 0,
            },
            5 => Chip::Mmc5(Box::new(Mmc5::new())),
            21..=26 | 85 => Chip::Vrc(Box::new(Vrc::new(n.mapper, n.submapper))),
            19 => Chip::N163(Box::default()),
            m => return Err(Unsupported(m)),
        };
        let chr_ram = n.chr_rom.is_empty();
        let chr = if chr_ram {
            vec![0; (n.chr_ram.max(8 * 1024)) as usize]
        } else {
            n.chr_rom.clone()
        };
        // an MMC5 board has up to 64 KiB and the header seldom says how much
        let least = if n.mapper == 5 { 64 } else { 8 };
        let own = if n.mapper == 19 { n163::RAM } else { 0 };
        let wram_size = (n.prg_ram + n.prg_nvram).max(least * 1024) as usize + own;
        let mirror = if n.mirroring == InesMirroring::FourScreen {
            Mirror::FourScreen
        } else if n.mirroring == InesMirroring::Vertical {
            Mirror::Vertical
        } else {
            Mirror::Horizontal
        };
        Ok(Cart {
            prg: n.prg_rom.clone(),
            chr,
            chr_ram,
            wram: vec![0; wram_size],
            chip,
            mirror,
            mapper: n.mapper,
            battery: n.battery,
        })
    }

    pub fn wram(&self) -> &[u8] {
        &self.wram
    }
    pub fn wram_mut(&mut self) -> &mut [u8] {
        &mut self.wram
    }

    fn prg_banks_16k(&self) -> usize {
        (self.prg.len() / 0x4000).max(1)
    }
    fn prg_banks_8k(&self) -> usize {
        (self.prg.len() / 0x2000).max(1)
    }
    fn chr_len(&self) -> usize {
        self.chr.len().max(1)
    }

    /// CPU read of `$4020-$FFFF`; `None` leaves the bus open.
    pub fn cpu_read(&self, addr: u16) -> Option<u8> {
        if let Chip::Mmc5(m) = &self.chip {
            return match addr {
                0x5000..=0x5FFF => m.read(addr),
                0x6000.. => Some(match m.bank(addr) {
                    Bank::Rom(n) => {
                        let o = n * 0x2000 + usize::from(addr & 0x1FFF);
                        self.prg[o % self.prg.len()]
                    }
                    Bank::Ram(n) => {
                        let o = n * 0x2000 + usize::from(addr & 0x1FFF);
                        self.wram[o % self.wram.len()]
                    }
                }),
                _ => None,
            };
        }
        if let Chip::Fme7 { prg, .. } = &self.chip
            && (0x6000..0x8000).contains(&addr)
        {
            let r = prg[0];
            return if r & 0x40 == 0 {
                let off =
                    (r as usize & 0x3F) % self.prg_banks_8k() * 0x2000 + (addr as usize & 0x1FFF);
                Some(self.prg[off])
            } else if r & 0x80 != 0 {
                Some(self.wram[(addr as usize - 0x6000) % self.wram.len()])
            } else {
                None
            };
        }
        if let Chip::N163(m) = &self.chip
            && addr < 0x6000
        {
            return m.read(addr, &self.wram[self.wram.len() - n163::RAM..]);
        }
        match addr {
            0x6000..=0x7FFF => {
                if let Chip::Mmc3 { ram_protect, .. } = self.chip
                    && ram_protect & 0x80 == 0
                {
                    return None;
                }
                Some(self.wram[(addr as usize - 0x6000) % self.wram.len()])
            }
            0x8000..=0xFFFF => Some(self.prg[self.prg_offset(addr)]),
            _ => None,
        }
    }

    /// The PRG-ROM byte behind a CPU address, always inside the ROM (a NES 2.0 size need not be whole banks).
    fn prg_offset(&self, addr: u16) -> usize {
        self.prg_bank_offset(addr) % self.prg.len()
    }

    fn prg_bank_offset(&self, addr: u16) -> usize {
        let a = addr as usize & 0x7FFF;
        let n16 = self.prg_banks_16k();
        let n8 = self.prg_banks_8k();
        match &self.chip {
            // the MMC5 maps its own windows in `cpu_read`
            Chip::Nrom | Chip::Cnrom { .. } | Chip::Mmc5(_) => a % self.prg.len(),
            Chip::Discrete {
                kind: Discrete::Camerica,
                prg,
                ..
            } => {
                if a < 0x4000 {
                    (*prg as usize % n16) * 0x4000 + a
                } else {
                    (n16 - 1) * 0x4000 + (a - 0x4000)
                }
            }
            Chip::Discrete { kind, prg, .. } => {
                let bank = match kind {
                    Discrete::Axrom | Discrete::Bnrom => *prg as usize & 0x0F,
                    Discrete::Nina3 | Discrete::Gxrom | Discrete::ColorDreams => *prg as usize,
                    _ => 0,
                };
                (bank * 0x8000 + a) % self.prg.len()
            }
            Chip::Nina001 { prg, .. } => (*prg as usize * 0x8000 + a) % self.prg.len(),
            Chip::Mmc2 { four, prg, .. } => {
                let slot = a / 0x2000;
                if *four {
                    if a < 0x4000 {
                        (*prg as usize & 0x0F) % n16 * 0x4000 + a
                    } else {
                        (n16 - 1) * 0x4000 + (a - 0x4000)
                    }
                } else if slot == 0 {
                    (*prg as usize & 0x0F) % n8 * 0x2000 + (a & 0x1FFF)
                } else {
                    (n8 * 4 + slot - 4) % n8 * 0x2000 + (a & 0x1FFF)
                }
            }
            Chip::Fme7 { prg, .. } => {
                let slot = a / 0x2000;
                let bank = if slot == 3 {
                    n8 - 1
                } else {
                    prg[slot + 1] as usize & 0x3F
                };
                bank % n8 * 0x2000 + (a & 0x1FFF)
            }
            Chip::Uxrom { bank } => {
                if a < 0x4000 {
                    (*bank as usize % n16) * 0x4000 + a
                } else {
                    (n16 - 1) * 0x4000 + (a - 0x4000)
                }
            }
            Chip::Mmc1 { control, prg, .. } => {
                let bank = (*prg & 0x0F) as usize;
                match (control >> 2) & 3 {
                    0 | 1 => ((bank & !1) % n16) * 0x4000 % self.prg.len() + a, // 32 KiB mode
                    2 => {
                        if a < 0x4000 {
                            a // first bank fixed at $8000
                        } else {
                            (bank % n16) * 0x4000 + (a - 0x4000)
                        }
                    }
                    _ => {
                        if a < 0x4000 {
                            (bank % n16) * 0x4000 + a
                        } else {
                            (n16 - 1) * 0x4000 + (a - 0x4000)
                        }
                    }
                }
            }
            Chip::Vrc(m) => m.prg_bank(a / 0x2000, n8) * 0x2000 + (a & 0x1FFF),
            Chip::N163(m) => m.prg_bank(a / 0x2000, n8) * 0x2000 + (a & 0x1FFF),
            Chip::Mmc3 { select, regs, .. } => {
                let swap = select & 0x40 != 0;
                let slot = a / 0x2000;
                let bank = match (slot, swap) {
                    (0, false) | (2, true) => regs[6] as usize & 0x3F,
                    (1, _) => regs[7] as usize & 0x3F,
                    (2, false) | (0, true) => n8 - 2,
                    _ => n8 - 1,
                };
                (bank % n8) * 0x2000 + (a & 0x1FFF)
            }
        }
    }

    /// CPU write of `$4020-$FFFF`. `cycle` is the CPU cycle count (MMC1 ignores writes on consecutive cycles).
    pub fn cpu_write(&mut self, addr: u16, v: u8, cycle: u64) {
        if let Chip::Mmc5(m) = &mut self.chip {
            match addr {
                0x5000..=0x5FFF => m.write(addr, v),
                0x6000..=0xFFFF => {
                    if let Bank::Ram(n) = m.bank(addr)
                        && m.ram_writable()
                    {
                        let o = n * 0x2000 + usize::from(addr & 0x1FFF);
                        let len = self.wram.len();
                        self.wram[o % len] = v;
                    }
                }
                _ => {}
            }
            return;
        }
        match &mut self.chip {
            Chip::Discrete {
                kind: Discrete::Nina3,
                prg,
                chr,
            } if (0x4100..0x6000).contains(&addr) && addr & 0xE100 == 0x4100 => {
                *prg = (v >> 3) & 1;
                *chr = v & 7;
                return;
            }
            Chip::Discrete {
                kind: Discrete::Jaleco87,
                chr,
                ..
            } if (0x6000..0x8000).contains(&addr) => {
                *chr = ((v & 1) << 1) | ((v >> 1) & 1);
                return;
            }
            Chip::Nina001 { prg, chr } if (0x7FFD..=0x7FFF).contains(&addr) => {
                match addr {
                    0x7FFD => *prg = v & 1,
                    0x7FFE => chr[0] = v & 0x0F,
                    _ => chr[1] = v & 0x0F,
                }
                // The registers sit on top of work RAM, which still takes the write.
            }
            _ => {}
        }
        if let Chip::N163(m) = &mut self.chip {
            let own = self.wram.len() - n163::RAM;
            if !(0x6000..0x8000).contains(&addr) {
                m.write(addr, v, &mut self.wram[own..]);
            } else if m.ram_writable(addr) {
                self.wram[usize::from(addr - 0x6000)] = v;
            }
            return;
        }
        if addr < 0x6000 {
            return;
        }
        if matches!(self.chip, Chip::Fme7 { .. }) && addr < 0x8000 {
            if let Chip::Fme7 { prg, .. } = &self.chip
                && prg[0] & 0xC0 == 0xC0
            {
                let n = self.wram.len();
                self.wram[(addr as usize - 0x6000) % n] = v;
            }
            return;
        }
        if (0x6000..0x8000).contains(&addr) {
            if let Chip::Mmc3 { ram_protect, .. } = self.chip
                && ram_protect & 0xC0 != 0x80
            {
                return;
            }
            let n = self.wram.len();
            self.wram[(addr as usize - 0x6000) % n] = v;
            return;
        }
        if addr < 0x8000 {
            return;
        }
        match &mut self.chip {
            Chip::Nrom | Chip::Mmc5(_) | Chip::N163(_) => {}
            Chip::Vrc(m) => {
                if let Some(mirror) = m.write(addr, v) {
                    self.mirror = mirror;
                }
            }
            Chip::Discrete { kind, prg, chr } => match kind {
                Discrete::Axrom => {
                    *prg = v & 7;
                    self.mirror = if v & 0x10 != 0 {
                        Mirror::Single1
                    } else {
                        Mirror::Single0
                    };
                }
                Discrete::ColorDreams => {
                    *prg = v & 3;
                    *chr = v >> 4;
                }
                Discrete::Gxrom => {
                    *prg = (v >> 4) & 3;
                    *chr = v & 3;
                }
                Discrete::Bnrom => *prg = v,
                Discrete::Camerica => {
                    if addr >= 0xC000 {
                        *prg = v;
                    } else if (0x9000..0xA000).contains(&addr) {
                        self.mirror = if v & 0x10 != 0 {
                            Mirror::Single1
                        } else {
                            Mirror::Single0
                        };
                    }
                }
                Discrete::Nina3 | Discrete::Jaleco87 => {}
            },
            Chip::Nina001 { .. } => {}
            Chip::Mmc2 { four, prg, chr, .. } => {
                match addr & 0xF000 {
                    0xA000 => *prg = v & 0x0F,
                    0xB000 => chr[0] = v & 0x1F,
                    0xC000 => chr[1] = v & 0x1F,
                    0xD000 => chr[2] = v & 0x1F,
                    0xE000 => chr[3] = v & 0x1F,
                    0xF000 => {
                        self.mirror = if v & 1 != 0 {
                            Mirror::Horizontal
                        } else {
                            Mirror::Vertical
                        };
                    }
                    _ => {}
                }
                let _ = four;
            }
            Chip::Fme7 {
                cmd,
                chr,
                prg,
                irq_ctl,
                counter,
                irq,
            } => match addr & 0xE000 {
                0x8000 => *cmd = v & 0x0F,
                0xA000 => match *cmd {
                    0..=7 => chr[*cmd as usize] = v,
                    8..=11 => prg[*cmd as usize - 8] = v,
                    12 => {
                        self.mirror = match v & 3 {
                            0 => Mirror::Vertical,
                            1 => Mirror::Horizontal,
                            2 => Mirror::Single0,
                            _ => Mirror::Single1,
                        }
                    }
                    13 => {
                        *irq_ctl = v;
                        *irq = false;
                    }
                    14 => *counter = (*counter & 0xFF00) | v as u16,
                    _ => *counter = (*counter & 0x00FF) | ((v as u16) << 8),
                },
                _ => {}
            },
            Chip::Uxrom { bank } => *bank = v,
            Chip::Cnrom { bank } => *bank = v,
            Chip::Mmc1 {
                shift,
                count,
                control,
                chr0,
                chr1,
                prg,
                last_write,
            } => {
                if cycle == *last_write + 1 {
                    *last_write = cycle;
                    return;
                }
                *last_write = cycle;
                if v & 0x80 != 0 {
                    *shift = 0;
                    *count = 0;
                    *control |= 0x0C;
                } else {
                    *shift |= (v & 1) << *count;
                    *count += 1;
                    if *count == 5 {
                        let value = *shift;
                        match (addr >> 13) & 3 {
                            0 => *control = value,
                            1 => *chr0 = value,
                            2 => *chr1 = value,
                            _ => *prg = value,
                        }
                        *shift = 0;
                        *count = 0;
                    }
                }
                let c = *control;
                self.mirror = match c & 3 {
                    0 => Mirror::Single0,
                    1 => Mirror::Single1,
                    2 => Mirror::Vertical,
                    _ => Mirror::Horizontal,
                };
            }
            Chip::Mmc3 {
                select,
                regs,
                mirror_h,
                ram_protect,
                latch,
                counter,
                reload,
                irq_enable,
                irq,
                ..
            } => {
                match (addr & 0xE001, addr & 1) {
                    (0x8000, _) => *select = v,
                    (0x8001, _) => {
                        let r = (*select & 7) as usize;
                        regs[r] = if r < 2 { v & 0xFE } else { v };
                    }
                    (0xA000, _) => *mirror_h = v & 1 != 0,
                    (0xA001, _) => *ram_protect = v,
                    (0xC000, _) => *latch = v,
                    (0xC001, _) => {
                        *counter = 0;
                        *reload = true;
                    }
                    (0xE000, _) => {
                        *irq_enable = false;
                        *irq = false;
                    }
                    _ => *irq_enable = true,
                }
                if self.mirror != Mirror::FourScreen {
                    self.mirror = if *mirror_h {
                        Mirror::Horizontal
                    } else {
                        Mirror::Vertical
                    };
                }
            }
        }
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let a = addr as usize & 0x1FFF;
        let len = self.chr_len();
        match &self.chip {
            Chip::Mmc5(m) => m.chr_offset(a) % len,
            Chip::Vrc(m) => m.chr_offset(a) % len,
            Chip::N163(m) => match m.target(a as u16) {
                Target::Chr(o) | Target::Ciram(o) => o % len,
            },
            Chip::Nrom | Chip::Uxrom { .. } => a % len,
            Chip::Cnrom { bank } => (*bank as usize * 0x2000 + a) % len,
            Chip::Discrete { kind, chr, .. } => match kind {
                Discrete::Axrom | Discrete::Bnrom | Discrete::Camerica => a % len,
                _ => (*chr as usize * 0x2000 + a) % len,
            },
            Chip::Nina001 { chr, .. } => (chr[a / 0x1000] as usize * 0x1000 + (a & 0xFFF)) % len,
            Chip::Mmc2 { chr, latch, .. } => {
                let side = a / 0x1000;
                (chr[side * 2 + (latch[side] & 1) as usize] as usize * 0x1000 + (a & 0xFFF)) % len
            }
            Chip::Fme7 { chr, .. } => (chr[a / 0x400] as usize * 0x400 + (a & 0x3FF)) % len,
            Chip::Mmc1 {
                control,
                chr0,
                chr1,
                ..
            } => {
                if control & 0x10 == 0 {
                    ((*chr0 as usize & !1) * 0x1000 + a) % len
                } else if a < 0x1000 {
                    (*chr0 as usize * 0x1000 + a) % len
                } else {
                    (*chr1 as usize * 0x1000 + (a - 0x1000)) % len
                }
            }
            Chip::Mmc3 { select, regs, .. } => {
                let a = if select & 0x80 != 0 { a ^ 0x1000 } else { a };
                let bank = match a / 0x400 {
                    0 => regs[0] as usize,
                    1 => regs[0] as usize + 1,
                    2 => regs[1] as usize,
                    3 => regs[1] as usize + 1,
                    n => regs[n - 2] as usize,
                };
                (bank * 0x400 + (a & 0x3FF)) % len
            }
        }
    }

    /// A pattern address the board leads to the console's nametable memory instead (the 163).
    pub(crate) fn chr_in_vram(&self, addr: u16) -> Option<usize> {
        match &self.chip {
            Chip::N163(m) => match m.target(addr) {
                Target::Ciram(o) => Some(o),
                Target::Chr(_) => None,
            },
            _ => None,
        }
    }

    pub fn chr_read(&self, addr: u16) -> u8 {
        self.chr[self.chr_offset(addr)]
    }
    pub fn chr_write(&mut self, addr: u16, v: u8) {
        if self.chr_ram {
            let o = self.chr_offset(addr);
            self.chr[o] = v;
        }
    }

    /// Offset into 4 KiB of nametable memory for a PPU address `$2000-$2FFF`.
    pub fn nt_offset(&self, addr: u16) -> usize {
        let table = ((addr >> 10) & 3) as usize;
        let page = match self.mirror {
            Mirror::Horizontal => table >> 1,
            Mirror::Vertical => table & 1,
            Mirror::Single0 => 0,
            Mirror::Single1 => 1,
            Mirror::FourScreen => table,
        };
        page * 0x400 + (addr as usize & 0x3FF)
    }

    /// What the CPU's read of `addr` changes in the cartridge.
    pub fn cpu_read_done(&mut self, addr: u16) {
        if let Chip::Mmc5(m) = &mut self.chip {
            m.read_done(addr);
        }
        if let Chip::N163(m) = &mut self.chip {
            m.read_done(addr);
        }
    }

    /// The nametable byte at a PPU address `$2000-$2FFF`, as the PPU reads it.
    pub(crate) fn nt_read(&mut self, addr: u16, vram: &[u8]) -> u8 {
        if let Chip::Mmc5(m) = &mut self.chip {
            return m.nt_read(addr, vram);
        }
        self.nt_peek(addr, vram)
    }

    pub(crate) fn nt_peek(&self, addr: u16, vram: &[u8]) -> u8 {
        if let Chip::Mmc5(m) = &self.chip {
            return m.nt_peek(addr, vram);
        }
        if let Chip::N163(m) = &self.chip {
            return match m.target(addr & 0x2FFF) {
                Target::Chr(o) => self.chr[o % self.chr.len()],
                Target::Ciram(o) => vram[o],
            };
        }
        vram[self.nt_offset(addr)]
    }

    pub(crate) fn nt_write(&mut self, addr: u16, v: u8, vram: &mut [u8]) {
        if let Chip::Mmc5(m) = &mut self.chip {
            return m.nt_write(addr, v, vram);
        }
        if let Chip::N163(m) = &self.chip {
            if let Target::Ciram(o) = m.target(addr & 0x2FFF) {
                vram[o] = v;
            }
            return;
        }
        vram[self.nt_offset(addr)] = v;
    }

    /// What the following PPU reads are for, and whether sprites are 8 x 16.
    pub(crate) fn set_fetch(&mut self, fetch: Fetch, tall: bool) {
        if let Chip::Mmc5(m) = &mut self.chip {
            m.set_fetch(fetch, tall);
        }
    }

    /// Background fetches for `line` start, at tile number `column`.
    pub(crate) fn set_line(&mut self, line: u16, column: u8) {
        if let Chip::Mmc5(m) = &mut self.chip {
            m.set_line(line, column);
        }
    }

    /// The cartridge's own sound, on the console mixer's scale.
    pub(crate) fn sound(&self) -> f64 {
        match &self.chip {
            Chip::Mmc5(m) => m.sound(),
            Chip::Vrc(m) => f64::from(m.sound()) * VRC6_LEVEL,
            Chip::N163(m) => m.sound(&self.wram[self.wram.len() - n163::RAM..]) * N163_LEVEL,
            _ => 0.0,
        }
    }

    /// A visible line started with rendering on.
    pub(crate) fn scanline(&mut self) {
        if let Chip::Mmc5(m) = &mut self.chip {
            m.scanline();
        }
    }

    /// The PPU is not drawing.
    pub(crate) fn ppu_idle(&mut self) {
        if let Chip::Mmc5(m) = &mut self.chip {
            m.idle();
        }
    }

    /// The PPU put `addr` on its address bus at PPU dot count `dot`. MMC3 counts rising edges of A12 that follow a long
    /// enough low period.
    pub fn ppu_bus(&mut self, addr: u16, dot: u64) {
        if let Chip::Mmc2 {
            four,
            latch,
            pending,
            ..
        } = &mut self.chip
        {
            // A tile fetch from the trigger addresses flips the latch after that fetch, so the change waits for the next one.
            if let Some((side, which)) = pending.take() {
                latch[(side & 1) as usize] = which & 1;
            }
            let hit = match addr {
                0x0FD8 => Some((0, 0)),
                0x0FE8 => Some((0, 1)),
                0x0FD9..=0x0FDF if *four => Some((0, 0)),
                0x0FE9..=0x0FEF if *four => Some((0, 1)),
                0x1FD8..=0x1FDF => Some((1, 0)),
                0x1FE8..=0x1FEF => Some((1, 1)),
                _ => None,
            };
            *pending = hit;
        }
        if let Chip::Mmc3 {
            latch,
            counter,
            reload,
            irq_enable,
            irq,
            a12_high,
            a12_low_since,
            ..
        } = &mut self.chip
        {
            let high = addr & 0x1000 != 0;
            if high && !*a12_high {
                // A rising edge counts when A12 was low for about three CPU cycles (nine PPU dots).
                if dot.wrapping_sub(*a12_low_since) >= 9 {
                    if *counter == 0 || *reload {
                        *counter = *latch;
                    } else {
                        *counter -= 1;
                    }
                    *reload = false;
                    if *counter == 0 && *irq_enable {
                        *irq = true;
                    }
                }
            }
            if !high && *a12_high {
                *a12_low_since = dot;
            }
            *a12_high = high;
        }
    }

    pub fn irq(&self) -> bool {
        if let Chip::Mmc5(m) = &self.chip {
            return m.irq();
        }
        match &self.chip {
            Chip::Vrc(m) => return m.irq(),
            Chip::N163(m) => return m.irq(),
            _ => {}
        }
        matches!(
            self.chip,
            Chip::Mmc3 { irq: true, .. } | Chip::Fme7 { irq: true, .. }
        )
    }

    /// A CPU cycle begins (the VRC and 163 counters: a write does not count its own cycle).
    pub fn cpu_begin(&mut self) {
        match &mut self.chip {
            Chip::Vrc(m) => m.tick(),
            Chip::N163(m) => {
                let own = self.wram.len() - n163::RAM;
                m.tick(&mut self.wram[own..]);
            }
            _ => {}
        }
    }

    /// One CPU cycle has passed (the FME-7's counter runs on the CPU clock).
    pub fn cpu_tick(&mut self) {
        if let Chip::Mmc5(m) = &mut self.chip {
            m.sound_tick();
        }
        if let Chip::Fme7 {
            irq_ctl,
            counter,
            irq,
            ..
        } = &mut self.chip
            && *irq_ctl & 0x80 != 0
        {
            let (n, wrapped) = counter.overflowing_sub(1);
            *counter = n;
            if wrapped && *irq_ctl & 1 != 0 {
                *irq = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `prg_kib` of PRG where every 8 KiB holds its own index, and `chr_kib` of CHR where every 1 KiB does.
    fn board(mapper: u16, prg_kib: usize, chr_kib: usize) -> Cart {
        let prg = (0..prg_kib / 8)
            .flat_map(|b| vec![b as u8; 0x2000])
            .collect();
        let chr = (0..chr_kib).flat_map(|b| vec![b as u8; 0x400]).collect();
        Cart::from_ines(&Ines::new(mapper, prg, chr)).unwrap()
    }

    /// Each wiring of the VRC2 and VRC4 finds its CHR registers, and submapper 0 finds both boards'.
    #[test]
    fn the_vrc_boards_wire_their_registers_differently() {
        for (mapper, submapper, pins) in [
            (21, 1, [2, 4]),
            (21, 2, [0x40, 0x80]),
            (21, 0, [2, 4]),
            (21, 0, [0x40, 0x80]),
            (22, 0, [2, 1]),
            (23, 1, [1, 2]),
            (23, 2, [4, 8]),
            (23, 3, [1, 2]),
            (23, 0, [4, 8]),
            (25, 1, [2, 1]),
            (25, 2, [8, 4]),
            (25, 0, [2, 1]),
        ] {
            let mut rom = Ines::new(mapper, vec![0; 0x20000], Vec::new());
            rom.chr_rom = (0..256usize).flat_map(|b| vec![b as u8; 0x400]).collect();
            rom.submapper = submapper;
            let mut c = Cart::from_ines(&rom).unwrap();
            // bank $5A in the register pair of slot 3 ($C002, $C003)
            c.cpu_write(0xC000 | pins[1], 0x0A, 0);
            c.cpu_write(0xC000 | pins[1] | pins[0], 0x05, 0);
            let want = if mapper == 22 { 0x2D } else { 0x5A };
            assert_eq!(c.chr_read(0x0C00), want, "{mapper}.{submapper}");
        }
    }

    #[test]
    fn vrc4_swaps_its_fixed_bank() {
        let mut c = board(23, 128, 0);
        c.cpu_write(0x8000, 5, 0);
        c.cpu_write(0xA000, 6, 0);
        let banks = |c: &Cart| [0x8000, 0xA000, 0xC000, 0xE000].map(|a| c.cpu_read(a).unwrap());
        assert_eq!(banks(&c), [5, 6, 14, 15]);
        c.cpu_write(0x9002, 2, 0);
        assert_eq!(banks(&c), [14, 6, 5, 15]);
    }

    #[test]
    fn the_vrc_counter_runs_by_line_or_by_cycle() {
        for (control, cycles) in [(2, 114 * 3), (6, 3)] {
            let mut c = board(24, 128, 128);
            c.cpu_write(0xF000, 0xFD, 0);
            c.cpu_write(0xF001, control, 0);
            let after = (1..).find(|_| {
                c.cpu_begin();
                c.irq()
            });
            // three lines of 341 dots are 341 cycles
            assert_eq!(after, Some(if control == 2 { 341 } else { cycles }));
            c.cpu_write(0xF002, 0, 0);
            assert!(!c.irq());
        }
    }

    #[test]
    fn vrc7_banks_three_windows() {
        let mut c = board(85, 128, 128);
        c.cpu_write(0x8000, 3, 0);
        c.cpu_write(0x8010, 4, 0);
        c.cpu_write(0x9000, 5, 0);
        c.cpu_write(0xD008, 77, 0);
        assert_eq!(
            [0x8000, 0xA000, 0xC000, 0xE000].map(|a| c.cpu_read(a).unwrap()),
            [3, 4, 5, 15]
        );
        assert_eq!(c.chr_read(0x1C00), 77);
    }

    #[test]
    fn the_163_banks_nametables_and_keeps_its_ram() {
        let mut c = board(19, 128, 128);
        let mut vram = vec![0; 0x1000];
        c.cpu_write(0xC000, 0xE1, 0);
        c.cpu_write(0xC800, 9, 0);
        c.nt_write(0x2005, 0x42, &mut vram);
        c.nt_write(0x2405, 0x43, &mut vram);
        assert_eq!((vram[0x405], c.nt_peek(0x2405, &vram)), (0x42, 9));
        c.cpu_write(0x8000, 0xE1, 0);
        assert_eq!(c.chr_in_vram(5), Some(0x405));
        c.cpu_write(0xE800, 0x40, 0);
        assert_eq!(c.chr_in_vram(5), None);
        // the chip's RAM steps by itself and reads back; work RAM needs $4x in $F800
        c.cpu_write(0xF800, 0x80, 0);
        c.cpu_write(0x4800, 0x11, 0);
        c.cpu_write(0x4800, 0x22, 0);
        c.cpu_write(0x6000, 0x33, 0);
        assert_eq!(c.wram()[0x2000..0x2002], [0x11, 0x22]);
        assert_eq!(c.cpu_read(0x6000), Some(0));
        c.cpu_write(0xF800, 0x4E, 0);
        c.cpu_write(0x6000, 0x33, 0);
        c.cpu_write(0x6800, 0x33, 0);
        assert_eq!(
            (c.cpu_read(0x6000), c.cpu_read(0x6800)),
            (Some(0x33), Some(0))
        );
    }

    #[test]
    fn the_163_counts_cycles_up_to_7fff() {
        let mut c = board(19, 128, 128);
        c.cpu_write(0x5000, 0xF0, 0);
        c.cpu_write(0x5800, 0xFF, 0);
        for _ in 0..14 {
            c.cpu_begin();
        }
        assert!(!c.irq());
        c.cpu_begin();
        assert!(c.irq());
        c.cpu_write(0x5000, 0, 0);
        assert!(!c.irq());
    }

    #[test]
    fn axrom_banks_32k_and_picks_the_screen() {
        let mut c = board(7, 128, 0);
        c.cpu_write(0x8000, 0x12, 0);
        assert_eq!(c.cpu_read(0x8000), Some(8));
        assert_eq!(c.cpu_read(0xFFFF), Some(11));
        assert_eq!(c.mirror, Mirror::Single1);
    }

    #[test]
    fn color_dreams_and_gxrom_split_the_register() {
        let mut c = board(11, 64, 32);
        c.cpu_write(0x8000, 0x31, 0);
        assert_eq!(c.cpu_read(0x8000), Some(4));
        assert_eq!(c.chr_read(0), 24);
        let mut g = board(66, 128, 32);
        g.cpu_write(0x8000, 0x21, 0);
        assert_eq!(g.cpu_read(0x8000), Some(8));
        assert_eq!(g.chr_read(0), 8);
    }

    #[test]
    fn camerica_fixes_the_last_16k() {
        let mut c = board(71, 64, 0);
        c.cpu_write(0xC000, 1, 0);
        assert_eq!(c.cpu_read(0x8000), Some(2));
        assert_eq!(c.cpu_read(0xC000), Some(6));
        c.cpu_write(0x9000, 0x10, 0);
        assert_eq!(c.mirror, Mirror::Single1);
    }

    #[test]
    fn nina_registers_sit_outside_the_rom() {
        let mut c = board(79, 64, 64);
        c.cpu_write(0x4100, 0x0B, 0);
        assert_eq!(c.cpu_read(0x8000), Some(4));
        assert_eq!(c.chr_read(0), 24);
        let mut j = board(87, 16, 32);
        j.cpu_write(0x6000, 2, 0);
        assert_eq!(j.chr_read(0), 8);
        let mut n = board(34, 64, 32);
        n.cpu_write(0x7FFD, 1, 0);
        n.cpu_write(0x7FFF, 3, 0);
        assert_eq!(n.cpu_read(0x8000), Some(4));
        assert_eq!(n.chr_read(0x1000), 12);
    }

    #[test]
    fn odd_sizes_and_bad_latches_do_not_panic() {
        let mut c = board(9, 16, 4);
        c.cpu_read(0xA000);
        c.cpu_read(0xFFFF);
        if let Chip::Mmc2 { latch, pending, .. } = &mut c.chip {
            *latch = [9, 9];
            *pending = Some((7, 7));
        }
        c.chr_read(0x1000);
        c.ppu_bus(0x1000, 0);
        c.chr_read(0x0000);
    }

    #[test]
    fn mmc2_latch_flips_after_the_trigger_fetch() {
        let mut c = board(9, 128, 64);
        c.cpu_write(0xB000, 2, 0); // left FD
        c.cpu_write(0xC000, 5, 0); // left FE
        assert_eq!(c.chr_read(0), 20, "power-on latch is FE");
        c.ppu_bus(0x0FD8, 0);
        assert_eq!(
            c.chr_read(0x0FD8),
            23,
            "the trigger fetch still uses the old bank"
        );
        c.ppu_bus(0x0000, 1);
        assert_eq!(c.chr_read(0), 8);
        c.cpu_write(0xA000, 3, 0);
        assert_eq!(c.cpu_read(0x8000), Some(3));
        assert_eq!(c.cpu_read(0xA000), Some(13));
    }

    #[test]
    fn mmc4_banks_16k() {
        let mut c = board(10, 128, 64);
        c.cpu_write(0xA000, 2, 0);
        assert_eq!(c.cpu_read(0x8000), Some(4));
        assert_eq!(c.cpu_read(0xC000), Some(14));
    }

    #[test]
    fn fme7_counts_cpu_cycles_to_an_irq() {
        let mut c = board(69, 128, 64);
        let reg = |c: &mut Cart, r: u8, v: u8| {
            c.cpu_write(0x8000, r, 0);
            c.cpu_write(0xA000, v, 0);
        };
        reg(&mut c, 9, 5);
        assert_eq!(c.cpu_read(0x8000), Some(5));
        assert_eq!(c.cpu_read(0xE000), Some(15));
        reg(&mut c, 8, 3);
        assert_eq!(c.cpu_read(0x6000), Some(3));
        reg(&mut c, 14, 2);
        reg(&mut c, 15, 0);
        reg(&mut c, 13, 0x81);
        for _ in 0..2 {
            c.cpu_tick();
        }
        assert!(!c.irq());
        c.cpu_tick(); // 0 -> $FFFF
        assert!(c.irq());
        reg(&mut c, 13, 0x81);
        assert!(!c.irq());
    }

    #[test]
    fn mmc5_maps_prg_rom_and_protected_ram() {
        let mut c = board(5, 128, 128);
        assert_eq!(c.cpu_read(0xE000), Some(15), "the last bank at power-on");
        c.cpu_write(0x5115, 0x86, 0);
        c.cpu_write(0x5100, 2, 0); // 16 + 8 + 8
        assert_eq!(c.cpu_read(0x8000), Some(6));
        assert_eq!(c.cpu_read(0xA000), Some(7));
        c.cpu_write(0x5116, 0x02, 0); // RAM page 2 at $C000
        c.cpu_write(0xC000, 9, 0);
        assert_eq!(c.cpu_read(0xC000), Some(0), "protected");
        c.cpu_write(0x5102, 2, 0);
        c.cpu_write(0x5103, 1, 0);
        c.cpu_write(0xC000, 9, 0);
        c.cpu_write(0x5113, 2, 0);
        assert_eq!(c.cpu_read(0x6000), Some(9), "the same page at $6000");
    }

    #[test]
    fn mmc5_has_a_chr_set_for_sprites_and_one_for_the_background() {
        let mut c = board(5, 128, 128);
        c.cpu_write(0x5101, 3, 0); // 1 KiB banks
        c.cpu_write(0x5124, 40, 0);
        c.cpu_write(0x5128, 50, 0);
        c.set_fetch(Fetch::Sprite, true);
        assert_eq!(c.chr_read(0x1000), 40);
        c.set_fetch(Fetch::Background, true);
        assert_eq!(c.chr_read(0x1000), 50);
        c.set_fetch(Fetch::Sprite, false);
        assert_eq!(c.chr_read(0x0000), 50, "8x8: the set written last");
        c.cpu_write(0x5101, 1, 0); // 4 KiB banks
        c.cpu_write(0x512B, 3, 0);
        c.set_fetch(Fetch::Background, true);
        assert_eq!(c.chr_read(0x1400), 13);
    }

    #[test]
    fn mmc5_nametables_fill_and_per_tile_attributes() {
        let mut c = board(5, 128, 128);
        let mut vram = [0u8; 4096];
        c.cpu_write(0x5105, 0b11_10_01_00, 0);
        c.cpu_write(0x5106, 0x42, 0);
        c.cpu_write(0x5107, 2, 0);
        c.nt_write(0x2400, 7, &mut vram);
        assert_eq!(vram[0x400], 7);
        assert_eq!(c.nt_read(0x2C00, &vram), 0x42);
        assert_eq!(c.nt_read(0x2FC0, &vram), 0xAA);
        c.cpu_write(0x5104, 2, 0);
        c.cpu_write(0x5C05, 0x83, 0); // tile 5: palette 2, 4 KiB bank 3
        c.cpu_write(0x5104, 1, 0);
        c.set_fetch(Fetch::Background, false);
        c.nt_read(0x2005, &vram);
        assert_eq!(c.nt_read(0x23C1, &vram), 0xAA);
        assert_eq!(c.chr_read(0x0400), 13);
    }

    #[test]
    fn mmc5_counts_lines_to_an_irq_and_multiplies() {
        let mut c = board(5, 128, 128);
        c.cpu_write(0x5203, 2, 0);
        c.cpu_write(0x5204, 0x80, 0);
        c.scanline(); // line 0
        c.scanline();
        assert!(!c.irq());
        c.scanline();
        assert!(c.irq());
        assert_eq!(c.cpu_read(0x5204), Some(0xC0));
        c.cpu_read_done(0x5204);
        assert!(!c.irq());
        c.ppu_idle();
        assert_eq!(c.cpu_read(0x5204), Some(0));
        c.cpu_write(0x5205, 200, 0);
        c.cpu_write(0x5206, 3, 0);
        assert_eq!(
            (c.cpu_read(0x5205), c.cpu_read(0x5206)),
            (Some(0x58), Some(2))
        );
    }

    #[test]
    fn mmc5_splits_the_screen_at_a_tile_with_its_own_scroll_and_bank() {
        let mut c = board(5, 128, 128);
        let vram = [0u8; 4096];
        c.cpu_write(0x5104, 2, 0);
        c.cpu_write(0x5C00 + 5 * 32 + 1, 0x77, 0); // row 5, column 1
        c.cpu_write(0x5FC8, 0b0000_1100, 0); // its attribute: lines 32-63, columns 0-3, right half of the top
        c.cpu_write(0x5104, 0, 0);
        c.cpu_write(0x5200, 0x80 | 2, 0); // the two tiles on the left
        c.cpu_write(0x5201, 40, 0);
        c.cpu_write(0x5202, 3, 0);
        c.set_fetch(Fetch::Background, false);
        c.set_line(0, 1);
        assert_eq!(c.nt_read(0x2001, &vram), 0x77);
        c.nt_read(0x23C0, &vram);
        assert_eq!(c.chr_read(0x0000), 12, "the split's bank");
        assert_eq!(c.nt_read(0x2002, &vram), 0, "column 2 is past the split");
        c.cpu_write(0x5200, 0xC0 | 2, 0); // now tile 2 onward
        c.set_line(0, 1);
        assert_eq!(c.nt_read(0x2001, &vram), 0, "column 1 is not in the split");
    }

    #[test]
    fn mmc5_has_two_pulse_channels_and_a_sample_channel() {
        let mut c = board(5, 128, 128);
        assert_eq!(c.sound(), 0.0);
        c.cpu_write(0x5011, 0x80, 0);
        assert!(c.sound() > 0.0);
        c.cpu_write(0x5011, 0, 0);
        c.cpu_write(0x5015, 1, 0);
        c.cpu_write(0x5000, 0x9F, 0); // half duty, constant full volume
        c.cpu_write(0x5002, 0x04, 0); // a period the 2A03 would mute
        c.cpu_write(0x5003, 0x08, 0);
        assert_eq!(c.cpu_read(0x5015), Some(1));
        let mut heard = false;
        for _ in 0..200 {
            c.cpu_tick();
            heard |= c.sound() > 0.0;
        }
        assert!(heard);
        c.cpu_write(0x5015, 0, 0);
        assert_eq!((c.cpu_read(0x5015), c.sound()), (Some(0), 0.0));
    }
}
