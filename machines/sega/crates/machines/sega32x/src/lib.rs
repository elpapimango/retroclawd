#![forbid(unsafe_code)]
//! The Sega 32X as an `Expansion` of the Genesis: it sits between the console and the cartridge, puts its own map over the
//! 68000's once the start-up program has turned it on, and mixes its picture and sound into the console's. The facts are the X
//! rows of `docs/hardware-facts.md`.
//!
//! The two SH-2s run behind the 68000 and catch up when it looks at something they share with it (`sync`). Their clock is 3/7
//! of the master clock, and everything here counts in it.

mod hardware;
mod idle;
pub mod pwm;
pub mod video;

use genesis::m68k::Size;
use genesis::{Cart, Config, Expansion, Genesis};
use hardware::{Hardware, Port};
use idle::Wait;
use serde::{Deserialize, Serialize};
use sh2::Cpu;
use std::any::Any;

pub use sh2;

/// The sizes of the three boot ROMs: the 68000's vectors, the master's and the slave's.
pub const BIOS_68K_SIZE: usize = 0x100;
pub const BIOS_MASTER_SIZE: usize = 0x800;
pub const BIOS_SLAVE_SIZE: usize = 0x400;
pub const SDRAM_SIZE: usize = 0x4_0000;

/// SH-2 clocks the two processors may stay behind the 68000 when it does not look.
const SLICE: u64 = 512;
/// Clocks one of them runs in one go while the other only waits.
const TURN: u64 = 32;

#[derive(Clone)]
pub struct Bios {
    pub m68k: Vec<u8>,
    pub master: Vec<u8>,
    pub slave: Vec<u8>,
}

impl Bios {
    fn check(&self) -> Result<(), String> {
        for (name, rom, size) in [
            ("68000", &self.m68k, BIOS_68K_SIZE),
            ("master SH-2", &self.master, BIOS_MASTER_SIZE),
            ("slave SH-2", &self.slave, BIOS_SLAVE_SIZE),
        ] {
            if rom.len() != size {
                return Err(format!(
                    "the 32X's {name} boot ROM has {size} bytes, this one has {}",
                    rom.len()
                ));
            }
        }
        Ok(())
    }

    fn crcs(&self) -> [u32; 3] {
        [&self.m68k, &self.master, &self.slave].map(|r| crc32fast::hash(r))
    }
}

#[derive(Clone)]
pub struct Sega32x {
    pub cpus: [Cpu; 2],
    wait: [Wait; 2],
    hw: Hardware,
    /// The clock both processors have reached.
    done: u64,
    /// How far one may run ahead of the other.
    slack: u64,
}

/// What a save state holds.
#[derive(Serialize, Deserialize)]
struct Saved {
    bios: [u32; 3],
    cpus: [Cpu; 2],
    wait: [Wait; 2],
    hw: Hardware,
    done: u64,
}

fn clocks(master: u64) -> u64 {
    // a damaged state may name any clock
    (u128::from(master) * 3 / 7) as u64
}

impl Sega32x {
    /// `exact`: the processors wait for each other's bus accesses.
    pub fn new(bios: Bios, pal: bool, exact: bool) -> Result<Self, String> {
        bios.check()?;
        Ok(Self {
            cpus: [Cpu::new(false), Cpu::new(true)],
            wait: Default::default(),
            hw: Hardware::new(bios, pal, exact),
            done: 0,
            slack: if exact { 16 } else { 48 },
        })
    }

    /// Runs both processors, and the lines and pulses between them, up to clock `target`.
    fn run_to(&mut self, target: u64, cart: &mut Cart) {
        while self.done < target {
            let event = self.hw.next_event();
            let limit = target.min(event).max(self.done);
            self.run_cpus(limit, cart);
            self.done = limit;
            if event <= limit {
                self.hw.event();
                self.registers_changed();
            }
        }
    }

    fn run_cpus(&mut self, limit: u64, cart: &mut Cart) {
        self.hw.limit = limit;
        for i in 0..2 {
            if !self.hw.running() || self.hw.stalled[i] {
                self.cpus[i].t = self.cpus[i].t.max(limit);
            }
        }
        loop {
            // a parked processor is wherever the other one needs it to be
            let i = match (self.wait[0].parked(), self.wait[1].parked()) {
                (true, true) => return,
                (true, false) => 1,
                (false, true) => 0,
                _ => usize::from(self.cpus[1].t < self.cpus[0].t),
            };
            if self.cpus[i].t >= limit || self.hw.stopped() {
                return;
            }
            let other = i ^ 1;
            let load = self.wait[other].load();
            self.hw.other_parked = load.is_some();
            let until = match load {
                Some(load) => {
                    self.hw.load = load;
                    limit
                }
                None => limit.min(self.cpus[other].t + self.slack),
            };
            let mut port = Port {
                hw: &mut self.hw,
                cart,
                cpu: i,
                seen: &mut self.wait[i].seen,
            };
            // a turn is short enough for `Wait` to see a loop close
            let until = until.min(port.hw.limit.min(self.cpus[i].t + TURN));
            self.cpus[i].run_until(&mut port, until);
            if !self.hw.stalled[i] {
                self.wait[i].look(&self.cpus[i]);
            }
            if let Some((place, now)) = self.hw.changed.take() {
                self.wait[other].changed(&mut self.cpus[other], place, now);
                if place == idle::place(0x4000) {
                    self.interrupt(now);
                }
            }
        }
    }

