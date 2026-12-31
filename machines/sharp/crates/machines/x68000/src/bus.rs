//! Everything outside the processor: memories, chips, time and interrupts. The registers' decode is in `io.rs`.

use crate::audio::Mixer;
use crate::clock::Ticker;
use crate::config::{Config, Execution, Model, SRAM_BYTES};
use crate::keyboard::Keyboard;
use hd63450::{Auto, DmaBus, Dmac};
use m68k::{BusFault, FunctionCode, IackResponse, Size};
use mc68901::{Mfp, TimerAb};
use msm6258::Msm6258;
use rp5c15::Rtc;
use serde::{Deserialize, Serialize};
use upd72065::Fdc;
use x68k_floppy::Floppy;
use x68k_video::{Video, reg};
use ym2151::Ym2151;
use z8530::Scc;

/// The MFP's lines (fact I2).
pub(crate) mod gpip {
    /// The front power switch: low while it is on.
    pub const POWER: u8 = 2;
    pub const OPM: u8 = 3;
    pub const V_DISP: u8 = 4;
    pub const RASTER: u8 = 6;
    pub const H_SYNC: u8 = 7;
}

/// The timer that clocks the MFP's serial port, wired to the keyboard (fact K1).
const TIMER_B: usize = 1;

/// DMA channels (fact D1).
pub(crate) const DMA_FLOPPY: usize = 0;
pub(crate) const DMA_ADPCM: usize = 3;

/// Microseconds from motor start to the ready line, and between two bytes of the mouse (4800 baud, 11 bits).
const SPIN_UP_US: u32 = 300_000;
const MOUSE_BYTE_US: u32 = 2_292;

/// Processor clocks an access waits, 68000 (fact T1).
const WAIT_VIDEO: u32 = 1;
const WAIT_IO: u32 = 2;

/// Where in its line the beam is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Beam {
    Sync,
    Blank,
    Display,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Mouse {
    dx: i32,
    dy: i32,
    pub(crate) buttons: u8,
    /// The bytes on their way and the time to the next.
    sending: Vec<u8>,
    wait: u32,
    rts: bool,
}

/// The floppy drives' control register and disk-change interrupt.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Drives {
    pub(crate) motor: bool,
    /// Drives the control register selects (bits 0-3).
    pub(crate) selected: u8,
    /// Microseconds the motor still needs.
    pub(crate) spin: u32,
    /// A disk went in or out: the drive interrupt.
    pub(crate) changed: bool,
    /// Drives whose eject button is locked.
    pub(crate) locked: u8,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Bus {
    #[serde(skip)]
    pub(crate) ipl: Vec<u8>,
    #[serde(skip)]
    pub(crate) cg: Vec<u8>,
    pub(crate) ram: Vec<u8>,
    pub(crate) sram: Vec<u8>,
    pub(crate) sram_write: bool,
    pub(crate) sram_dirty: bool,
    fit_ram: bool,
    pub(crate) x68030: bool,
    waits: bool,
    pub(crate) cpu_hz: u32,
    /// The first reads of a reset come from the ROM.
    pub(crate) booting: bool,
    /// The 68EC030's access control registers and status register (fact C2).
    #[serde(with = "access_control")]
    mmu: pmmu::Pmmu,
    pub(crate) clock030: crate::clock030::Clock030,
    /// Below this address only the supervisor may go.
    pub(crate) protected: u32,

    pub(crate) video: Video,
    pub(crate) mfp: Mfp,
    pub(crate) dmac: Dmac,
    pub(crate) opm: Ym2151,
    pub(crate) adpcm: Msm6258,
    pub(crate) fdc: Fdc,
    pub(crate) scc: Scc,
    pub(crate) rtc: Rtc,
    pub(crate) keyboard: Keyboard,
    pub(crate) mouse: Mouse,
    pub(crate) drives: Drives,
    /// Written disks the program has ejected; the host still gets their contents.
    pub(crate) ejected: [Option<Floppy>; upd72065::UNITS],
    /// The two joystick ports as the 8255 reads them (low is pressed), its port C and its control word.
    pub(crate) joy: [u8; 2],
    pub(crate) ppi_c: u8,
    pub(crate) ppi_mode: u8,
    /// The I/O controller: interrupt enables and vector.
    pub(crate) ioc_enable: u8,
    pub(crate) ioc_vector: u8,
    pub(crate) contrast: u8,
    pub(crate) sysport: [u8; 16],
    pub(crate) nmi: bool,
    pub(crate) power_off: u8,

    /// CPU clocks since power-on.
    pub(crate) now: u64,
    /// The time of the earliest thing a chip does by itself.
    next_event: u64,
    mfp_clock: Ticker,
    opm_clock: Ticker,
    adpcm_clock: [Ticker; 2],
    us_clock: Ticker,
    ms: u32,
    line: u32,
    beam: Beam,
    line_at: u64,
    line_len: u64,
    line_rest: u64,
    pub(crate) frames: u64,
    frame_ended: bool,
    frame_at: u64,
    pub(crate) frame_clocks: u64,
    mixer: Mixer,
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::WriteLog,
}

