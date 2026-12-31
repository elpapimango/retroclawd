//! The Super Nintendo / Super Famicom: 65C816 (`rc-w65c816`), S-PPU, S-SMP (`rc-spc700`) with the S-DSP, DMA and HDMA,
//! LoROM / HiROM cartridges and the DSP-1, Super FX and SA-1 coprocessors (`chip`). Timing is kept per bus access (6, 8 or
//! 12 master clocks by region) and the picture is drawn a scanline at a time. Save states: `state`.
#![forbid(unsafe_code)]

pub mod apu;
pub mod chip;
pub mod dsp;
pub mod ppu;
pub mod state;
pub mod upd7725;

use apu::Apu;
use chip::Chip;
use ppu::Ppu;
use serde::{Deserialize, Serialize};
use sfc::{Mapping, Sfc};
use w65c816::Cpu;

pub const MASTER_HZ: f64 = 21_477_272.0;
pub const LINE_CLOCKS: u64 = 1364;
pub const LINES: u16 = 262;
pub const SAMPLE_RATE: u32 = 32_000;

#[derive(Clone, Serialize, Deserialize)]
struct DmaChannel {
    ctrl: u8,
    dest: u8,
    src: u32,
    size: u16,
    ibank: u8,
    table: u16,
    line: u8,
    unused: u8,
    // hdma state
    hdma_active: bool,
    hdma_do: bool,
}

impl DmaChannel {
    fn new() -> Self {
        DmaChannel {
            ctrl: 0xFF,
            dest: 0xFF,
            src: 0xFFFFFF,
            size: 0xFFFF,
            ibank: 0xFF,
            table: 0xFFFF,
            line: 0xFF,
            unused: 0xFF,
            hdma_active: false,
            hdma_do: false,
        }
    }
}

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 5] = ["bg1", "bg2", "bg3", "bg4", "sprites"];

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 3] = ["ppu", "apu", "cpu"];
#[cfg(feature = "debug")]
const LOG_PPU: u8 = 0;
#[cfg(feature = "debug")]
const LOG_APU: u8 = 1;
#[cfg(feature = "debug")]
const LOG_CPU: u8 = 2;

#[derive(Clone, Serialize, Deserialize)]
pub struct System {
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub write_log: write_log::WriteLog,
    /// The cartridge is not part of a state (a state carries a checksum of it).
    #[serde(skip)]
    rom: Vec<u8>,
    sram: Vec<u8>,
    pub chip: Chip,
    /// Whether the cartridge RAM is kept by a battery.
    #[serde(skip)]
    battery: bool,
    #[serde(skip, default = "default_mapping")]
    mapping: Mapping,
    wram: Vec<u8>,
    pub ppu: Ppu,
    pub apu: Apu,
    // cpu side
    wram_addr: u32,
    nmitimen: u8,
    nmi_flag: bool,
    nmi_pending_edge: bool,
    irq_line_fired: bool,
    irq_flag: bool,
    htime: u16,
    vtime: u16,
    wrmpya: u8,
    wrdiv: u16,
    rddiv: u16,
    rdmpy: u16,
    mdmaen: u8,
    hdmaen: u8,
    /// Channels HDMA has used since a general DMA last looked: it takes them away from that DMA.
    #[serde(skip)]
    hdma_took: u8,
    memsel: u8,
    joy: [u16; 2],
    joy_auto: [u16; 4],
    joy_shift: [u16; 2],
    joy_strobe: bool,
    dma: [DmaChannel; 8],
    open_bus: u8,
    // H/V counter latch ($2137, $213C, $213D, $213F) and the programmable I/O port
    wrio: u8,
    ophct: u16,
    opvct: u16,
    hv_read_high: [bool; 2],
    latch_flag: bool,
    ppu2_open: u8,
    // timing
    refresh_done: bool,
    refresh_ahead: u32,
    pub line: u16,
    pub dot_clock: u64,
    clocks: u64,
    in_vblank: bool,
    hvbjoy_hblank: bool,
    pub frame_ready: bool,
    pub frames: u64,
}

fn default_mapping() -> Mapping {
    Mapping::LoRom
}

/// The DRAM refresh: where in the line it starts (master clocks) and how long the processor waits.
const REFRESH_AT: u64 = 538;
const REFRESH_CLOCKS: u64 = 40;

/// Master clocks of line 0 that have passed when the first instruction after reset starts. Measured against the reference with
/// `examples/resetprobe.rs` (its first `LDA $2137` latches dot 53 there, 7 here without it): 184 puts ours on the same dot.
const POWER_ON_CLOCKS: u64 = 184;

/// The horizontal counter (a dot, 0-339) at `clocks` master clocks into a line: a dot is 4 clocks, except dots 323 and 327 which are 6.
fn dot_of(clocks: u64) -> u16 {
    match clocks {
        0..=1291 => (clocks / 4) as u16,
        1292..=1297 => 323,
        1298..=1309 => 324 + ((clocks - 1298) / 4) as u16,
        1310..=1315 => 327,
        _ => 328 + ((clocks - 1316) / 4).min(11) as u16,
    }
}

fn rom_speed_clocks(bank: u8, addr: u16, memsel: u8) -> u64 {
    match bank {
        0x00..=0x3F | 0x80..=0xBF => match addr {
            0x0000..=0x1FFF => 8,
            0x2000..=0x3FFF => 6,
            0x4000..=0x41FF => 12,
            0x4200..=0x5FFF => 6,
            _ => {
                if bank >= 0x80 && memsel & 1 != 0 {
                    6
                } else {
                    8
                }
            }
        },
        _ => {
            if bank >= 0xC0 && memsel & 1 != 0 {
                6
            } else {
                8
            }
        }
    }
}

