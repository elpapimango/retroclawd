//! The Nintendo Entertainment System / Famicom (NTSC and PAL): a Ricoh 2A03 (6502 without decimal mode plus the sound unit), the 2C02
//! picture processor, a cartridge with a mapper chip, and two standard controllers.
//!
//! The 6502 core reports every bus cycle in order; each one advances the PPU by three dots (PAL: 3.2, one more every fifth
//! cycle) and the APU by one cycle, so the picture, the sound and the interrupts stay in step to the cycle.

pub mod apu;
pub mod cart;
mod mmc5;
mod n163;
pub mod palette;
mod palette_data;
pub mod ppu;
pub mod state;
mod vrc;

use cart::Cart;
use mos6502::{Bus, Cpu};

pub const WIDTH: usize = ppu::WIDTH;
pub const HEIGHT: usize = ppu::HEIGHT;
/// CPU clock of the NTSC machine (master 21.477272 MHz / 12).
pub const CPU_HZ: f64 = 1_789_772.727;
/// CPU clock of the PAL machine (master 26.601712 MHz / 16).
pub const PAL_CPU_HZ: f64 = 1_662_607.0;
pub const SAMPLE_RATE: u32 = 48_000;

/// The TV system the console was made for: it sets the clocks, the lines of a frame and the sound tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tv {
    #[default]
    Ntsc,
    Pal,
}

impl Tv {
    pub fn cpu_hz(self) -> f64 {
        match self {
            Tv::Ntsc => CPU_HZ,
            Tv::Pal => PAL_CPU_HZ,
        }
    }
}

/// What the cartridge says about its TV system: only the NES 2.0 header's timing byte is used (iNES files seldom say).
fn header_tv(rom: &[u8]) -> Tv {
    let nes20 = rom.len() >= 16 && rom[7] & 0x0C == 0x08;
    if nes20 && rom[12] & 3 == 1 {
        Tv::Pal
    } else {
        Tv::Ntsc
    }
}

/// Controller buttons, as bits of the byte the host sets.
pub mod button {
    pub const A: u8 = 1;
    pub const B: u8 = 2;
    pub const SELECT: u8 = 4;
    pub const START: u8 = 8;
    pub const UP: u8 = 16;
    pub const DOWN: u8 = 32;
    pub const LEFT: u8 = 64;
    pub const RIGHT: u8 = 128;
}

/// How many of a CPU cycle's three PPU dots run before the bus access of that cycle (the rest run after it). Fitted against
/// the blargg ppu_vbl_nmi suite (values 0-3 tried; 2 passes all ten).
const PRE: u32 = 2;
fn pre() -> u32 {
    PRE
}

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 2] = ["background", "sprites"];

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 3] = ["ppu", "apu", "mapper"];
#[cfg(feature = "debug")]
const LOG_PPU: u8 = 0;
#[cfg(feature = "debug")]
const LOG_APU: u8 = 1;
#[cfg(feature = "debug")]
const LOG_MAPPER: u8 = 2;

#[derive(Clone)]
pub struct System {
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
    pub ppu: ppu::Ppu,
    pub apu: apu::Apu,
    pub cart: Cart,
    pub ram: [u8; 2048],
    open_bus: u8,
    pub cycles: u64,
    pub pads: [u8; 2],
    pad_shift: [u8; 2],
    strobe: bool,
    /// CPU cycle in which the PPU's NMI line rose, until the CPU's instruction boundary has seen it.
    nmi_cycle: Option<u64>,
    in_dma: bool,
    tv: Tv,
}

impl System {
    /// The line is the PPU's scanline, the cycle its dot.
    #[cfg(feature = "debug")]
    fn log_write(&mut self, addr: u16, v: u8) {
        let chip = match addr {
            0x2000..=0x3FFF | 0x4014 => LOG_PPU,
            0x4000..=0x4013 | 0x4015 | 0x4017 => LOG_APU,
            0x4020.. => LOG_MAPPER,
            _ => return,
        };
        self.write_log.push(
            chip,
            self.ppu.scanline,
            Some(self.ppu.dot.into()),
            addr.into(),
            v.into(),
        );
    }

