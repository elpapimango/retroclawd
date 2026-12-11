//! The cartridge: PRG and CHR memory and the mapper chips that bank them (mappers 0 NROM, 1 MMC1, 2 UxROM, 3 CNROM, 4 MMC3).
//! Written from the nesdev wiki's register descriptions; nothing here comes from another emulator's source.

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
            m => return Err(Unsupported(m)),
        };
        let chr_ram = n.chr_rom.is_empty();
        let chr = if chr_ram {
            vec![0; (n.chr_ram.max(8 * 1024)) as usize]
        } else {
            n.chr_rom.clone()
        };
        let wram_size = (n.prg_ram + n.prg_nvram).max(8 * 1024) as usize;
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

    fn prg_offset(&self, addr: u16) -> usize {
        let a = addr as usize & 0x7FFF;
        let n16 = self.prg_banks_16k();
        let n8 = self.prg_banks_8k();
        match &self.chip {
            Chip::Nrom | Chip::Cnrom { .. } => a % self.prg.len(),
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
            Chip::Nrom => {}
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
            Chip::Nrom | Chip::Uxrom { .. } => a % len,
            Chip::Cnrom { bank } => (*bank as usize * 0x2000 + a) % len,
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

    /// The PPU put `addr` on its address bus at PPU dot count `dot`. MMC3 counts rising edges of A12 that follow a long
    /// enough low period.
    pub fn ppu_bus(&mut self, addr: u16, dot: u64) {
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
        matches!(self.chip, Chip::Mmc3 { irq: true, .. })
    }
}