impl System {
    /// The cycle is the master clock within the line. DMA writes are logged like the processor's.
    #[cfg(feature = "debug")]
    fn log_write(&mut self, a: u32, v: u8) {
        if (a >> 16) & 0x7F > 0x3F {
            return;
        }
        let chip = match a as u16 {
            0x2100..=0x213F => LOG_PPU,
            0x2140..=0x217F => LOG_APU,
            0x4200..=0x43FF => LOG_CPU,
            _ => return,
        };
        self.write_log.push(
            chip,
            self.line,
            Some(self.clocks as u32),
            a & 0xFFFF,
            v.into(),
        );
    }

    fn mapping_id(&self) -> u8 {
        match self.mapping {
            Mapping::LoRom => 0,
            Mapping::HiRom => 1,
            Mapping::ExHiRom => 2,
        }
    }

    /// Whether a loaded state fits this machine and the fields it sets are inside what the code indexes with.
    fn check_state(&self, s: &System) -> Result<(), String> {
        if s.sram.len() != self.sram.len() {
            return Err("the battery RAM has another size".to_string());
        }
        if s.wram.len() != self.wram.len() {
            return Err("the work RAM has another size".to_string());
        }
        if s.wram_addr > 0x1FFFF {
            return Err("the work RAM address is out of range".to_string());
        }
        if s.line > LINES {
            return Err("the scanline is out of range".to_string());
        }
        self.chip.check_state(&s.chip)?;
        s.ppu.check_state(&self.ppu)?;
        s.apu.check_state()
    }

    /// The scheduling fields: the clocks the sound CPU is behind by must be a sane stretch (it runs them as one batch).
    fn check_schedule(
        &self,
        last_clocks: u64,
        spc_budget: i64,
        stage: u8,
        line_base: u64,
    ) -> Result<(), String> {
        const PER: i64 = 21_477_272;
        // the clock counts inside a line (a line is 1364 clocks; a long DMA adds up to a few hundred thousand)
        if self.clocks >= 1 << 23
            || last_clocks > self.clocks
            || self.clocks - last_clocks > 1 << 22
        {
            return Err("the sound CPU's clock is out of range".to_string());
        }
        if !(-16 * PER..PER).contains(&spc_budget) {
            return Err("the sound CPU's budget is out of range".to_string());
        }
        if line_base > 1 << 60 {
            return Err("the line counter is out of range".to_string());
        }
        if stage > 2 {
            return Err("the line stage is out of range".to_string());
        }
        Ok(())
    }

    fn rom_byte(&self, bank: u8, addr: u16) -> Option<u8> {
        let len = self.rom.len();
        if len == 0 {
            return None;
        }
        let off = match self.mapping {
            Mapping::LoRom => match bank {
                0x00..=0x3F | 0x80..=0xBF if addr >= 0x8000 => {
                    ((bank as usize & 0x7F) << 15) | (addr as usize & 0x7FFF)
                }
                0x40..=0x6F | 0xC0..=0xEF => {
                    ((bank as usize & 0x7F) << 15) | (addr as usize & 0x7FFF)
                }
                0x70..=0x7D | 0xF0..=0xFF if addr >= 0x8000 => {
                    ((bank as usize & 0x7F) << 15) | (addr as usize & 0x7FFF)
                }
                _ => return None,
            },
            _ => match bank {
                0x00..=0x3F | 0x80..=0xBF if addr >= 0x8000 => {
                    ((bank as usize & 0x3F) << 16) | addr as usize
                }
                0x40..=0x7D | 0xC0..=0xFF => ((bank as usize & 0x3F) << 16) | addr as usize,
                _ => return None,
            },
        };
        Some(self.rom[off % len])
    }

    fn sram_index(&self, bank: u8, addr: u16) -> Option<usize> {
        if self.sram.is_empty() {
            return None;
        }
        let i = match self.mapping {
            Mapping::LoRom => match bank {
                0x70..=0x7D | 0xF0..=0xFF if addr < 0x8000 => {
                    ((bank as usize & 0x0F) << 15) | addr as usize
                }
                _ => return None,
            },
            _ => match bank {
                0x20..=0x3F | 0xA0..=0xBF if (0x6000..0x8000).contains(&addr) => {
                    ((bank as usize & 0x1F) << 13) | (addr as usize & 0x1FFF)
                }
                _ => return None,
            },
        };
        Some(i % self.sram.len())
    }

    /// Spends bus time. Once a line the DRAM refresh stops the processor for 40 master clocks, from about clock 538 on: every
    /// refresh point the span reaches adds them (measured against the reference with `examples/timingprobe.rs`). A long block
    /// (DMA) runs past line ends before they are processed; the refreshes of those later lines are counted now and
    /// `refresh_ahead` hands them to `line_start`.
    fn spend(&mut self, clocks: u64) {
        let start = self.clocks;
        self.clocks += clocks;
        let mut k = 0;
        loop {
            let point = REFRESH_AT + k * LINE_CLOCKS;
            if point > self.clocks {
                break;
            }
            if start < point && !(k == 0 && self.refresh_done) {
                self.clocks += REFRESH_CLOCKS;
                if k == 0 {
                    self.refresh_done = true;
                } else {
                    self.refresh_ahead += 1;
                }
            }
            k += 1;
        }
    }

