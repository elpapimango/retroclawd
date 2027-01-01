use m68k::m68000::{Cpu, RunState};
use machine::{Addr, AudioFormat, FrameRate, Machine, RunStats};

use crate::bus::Bus;
use crate::config::{Config, M68K_DIVIDER, Region, frame_clocks};
use crate::sound::SAMPLE_MASTER_CLOCKS;

/// Width and height of the frame until the VDP draws one.
const BLANK_WIDTH: u32 = 320;
const BLANK_HEIGHT: u32 = 224;

pub struct Genesis {
    cpu: Cpu,
    bus: Bus,
    region: Region,
    stop_reported: bool,
    /// The CRC of the ROM: states carry it, and load only into the same cartridge.
    rom_crc: u32,
    poked_frame: u64,
    weave: bool,
}

impl Genesis {
    /// The parts of `LAYERS` this machine has.
    #[cfg(feature = "debug")]
    pub fn layers(&self) -> &'static [&'static str] {
        let pictures = self.bus.expansion().is_some_and(|e| e.has_picture());
        &crate::LAYERS[..if pictures { 5 } else { 4 }]
    }

    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.bus.vdp.hidden_layers = hidden;
    }

    #[cfg(feature = "debug")]
    pub fn log_chips(&self) -> Vec<&'static str> {
        let added = self.bus.expansion().map_or(&[][..], |e| e.log_chips());
        crate::LOG_CHIPS.iter().chain(added).copied().collect()
    }

    /// Logs the register writes of these chips from now on; none switches it off.
    #[cfg(feature = "debug")]
    pub fn set_write_log(&mut self, wanted: &[String]) -> Result<(), String> {
        let chips = self.log_chips();
        self.bus.sound.write_log.enable(&chips, wanted)?;
        if let Some(log) = self.bus.expansion_mut().and_then(|e| e.write_log_mut()) {
            log.enable(&chips, wanted)?;
        }
        Ok(())
    }

    /// The writes since the last call, in order of time; the position in a line is in master clocks.
    #[cfg(feature = "debug")]
    pub fn take_write_log(&mut self) -> Vec<write_log::Entry> {
        let beam = write_log::Beam {
            line: 0,
            start: 0,
            // the video chip's `LINE_CLOCKS`
            line_clocks: 3420,
            lines: self.bus.sound.log_lines.into(),
        };
        let mut own = std::mem::take(&mut self.bus.sound.write_log);
        let added = self.bus.expansion_mut().and_then(|e| e.write_log_mut());
        let entries = match added {
            Some(added) => write_log::ClockLog::merge(&mut [&mut own, added], beam),
            None => write_log::ClockLog::merge(&mut [&mut own], beam),
        };
        self.bus.sound.write_log = own;
        entries
    }

    /// The chips for the debugger's dumps (the Mega-CD's own are not among them).
    #[allow(clippy::type_complexity)] // name, fields, raw registers
    pub fn chip_dumps(&self) -> [(&'static str, Vec<(&'static str, u64)>, Vec<u8>); 3] {
        let (vdp, vdp_registers) = self.bus.vdp.debug_dump();
        let (ym, psg) = self.bus.sound.chips();
        let (fm, operators) = ym.debug_dump();
        [
            ("vdp", vdp, vdp_registers),
            ("ym2612", fm, operators),
            ("psg", psg.debug_fields(), Vec::new()),
        ]
    }

    /// Video, colour and vertical scroll memory as bytes (the words big-endian).
    pub fn debug_space(&self, space: &str, addr: u64) -> Option<u8> {
        let vdp = &self.bus.vdp;
        let a = addr as usize;
        let word = |words: &[u16]| words[(a / 2) % words.len()].to_be_bytes()[a & 1];
        match space {
            "z80" => Some(self.z80_peek(addr as u16)),
            "vram" => Some(vdp.vram()[a % vdp.vram().len()]),
            "cram" => Some(word(vdp.cram())),
            "vsram" => Some(word(vdp.vsram())),
            _ => None,
        }
    }

    /// A copy of the whole machine, for run-ahead. `None` when its expansion cannot be copied.
    pub fn try_clone(&self) -> Option<Genesis> {
        Some(Genesis {
            cpu: self.cpu.clone(),
            bus: self.bus.try_clone()?,
            region: self.region,
            stop_reported: self.stop_reported,
            rom_crc: self.rom_crc,
            poked_frame: self.poked_frame,
            weave: self.weave,
        })
    }

    pub fn new(config: Config) -> Result<Self, String> {
        Self::with_expansion(config, None)
    }

    /// A machine with hardware on the cartridge port (the Mega-CD), attached before the first reset.
    pub fn with_expansion(
        config: Config,
        expansion: Option<Box<dyn crate::Expansion>>,
    ) -> Result<Self, String> {
        if config.rom.is_empty() {
            return Err("the cartridge ROM is empty".to_string());
        }
        let cheat_cart = config
            .cheat_cart
            .clone()
            .map(crate::cheat_cart::CheatCart::new)
            .transpose()?;
        let mut machine = Self {
            cpu: Cpu::new(),
            bus: Bus::new(&config),
            region: config.region,
            stop_reported: false,
            poked_frame: 0,
            weave: config.interlace_weave,
            rom_crc: {
                let mut h = crc32fast::Hasher::new();
                h.update(&config.rom);
                if let Some(upper) = &config.lock_on {
                    h.update(upper);
                }
                if let Some(program) = &config.cheat_cart {
                    h.update(program);
                }
                h.finalize()
            },
        };
        machine.bus.cart.cheat_cart = cheat_cart;
        // A TMSS console without its boot ROM: the registers the boot ROM sets are set here (mode 5, display off, 40 cells,
        // increment 2), as the reference emulators do.
        if config.tmss.as_ref().is_some_and(|t| t.boot_rom.is_none()) {
            for (reg, value) in [(0, 0x04), (1, 0x04), (12, 0x81), (15, 0x02)] {
                machine.bus.vdp.set_register(reg, value);
            }
        }
        if let Some(e) = expansion {
            machine.bus.vdp.keep_backdrop(e.has_picture());
            machine.bus.attach_expansion(e);
        }
        machine.bus.vdp.set_weave(config.interlace_weave);
        machine.bus.vdp.set_fifo_stalls(config.exact_timing);
        machine.reset();
        Ok(machine)
    }

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn bus_mut(&mut self) -> &mut Bus {
        &mut self.bus
    }

    pub fn bus(&self) -> &Bus {
        &self.bus
    }

    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// The battery RAM and whether it is meant to be kept between sessions.
    pub fn sram(&self) -> Option<(&[u8], bool)> {
        self.bus.cart.sram_data()
    }

    pub fn load_sram(&mut self, bytes: &[u8]) {
        self.bus.cart.load_sram(bytes);
    }

    /// Whether battery RAM changed since it was loaded or last saved.
    pub fn sram_dirty(&self) -> bool {
        self.bus.cart.sram_dirty()
    }

    /// Flips the switch of an Action Replay; its new position, or `None` without one.
    pub fn flip_cheat_switch(&mut self) -> Option<bool> {
        self.bus.cart.cheat_cart.as_mut()?.flip_switch()
    }

    pub fn mark_sram_saved(&mut self) {
        self.bus.cart.mark_sram_saved();
    }

    /// Whether the guest just locked its battery RAM after changing it (the moment games finish a save).
    pub fn take_sram_flush(&mut self) -> bool {
        self.bus.take_sram_flush()
    }

    /// The Z80's registers, for the debugger.
    pub fn z80_registers(&self) -> Vec<(&'static str, u64)> {
        self.bus.z80.cpu.registers()
    }

    pub fn z80_pc(&self) -> u16 {
        self.bus.z80.cpu.pc
    }

    /// A byte of the Z80's address space with no side effects.
    pub fn z80_peek(&self, addr: u16) -> u8 {
        self.bus.z80_peek(addr)
    }

    /// Presses or releases a pad button by its name (`Up`, `A`, `Start`, `Mode`, ...) on port 0 or 1.
    pub fn set_pad_button(&mut self, port: usize, name: &str, pressed: bool) -> Result<(), String> {
        let mask = crate::io::BUTTONS
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|&(_, m)| m)
            .ok_or_else(|| format!("unknown pad button \"{name}\""))?;
        if port > 3 {
            return Err(format!("no pad port {port}"));
        }
        self.bus.io.set_button(port, mask, pressed);
        Ok(())
    }

    /// The report of the stop at an address no fact covers, once.
    pub fn take_stop_report(&mut self) -> Option<String> {
        if self.stop_reported {
            return None;
        }
        let report = match self.bus.stop() {
            Some(stop) => stop.report(),
            None => self.bus.expansion_stop()?,
        };
        self.stop_reported = true;
        Some(report)
    }
}