    /// Lets a parked processor go on that an interrupt has come for.
    fn interrupt(&mut self, now: u64) {
        for i in 0..2 {
            if self.wait[i].parked() && u32::from(self.hw.level(i)) > self.cpus[i].sr() >> 4 & 15 {
                self.wait[i].interrupt(&mut self.cpus[i], now);
            }
        }
    }

    /// The registers show something else from clock `done` on.
    fn registers_changed(&mut self) {
        for i in 0..2 {
            self.wait[i].registers_changed(&mut self.cpus[i], self.done);
        }
        self.interrupt(self.done);
    }

    fn sync_to(&mut self, now: u64, cart: &mut Cart) {
        self.run_to(clocks(now), cart);
    }

    /// Does what the 68000's last write asks of the processors.
    fn apply_reset(&mut self, cart: &mut Cart) {
        if !std::mem::take(&mut self.hw.start_cpus) {
            return;
        }
        for i in 0..2 {
            self.wait[i] = Wait::default();
            self.cpus[i] = Cpu::new(i == 1);
            self.cpus[i].t = self.done;
            let mut port = Port {
                hw: &mut self.hw,
                cart,
                cpu: i,
                seen: &mut self.wait[i].seen,
            };
            self.cpus[i].reset(&mut port);
        }
    }

    /// Whether the processors run (the start-up program lets them go).
    pub fn running(&self) -> bool {
        self.hw.running()
    }

    pub fn video(&self) -> &video::Video {
        &self.hw.video
    }

    pub fn pwm(&self) -> &pwm::Pwm {
        &self.hw.pwm
    }

    pub fn sdram(&self) -> &[u8] {
        &self.hw.sdram
    }

    /// The adapter's own registers, for the debugger.
    pub fn fields(&self) -> Vec<(&'static str, u64)> {
        self.hw.fields()
    }

    /// A byte as one of the SH-2s would see it, its cache included; no side effects.
    pub fn peek_sh2(&self, cpu: usize, addr: u32, cart: &Cart) -> u8 {
        self.cpus[cpu]
            .peek_cached(addr)
            .unwrap_or_else(|| self.hw.peek_sh2(cpu, addr & 0x1FFF_FFFF, cart))
    }

    /// Writes a byte of the SDRAM or the frame buffer as the debugger does.
    pub fn poke_sh2(&mut self, cpu: usize, addr: u32, value: u8) -> bool {
        let a = addr & 0x1FFF_FFFF;
        if !self.hw.poke(a, value) {
            return false;
        }
        self.cpus[cpu].poke_cached(addr, value);
        true
    }

    /// The clock both SH-2s have reached.
    pub fn clock(&self) -> u64 {
        self.done
    }
}

impl Expansion for Sega32x {
    fn claims(&self, addr: u32) -> bool {
        (0xA1_5100..0xA1_5400).contains(&addr)
            || (0xA1_30EC..0xA1_30F0).contains(&addr)
            || self.hw.enabled() && (addr < 0x40_0000 || (0x84_0000..0xA0_0000).contains(&addr))
    }

    fn read(&mut self, addr: u32, size: Size, cart: &mut Cart, now: u64) -> Option<u32> {
        if hardware::shared(addr) {
            self.sync_to(now, cart);
        }
        let now = clocks(now).max(self.done);
        Some(match size {
            Size::Byte => {
                let w = self.hw.read_68k(addr & !1, cart, now)?;
                u32::from(if addr & 1 == 0 { w >> 8 } else { w & 0xFF })
            }
            Size::Word => self.hw.read_68k(addr, cart, now)?.into(),
            Size::Long => {
                let high = self.hw.read_68k(addr, cart, now)?;
                u32::from(high) << 16 | u32::from(self.hw.read_68k(addr + 2, cart, now)?)
            }
        })
    }

    fn write(&mut self, addr: u32, size: Size, value: u32, cart: &mut Cart, now: u64) -> bool {
        if hardware::shared(addr) {
            self.sync_to(now, cart);
        }
        let now = clocks(now).max(self.done);
        let ok = match size {
            Size::Byte => {
                let mask = if addr & 1 == 0 { 0xFF00 } else { 0x00FF };
                let v = (value & 0xFF) as u16;
                self.hw.write_68k(addr & !1, v << 8 | v, mask, cart, now)
            }
            Size::Word => self.hw.write_68k(addr, value as u16, 0xFFFF, cart, now),
            Size::Long => {
                self.hw
                    .write_68k(addr, (value >> 16) as u16, 0xFFFF, cart, now)
                    && self.hw.write_68k(addr + 2, value as u16, 0xFFFF, cart, now)
            }
        };
        self.apply_reset(cart);
        if hardware::shared(addr) {
            self.registers_changed();
        }
        ok
    }