    /// Copies the current beam position to the counters the program reads back through $213C and $213D.
    fn latch_hv(&mut self) {
        self.ophct = dot_of(self.clocks);
        self.opvct = self.line;
        self.latch_flag = true;
    }

    fn read_raw(&mut self, a: u32) -> u8 {
        let bank = (a >> 16) as u8;
        let addr = a as u16;
        if !matches!(bank, 0x7E | 0x7F)
            && let Some(v) = self.chip.read(
                self.mapping,
                &self.rom,
                &mut self.sram,
                bank,
                addr,
                self.open_bus,
            )
        {
            return v;
        }
        let v = match bank {
            0x7E => Some(self.wram[addr as usize]),
            0x7F => Some(self.wram[0x10000 + addr as usize]),
            0x00..=0x3F | 0x80..=0xBF => match addr {
                0x0000..=0x1FFF => Some(self.wram[addr as usize]),
                0x2137 => {
                    if self.wrio & 0x80 != 0 {
                        self.latch_hv();
                    }
                    Some(self.open_bus)
                }
                0x213C | 0x213D => {
                    let which = (addr & 1) as usize; // $213C: horizontal (0), $213D: vertical (1)
                    let counter = if which == 0 { self.ophct } else { self.opvct };
                    let v = if self.hv_read_high[which] {
                        (counter >> 8) as u8 & 1 | (self.ppu2_open & 0xFE)
                    } else {
                        counter as u8
                    };
                    self.hv_read_high[which] = !self.hv_read_high[which];
                    self.ppu2_open = v;
                    Some(v)
                }
                0x213F => {
                    let v = (self.ppu.field as u8) << 7
                        | (self.latch_flag as u8) << 6
                        | (self.ppu2_open & 0x20)
                        | 0x03;
                    self.latch_flag = false;
                    self.hv_read_high = [false; 2];
                    self.ppu2_open = v;
                    Some(v)
                }
                0x2100..=0x213F => Some(self.ppu.read((addr & 0xFF) as u8, self.open_bus)),
                0x2140..=0x217F => {
                    let v = self.apu.apu_to_cpu[(addr & 3) as usize];
                    if self.apu.trace_ports {
                        self.apu.port_log.push(('R', (addr & 3) as u8, v));
                    }
                    Some(v)
                }
                0x2180 => {
                    let v = self.wram[self.wram_addr as usize & 0x1FFFF];
                    self.wram_addr = (self.wram_addr + 1) & 0x1FFFF;
                    Some(v)
                }
                0x4016 => {
                    let v = if self.joy_strobe {
                        (self.joy[0] >> 15) as u8 & 1
                    } else {
                        let b = (self.joy_shift[0] >> 15) as u8 & 1;
                        self.joy_shift[0] = (self.joy_shift[0] << 1) | 1;
                        b
                    };
                    Some(v | (self.open_bus & 0xFC))
                }
                0x4017 => {
                    let v = if self.joy_strobe {
                        (self.joy[1] >> 15) as u8 & 1
                    } else {
                        let b = (self.joy_shift[1] >> 15) as u8 & 1;
                        self.joy_shift[1] = (self.joy_shift[1] << 1) | 1;
                        b
                    };
                    Some(v | 0x1C | (self.open_bus & 0xE0))
                }
                0x4210 => {
                    let v = 0x02 | if self.nmi_flag { 0x80 } else { 0 } | (self.open_bus & 0x70);
                    self.nmi_flag = false;
                    Some(v)
                }
                0x4211 => {
                    let v = if self.irq_flag { 0x80 } else { 0 } | (self.open_bus & 0x7F);
                    self.irq_flag = false;
                    Some(v)
                }
                0x4212 => {
                    let vis = self.ppu.visible_lines();
                    let autojoy = self.line > vis && self.line < vis + 4;
                    Some(
                        if self.in_vblank { 0x80 } else { 0 }
                            | if self.hvbjoy_hblank { 0x40 } else { 0 }
                            | autojoy as u8
                            | (self.open_bus & 0x3E),
                    )
                }
                0x4213 => Some(self.wrio),
                0x4214 => Some(self.rddiv as u8),
                0x4215 => Some((self.rddiv >> 8) as u8),
                0x4216 => Some(self.rdmpy as u8),
                0x4217 => Some((self.rdmpy >> 8) as u8),
                0x4218..=0x421F => {
                    let i = (addr - 0x4218) as usize;
                    Some(if i & 1 == 0 {
                        self.joy_auto[i / 2] as u8
                    } else {
                        (self.joy_auto[i / 2] >> 8) as u8
                    })
                }
                0x4300..=0x437F => {
                    let c = &self.dma[((addr >> 4) & 7) as usize];
                    Some(match addr & 15 {
                        0 => c.ctrl,
                        1 => c.dest,
                        2 => c.src as u8,
                        3 => (c.src >> 8) as u8,
                        4 => (c.src >> 16) as u8,
                        5 => c.size as u8,
                        6 => (c.size >> 8) as u8,
                        7 => c.ibank,
                        8 => c.table as u8,
                        9 => (c.table >> 8) as u8,
                        10 => c.line,
                        0xB | 0xF => c.unused,
                        _ => self.open_bus,
                    })
                }
                _ => self
                    .sram_index(bank, addr)
                    .map(|i| self.sram[i])
                    .or_else(|| self.rom_byte(bank, addr)),
            },
            _ => self
                .sram_index(bank, addr)
                .map(|i| self.sram[i])
                .or_else(|| self.rom_byte(bank, addr)),
        };
        v.unwrap_or(self.open_bus)
    }