impl Bus {
    pub(crate) fn new(cfg: &Config) -> Self {
        let hz = cfg.cpu_hz;
        let mut rtc = Rtc::default();
        rtc.set_time(cfg.rtc_time, 0, true);
        let mut bus = Self {
            ipl: cfg.ipl.clone(),
            cg: cfg.cg.clone(),
            ram: vec![0; cfg.ram_mib as usize * 0x10_0000],
            sram: cfg.sram.clone().unwrap_or_else(|| vec![0; SRAM_BYTES]),
            sram_write: false,
            sram_dirty: false,
            fit_ram: cfg.fit_ram,
            x68030: cfg.model == Model::X68030,
            mmu: pmmu::Pmmu::new(),
            clock030: crate::clock030::Clock030::default(),
            waits: cfg.execution == Execution::Accurate,
            cpu_hz: hz,
            booting: true,
            protected: 0x2000,
            video: Video::new(),
            mfp: Mfp::new(),
            dmac: Dmac::new(),
            opm: Ym2151::new(),
            adpcm: Msm6258::new(),
            fdc: Fdc::new(),
            scc: Scc::new(),
            rtc,
            keyboard: Keyboard::default(),
            mouse: Mouse::default(),
            drives: Drives::default(),
            ejected: Default::default(),
            joy: [0xFF; 2],
            ppi_c: 0x0B,
            ppi_mode: 0x92,
            ioc_enable: 0,
            ioc_vector: 0,
            contrast: 14,
            sysport: [0; 16],
            nmi: false,
            power_off: 0,
            now: 0,
            next_event: 0,
            mfp_clock: Ticker::new(4_000_000, hz),
            opm_clock: Ticker::new(4_000_000, hz),
            adpcm_clock: [Ticker::new(8_000_000, hz), Ticker::new(4_000_000, hz)],
            us_clock: Ticker::new(1_000_000, hz),
            ms: 0,
            line: 0,
            beam: Beam::Sync,
            line_at: 0,
            line_len: 1,
            line_rest: 0,
            frames: 0,
            frame_ended: false,
            frame_at: 0,
            frame_clocks: u64::from(hz) / 55,
            mixer: Mixer::default(),
            #[cfg(feature = "debug")]
            write_log: write_log::WriteLog::default(),
        };
        bus.fit_ram_setting();
        for (line, level) in [
            (0, true),
            (1, true),
            (gpip::POWER, false),
            (gpip::OPM, true),
            (5, true),
            (gpip::RASTER, true),
        ] {
            bus.mfp.set_input(line, level);
        }
        bus.begin_line();
        bus
    }