    fn take_wait(&mut self) -> u64 {
        std::mem::take(&mut self.hw.wait_68k) * 7
    }

    fn answers_z80(&self) -> bool {
        true
    }

    fn dma_read_word(&mut self, addr: u32, cart: &Cart) -> Option<u16> {
        self.hw.memory_68k(addr, cart)
    }

    fn peek(&self, addr: u32, cart: &Cart) -> u8 {
        let w = self
            .hw
            .peek_68k(addr & !1, cart, self.done)
            .unwrap_or(0xFFFF);
        w.to_be_bytes()[(addr & 1) as usize]
    }

    fn advance(&mut self, now: u64, cart: &mut Cart) {
        if clocks(now) >= self.done + SLICE {
            self.sync_to(now, cart);
        }
    }

    fn sync(&mut self, now: u64, cart: &mut Cart) {
        self.sync_to(now, cart);
    }

    fn reset(&mut self) {
        self.hw.reset(self.done);
    }

    fn has_picture(&self) -> bool {
        true
    }

    fn compose(&self, width: u32, height: u32, rgb: &mut Vec<u8>, backdrop: &[bool]) -> u32 {
        let v = &self.hw.video;
        let (w, h) = (width as usize, height as usize);
        if !v.any_on() || w == 0 || backdrop.len() != w * h {
            return width;
        }
        // a woven interlaced picture shows each 32X line twice
        let twice = usize::from(h > video::MAX_LINES);
        let mut out = Vec::with_capacity(video::WIDTH * h * 3);
        for y in 0..h {
            let line = v.line(y >> twice);
            for x in 0..video::WIDTH {
                let at = y * w + x * w / video::WIDTH;
                match line.map(|l| l[x]) {
                    Some(c) if c & 0x8000 != 0 || backdrop[at] => {
                        out.extend([c, c >> 5, c >> 10].map(|c| {
                            let c = (c & 0x1F) as u8;
                            c << 3 | c >> 2
                        }));
                    }
                    _ => out.extend_from_slice(&rgb[at * 3..at * 3 + 3]),
                }
            }
        }
        *rgb = out;
        video::WIDTH as u32
    }

    fn mix_audio(&mut self, out: &mut [f32], _frame_clocks: u64) {
        self.hw.pwm.run_to(self.done);
        self.hw.pwm.mix(out);
    }

    fn save_state(&self) -> Option<Vec<u8>> {
        let saved = Saved {
            bios: self.hw.bios.crcs(),
            cpus: self.cpus.clone(),
            wait: self.wait.clone(),
            hw: self.hw.clone(),
            done: self.done,
        };
        Some(
            bincode::serde::encode_to_vec(&saved, bincode::config::standard())
                .expect("a state always encodes"),
        )
    }

    fn load_state(&mut self, bytes: &[u8], now: u64) -> Result<(), String> {
        let (mut saved, used): (Saved, usize) =
            bincode::serde::decode_from_slice(bytes, bincode::config::standard())
                .map_err(|e| format!("the 32X state is damaged: {e}"))?;
        if used != bytes.len() {
            return Err("the 32X state is damaged: trailing bytes".to_string());
        }
        if saved.bios != self.hw.bios.crcs() {
            return Err("the state was saved with other 32X boot ROMs".to_string());
        }
        if saved.done > clocks(now).saturating_add(SLICE) {
            return Err("the 32X state has its clocks out of order".to_string());
        }
        if !saved.cpus.iter().all(Cpu::is_consistent)
            || !saved.wait.iter().all(Wait::is_consistent)
            || !saved.hw.is_consistent(saved.done)
        {
            return Err("the 32X state is damaged".to_string());
        }
        saved.hw.take_fixed_parts(&self.hw)?;
        self.cpus = saved.cpus;
        self.wait = saved.wait;
        self.hw = saved.hw;
        self.done = saved.done;
        Ok(())
    }

    fn stop_report(&self) -> Option<String> {
        self.hw.stop.clone()
    }

    fn clone_box(&self) -> Option<Box<dyn Expansion>> {
        Some(Box::new(self.clone()))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// A Genesis with the 32X on its cartridge port and the 32X cartridge of `config` in it.
pub fn machine(config: Config, bios: Bios) -> Result<Genesis, String> {
    let exp = Sega32x::new(bios, config.region.is_pal(), config.exact_timing)?;
    Genesis::with_expansion(config, Some(Box::new(exp)))
}