    fn tick_ppu(&mut self, n: u32) {
        for _ in 0..n {
            self.ppu.tick(&mut self.cart);
            if self.ppu.nmi_edge {
                self.ppu.nmi_edge = false;
                self.nmi_cycle = Some(self.cycles + 1);
            }
            if self.ppu.cancel_nmi {
                self.ppu.cancel_nmi = false;
                self.nmi_cycle = None;
            }
        }
    }

    fn begin_cycle(&mut self) {
        self.cart.cpu_begin();
        self.apu.tick(self.cart.sound());
        self.tick_ppu(pre());
    }

    fn end_cycle(&mut self) {
        // PAL's 3.2 dots a cycle: one more on every fifth cycle
        let extra = u32::from(self.tv == Tv::Pal && self.cycles % 5 == 4);
        self.tick_ppu(3 - pre() + extra);
        self.cycles += 1;
        self.cart.cpu_tick();
        if !self.in_dma
            && let Some(addr) = self.apu.dmc_request()
        {
            self.dmc_dma(addr);
        }
    }

    /// The DMC fetches a sample byte: the CPU loses four cycles.
    fn dmc_dma(&mut self, addr: u16) {
        self.in_dma = true;
        for _ in 0..3 {
            self.begin_cycle();
            self.end_cycle();
        }
        self.begin_cycle();
        let b = self.read_inner(addr);
        self.end_cycle();
        self.apu.dmc_dma_done(b);
        self.in_dma = false;
    }

    fn oam_dma(&mut self, page: u8) {
        self.in_dma = true;
        self.begin_cycle();
        self.end_cycle();
        if self.cycles & 1 == 1 {
            self.begin_cycle();
            self.end_cycle();
        }
        for i in 0..256u16 {
            self.begin_cycle();
            let b = self.read_inner((page as u16) << 8 | i);
            self.end_cycle();
            self.begin_cycle();
            self.ppu.write_reg(4, b, &mut self.cart);
            self.end_cycle();
        }
        self.in_dma = false;
    }

    fn take_cancel(&mut self) {
        if self.ppu.cancel_nmi {
            self.ppu.cancel_nmi = false;
            self.nmi_cycle = None;
        }
    }

    fn read_inner(&mut self, addr: u16) -> u8 {
        let v = match addr {
            0..=0x1FFF => self.ram[addr as usize & 0x7FF],
            0x2000..=0x3FFF => self.ppu.read_reg(addr, &mut self.cart),
            0x4015 => (self.apu.read_status() & !0x20) | (self.open_bus & 0x20),
            0x4016 | 0x4017 => {
                let p = (addr & 1) as usize;
                let bit = if self.strobe {
                    self.pads[p] & 1
                } else {
                    let b = self.pad_shift[p] & 1;
                    self.pad_shift[p] = (self.pad_shift[p] >> 1) | 0x80;
                    b
                };
                (self.open_bus & 0xE0) | bit
            }
            0x4000..=0x401F => self.open_bus,
            _ => {
                let v = self.cart.cpu_read(addr).unwrap_or(self.open_bus);
                self.cart.cpu_read_done(addr);
                v
            }
        };
        self.open_bus = v;
        self.take_cancel();
        v
    }

    fn write_inner(&mut self, addr: u16, v: u8) {
        #[cfg(feature = "debug")]
        self.log_write(addr, v);
        self.open_bus = v;
        match addr {
            0..=0x1FFF => self.ram[addr as usize & 0x7FF] = v,
            0x2000..=0x3FFF => self.ppu.write_reg(addr, v, &mut self.cart),
            0x4014 => self.oam_dma(v),
            0x4016 => {
                let s = v & 1 != 0;
                if self.strobe && !s {
                    self.pad_shift = self.pads;
                }
                self.strobe = s;
                if s {
                    self.pad_shift = self.pads;
                }
            }
            0x4000..=0x4013 | 0x4015 | 0x4017 => self.apu.write(addr, v),
            0x4018..=0x401F => {}
            _ => self.cart.cpu_write(addr, v, self.cycles),
        }
        self.take_cancel();
    }

    fn irq_line(&self) -> bool {
        self.apu.irq() || self.cart.irq()
    }
}