    /// Checks a deserialized state's sizes and takes over what a state does not hold.
    pub(crate) fn adopt(&mut self, old: &mut Self) -> Result<(), String> {
        if self.ram.len() != old.ram.len()
            || self.sram.len() != old.sram.len()
            || !self.video.valid()
        {
            return Err("a memory has the wrong size".into());
        }
        if self.cpu_hz != old.cpu_hz || self.x68030 != old.x68030 || !self.rtc.is_consistent() {
            return Err("the processor or the clock differs".into());
        }
        if self.now > 1 << 56
            || !(1..=u64::from(self.cpu_hz)).contains(&self.line_len)
            || self.line_at.abs_diff(self.now) > u64::from(self.cpu_hz)
            || self.frame_at > self.now
        {
            return Err("the beam's place is impossible".into());
        }
        let clocks = |b: &Self| {
            [
                b.mfp_clock,
                b.opm_clock,
                b.adpcm_clock[0],
                b.adpcm_clock[1],
                b.us_clock,
            ]
        };
        if !clocks(self)
            .iter()
            .zip(clocks(old))
            .all(|(c, like)| c.valid(&like, self.now))
        {
            return Err("a chip's clock differs".into());
        }
        if !self.opm.valid() || !self.adpcm.valid() {
            return Err("a sound chip is damaged".into());
        }
        if !self.fdc.valid() || !self.ejected.iter().flatten().all(Floppy::valid) {
            return Err("a floppy disk or its controller is damaged".into());
        }
        self.ipl = std::mem::take(&mut old.ipl);
        self.cg = std::mem::take(&mut old.cg);
        self.waits = old.waits;
        self.fit_ram = old.fit_ram;
        self.video.keep_picture(&mut old.video);
        #[cfg(feature = "debug")]
        {
            self.write_log = std::mem::take(&mut old.write_log);
        }
        self.next_event = self.now;
        Ok(())
    }

    /// The RESET line: the chips start again, memories stay.
    pub(crate) fn reset_chips(&mut self) {
        self.video.reset();
        self.mfp.reset();
        self.dmac.reset();
        self.opm.reset();
        self.adpcm.reset();
        self.fdc.reset();
        self.scc.reset();
        self.sram_write = false;
        self.ioc_enable = 0;
        self.ppi_c = 0x0B;
        self.ppi_mode = 0x92;
        self.nmi = false;
        self.next_event = self.now;
    }

    /// The memory size among the settings, when the settings are there (fact R3).
    pub(crate) fn fit_ram_setting(&mut self) {
        let signed = self.sram[..8] == [0x82, 0x77, 0x36, 0x38, 0x30, 0x30, 0x30, 0x57];
        let size = (self.ram.len() as u32).to_be_bytes();
        if self.fit_ram && signed && self.sram[8..12] != size {
            self.sram[8..12].copy_from_slice(&size);
            self.sram_dirty = true;
        }
    }

    // ---- time ----

    /// Starts the next line at the end of this one.
    fn begin_line(&mut self) {
        self.line_at += self.line_len;
        let t = self.video.timing();
        let n = u64::from(t.line_num) * u64::from(self.cpu_hz) + self.line_rest;
        self.line_len = (n / u64::from(t.line_den)).max(1);
        self.line_rest = n % u64::from(t.line_den);
        self.beam = Beam::Sync;
    }

    /// The CPU clock of the beam's next change.
    fn beam_next(&self) -> u64 {
        let t = self.video.timing();
        let place =
            |chars: u32| self.line_at + self.line_len * u64::from(chars) / u64::from(t.chars);
        match self.beam {
            Beam::Sync => place(t.sync_end),
            Beam::Blank => place(t.disp_start.max(t.sync_end)),
            Beam::Display => self.line_at + self.line_len,
        }
    }

    fn move_beam(&mut self) {
        let t = self.video.timing();
        match self.beam {
            Beam::Sync => {
                self.beam = Beam::Blank;
                self.mfp.set_input(gpip::H_SYNC, false);
            }
            Beam::Blank => {
                self.beam = Beam::Display;
                if (t.first..t.last).contains(&self.line) {
                    self.video.render_line((self.line - t.first) as usize);
                }
            }
            Beam::Display => {
                self.begin_line();
                self.line = if self.line + 1 >= t.lines {
                    0
                } else {
                    self.line + 1
                };
                self.mfp.set_input(gpip::H_SYNC, true);
                let raster = self.line == u32::from(self.video.crtc(reg::RASTER));
                self.mfp.set_input(gpip::RASTER, !raster);
                self.video.line_start();
                if self.line == t.first {
                    self.set_v_disp(true);
                    self.video.frame_start();
                }
                if self.line == t.last % t.lines {
                    self.set_v_disp(false);
                    self.video.frame_end();
                    self.sync_sound();
                    self.frames += 1;
                    self.frame_ended = true;
                    self.frame_clocks = self.now - self.frame_at;
                    self.frame_at = self.now;
                }
            }
        }
    }