impl Machine for Genesis {
    fn clock_hz(&self) -> u64 {
        self.region.master_hz()
    }

    fn frame_hz(&self) -> u64 {
        self.region.master_hz() / frame_clocks(self.region)
    }

    fn frame_rate(&self) -> FrameRate {
        FrameRate {
            num: self.region.master_hz() as u32,
            den: frame_clocks(self.region) as u32,
        }
    }

    fn audio_format(&self) -> AudioFormat {
        // One sample per 24 YM2612 chip cycles (1008 master clocks): 53 267.04 Hz on NTSC, 52 780.5 Hz on PAL.
        AudioFormat {
            channels: 2,
            sample_rate: (self.region.master_hz() / SAMPLE_MASTER_CLOCKS) as u32,
        }
    }

    fn drain_audio(&mut self) -> Vec<f32> {
        self.bus.bring_up_to_date();
        self.bus.sound.run_to(self.bus.now);
        let mut out = self.bus.sound.drain();
        if let Some(e) = self.bus.expansion_mut() {
            e.mix_audio(&mut out, SAMPLE_MASTER_CLOCKS);
        }
        out
    }

    fn run(&mut self, running: &mut dyn FnMut(&dyn Machine) -> bool) -> RunStats {
        machine::Clock::new(self.frame_hz()).run(self, running)
    }