impl Bus for System {
    fn read(&mut self, addr: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(addr.into(), 1, 0xFFFF);
        self.begin_cycle();
        let v = self.read_inner(addr);
        self.end_cycle();
        v
    }
    fn write(&mut self, addr: u16, val: u8) {
        self.begin_cycle();
        self.write_inner(addr, val);
        self.end_cycle();
    }
    fn dummy_cycle(&mut self, addr: u16, write: bool, value: u8) {
        // The hardware really performs these accesses (a dummy read of $2002 clears the flag).
        if write {
            self.write(addr, value);
        } else {
            self.read(addr);
        }
    }
}

#[derive(Clone)]
pub struct Nes {
    pub cpu: Cpu,
    pub sys: System,
    /// Cycles of the last instruction including DMA, for hosts that count them.
    pub last_cycles: u32,
}

impl Nes {
    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.sys.ppu.hidden_layers = hidden;
    }

    #[cfg(feature = "debug")]
    pub fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.sys.write_log
    }

    /// The chips for the debugger's dumps.
    #[allow(clippy::type_complexity)] // name, fields, raw registers
    pub fn chip_dumps(&self) -> [(&'static str, Vec<(&'static str, u64)>); 3] {
        let cart = &self.sys.cart;
        [
            ("ppu", self.sys.ppu.debug_fields()),
            ("apu", self.sys.apu.debug_fields()),
            (
                "mapper",
                vec![
                    ("number", cart.mapper.into()),
                    ("battery", cart.battery.into()),
                ],
            ),
        ]
    }

    pub fn new(cart: Cart) -> Nes {
        Nes::new_tv(cart, Tv::Ntsc)
    }

    pub fn new_tv(cart: Cart, tv: Tv) -> Nes {
        let mut sys = System {
            #[cfg(feature = "debug")]
            write_log: write_log::WriteLog::default(),
            tv,
            ppu: ppu::Ppu::new_tv(tv),
            apu: apu::Apu::new_tv(tv),
            cart,
            ram: [0; 2048],
            open_bus: 0,
            cycles: 0,
            pads: [0; 2],
            pad_shift: [0; 2],
            strobe: false,
            nmi_cycle: None,
            in_dma: false,
        };
        sys.apu.sample_rate = SAMPLE_RATE as f64;
        sys.apu.clock_hz = tv.cpu_hz();
        let mut cpu = Cpu::ricoh_2a03();
        // The reset sequence takes seven cycles; the three fake pushes leave the stack pointer at $FD.
        for _ in 0..5 {
            sys.begin_cycle();
            sys.end_cycle();
        }
        cpu.reset(&mut sys);
        cpu.sp = 0xFD;
        Nes {
            cpu,
            sys,
            last_cycles: 0,
        }
    }

    pub fn from_ines(bytes: &[u8]) -> Result<Nes, String> {
        Nes::from_ines_tv(bytes, None)
    }

    /// As `from_ines`, with the TV system given instead of the header's.
    pub fn from_ines_tv(bytes: &[u8], tv: Option<Tv>) -> Result<Nes, String> {
        let n = ines::Ines::parse(bytes).map_err(|e| e.to_string())?;
        let cart = Cart::from_ines(&n).map_err(|e| format!("mapper {} is not supported", e.0))?;
        Ok(Nes::new_tv(cart, tv.unwrap_or_else(|| header_tv(bytes))))
    }

    pub fn tv(&self) -> Tv {
        self.sys.tv
    }

    /// The machine's changing state as an `RCST` blob (see `state`).
    pub fn save_state(&self) -> Vec<u8> {
        state::save(self)
    }

    /// Loads a blob made by `save_state` of the same cartridge; on an error the machine is unchanged.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        state::load(self, bytes)
    }

    pub fn reset(&mut self) {
        self.sys.ppu.reset();
        self.sys.apu.reset();
        self.cpu.reset(&mut self.sys);
    }

    pub fn set_pad(&mut self, port: usize, buttons: u8) {
        self.sys.pads[port & 1] = buttons;
    }

    /// One CPU instruction (and the DMA it started). Returns the CPU cycles it took.
    pub fn step(&mut self) -> u32 {
        let start = self.sys.cycles;
        if self.sys.irq_line() {
            self.cpu.request_irq();
        }
        self.cpu.step(&mut self.sys);
        let end = self.sys.cycles;
        // An NMI edge in the last cycle of an instruction is seen one instruction late.
        if let Some(c) = self.sys.nmi_cycle
            && (c < end || c <= start)
        {
            self.sys.nmi_cycle = None;
            self.cpu.request_nmi();
        }
        self.last_cycles = (end - start) as u32;
        self.last_cycles
    }

    /// One CPU instruction, and whether the frame ended in it (the PPU reached the start of vertical blank).
    pub fn step_frame(&mut self) -> (u32, bool) {
        let c = self.step();
        let end = self.sys.ppu.frame_done;
        self.sys.ppu.frame_done = false;
        (c, end)
    }

    /// CPU cycles until the PPU's next start of vertical blank (scanline 241, dot 1), for the host's frame budget.
    pub fn cycles_to_frame_end(&self) -> u32 {
        let p = &self.sys.ppu;
        let now = p.scanline as i64 * 341 + p.dot as i64;
        let end = 241 * 341 + 1;
        let dots = if end > now {
            end - now
        } else {
            (i64::from(p.last_line()) + 1) * 341 - now + end
        };
        match self.sys.tv {
            Tv::Ntsc => (dots as u32).div_ceil(3),
            Tv::Pal => (dots as u32 * 5).div_ceil(16),
        }
    }

    /// Side-effect-free read for debuggers (the PPU and APU registers read as zero).
    pub fn peek(&self, addr: u16) -> u8 {
        match addr {
            0..=0x1FFF => self.sys.ram[addr as usize & 0x7FF],
            0x4018..=0xFFFF => self.sys.cart.cpu_read(addr).unwrap_or(0),
            _ => 0,
        }
    }

    /// Side-effect-free read of a named memory space for the debugger's viewers: `main` (the CPU bus), `ppu` (the PPU bus:
    /// pattern tables, nametables, palette), `oam` (the 256 sprite bytes) and `palette` (the 32 colour indices).
    pub fn peek_space(&self, space: &str, addr: u64) -> Option<u8> {
        let a = addr as usize;
        match space {
            "main" => Some(self.peek(addr as u16)),
            "ppu" => Some(match a & 0x3FFF {
                0..=0x1FFF => self.sys.cart.chr_read(a as u16 & 0x1FFF),
                0x2000..=0x3EFF => self.sys.cart.nt_peek(a as u16 & 0x2FFF, &self.sys.ppu.vram),
                _ => self.sys.ppu.palette[a & 0x1F],
            }),
            "oam" => Some(self.sys.ppu.oam[a & 0xFF]),
            "palette" => Some(self.sys.ppu.palette[a & 0x1F]),
            _ => None,
        }
    }

    /// Sets a controller button by the host's key name (`Joy1A`, `Joy2Start`, ...); false when the name is not a key.
    pub fn set_key(&mut self, name: &str, pressed: bool) -> bool {
        let Some(rest) = name.strip_prefix("Joy") else {
            return false;
        };
        let (port, button) = match rest.split_at_checked(1) {
            Some(("1", b)) => (0, b),
            Some(("2", b)) => (1, b),
            _ => return false,
        };
        let bit = match button {
            "A" => button::A,
            "B" => button::B,
            "Select" => button::SELECT,
            "Start" => button::START,
            "Up" => button::UP,
            "Down" => button::DOWN,
            "Left" => button::LEFT,
            "Right" => button::RIGHT,
            _ => return false,
        };
        if pressed {
            self.sys.pads[port] |= bit;
        } else {
            self.sys.pads[port] &= !bit;
        }
        true
    }

    /// The cartridge's battery-backed RAM, if it has a battery.
    pub fn battery_ram(&self) -> Option<&[u8]> {
        self.sys.cart.battery.then(|| self.sys.cart.wram())
    }

    /// Restores battery-backed RAM saved earlier (a shorter or longer file fills what fits).
    pub fn set_battery_ram(&mut self, data: &[u8]) {
        let w = self.sys.cart.wram_mut();
        let n = w.len().min(data.len());
        w[..n].copy_from_slice(&data[..n]);
    }

    /// The picture as packed RGB24 (256 x 240).
    pub fn render_rgb(&self) -> Vec<u8> {
        let pal = palette::argb();
        let mut out = Vec::with_capacity(WIDTH * HEIGHT * 3);
        for &p in &self.sys.ppu.frame {
            let c = pal[p as usize & 0x1FF];
            out.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
        out
    }

    /// Runs until the PPU reaches the start of vertical blank.
    pub fn run_frame(&mut self) {
        self.sys.ppu.frame_done = false;
        while !self.sys.ppu.frame_done {
            self.step();
        }
    }

    /// The finished picture as 0xAARRGGBB pixels.
    pub fn frame_argb(&self) -> Vec<u32> {
        let pal = palette::argb();
        self.sys
            .ppu
            .frame
            .iter()
            .map(|&p| pal[p as usize & 0x1FF])
            .collect()
    }

    /// Audio produced since the last call, interleaved stereo i16 at [`SAMPLE_RATE`].
    pub fn take_audio(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.sys.apu.samples)
    }
}