    fn write_raw(&mut self, a: u32, v: u8) {
        #[cfg(feature = "debug")]
        self.log_write(a, v);
        let bank = (a >> 16) as u8;
        let addr = a as u16;
        if !matches!(bank, 0x7E | 0x7F)
            && self
                .chip
                .write(self.mapping, &self.rom, &mut self.sram, bank, addr, v)
        {
            return;
        }
        match bank {
            0x7E => self.wram[addr as usize] = v,
            0x7F => self.wram[0x10000 + addr as usize] = v,
            0x00..=0x3F | 0x80..=0xBF => match addr {
                0x0000..=0x1FFF => self.wram[addr as usize] = v,
                0x2100..=0x213F => self.ppu.write((addr & 0xFF) as u8, v),
                0x2140..=0x217F => {
                    self.apu.cpu_to_apu[(addr & 3) as usize] = v;
                    if self.apu.trace_ports {
                        self.apu.port_log.push(('W', (addr & 3) as u8, v));
                    }
                }
                0x2180 => {
                    self.wram[self.wram_addr as usize & 0x1FFFF] = v;
                    self.wram_addr = (self.wram_addr + 1) & 0x1FFFF;
                }
                0x2181 => self.wram_addr = (self.wram_addr & 0x1FF00) | v as u32,
                0x2182 => self.wram_addr = (self.wram_addr & 0x100FF) | (v as u32) << 8,
                0x2183 => self.wram_addr = (self.wram_addr & 0x0FFFF) | ((v as u32 & 1) << 16),
                0x4016 => {
                    self.joy_strobe = v & 1 != 0;
                    if self.joy_strobe {
                        self.joy_shift = self.joy;
                    }
                }
                0x4200 => {
                    let was = self.nmitimen;
                    self.nmitimen = v;
                    if v & 0x30 == 0 {
                        self.irq_flag = false;
                    }
                    if v & 0x80 != 0 && was & 0x80 == 0 && self.in_vblank && !self.nmi_flag {
                        self.nmi_flag = true;
                        self.nmi_pending_edge = true;
                    }
                }
                0x4202 => self.wrmpya = v,
                0x4203 => self.rdmpy = self.wrmpya as u16 * v as u16,
                0x4204 => self.wrdiv = (self.wrdiv & 0xFF00) | v as u16,
                0x4205 => self.wrdiv = (self.wrdiv & 0x00FF) | (v as u16) << 8,
                0x4206 => {
                    if v == 0 {
                        self.rddiv = 0xFFFF;
                        self.rdmpy = self.wrdiv;
                    } else {
                        self.rddiv = self.wrdiv / v as u16;
                        self.rdmpy = self.wrdiv % v as u16;
                    }
                }
                0x4201 => {
                    // a 1 to 0 change of bit 7 latches the counters (the light-gun input)
                    if self.wrio & 0x80 != 0 && v & 0x80 == 0 {
                        self.latch_hv();
                    }
                    self.wrio = v;
                }
                0x4207 => self.htime = (self.htime & 0x100) | v as u16,
                0x4208 => self.htime = (self.htime & 0xFF) | (v as u16 & 1) << 8,
                0x4209 => self.vtime = (self.vtime & 0x100) | v as u16,
                0x420A => self.vtime = (self.vtime & 0xFF) | (v as u16 & 1) << 8,
                0x420B => self.mdmaen = v,
                0x420C => self.hdmaen = v,
                0x420D => self.memsel = v,
                0x4300..=0x437F => {
                    let c = &mut self.dma[((addr >> 4) & 7) as usize];
                    match addr & 15 {
                        0 => c.ctrl = v,
                        1 => c.dest = v,
                        2 => c.src = (c.src & 0xFFFF00) | v as u32,
                        3 => c.src = (c.src & 0xFF00FF) | (v as u32) << 8,
                        4 => c.src = (c.src & 0x00FFFF) | (v as u32) << 16,
                        5 => c.size = (c.size & 0xFF00) | v as u16,
                        6 => c.size = (c.size & 0x00FF) | (v as u16) << 8,
                        7 => c.ibank = v,
                        8 => c.table = (c.table & 0xFF00) | v as u16,
                        9 => c.table = (c.table & 0x00FF) | (v as u16) << 8,
                        10 => c.line = v,
                        0xB | 0xF => c.unused = v,
                        _ => {}
                    }
                }
                _ => {
                    if let Some(i) = self.sram_index(bank, addr) {
                        self.sram[i] = v;
                    }
                }
            },
            _ => {
                if let Some(i) = self.sram_index(bank, addr) {
                    self.sram[i] = v;
                }
            }
        }
    }
}

impl w65c816::Bus for System {
    fn read(&mut self, a: u32) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(a, 1, 0xFF_FFFF);
        self.spend(rom_speed_clocks((a >> 16) as u8, a as u16, self.memsel));
        let v = self.read_raw(a);
        self.open_bus = v;
        v
    }
    fn write(&mut self, a: u32, v: u8) {
        self.spend(rom_speed_clocks((a >> 16) as u8, a as u16, self.memsel));
        self.open_bus = v;
        self.write_raw(a, v);
    }
    fn idle(&mut self, _a: u32) {
        self.spend(6);
    }
}