    fn step(&mut self) -> u32 {
        let start = self.bus.now;
        if self.bus.any_stop() {
            self.bus.now += 4 * M68K_DIVIDER;
            return (4 * M68K_DIVIDER) as u32;
        }
        self.bus.pc = self.cpu.pc;
        self.bus.catch_up();
        self.cpu.set_ipl(self.bus.vdp.irq_level());
        self.cpu.step(&mut self.bus);
        self.bus.catch_up();
        let frames = self.bus.vdp.frames();
        if frames != self.poked_frame {
            self.poked_frame = frames;
            self.bus.apply_pokes();
        }
        (self.bus.now - start) as u32
    }

    fn halted(&self) -> bool {
        self.bus.any_stop() || self.cpu.run_state() == RunState::Halted
    }

    fn pc(&self) -> Addr {
        u64::from(self.cpu.pc)
    }

    fn registers(&self) -> Vec<(&'static str, u64)> {
        const D: [&str; 8] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"];
        const A: [&str; 7] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6"];
        let c = &self.cpu;
        let mut regs: Vec<(&'static str, u64)> =
            D.iter().zip(c.d).map(|(n, v)| (*n, u64::from(v))).collect();
        regs.extend(A.iter().zip(c.a).map(|(n, v)| (*n, u64::from(v))));
        regs.extend([
            ("A7", u64::from(c.a7())),
            ("USP", u64::from(c.usp)),
            ("SSP", u64::from(c.ssp)),
            ("PC", u64::from(c.pc)),
            ("SR", u64::from(c.sr())),
        ]);
        regs
    }

    fn render_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        match self.bus.vdp.frame() {
            Some((w, h, rgb)) => {
                let mut rgb = rgb.to_vec();
                #[cfg(feature = "debug")]
                if self.bus.vdp.hidden_layers >> 4 & 1 != 0 {
                    return Some((w, h, rgb));
                }
                let w = match self.bus.expansion() {
                    Some(e) => e.compose(w, h, &mut rgb, self.bus.vdp.backdrop()),
                    None => w,
                };
                Some((w, h, rgb))
            }
            None => Some((
                BLANK_WIDTH,
                BLANK_HEIGHT,
                vec![0; (BLANK_WIDTH * BLANK_HEIGHT * 3) as usize],
            )),
        }
    }

    fn read_memory(&self, addr: Addr) -> u8 {
        self.bus.peek(addr as u32)
    }

    fn load(&mut self, addr: Addr, bytes: &[u8]) -> usize {
        // Only work RAM can be written from outside.
        let mut written = 0;
        for (i, &b) in bytes.iter().enumerate() {
            let a = (addr as u32).wrapping_add(i as u32) & 0x00FF_FFFF;
            if (0xE0_0000..=0xFF_FFFF).contains(&a) {
                self.bus.ram_mut()[(a & 0xFFFF) as usize] = b;
                written += 1;
            }
        }
        written
    }

    fn set_pc(&mut self, addr: Addr) {
        self.cpu.pc = addr as u32;
    }