    fn set_v_disp(&mut self, on: bool) {
        self.mfp.set_input(gpip::V_DISP, on);
        self.mfp.timer_input(TimerAb::A, on);
    }

    /// The raster line and the clocks into it, for the debugger.
    #[must_use]
    pub fn beam(&self) -> (u32, u32) {
        (self.line, self.now.saturating_sub(self.line_at) as u32)
    }

    pub(crate) fn take_frame_end(&mut self) -> bool {
        std::mem::take(&mut self.frame_ended)
    }

    /// ADPCM clocks a sample (fact A1).
    fn adpcm_divider(&self) -> u32 {
        [1024, 768, 512, 512][usize::from(self.ppi_c >> 2 & 3)]
    }

    /// The FM chip's CT1 output picks the ADPCM chip's clock: 0 is 8 MHz, 1 is 4 MHz (fact A1).
    fn adpcm_slow(&self) -> usize {
        usize::from(self.opm.ct(2))
    }

    /// Brings the sound chips to now. Every register write of theirs calls this first.
    pub(crate) fn sync_sound(&mut self) {
        let fm = self.opm_clock.advance(self.now);
        let level = self.adpcm.output();
        let pan = (self.ppi_c & 1 == 0, self.ppi_c & 2 == 0);
        let mixer = &mut self.mixer;
        self.opm.tick(fm, |l, r| mixer.push((l, r), level, pan));
        let slow = self.adpcm_slow();
        let clocks = [
            self.adpcm_clock[0].advance(self.now),
            self.adpcm_clock[1].advance(self.now),
        ][slow];
        let divider = self.adpcm_divider();
        self.adpcm.tick(clocks, divider);
        self.mfp.set_input(gpip::OPM, !self.opm.irq());
    }

    /// Something changed that may bring the next event nearer.
    pub(crate) fn wake(&mut self) {
        self.next_event = self.now;
    }

    /// Lets the chips do what is due by now.
    pub(crate) fn catch_up(&mut self) {
        while self.now >= self.next_event {
            let now = self.now;
            // the beam's changes are handled at their own time, everything else at now: an instruction is short
            while self.beam_next() <= now {
                self.move_beam();
            }
            self.sync_mfp();
            self.sync_slow();
            if self.sound_next() <= now {
                self.sync_sound();
            }
            self.device_dma();
            self.next_event = self
                .beam_next()
                .min(self.mfp_next())
                .min(self.us_clock.when(self.slow_next()))
                .min(self.sound_next())
                .max(now + 1);
            if self.now == now {
                break;
            }
        }
    }

    fn mfp_next(&self) -> u64 {
        self.mfp
            .next_timeout()
            .map_or(u64::MAX, |n| self.mfp_clock.when(n.min(1 << 20) as u32))
    }

    pub(crate) fn sync_mfp(&mut self) {
        let n = self.mfp_clock.advance(self.now);
        self.mfp.tick_with_usart_on(TIMER_B, u64::from(n));
        if let Some(v) = self.mfp.usart_take_tx() {
            self.keyboard.command(v);
        }
        // system port $E8E007 bit 3 lets the keyboard send (fact K2)
        if self.sysport[7] & 8 != 0
            && self.mfp.usart_can_receive()
            && let Some(v) = self.keyboard.take()
        {
            self.mfp.usart_rx_begin(v);
        }
    }

    /// Clocks to the sound chips' next event: an FM timer or an ADPCM sample.
    fn sound_next(&self) -> u64 {
        let fm = self
            .opm
            .next_timeout()
            .map_or(u64::MAX, |n| self.opm_clock.when(n));
        let voice = self
            .adpcm
            .next_sample(self.adpcm_divider())
            .map_or(u64::MAX, |n| self.adpcm_clock[self.adpcm_slow()].when(n));
        fm.min(voice)
    }