const HDMA_COUNT: [usize; 8] = [1, 2, 2, 4, 4, 4, 2, 4];
const HDMA_OFFS: [[u8; 4]; 8] = [
    [0, 0, 0, 0],
    [0, 1, 0, 0],
    [0, 0, 0, 0],
    [0, 0, 1, 1],
    [0, 1, 2, 3],
    [0, 1, 0, 1],
    [0, 0, 0, 0],
    [0, 0, 1, 1],
];

impl System {
    fn dma_unit(
        &mut self,
        c: usize,
        a_addr: &mut u32,
        remaining: &mut u32,
        fixed: bool,
        dec: bool,
        mode: usize,
    ) {
        let ctrl = self.dma[c].ctrl;
        let b_to_a = ctrl & 0x80 != 0;
        for &offset in HDMA_OFFS[mode].iter().take(HDMA_COUNT[mode]) {
            if *remaining == 0 {
                break;
            }
            let b = 0x2100 | (self.dma[c].dest.wrapping_add(offset)) as u32;
            if b_to_a {
                let v = self.read_raw(b);
                self.write_raw(*a_addr, v);
            } else {
                let v = self.read_raw(*a_addr);
                self.open_bus = v;
                self.write_raw(b, v);
            }
            self.spend(8);
            if !fixed {
                let bank = *a_addr & 0xFF0000;
                let lo = (*a_addr as u16).wrapping_add(if dec { 0xFFFF } else { 1 });
                *a_addr = bank | lo as u32;
            }
            *remaining -= 1;
        }
    }

    /// The top of the frame: no channel has reached the end of its table, and the ones enabled now start at A1T. A channel
    /// enabled later in the frame carries on from whatever is in `$43x8-$43xA` (Fullsnes, "$420C": the program sets them up).
    fn hdma_init(&mut self) {
        let en = self.hdmaen;
        for c in 0..8 {
            self.dma[c].hdma_active = true;
            self.dma[c].hdma_do = false;
            if en & (1 << c) == 0 {
                continue;
            }
            self.dma[c].table = self.dma[c].src as u16;
            self.hdma_took |= 1 << c;
            self.hdma_load(c);
        }
    }

    fn hdma_load(&mut self, c: usize) {
        let bank = self.dma[c].src & 0xFF0000;
        let t = self.dma[c].table;
        let line = self.read_raw(bank | t as u32);
        self.dma[c].table = t.wrapping_add(1);
        self.dma[c].line = line;
        if line == 0 {
            self.dma[c].hdma_active = false;
            self.dma[c].hdma_do = false;
            return;
        }
        self.dma[c].hdma_do = true;
        if self.dma[c].ctrl & 0x40 != 0 {
            let t = self.dma[c].table;
            let lo = self.read_raw(bank | t as u32);
            let hi = self.read_raw(bank | t.wrapping_add(1) as u32);
            self.dma[c].size = lo as u16 | (hi as u16) << 8;
            self.dma[c].table = t.wrapping_add(2);
        }
    }

    fn hdma_line(&mut self) {
        let en = self.hdmaen;
        for c in 0..8 {
            if en & (1 << c) == 0 || !self.dma[c].hdma_active {
                continue;
            }
            self.hdma_took |= 1 << c;
            let ctrl = self.dma[c].ctrl;
            let mode = (ctrl & 7) as usize;
            if self.dma[c].hdma_do {
                let indirect = ctrl & 0x40 != 0;
                let mut addr = if indirect {
                    (self.dma[c].ibank as u32) << 16 | self.dma[c].size as u32
                } else {
                    (self.dma[c].src & 0xFF0000) | self.dma[c].table as u32
                };
                let mut left = HDMA_COUNT[mode] as u32;
                let start = addr;
                self.dma_unit(c, &mut addr, &mut left, false, false, mode);
                let used = addr.wrapping_sub(start) as u16;
                if indirect {
                    self.dma[c].size = self.dma[c].size.wrapping_add(used);
                } else {
                    self.dma[c].table = self.dma[c].table.wrapping_add(used);
                }
            }
            // the whole byte counts down and its new bit 7 says whether the next line transfers, so $80 means one
            // transfer and then 127 idle lines
            let line = self.dma[c].line.wrapping_sub(1);
            self.dma[c].line = line;
            self.dma[c].hdma_do = line & 0x80 != 0;
            if line & 0x7F == 0 {
                self.hdma_load(c);
            }
        }
    }
}

#[derive(Clone)]
pub struct Snes {
    pub cpu: Cpu,
    pub spc: spc700::Cpu,
    pub sys: System,
    spc_budget: i64,
    last_clocks: u64,
    stage: u8,
    line_base: u64,
    /// Dev aid: when set, the program counters of the last 64 sound-CPU instructions are kept in `spc_history`.
    pub record_spc: bool,
    pub spc_history: std::collections::VecDeque<u16>,
}