#[cfg(test)]
mod tv_tests {
    use super::*;

    /// A 16 KiB NROM cartridge that loops at its start. `nes20_timing` makes the header NES 2.0 with that timing byte.
    fn rom(nes20_timing: Option<u8>) -> Vec<u8> {
        let mut r = vec![0x4E, 0x45, 0x53, 0x1A, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        if let Some(t) = nes20_timing {
            r[7] = 0x08;
            r[12] = t;
        }
        let mut prg = vec![0xEAu8; 0x4000];
        prg[..3].copy_from_slice(&[0x4C, 0x00, 0x80]); // JMP $8000
        prg[0x3FFC..0x3FFE].copy_from_slice(&[0x00, 0x80]);
        r.extend(prg);
        r.extend(vec![0u8; 0x2000]);
        r
    }

    fn frame_cycles(n: &mut Nes) -> u64 {
        while !n.step_frame().1 {}
        let start = n.sys.cycles;
        for _ in 0..10 {
            while !n.step_frame().1 {}
        }
        (n.sys.cycles - start) / 10
    }

    #[test]
    fn a_pal_frame_is_312_lines_at_3_2_dots_a_cycle() {
        let mut n = Nes::from_ines_tv(&rom(None), Some(Tv::Pal)).unwrap();
        assert_eq!(frame_cycles(&mut n), 33_247);
        let mut n = Nes::from_ines_tv(&rom(None), Some(Tv::Ntsc)).unwrap();
        assert_eq!(frame_cycles(&mut n), 29_780);
    }

    #[test]
    fn the_nes_2_0_header_names_the_tv_system_and_the_option_overrides_it() {
        assert_eq!(Nes::from_ines(&rom(None)).unwrap().tv(), Tv::Ntsc);
        assert_eq!(Nes::from_ines(&rom(Some(1))).unwrap().tv(), Tv::Pal);
        assert_eq!(Nes::from_ines(&rom(Some(2))).unwrap().tv(), Tv::Ntsc);
        let n = Nes::from_ines_tv(&rom(Some(1)), Some(Tv::Ntsc)).unwrap();
        assert_eq!(n.tv(), Tv::Ntsc);
    }

    #[test]
    fn a_pal_picture_has_a_black_border() {
        let mut n = Nes::from_ines_tv(&rom(None), Some(Tv::Pal)).unwrap();
        for _ in 0..3 {
            while !n.step_frame().1 {}
        }
        let f = &n.sys.ppu.frame;
        assert_eq!(f[100], 0x0F, "the top line");
        assert_eq!(f[5 * WIDTH + 1], 0x0F, "the left two columns");
        assert_eq!(f[5 * WIDTH + 254], 0x0F, "the right two columns");
        assert_ne!(f[5 * WIDTH + 2], 0x0F);
    }

    #[test]
    fn a_state_keeps_its_tv_system() {
        let mut pal = Nes::from_ines_tv(&rom(None), Some(Tv::Pal)).unwrap();
        for _ in 0..3 {
            while !pal.step_frame().1 {}
        }
        for _ in 0..100 {
            pal.step(); // into the vertical blank, past NTSC's last line
        }
        while pal.sys.ppu.scanline < 280 {
            pal.step();
        }
        let state = pal.save_state();
        let mut again = Nes::from_ines_tv(&rom(None), Some(Tv::Pal)).unwrap();
        again.load_state(&state).unwrap();
        assert_eq!(frame_cycles(&mut again), 33_247);
        let mut ntsc = Nes::from_ines(&rom(None)).unwrap();
        assert!(ntsc.load_state(&state).is_err());
    }
}