    /// Microseconds to the next event of the floppy controller, the mouse and the millisecond tick.
    fn slow_next(&self) -> u32 {
        let mut n = 1000 - self.ms;
        if let Some(t) = self.fdc.next_event() {
            n = n.min(t);
        }
        if !self.mouse.sending.is_empty() {
            n = n.min(self.mouse.wait);
        }
        n.max(1)
    }

    /// The chips that count microseconds.
    pub(crate) fn sync_slow(&mut self) {
        let us = self.us_clock.advance(self.now);
        if us == 0 {
            return;
        }
        self.fdc.tick(us);
        if self.drives.motor && self.drives.spin > 0 {
            self.drives.spin = self.drives.spin.saturating_sub(us);
            self.update_ready();
        }
        self.ms += us;
        while self.ms >= 1000 {
            self.ms -= 1000;
            self.keyboard.tick_ms();
        }
        if !self.mouse.sending.is_empty() {
            self.mouse.wait = self.mouse.wait.saturating_sub(us);
            if self.mouse.wait == 0 {
                let v = self.mouse.sending.remove(0);
                self.scc.receive(z8530::B, v);
                self.mouse.wait = MOUSE_BYTE_US;
            }
        }
    }

    // ---- floppy drives ----

    pub(crate) fn update_ready(&mut self) {
        let turning = self.drives.motor && self.drives.spin == 0 || self.opm.ct(1);
        for u in 0..upd72065::UNITS {
            let ready = turning && self.fdc.disk(u).is_some();
            self.fdc.set_ready(u, ready);
        }
    }

    pub(crate) fn set_motor(&mut self, on: bool) {
        if on && !self.drives.motor {
            self.drives.spin = SPIN_UP_US;
        }
        self.drives.motor = on;
        self.update_ready();
    }

    pub(crate) fn insert(&mut self, unit: usize, disk: Floppy, changed: bool) {
        self.fdc.insert(unit, disk);
        self.ejected[unit] = None;
        self.drives.changed |= changed;
        self.update_ready();
    }

    /// The program ejects a disk (fact F4).
    pub(crate) fn eject_by_program(&mut self, unit: usize) {
        let written = self.fdc.dirty(unit);
        let disk = self.eject(unit);
        if written {
            self.ejected[unit] = disk;
        }
    }

    pub(crate) fn eject(&mut self, unit: usize) -> Option<Floppy> {
        let disk = self.fdc.eject(unit);
        self.drives.changed |= disk.is_some();
        self.update_ready();
        disk
    }

    // ---- mouse ----

    pub(crate) fn mouse_move(&mut self, dx: i32, dy: i32) {
        self.mouse.dx += dx;
        self.mouse.dy += dy;
    }

    /// The mouse answers each fall of its request line with three bytes (fact K5).
    pub(crate) fn mouse_request(&mut self) {
        let rts = self.scc.rts(z8530::B);
        if std::mem::replace(&mut self.mouse.rts, rts) && !rts && self.mouse.sending.is_empty() {
            let m = &mut self.mouse;
            let over = |v: i32, plus: u8, minus: u8| match v {
                128.. => plus,
                ..=-129 => minus,
                _ => 0,
            };
            let status = m.buttons | over(m.dx, 0x10, 0x20) | over(m.dy, 0x40, 0x80);
            let (dx, dy) = (m.dx.clamp(-128, 127), m.dy.clamp(-128, 127));
            m.sending = vec![status, dx as i8 as u8, dy as i8 as u8];
            m.dx = 0;
            m.dy = 0;
            m.wait = MOUSE_BYTE_US;
            self.wake();
        }
    }

    // ---- DMA ----

