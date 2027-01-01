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
use video::NEAR;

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

/// The chips whose register writes can be logged, after the console's own. The SH-2s' writes have their addresses at
/// `$4000`, the 68000's at `$A15100`.
#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 3] = ["32x", "32x-vdp", "pwm"];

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
            if self.cpus[i].t >= limit {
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

    /// An SH-2: 0 the master, 1 the slave.
    pub fn cpu(&self, index: usize) -> &Cpu {
        &self.cpus[index]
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
        if addr >> 29 > 1 || !self.hw.poke(a, value) {
            return false;
        }
        self.cpus[cpu].poke_cached(addr, value);
        for i in 0..2 {
            self.wait[i].changed(&mut self.cpus[i], idle::place(a), self.done);
        }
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
        let mut hw = self.hw.clone();
        // nobody may have asked for the sound yet
        hw.pwm.run_to(self.done);
        let saved = Saved {
            bios: self.hw.bios.crcs(),
            cpus: self.cpus.clone(),
            wait: self.wait.clone(),
            hw,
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
        if saved.done.abs_diff(clocks(now)) > NEAR
            || (0..2)
                .any(|i| saved.cpus[i].t.abs_diff(saved.done) > NEAR && !saved.wait[i].parked())
        {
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

    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &LOG_CHIPS
    }

    #[cfg(feature = "debug")]
    fn write_log_mut(&mut self) -> Option<&mut write_log::ClockLog> {
        Some(&mut self.hw.write_log)
    }

    fn stop_report(&self) -> Option<String> {
        // every address has a fact (X12): nothing stops it
        None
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

#[cfg(test)]
mod tests {
    use super::*;
    use genesis::Region;
    use machine::Machine;

    const CODE: usize = 0x200;

    /// A boot ROM that starts `code` at $200 with the stack in the SDRAM.
    fn rom(size: usize, code: &[u16]) -> Vec<u8> {
        let mut rom = vec![0; size];
        rom[..8].copy_from_slice(&[0, 0, 2, 0, 6, 4, 0, 0]);
        for (at, w) in rom[CODE..].as_chunks_mut::<2>().0.iter_mut().zip(code) {
            *at = w.to_be_bytes();
        }
        rom
    }

    /// Counts in the SDRAM at $100 and in a communication register: the longword at `long`, the register at `comm`.
    fn counter(long: u16, comm: u16) -> [u16; 14] {
        [
            0xD104, // mov.l @($214,pc),r1
            0xD205, // mov.l @($218,pc),r2
            0xE000, // mov #0,r0
            0x7001, // loop: add #1,r0
            0x2102, // mov.l r0,@r1
            0x2201, // mov.w r0,@r2
            0xAFFB, // bra loop
            0x0009, // nop
            0x0009, 0x0009, //
            0x2600, long, // $214
            0x2000, comm, // $218
        ]
    }

    fn bios(master: &[u16], slave: &[u16]) -> Bios {
        Bios {
            m68k: vec![0; BIOS_68K_SIZE],
            master: rom(BIOS_MASTER_SIZE, master),
            slave: rom(BIOS_SLAVE_SIZE, slave),
        }
    }

    fn cart() -> Cart {
        let data: Vec<u8> = (0..0x10_0000u32).map(|i| (i >> 8 ^ i) as u8).collect();
        let c = genesis_cart(data);
        let header = c.header.clone();
        Cart::new(c.rom, &header)
    }

    fn genesis_cart(mut data: Vec<u8>) -> md_cart::Cartridge {
        data[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        md_cart::Cartridge::parse(&data).unwrap()
    }

    /// Out of reset, with the adapter on.
    fn started(bios: Bios, exact: bool) -> (Sega32x, Cart) {
        let (mut x, mut c) = (Sega32x::new(bios, false, exact).unwrap(), cart());
        assert!(x.write(0xA1_5100, Size::Word, 3, &mut c, 0));
        (x, c)
    }

    fn counting(exact: bool) -> (Sega32x, Cart) {
        started(
            bios(&counter(0x100, 0x4020), &counter(0x104, 0x4022)),
            exact,
        )
    }

    fn long(x: &Sega32x, at: usize) -> u32 {
        u32::from_be_bytes(x.sdram()[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn boot_roms_of_a_wrong_size_are_refused() {
        let mut b = bios(&[], &[]);
        b.slave.pop();
        assert!(
            Sega32x::new(b, false, true)
                .err()
                .unwrap()
                .contains("slave")
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_writes_of_all_three_processors_are_logged() {
        let (mut x, mut c) = counting(true);
        let names = [&genesis::LOG_CHIPS[..], &LOG_CHIPS].concat();
        let wanted = ["32x".to_string(), "pwm".to_string()];
        x.write_log_mut().unwrap().enable(&names, &wanted).unwrap();
        x.sync(100_000, &mut c);
        assert!(x.write(0xA1_5130, Size::Word, 5, &mut c, 100_000));
        // not asked for
        assert!(x.write(0xA1_5180, Size::Word, 1, &mut c, 100_000));
        let beam = write_log::Beam {
            line: 0,
            start: 0,
            line_clocks: 3420,
            lines: 262,
        };
        let log = write_log::ClockLog::merge(&mut [x.write_log_mut().unwrap()], beam);
        for (chip, address) in [(3, 0x4020), (3, 0x4022), (5, 0xA1_5130)] {
            let found = |e: &&write_log::Entry| (e.chip, e.address & 0xFF_FFFF) == (chip, address);
            assert!(log.iter().any(|e| found(&e)), "{address:X}: {log:?}");
        }
        assert!(log.iter().all(|e| e.chip != 4));
        assert!(log.is_sorted_by_key(|e| (e.line, e.cycle)));
    }

    #[test]
    fn both_processors_run_from_their_boot_roms_and_talk_to_the_68000() {
        for exact in [false, true] {
            let (mut x, mut c) = counting(exact);
            x.sync(1_000_000, &mut c);
            let counts = [long(&x, 0x100), long(&x, 0x104)];
            assert!(counts.iter().all(|&n| n > 1000), "{counts:?}");
            assert!(counts[0].abs_diff(counts[1]) < 100, "{counts:?}");
            let seen = x.read(0xA1_5120, Size::Long, &mut c, 1_000_000).unwrap();
            assert!((seen >> 16).abs_diff(counts[0] & 0xFFFF) < 3);
            assert!((seen & 0xFFFF).abs_diff(counts[1] & 0xFFFF) < 3);
        }
    }

    #[test]
    fn a_processor_that_waits_is_parked_and_goes_on_when_the_other_writes() {
        // the slave waits for the register the 68000 writes and copies it to the next one
        let slave = [
            0xD204, // mov.l @($214,pc),r2
            0x6021, // loop: mov.w @r2,r0
            0x2008, // tst r0,r0
            0x89FC, // bt loop
            0x8121, // mov.w r0,@(2,r2)
            0xAFFE, // bra self
            0x0009, 0x0009, 0x0009, 0x0009, //
            0x2000, 0x4028, // $214
        ];
        let idle = [0xAFFE, 0x0009];
        let (mut x, mut c) = started(bios(&idle, &slave), true);
        x.sync(1_000_000, &mut c);
        assert!(x.wait.iter().all(Wait::parked));
        assert_eq!(x.read(0xA1_512A, Size::Word, &mut c, 1_000_000), Some(0));
        x.write(0xA1_5128, Size::Word, 0x1234, &mut c, 1_000_100);
        x.sync(1_001_000, &mut c);
        assert_eq!(
            x.read(0xA1_512A, Size::Word, &mut c, 1_001_000),
            Some(0x1234)
        );
    }

    #[test]
    fn the_memories_repeat_and_the_rest_reads_zero() {
        // mov.l @($210,pc),r1; mov.l @($214,pc),r2; mov #5,r3; mov.l @r1,r0; mov.l @r2,r3; bra self
        let master = [
            0xD103, 0xD204, 0xE305, 0x6012, 0x6322, 0xAFFE, 9, 9, 0x2604, 0x0100, 0x2800, 0,
        ];
        let (mut x, mut c) = started(bios(&master, &[0xAFFE, 9]), true);
        assert!(x.poke_sh2(0, 0x0600_0103, 7));
        x.sync(100_000, &mut c);
        assert_eq!((x.cpu(0).r[0], x.cpu(0).r[3]), (7, 0));
        assert_eq!(x.peek_sh2(1, 0x0604_0103, &c), 7);
    }

    #[test]
    fn the_video_right_belongs_to_one_side() {
        let (mut x, mut c) = started(bios(&[0xAFFE, 9], &[0xAFFE, 9]), true);
        x.write(0x84_0000, Size::Word, 0xBEEF, &mut c, 1000);
        assert_eq!(x.read(0x84_0000, Size::Word, &mut c, 2000), Some(0xBEEF));
        x.write(0xA1_5200, Size::Word, 0x7FFF, &mut c, 3000);
        assert_eq!(x.video().palette[0], 0x7FFF);
        // to the SH-2s: the 68000 reads 0 and writes nothing
        x.write(0xA1_5100, Size::Word, 0x8003, &mut c, 4000);
        assert_eq!(x.read(0x84_0000, Size::Word, &mut c, 5000), Some(0));
        x.write(0xA1_5200, Size::Word, 0x1111, &mut c, 6000);
        x.write(0x84_0000, Size::Word, 0x1111, &mut c, 7000);
        x.write(0xA1_5100, Size::Word, 0x0003, &mut c, 8000);
        assert_eq!(x.video().palette[0], 0x7FFF);
        assert_eq!(x.read(0x84_0000, Size::Word, &mut c, 9000), Some(0xBEEF));
    }

    #[test]
    fn the_picture_goes_over_or_under_the_consoles() {
        let (mut x, mut c) = started(bios(&[0xAFFE, 9], &[0xAFFE, 9]), true);
        let mut at = 1000;
        let mut write = |x: &mut Sega32x, c: &mut Cart, addr, value| {
            at += 100;
            assert!(x.write(addr, Size::Word, value, c, at));
        };
        for line in 0..224 {
            write(&mut x, &mut c, 0x84_0000 + 2 * line, 0x100);
        }
        write(&mut x, &mut c, 0x84_0200, 0x801F); // red in front
        write(&mut x, &mut c, 0x84_0202, 0x03E0); // green behind
        write(&mut x, &mut c, 0x84_0204, 0x03E0);
        write(&mut x, &mut c, 0xA1_5180, 2);
        write(&mut x, &mut c, 0xA1_518A, 1);
        x.sync(3 * 896_040, &mut c);
        let mut rgb = vec![9; 320 * 224 * 3];
        let mut backdrop = vec![false; 320 * 224];
        backdrop[1] = true;
        assert_eq!(x.compose(320, 224, &mut rgb, &backdrop), 320);
        assert_eq!(rgb[..9], [255, 0, 0, 0, 255, 0, 9, 9, 9]);
        // a picture of 256 columns is brought to the 32X's width
        let mut narrow = vec![9; 256 * 224 * 3];
        assert_eq!(
            x.compose(256, 224, &mut narrow, &vec![false; 256 * 224]),
            320
        );
        assert_eq!(narrow.len(), 320 * 224 * 3);
    }

    #[test]
    fn a_saved_state_resumes_exactly_and_fits_only_its_machine() {
        let (mut a, mut c) = counting(true);
        a.sync(1_000_000, &mut c);
        let blob = a.save_state().unwrap();
        let mut b = counting(true).0;
        b.load_state(&blob, 1_000_000).unwrap();
        assert_eq!(b.save_state().unwrap(), blob);
        a.sync(3_000_000, &mut c);
        b.sync(3_000_000, &mut c);
        assert_eq!(a.save_state().unwrap(), b.save_state().unwrap());

        let other = bios(&[1], &[2]);
        let mut x = Sega32x::new(other, false, true).unwrap();
        assert!(x.load_state(&blob, 1_000_000).unwrap_err().contains("boot"));
        let mut x = Sega32x::new(a.hw.bios.clone(), true, true).unwrap();
        assert!(
            x.load_state(&blob, 1_000_000)
                .unwrap_err()
                .contains("region")
        );
        assert!(
            b.load_state(&blob, 9_000_000)
                .unwrap_err()
                .contains("clocks")
        );
    }

    #[test]
    fn damaged_states_never_panic_and_never_half_load() {
        let (mut a, mut c) = counting(true);
        a.sync(300_000, &mut c);
        let blob = a.save_state().unwrap();
        let mut target = Sega32x::new(a.hw.bios.clone(), false, true).unwrap();
        let before = target.save_state().unwrap();
        for len in (0..blob.len()).step_by(blob.len() / 60) {
            assert!(target.load_state(&blob[..len], 300_000).is_err(), "{len}");
        }
        assert_eq!(target.save_state().unwrap(), before);
        // the memories are most of a state: the fields around them get their own share of the damage
        let mut seed = 0x1234_5678u32;
        for turn in 0..200 {
            let mut bad = blob.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let span = [bad.len(), 6000][turn & 1];
                let at = (seed >> 8) as usize % span;
                let at = if turn & 2 == 0 {
                    at
                } else {
                    bad.len() - 1 - at
                };
                bad[at] ^= 1 << (seed & 7);
            }
            let mut t = target.clone();
            if t.load_state(&bad, 300_000).is_ok() {
                t.sync(330_000, &mut c);
                t.mix_audio(&mut [0.0; 64], 0);
            }
        }
    }

    #[test]
    fn a_state_belongs_to_its_region() {
        let idle = [0xAFFE, 9];
        let new = |pal| Sega32x::new(bios(&idle, &idle), pal, true).unwrap();
        let state = new(true).save_state().unwrap();
        new(true).load_state(&state, 0).expect("the same region");
        assert!(new(false).load_state(&state, 0).is_err());
    }

    #[test]
    fn a_whole_machine_draws_the_32xs_size_and_resumes() {
        let new = || {
            let rom = genesis_cart(vec![0x4E; 0x1_0000]).rom;
            let b = bios(&counter(0x100, 0x4020), &counter(0x104, 0x4022));
            machine(Config::new(rom, Region::Usa), b).unwrap()
        };
        let mut a = new();
        for _ in 0..2000 {
            a.step();
        }
        let state = a.save_state();
        let mut b = new();
        b.load_state(&state).unwrap();
        assert_eq!(b.save_state(), state);
        assert!(a.render_frame().is_some());
        let mut plain = Genesis::new(Config::new(vec![0u8; 0x400], Region::Usa)).unwrap();
        assert!(plain.load_state(&state).is_err());
    }
}