    fn save_state(&self) -> Vec<u8> {
        crate::state::save(&self.cpu, &self.bus, self.rom_crc)
    }

    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let loaded = crate::state::load(
            bytes,
            self.rom_crc,
            self.region,
            self.bus.sound.ym().kind(),
            self.bus.expansion().is_some(),
        )
        .map_err(|e| e.to_string())?;
        match (&loaded.cart.cheat_cart, &self.bus.cart.cheat_cart) {
            (None, None) => {}
            (Some(a), Some(b)) if a.same_kind(b) => {}
            _ => return Err("the state was saved with another cheat cartridge".to_string()),
        }
        // the expansion goes first: it is the only part that can still refuse, and it changes nothing when it does
        if let (Some(blob), Some(exp)) = (loaded.expansion.as_deref(), self.bus.expansion_mut()) {
            exp.load_state(blob, loaded.now)?;
        }
        self.cpu = loaded.cpu;
        self.bus.now = loaded.now;
        self.bus.refresh_at = loaded.refresh_at;
        self.bus.ram_mut().copy_from_slice(&loaded.ram);
        self.bus.vdp = loaded.vdp;
        self.bus
            .vdp
            .keep_backdrop(self.bus.expansion().is_some_and(|e| e.has_picture()));
        self.bus.vdp.set_weave(self.weave);
        self.bus.vdp.set_fifo_stalls(self.bus.exact);
        self.bus.io = loaded.io;
        self.bus.z80 = loaded.z80;
        #[cfg(feature = "debug")]
        let (write_log, log_lines) = (
            std::mem::take(&mut self.bus.sound.write_log),
            self.bus.sound.log_lines,
        );
        self.bus.sound = loaded.sound;
        #[cfg(feature = "debug")]
        {
            self.bus.sound.write_log = write_log;
            self.bus.sound.log_lines = log_lines;
        }
        self.bus.cart.adopt(loaded.cart);
        self.bus.tmss.adopt(loaded.tmss);
        self.bus.take_stop();
        self.stop_reported = false;
        Ok(())
    }

    fn reset(&mut self) {
        self.stop_reported = false;
        self.bus.take_stop();
        self.bus.cart.reset();
        if let Some(e) = self.bus.expansion_mut() {
            e.reset();
        }
        self.cpu.reset(&mut self.bus);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ROM whose reset vectors start the given program at `$200`.
    fn rom(program: &[u16]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..4].copy_from_slice(&0x00FF_FE00u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x200u32.to_be_bytes());
        for (i, w) in program.iter().enumerate() {
            rom[0x200 + 2 * i..0x202 + 2 * i].copy_from_slice(&w.to_be_bytes());
        }
        rom
    }

    fn machine(program: &[u16]) -> Genesis {
        Genesis::new(Config::new(rom(program), Region::Usa)).unwrap()
    }

    #[test]
    fn the_frame_rate_is_the_exact_ratio_of_each_region() {
        let g = machine(&[0x60FE]);
        assert_eq!(g.frame_rate().num, 53_693_175);
        assert_eq!(g.frame_rate().den, 896_040);
        let p = Genesis::new(Config::new(rom(&[0x60FE]), Region::Europe)).unwrap();
        assert_eq!(p.frame_rate().num, 53_203_424);
        assert_eq!(p.frame_rate().den, 1_070_460);
        assert_eq!(g.audio_format().channels, 2);
    }

    #[test]
    fn a_ram_cheat_is_written_once_a_frame() {
        let mut config = Config::new(rom(&[0x60FE]), Region::Usa);
        config.cheats = crate::cheats::parse("FF0010:BEEF, FF0020:7F").unwrap();
        let mut g = Genesis::new(config).unwrap();
        assert_eq!(
            g.read_memory(0xFF_0010),
            0,
            "not before the first frame ends"
        );
        let mut spent = 0u64;
        while spent < 1_000_000 {
            spent += u64::from(g.step());
        }
        assert_eq!(
            (
                g.read_memory(0xFF_0010),
                g.read_memory(0xFF_0011),
                g.read_memory(0xFF_0020)
            ),
            (0xBE, 0xEF, 0x7F)
        );
    }

    #[test]
    fn reset_loads_the_vectors_from_the_rom() {
        let g = machine(&[0x60FE]);
        assert_eq!(g.cpu().ssp, 0x00FF_FE00);
    }

    #[test]
    fn a_program_in_the_rom_writes_work_ram() {
        // MOVE.W #$BEEF,$FF0000 ; BRA.S *
        let mut g = machine(&[0x33FC, 0xBEEF, 0x00FF, 0x0000, 0x60FE]);
        for _ in 0..10 {
            g.step();
        }
        assert_eq!(g.read_memory(0xFF_0000), 0xBE);
        assert_eq!(g.read_memory(0xFF_0001), 0xEF);
        assert!(!g.halted());
    }

    #[test]
    fn stepping_returns_master_clocks_that_add_up_to_the_clock() {
        let mut g = machine(&[0x4E71, 0x4E71, 0x60FE]);
        let before = g.bus().now;
        let spent: u32 = (0..3).map(|_| g.step()).sum();
        assert_eq!(u64::from(spent), g.bus().now - before);
        // a NOP is 4 CPU clocks = 28 master clocks
        assert_eq!(machine(&[0x4E71, 0x60FE]).step(), 28);
    }

    #[test]
    fn an_access_nothing_covers_stops_the_machine_once() {
        // MOVE.W $500000,D0
        let mut g = machine(&[0x3039, 0x0050, 0x0000, 0x60FE]);
        g.step();
        assert!(g.halted());
        let report = g.take_stop_report().unwrap();
        assert!(report.contains("$500000"), "{report}");
        assert!(g.take_stop_report().is_none());
    }

    #[test]
    fn an_empty_rom_is_refused() {
        assert!(Genesis::new(Config::new(Vec::new(), Region::Usa)).is_err());
    }

    fn busy_machine() -> Genesis {
        // MOVE.W #$BEEF,$FF0000 ; ADDQ.W #1,$FF0002 ; BRA.S back to the add
        let mut g = machine(&[
            0x33FC, 0xBEEF, 0x00FF, 0x0000, 0x5279, 0x00FF, 0x0002, 0x60F8,
        ]);
        for _ in 0..200 {
            g.step();
        }
        g
    }

    #[test]
    fn a_saved_state_continues_exactly_like_the_machine_it_came_from() {
        let mut a = busy_machine();
        let state = a.save_state();
        let mut b = machine(&[
            0x33FC, 0xBEEF, 0x00FF, 0x0000, 0x5279, 0x00FF, 0x0002, 0x60F8,
        ]);
        b.load_state(&state).unwrap();
        assert_eq!(a.registers(), b.registers());
        for _ in 0..500 {
            assert_eq!(a.step(), b.step());
        }
        assert_eq!(a.registers(), b.registers());
        assert_eq!(a.bus().ram(), b.bus().ram());
        assert_eq!(a.save_state(), b.save_state());
    }

    #[test]
    fn a_state_from_another_cartridge_region_or_a_damaged_file_is_refused_and_changes_nothing() {
        let mut a = busy_machine();
        let state = a.save_state();
        let other_rom = {
            let mut r = rom(&[0x4E71, 0x60FE]);
            r[0x300] = 1;
            r
        };
        let mut b = Genesis::new(Config::new(other_rom, Region::Usa)).unwrap();
        assert!(b.load_state(&state).unwrap_err().contains("cartridge"));
        let mut p = Genesis::new(Config::new(rom(&[0x4E71, 0x60FE]), Region::Europe)).unwrap();
        assert!(p.load_state(&state).is_err());
        let before = a.save_state();
        for len in [0, 3, 10, state.len() / 2, state.len() - 1] {
            assert!(a.load_state(&state[..len]).is_err(), "{len}");
        }
        let mut bad = state.clone();
        let mid = bad.len() / 2;
        bad[mid] ^= 0x55;
        assert!(a.load_state(&bad).unwrap_err().contains("damaged"));
        let mut magic = state.clone();
        magic[0] = b'X';
        assert!(a.load_state(&magic).is_err());
        assert_eq!(a.save_state(), before, "a refused state changes nothing");
    }

    #[test]
    fn a_state_that_claims_a_huge_payload_is_refused() {
        let mut a = busy_machine();
        let mut state = a.save_state();
        // the payload length field: 4 magic + 1 + 7 id + 2 schema + 4 crc + 1 region + 1 chip = 20
        state[20..28].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(a.load_state(&state).unwrap_err().contains("limit"));
    }

    #[test]
    fn random_damage_to_a_state_never_panics_even_with_a_matching_checksum() {
        let a = busy_machine();
        let state = a.save_state();
        // header: 4 magic + 1 + 7 id + 2 schema + 4 rom crc + 1 region + 1 chip + 8 length = 28, then the payload checksum
        let body_at = 32;
        let mut seed = 12345u32;
        let mut accepted = 0;
        let sweep: usize = std::env::var("RC_SWEEP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        for round in 0..400 * sweep {
            let mut bad = state.clone();
            for _ in 0..(1 + round % 6) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = body_at + (seed >> 8) as usize % (bad.len() - body_at);
                bad[i] = (seed >> 3) as u8;
            }
            let crc = crc32fast::hash(&bad[body_at..]);
            bad[28..32].copy_from_slice(&crc.to_le_bytes());
            let mut b = busy_machine();
            if b.load_state(&bad).is_ok() {
                accepted += 1;
            }
            // whatever happened, the machine still runs and can be drained
            for _ in 0..200 {
                b.step();
            }
            let _ = b.drain_audio();
            let _ = b.render_frame();
        }
        assert!(accepted > 0, "some damage lands where it is harmless");
    }
}