    /// Moves the bytes the floppy and ADPCM chips ask for.
    fn device_dma(&mut self) {
        // one operand a request: a channel set to another address leaves the request standing, and the chip overruns
        if self.fdc.drq() && self.dmac.wants(DMA_FLOPPY) && self.dma_operand(DMA_FLOPPY) {
            self.fdc.terminal_count();
        }
        if self.adpcm.request() && self.dmac.wants(DMA_ADPCM) {
            self.dma_operand(DMA_ADPCM);
        }
    }

    /// One operand; the processor loses the bus for it. True when the channel is done.
    fn dma_operand(&mut self, channel: usize) -> bool {
        let mut dmac = std::mem::take(&mut self.dmac);
        let moved = dmac.transfer(channel, self);
        self.dmac = dmac;
        // the X68030's controller runs at half the processor's clock
        self.now += u64::from(moved.clocks) << u8::from(self.x68030);
        moved.done
    }

    /// DMA that asks for itself: true when the processor has to wait for it.
    pub(crate) fn own_dma(&mut self, turn: u32) -> bool {
        match self.dmac.auto() {
            Some((n, Auto::Maximum)) => {
                self.dma_operand(n);
                true
            }
            Some((n, Auto::Limited(part))) => {
                if turn.is_multiple_of(part) {
                    self.dma_operand(n);
                }
                false
            }
            None => false,
        }
    }

    // ---- interrupts ----

    /// The I/O controller's requests: floppy controller, drives, hard disk, printer (fact I3).
    pub(crate) fn ioc_status(&self) -> u8 {
        self.ioc_enable & 15
            | if self.fdc.irq() { 0x80 } else { 0 }
            | if self.drives.changed { 0x40 } else { 0 }
    }

    fn ioc_request(&self) -> Option<u8> {
        if self.ioc_enable & 4 != 0 && self.fdc.irq() {
            Some(0)
        } else if self.ioc_enable & 2 != 0 && self.drives.changed {
            Some(1)
        } else {
            None
        }
    }

    pub(crate) fn interrupt_level(&self) -> u8 {
        if self.nmi {
            7
        } else if self.mfp.irq() {
            6
        } else if self.scc.irq() {
            5
        } else if self.dmac.irq() {
            3
        } else if self.ioc_request().is_some() {
            1
        } else {
            0
        }
    }

    pub(crate) fn drain_audio(&mut self) -> Vec<i16> {
        self.sync_sound();
        self.mixer.drain()
    }

    /// Clocks an access to `a` waits.
    fn wait(&self, a: u32) -> u32 {
        if !self.waits {
            return 0;
        }
        match a >> 16 {
            0x00..0xC0 | 0xF0.. => 0,
            0xC0..0xE8 => WAIT_VIDEO,
            _ => WAIT_IO,
        }
    }
}

/// What the DMA controller sees: the same map, its function code giving the privilege.
impl DmaBus for Bus {
    fn read8(&mut self, a: u32, fc: u8) -> Result<u8, hd63450::BusError> {
        if a == 0xE9_4003 {
            return Ok(self.fdc.dma_read());
        }
        self.read_byte(a, fc & 4 != 0).ok_or(hd63450::BusError)
    }
    fn write8(&mut self, a: u32, fc: u8, v: u8) -> Result<(), hd63450::BusError> {
        if a == 0xE9_4003 {
            self.fdc.dma_write(v);
            return Ok(());
        }
        self.write_byte(a, v, fc & 4 != 0).ok_or(hd63450::BusError)
    }
    fn read16(&mut self, a: u32, fc: u8) -> Result<u16, hd63450::BusError> {
        self.read_word(a, fc & 4 != 0).ok_or(hd63450::BusError)
    }
    fn write16(&mut self, a: u32, fc: u8, v: u16) -> Result<(), hd63450::BusError> {
        self.write_word(a, v, fc & 4 != 0).ok_or(hd63450::BusError)
    }
}

/// The registers of the 68EC030's reduced memory management in a saved state.
mod access_control {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S: Serializer>(m: &pmmu::Pmmu, s: S) -> Result<S::Ok, S::Error> {
        (m.tt0, m.tt1, m.mmusr).serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<pmmu::Pmmu, D::Error> {
        let mut m = pmmu::Pmmu::new();
        (m.tt0, m.tt1, m.mmusr) = Deserialize::deserialize(d)?;
        Ok(m)
    }
}

impl pmmu::HasPmmu for Bus {
    fn pmmu(&mut self) -> &mut pmmu::Pmmu {
        &mut self.mmu
    }
}

impl m68k::Bus for Bus {
    #[cfg(feature = "debug")]
    write_log::note_program_operands!();