impl Snes {
    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.sys.ppu.hidden_layers = hidden;
    }

    #[cfg(feature = "debug")]
    pub fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.sys.write_log
    }

    /// The chips for the debugger's dumps. `dma` is 8 channels of control, destination, source (3 bytes), size (2 bytes);
    /// `dsp` is its 128 registers.
    #[allow(clippy::type_complexity)] // name, fields, raw registers
    pub fn chip_dumps(&self) -> [(&'static str, Vec<(&'static str, u64)>, Vec<u8>); 3] {
        let sys = &self.sys;
        let dma = sys
            .dma
            .iter()
            .flat_map(|c| {
                let [a, b, d, _] = c.src.to_le_bytes();
                let [l, h] = c.size.to_le_bytes();
                [c.ctrl, c.dest, a, b, d, l, h]
            })
            .collect();
        [
            ("ppu", sys.ppu.debug_fields(), Vec::new()),
            (
                "dma",
                vec![("mdmaen", sys.mdmaen.into()), ("hdmaen", sys.hdmaen.into())],
                dma,
            ),
            ("dsp", Vec::new(), sys.apu.dsp.regs.to_vec()),
        ]
    }

    pub fn from_sfc(sfc: &Sfc) -> Snes {
        let (chip, ram) = Chip::of(sfc);
        let sram = vec![0u8; ram];
        let mut sys = System {
            #[cfg(feature = "debug")]
            write_log: write_log::WriteLog::default(),
            rom: sfc.rom.clone(),
            sram,
            chip,
            battery: sfc.header.has_battery() || sfc.header.coprocessor() == sfc::Coprocessor::None,
            mapping: sfc.mapping,
            wram: vec![0x55; 0x20000],
            ppu: Ppu::new(),
            apu: Apu::new(),
            wram_addr: 0,
            nmitimen: 0,
            nmi_flag: false,
            nmi_pending_edge: false,
            irq_line_fired: false,
            irq_flag: false,
            wrio: 0xFF,
            ophct: 0,
            opvct: 0,
            hv_read_high: [false; 2],
            latch_flag: false,
            ppu2_open: 0,
            htime: 0x1FF,
            vtime: 0x1FF,
            wrmpya: 0xFF,
            wrdiv: 0xFFFF,
            rddiv: 0,
            rdmpy: 0,
            mdmaen: 0,
            hdmaen: 0,
            hdma_took: 0,
            memsel: 0,
            joy: [0; 2],
            joy_auto: [0; 4],
            joy_shift: [0; 2],
            joy_strobe: false,
            dma: std::array::from_fn(|_| DmaChannel::new()),
            open_bus: 0,
            refresh_done: false,
            refresh_ahead: 0,
            line: 0,
            dot_clock: 0,
            clocks: 0,
            in_vblank: false,
            hvbjoy_hblank: false,
            frame_ready: false,
            frames: 0,
        };
        let mut cpu = Cpu::new();
        cpu.reset(&mut sys);
        let mut spc = spc700::Cpu::new();
        spc.reset(&mut sys.apu);
        sys.clocks = POWER_ON_CLOCKS;
        Snes {
            cpu,
            spc,
            sys,
            spc_budget: 0,
            last_clocks: 0,
            stage: 0,
            line_base: 0,
            record_spc: false,
            spc_history: Default::default(),
        }
    }

    /// The machine's changing state as an `RCST` blob (see `state`).
    pub fn save_state(&self) -> Vec<u8> {
        state::save(self)
    }

    /// Loads a blob made by `save_state` of the same cartridge; on an error the machine is unchanged.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        state::load(self, bytes)
    }

    /// The reset button: both processors restart from their vectors; RAM and the picture units keep their contents.
    pub fn reset(&mut self) {
        self.cpu.reset(&mut self.sys);
        self.spc.reset(&mut self.sys.apu);
        self.sys.clocks = POWER_ON_CLOCKS;
        self.last_clocks = 0;
        self.line_base = 0;
        self.stage = 0;
        self.sys.line = 0;
    }

    pub fn battery_ram(&self) -> &[u8] {
        if self.sys.battery {
            &self.sys.sram
        } else {
            &[]
        }
    }

    /// Gives a DSP cartridge its processor: the 8192 byte program and data image. Without it such a game does not run.
    pub fn set_dsp_firmware(&mut self, image: &[u8]) -> Result<(), String> {
        if let Chip::Dsp(dsp) = &mut self.sys.chip {
            *dsp = Some(Box::new(upd7725::Dsp::new(image)?));
        }
        Ok(())
    }

    /// Whether the cartridge has a DSP that still needs its firmware.
    pub fn needs_dsp_firmware(&self) -> bool {
        matches!(self.sys.chip, Chip::Dsp(None))
    }
    pub fn set_battery_ram(&mut self, d: &[u8]) {
        let n = d.len().min(self.sys.sram.len());
        self.sys.sram[..n].copy_from_slice(&d[..n]);
    }
    pub fn set_pad(&mut self, port: usize, mask: u16) {
        self.sys.joy[port & 1] = mask;
    }
    /// A host key by the adapter's name (`Joy1A`, `Joy2Start`...): false if unknown.
    pub fn set_key(&mut self, name: &str, pressed: bool) -> bool {
        let Some(rest) = name.strip_prefix("Joy") else {
            return false;
        };
        let (port, button) = rest.split_at(1);
        let port = match port {
            "1" => 0,
            "2" => 1,
            _ => return false,
        };
        // register bits, most significant first: B Y Select Start Up Down Left Right A X L R
        let bit = match button {
            "B" => 15,
            "Y" => 14,
            "Select" => 13,
            "Start" => 12,
            "Up" => 11,
            "Down" => 10,
            "Left" => 9,
            "Right" => 8,
            "A" => 7,
            "X" => 6,
            "L" => 5,
            "R" => 4,
            _ => return false,
        };
        if pressed {
            self.sys.joy[port] |= 1 << bit;
        } else {
            self.sys.joy[port] &= !(1 << bit);
        }
        true
    }

    /// The picture as 24-bit RGB, `ppu.frame_width() x ppu.frame_height`.
    pub fn render_rgb(&self) -> Vec<u8> {
        self.sys
            .ppu
            .picture()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
            .collect()
    }

    pub fn take_audio(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.sys.apu.dsp.samples)
    }
    /// Side-effect-free read of a named memory space for the debugger's viewers: `main` (the 24-bit CPU bus), `wram`,
    /// `vram` (bytes of the 32K words), `cgram`, `oam` (544 bytes) and `apuram` (the SPC700's 64 KB).
    pub fn peek_space(&mut self, space: &str, addr: u64) -> Option<u8> {
        let a = addr as usize;
        match space {
            "main" => Some(self.peek(addr as u32 & 0xFF_FFFF)),
            "wram" => Some(self.sys.wram[a & 0x1FFFF]),
            "vram" => {
                let w = self.sys.ppu.vram[(a >> 1) & 0x7FFF];
                Some(if a & 1 == 0 { w as u8 } else { (w >> 8) as u8 })
            }
            "cgram" => {
                let w = self.sys.ppu.cgram[(a >> 1) & 0xFF];
                Some(if a & 1 == 0 { w as u8 } else { (w >> 8) as u8 })
            }
            "oam" => Some(self.sys.ppu.oam[a % 544]),
            "apuram" => Some(self.sys.apu.ram[a & 0xFFFF]),
            _ => None,
        }
    }

    pub fn peek(&mut self, a: u32) -> u8 {
        self.sys.read_raw(a)
    }

    fn advance_spc(&mut self) {
        let dt = self.sys.clocks - self.last_clocks;
        self.last_clocks = self.sys.clocks;
        self.sys.chip.run(dt, &self.sys.rom, &mut self.sys.sram);
        self.spc_budget += dt as i64 * 1_024_000;
        const PER: i64 = 21_477_272;
        while self.spc_budget >= PER {
            if self.record_spc {
                if self.spc_history.len() == 64 {
                    self.spc_history.pop_front();
                }
                self.spc_history.push_back(self.spc.pc);
            }
            let c = self.spc.step(&mut self.sys.apu);
            self.sys.apu.tick(c);
            self.spc_budget -= c as i64 * PER;
        }
    }

    /// One instruction (or one idle slice while waiting) with the DMA, sound unit and interrupt checks it triggers.
    fn step_one(&mut self) {
        let irq = self.sys.irq_flag || self.sys.chip.irq();
        self.cpu.set_irq(irq);
        if self.sys.nmi_pending_edge {
            self.sys.nmi_pending_edge = false;
            self.cpu.trigger_nmi();
        }
        if self.cpu.waiting && !irq && !self.cpu.nmi_pending {
            self.sys.clocks += 8;
        } else {
            self.cpu.step(&mut self.sys);
        }
        if self.sys.mdmaen != 0 {
            self.run_gp_dma();
        }
        self.advance_spc();
        self.check_irq();
    }

    fn check_irq(&mut self) {
        let mode = (self.sys.nmitimen >> 4) & 3;
        if mode == 0 || self.sys.irq_line_fired {
            return;
        }
        let dot_clock = self.sys.clocks;
        let hit = match mode {
            1 => dot_clock >= self.sys.htime as u64 * 4 + 14,
            2 => self.sys.line == self.sys.vtime && dot_clock >= 10,
            _ => self.sys.line == self.sys.vtime && dot_clock >= self.sys.htime as u64 * 4 + 14,
        };
        if hit {
            self.sys.irq_flag = true;
            self.sys.irq_line_fired = true;
        }
    }

    /// Runs one frame (262 lines) and leaves the picture in `sys.ppu.frame`.
    pub fn run_frame(&mut self) {
        loop {
            let (_, ended) = self.step();
            if ended {
                return;
            }
        }
    }

    /// The general DMA the last instruction started. The beam moves on while it runs, so HDMA cuts in; a channel that both
    /// use is taken away from the general DMA.
    fn run_gp_dma(&mut self) {
        let en = std::mem::take(&mut self.sys.mdmaen);
        self.sys.spend(12);
        for c in 0..8 {
            if en & (1 << c) == 0 {
                continue;
            }
            self.sys.spend(8);
            self.sys.hdma_took = 0;
            let ctrl = self.sys.dma[c].ctrl;
            let mode = (ctrl & 7) as usize;
            let mut src = self.sys.dma[c].src;
            let mut remaining = if self.sys.dma[c].size == 0 {
                0x10000
            } else {
                self.sys.dma[c].size as u32
            };
            while remaining > 0 {
                self.sys.dma_unit(
                    c,
                    &mut src,
                    &mut remaining,
                    ctrl & 8 != 0,
                    ctrl & 0x10 != 0,
                    mode,
                );
                self.sync_lines();
                if self.sys.hdma_took & (1 << c) != 0 {
                    break;
                }
            }
            // HDMA owns the registers of a channel it took
            if self.sys.hdma_took & (1 << c) == 0 {
                self.sys.dma[c].src = src;
                self.sys.dma[c].size = 0;
            }
        }
    }

    /// Does what is due at the beam position: the start of a line, its horizontal blank and its end.
    fn sync_lines(&mut self) {
        loop {
            if self.stage == 0 {
                self.line_start();
                self.stage = 1;
            }
            let target = if self.stage == 1 { 1096 } else { LINE_CLOCKS };
            if self.sys.clocks < target {
                return;
            }
            if self.stage == 1 {
                self.hblank_start();
                self.stage = 2;
            } else {
                // the other processors catch up and a timer interrupt still due on this line is taken
                self.advance_spc();
                self.check_irq();
                self.sys.clocks -= LINE_CLOCKS;
                self.last_clocks = self.last_clocks.saturating_sub(LINE_CLOCKS);
                self.line_base += LINE_CLOCKS;
                self.sys.line += 1;
                // an interlaced frame's first field is one line longer
                let long = self.sys.ppu.interlaced() && !self.sys.ppu.field;
                if self.sys.line >= LINES + long as u16 {
                    self.sys.line = 0;
                }
                self.stage = 0;
            }
        }
    }

    /// One instruction: the master clocks it took and whether the frame ended (vertical blank began) in it.
    pub fn step(&mut self) -> (u32, bool) {
        let before = self.sys.clocks + self.line_base;
        self.sync_lines();
        self.step_one();
        let ended = std::mem::take(&mut self.sys.frame_ready);
        let now = self.sys.clocks + self.line_base;
        ((now - before) as u32, ended)
    }

    fn line_start(&mut self) {
        let line = self.sys.line;
        let vis = self.sys.ppu.visible_lines();
        self.sys.irq_line_fired = false;
        self.sys.refresh_done = self.sys.refresh_ahead > 0;
        self.sys.refresh_ahead = self.sys.refresh_ahead.saturating_sub(1);
        self.sys.hvbjoy_hblank = false;
        if line == 0 {
            self.sys.ppu.next_field();
            self.sys.in_vblank = false;
            self.sys.nmi_flag = false;
            self.sys.ppu.range_over = false;
            self.sys.ppu.time_over = false;
            self.sys.hdma_init();
        }
        if line == vis + 1 {
            self.sys.in_vblank = true;
            self.sys.nmi_flag = true;
            if self.sys.nmitimen & 0x80 != 0 {
                self.sys.nmi_pending_edge = true;
            }
            if self.sys.nmitimen & 1 != 0 {
                self.sys.joy_auto = [self.sys.joy[0], self.sys.joy[1], 0, 0];
            }
            self.sys.frame_ready = true;
            self.sys.frames += 1;
        }
    }

    fn hblank_start(&mut self) {
        let line = self.sys.line;
        let vis = self.sys.ppu.visible_lines();
        self.sys.hvbjoy_hblank = true;
        if (1..=vis).contains(&line) {
            self.sys.ppu.render_line(line as usize);
        }
        if line < vis {
            self.sys.hdma_line();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Yoshi's Island turns channels on at line 12, after setting `$43x8-$43xA` up by hand in vertical blank.
    #[test]
    fn a_channel_enabled_after_the_top_of_the_frame_still_runs() {
        let mut sfc = sfc::Sfc::build(vec![0; 0x8000], &sfc::BuildOptions::default()).unwrap();
        sfc.fix_checksum();
        let mut s = Snes::from_sfc(&sfc).sys;
        // a table at $7E:1000: one line, then the byte to send
        for (i, v) in [0x81u8, 0xA7, 0].iter().enumerate() {
            s.write_raw(0x7E1000 + i as u32, *v);
        }
        s.write_raw(0x7E2000, 0);
        s.hdma_init();
        // channel 0, to WRAM through $2180, from $7E:1000; one line to go before the first entry is read
        for (reg, v) in [
            (0x4300, 0x00),
            (0x4301, 0x80),
            (0x4304, 0x7E),
            (0x4308, 0x00),
            (0x4309, 0x10),
            (0x430A, 0x01),
            (0x2181, 0x00),
            (0x2182, 0x20),
            (0x2183, 0x00),
            (0x420C, 0x01),
        ] {
            s.write_raw(reg, v);
        }
        s.hdma_line();
        assert_eq!(s.read_raw(0x7E2000), 0);
        s.hdma_line();
        assert_eq!(s.read_raw(0x7E2000), 0xA7);
    }

    #[test]
    fn a_line_count_of_80_transfers_once() {
        let mut sfc = sfc::Sfc::build(vec![0; 0x8000], &sfc::BuildOptions::default()).unwrap();
        sfc.fix_checksum();
        let mut s = Snes::from_sfc(&sfc).sys;
        for (i, v) in [0x80u8, 0xA7, 0xB8, 0].iter().enumerate() {
            s.write_raw(0x7E1000 + i as u32, *v);
        }
        for (reg, v) in [
            (0x4300, 0x00),
            (0x4301, 0x80),
            (0x4302, 0x00),
            (0x4303, 0x10),
            (0x4304, 0x7E),
            (0x2181, 0x00),
            (0x2182, 0x20),
            (0x2183, 0x00),
            (0x420C, 0x01),
        ] {
            s.write_raw(reg, v);
        }
        s.write_raw(0x7E2001, 0);
        s.hdma_init();
        s.hdma_line();
        s.hdma_line();
        assert_eq!(s.read_raw(0x7E2000), 0xA7);
        assert_eq!(s.read_raw(0x7E2001), 0);
    }
}