    /// The 68EC030 runs the memory management instructions but has no translation to control: a root pointer or a translation
    /// control register does not keep what is written (fact C2). There is no coprocessor.
    fn coprocessor(&mut self, cpu: &mut m68k::Cpu, id: u8, opcode: u16) -> m68k::CoprocessorResult {
        if id != 0 || !self.x68030 {
            return m68k::CoprocessorResult::NotPresent;
        }
        let result = pmmu::execute(cpu, self, opcode);
        (self.mmu.tc, self.mmu.crp, self.mmu.srp) = (0, 0, 0);
        result
    }

    fn read(&mut self, a: u32, size: Size, fc: FunctionCode) -> Result<u32, BusFault> {
        #[cfg(feature = "debug")]
        if fc.0 & 3 != 2 {
            write_log::reads::note(a, size.bytes(), 0xFF_FFFF);
        }
        let a = a & 0xFF_FFFF;
        if !self.x68030 {
            self.now += u64::from(4 + self.wait(a));
        }
        let sup = fc.is_supervisor();
        let v = match size {
            Size::Byte => self.read_byte(a, sup).map(u32::from),
            Size::Word => self.read_word(a, sup).map(u32::from),
            Size::Long => self.read_word(a, sup).and_then(|h| {
                Some(u32::from(h) << 16 | u32::from(self.read_word((a + 2) & 0xFF_FFFF, sup)?))
            }),
        }
        .ok_or(BusFault)?;
        if self.x68030 {
            if matches!(
                fc,
                FunctionCode::USER_PROGRAM | FunctionCode::SUPERVISOR_PROGRAM
            ) {
                self.clock030
                    .fetched(a, v as u16, access_clocks(a, Size::Long));
            } else {
                self.clock030.accessed(access_clocks(a, size));
            }
        }
        Ok(v)
    }

    fn write(&mut self, a: u32, size: Size, v: u32, fc: FunctionCode) -> Result<(), BusFault> {
        let a = a & 0xFF_FFFF;
        if self.x68030 {
            self.clock030.accessed(access_clocks(a, size));
        } else {
            self.now += u64::from(4 + self.wait(a));
        }
        let sup = fc.is_supervisor();
        match size {
            Size::Byte => self.write_byte(a, v as u8, sup),
            Size::Word => self.write_word(a, v as u16, sup),
            Size::Long => self
                .write_word(a, (v >> 16) as u16, sup)
                .and_then(|()| self.write_word((a + 2) & 0xFF_FFFF, v as u16, sup)),
        }
        .ok_or(BusFault)
    }

    fn iack(&mut self, level: u8) -> IackResponse {
        self.wake();
        let vector = match level {
            7 => {
                self.nmi = false;
                return IackResponse::Autovector;
            }
            6 => self.mfp.iack(),
            5 => self.scc.iack(),
            3 => self.dmac.iack(),
            1 => self.ioc_request().map(|n| {
                if n == 1 {
                    self.drives.changed = false;
                }
                self.ioc_vector & 0xFC | n
            }),
            _ => None,
        };
        vector.map_or(IackResponse::Spurious, IackResponse::Vector)
    }

    fn sync(&mut self, clocks: u32) {
        self.now += u64::from(clocks);
    }

    fn reset_devices(&mut self) {
        self.reset_chips();
    }
}

/// The X68030's price for an access, in its own clocks (fact T2).
fn access_clocks(a: u32, size: Size) -> u32 {
    let (one, narrow) = match a >> 16 {
        0x00..0xC0 => (4, false),
        0xF0.. => (6, true),
        0xC0..0xE8 => (8, true),
        _ => (12, true),
    };
    if narrow && size == Size::Long {
        2 * one
    } else {
        one
    }
}
