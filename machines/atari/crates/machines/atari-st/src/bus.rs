//! The ST memory map as the 68000 sees it.
//!
//! | Range | Contents | Source |
//! |---|---|---|
//! | `$000000-$000007` | the first 8 bytes of the ROM (reset SSP and PC) | TOS documentation 3.5 "The system vectors": "a mirror image of the first eight bytes of the ROM" (https://freemint.github.io/tos.hyp/en/the_system_vectors.html) |
//! | `$000008-` RAM top | RAM | |
//! | `$FA0000-$FBFFFF` | cartridge (128 KB) | Atari Compendium chapter 5 "Cartridges" (http://bus-error.nokturnal.pl/atari_compendium/html/chap5.htm) |
//! | `$FC0000-$FEFFFF` | 192 KB TOS ROM | ST Internals memory map "Start of ROM OS (for versions below 1.4)"; EmuTOS 1.4 192 KB image header (reset PC `$FC0030`) |
//! | `$FF8000-$FFFFFF` | I/O | ST Internals register list (https://atarimuseum.ctrl-alt-rees.com/computers/16bits/STINTERN.htm) |
//!
//! Bus errors (TOS documentation 3.5, bus error vector): in user mode an access to the hardware registers or below
//! `$800`; in supervisor mode an access to nonexistent memory.
//!
//! Unspecified by the sources read so far, chosen deterministically (spec section 9) and to be checked against the
//! Atari hardware documentation: RAM between the configured top and `$3FFFFF` reads `$FF` per byte and ignores
//! writes, without a bus error; writes to `$0-$7` and to the ROM are ignored; an empty cartridge port reads `$FF`;
//! `$400000-$F9FFFF` and `$FF0000-$FF7FFF` are nonexistent (bus error).

use crate::acia::{Acias, NullPeer, SerialPeer};
use crate::config::{Chipset, Config};
use crate::dma::{Dma, FDC_BYTE_CYCLES};
use crate::io::{self, Decode, Device};
use crate::iolog::IoAccess;
use crate::mfp_clock::MfpClock;
use crate::mmu::Mmu;
use crate::psg::Psg;
use crate::scheduler;
use crate::serial::FileSink;
use m68k::{Bus as M68kBus, BusFault, FunctionCode, IackResponse, Size};
use mc68901::Mfp;
use st_shifter::{Monitor, Shifter};

/// Interrupt levels (TOS documentation, "The system vectors": `$68` level 2 HBL, `$70` level 4 VBL, `$78` level 6
/// MFP).
pub const HBL_LEVEL: u8 = 2;
pub const VBL_LEVEL: u8 = 4;
pub const MFP_LEVEL: u8 = 6;

/// The ST and Mega ST's ROM window (`Chipset::rom_base`, `rom_size` give the STE's).
pub const ROM_BASE: u32 = 0xFC_0000;
/// TOS 1.0x and the EmuTOS 192 KB images.
pub const ROM_SIZE: usize = 196_608;
const RAM_DECODE_END: u32 = 0x40_0000;
/// [D] A Blitter that does not hog the bus and the CPU take turns, "each will get 64 bus cycles while the other is halted"
/// (Atari, *BLiTTER* user manual, 15 June 1987, "Bus Accesses", HOG): the Blitter's turn is 64 bus cycles of 4 clocks, the
/// CPU's 64 of its own bus cycles (in `accurate` mode counted as they happen; `fast` mode has no bus cycles and gives the CPU
/// 384 clocks, 64 cycles at the 6 clocks a cycle of probe P34's loop takes). [O] P34 (Hatari 2.6.1): handing the bus over costs
/// 8 clocks a turn; the CPU then keeps 384 of 648 clocks (59.3%; Hatari's loops: 59.2%).
const BLIT_BURST_CLOCKS: u32 = 256;
const BLIT_CPU_CYCLES: u64 = 64;
const BLIT_FAST_CPU_SLICE: u64 = 384;
/// [O] CPU bus cycles from the start of a sharing blit to its first turn: P34 against 30 Hatari runs has the fewest numbers
/// outside their range at 4 or 5 (11; 17 at 0).
const BLIT_START_CYCLES: u64 = 4;
/// A blit that hogs the bus runs in bursts of at most a frame, with a CPU slice between them (hostile counts).
const BLIT_HOG_BURST_CLOCKS: u32 = 160_256;
const CARTRIDGE: std::ops::Range<u32> = 0xFA_0000..0xFC_0000;
/// [H] *Internals* p.96: "Up to 128K in the address space $FA0000 to $FBFFFF can be addressed."
pub const CARTRIDGE_BYTES: usize = 128 * 1024;
const IO_BASE: u32 = 0xFF_8000;
const SUPERVISOR_ONLY_BELOW: u32 = 0x800;

/// Why the machine stopped at an I/O access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// The device is known but not emulated yet.
    NotEmulated(Device),
    /// No hardware fact covers the access (see `io.rs`).
    NoFact,
    /// The CPU touched a watched range (the adapter option `watch`).
    Watch,
}

/// The first I/O access the machine cannot answer: the machine stops there (spec section 16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoStop {
    pub reason: StopReason,
    pub addr: u32,
    pub size: Size,
    pub write: bool,
    pub value: u32,
    pub fc: FunctionCode,
    pub at_cycle: u64,
}

/// PSG port A bit 5: the Centronics strobe, active low (*Internals* p.59).
const PRINTER_STROBE: u8 = 0x20;

/// The device on the far end of the MFP's serial line.
struct Rs232(Box<dyn SerialPeer + Send>);

impl std::fmt::Debug for Rs232 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Rs232")
    }
}

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 9] = [
    "mmu",
    "shifter",
    "dma",
    "psg",
    "dma-sound",
    "blitter",
    "mfp",
    "acia",
    "other",
];
#[cfg(feature = "debug")]
const LOG_MMU: u8 = 0;
#[cfg(feature = "debug")]
const LOG_SHIFTER: u8 = 1;
#[cfg(feature = "debug")]
const LOG_DMA: u8 = 2;
#[cfg(feature = "debug")]
const LOG_PSG: u8 = 3;
#[cfg(feature = "debug")]
const LOG_DMA_SOUND: u8 = 4;
#[cfg(feature = "debug")]
const LOG_BLITTER: u8 = 5;
#[cfg(feature = "debug")]
const LOG_MFP: u8 = 6;
#[cfg(feature = "debug")]
const LOG_ACIA: u8 = 7;
#[cfg(feature = "debug")]
const LOG_OTHER: u8 = 8;

#[derive(Debug)]
pub struct StBus {
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
    ram: Vec<u8>,
    mmu: Mmu,
    rom: Vec<u8>,
    /// What is fitted (`Config`'s ROM is checked against it).
    pub(crate) chipset: Chipset,
    /// The registers of the STE and Mega ST (see `ste.rs`).
    pub(crate) ste: crate::ste::SteRegs,
    stop: Option<IoStop>,
    /// Emulated time in CPU clocks. `fast`: the start of the running instruction; `accurate`: the cycle being run.
    pub(crate) now: u64,
    pub(crate) sched: scheduler::Scheduler,
    pub(crate) region: crate::config::Region,
    pub(crate) vbl_count: u64,
    pub(crate) last_vbl_at: u64,
    pub(crate) hbl_count: u64,
    /// This frame's shape (chosen at its start) and the lines done in it.
    pub(crate) geometry: scheduler::FrameGeometry,
    pub(crate) line: u32,
    /// The number of the one MFP timeout event that is current.
    pub(crate) mfp_event: u64,
    /// The picture drawn at the last VBL (640 x 400 RGB).
    pub(crate) frame: Vec<u8>,
    /// `--accuracy accurate`: time passes with every bus cycle.
    pub(crate) accurate: bool,
    /// `borders = on`: the picture is drawn with its borders (`st_shifter::OVERSCAN_WIDTH` x `OVERSCAN_HEIGHT`).
    pub(crate) borders: bool,
    /// `accurate`: clocks the CPU is held off the bus by DMA bursts that came due while events ran (taken by the cycle).
    pub(crate) stall: u64,
    /// The GLUE's interrupt latches, cleared by their acknowledge cycles.
    hbl_pending: bool,
    vbl_pending: bool,
    /// An interrupt was acknowledged in the instruction just run (`interrupt_level`).
    acked: bool,
    pub(crate) mfp: Mfp,
    pub(crate) shifter: Shifter,
    pub(crate) psg: Psg,
    pub(crate) acias: Acias,
    /// What the MFP's RS-232 line is connected to (nothing, unless the host attached something).
    rs232: Rs232,
    printer: Option<FileSink>,
    /// The ROM cartridge in the slot, at most [`CARTRIDGE_BYTES`] bytes.
    cartridge: Option<Vec<u8>>,
    pub(crate) dma: Dma,
    /// A DMA/FDC register was accessed: the controller's events may have moved.
    pub(crate) fdc_dirty: bool,
    /// The FDC's INTRQ as GPIP I5 last saw it.
    fdc_irq: bool,
    /// An ACIA register was accessed: its service events may have moved.
    pub(crate) acia_dirty: bool,
    pub(crate) monitor: Monitor,
    /// The memory watchpoints (configuration, not state).
    watch: crate::watch::WatchList,
    /// The CPU clock in Hz (the DMA sound's frames are timed against it).
    cpu_hz: u64,
    clock: MfpClock,
    /// MFP ticks the MFP has been advanced by.
    mfp_ticks: u64,
    /// An MFP register was written: its next timeout may have moved.
    pub(crate) mfp_dirty: bool,
    /// The address of the instruction running, for the I/O log.
    pub(crate) pc: u32,
    io_log: Vec<IoAccess>,
    io_log_limit: u32,
}

/// The bus and every device behind it as data: what a save state holds of the machine's hardware (not the TOS image,
/// the I/O log, the stop record or the configuration).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct BusState {
    ram: Vec<u8>,
    mmu: Mmu,
    hbl_pending: bool,
    vbl_pending: bool,
    acked: bool,
    mfp: Mfp,
    shifter: Shifter,
    psg: crate::psg::PsgState,
    acias: [crate::acia::PortState; 2],
    dma: crate::dma::DmaState,
    fdc_dirty: bool,
    fdc_irq: bool,
    acia_dirty: bool,
    clock: MfpClock,
    mfp_ticks: u64,
    mfp_dirty: bool,
    pc: u32,
}

/// Where an address falls.
#[derive(Debug)]
pub(crate) enum Region {
    Ram(usize),
    UnfittedRam,
    Rom(usize),
    /// The offset into the 128 KB cartridge window.
    Cartridge(usize),
    Io,
    None,
}

/// The image must start the CPU inside itself: the reset PC (long 1 of the image, read through the `$0-$7` mirror)
/// even and within `$FC0000-$FEFFFF`. A TOS image starts with `BRA.S` (`$602E` in TOS 1.0x and EmuTOS 1.4); seen as
/// `$2E60`, the image is byte-swapped, a common result of reading the two ROM chips separately.
fn check_reset_pc(rom: &[u8], base: u32, size: usize) -> Result<(), String> {
    if rom[0..2] == [0x2E, 0x60] {
        return Err("this TOS image looks byte-swapped (it starts 2E 60 instead of 60 2E): swap each pair of bytes".into());
    }
    let pc = u32::from_be_bytes([rom[4], rom[5], rom[6], rom[7]]) & 0xFF_FFFF;
    if pc & 1 != 0 {
        return Err(format!(
            "the image's reset PC ${pc:06X} is odd: not a TOS image for the ST"
        ));
    }
    if !(base..base + size as u32).contains(&pc) {
        return Err(format!(
            "the image's reset PC ${pc:06X} is outside the ROM at ${base:06X}-${:06X}: not a {} KB TOS image for this machine",
            base + size as u32 - 1,
            size / 1024
        ));
    }
    Ok(())
}

impl StBus {
    /// An I/O write as the CPU made it (address, then the byte, word or long). The line is the one the frame is in,
    /// the cycle the CPU clock since that line began (in `fast` mode: at the start of the instruction).
    #[cfg(feature = "debug")]
    fn log_write(&mut self, addr: u32, value: u32) {
        let addr = addr & 0xFF_FFFF;
        if addr < 0xFF_8000 {
            return;
        }
        let chip = match addr {
            0xFF_8000..=0xFF_81FF => LOG_MMU,
            0xFF_8200..=0xFF_82FF => LOG_SHIFTER,
            0xFF_8600..=0xFF_86FF => LOG_DMA,
            0xFF_8800..=0xFF_88FF => LOG_PSG,
            0xFF_8900..=0xFF_89FF => LOG_DMA_SOUND,
            0xFF_8A00..=0xFF_8AFF => LOG_BLITTER,
            0xFF_FA00..=0xFF_FAFF => LOG_MFP,
            0xFF_FC00..=0xFF_FCFF => LOG_ACIA,
            _ => LOG_OTHER,
        };
        let cycle = self.now.saturating_sub(self.shifter.line_start());
        self.write_log.push(
            chip,
            self.line as u16,
            u32::try_from(cycle).ok(),
            addr,
            value,
        );
    }

    pub fn new(cfg: &Config) -> Result<Self, String> {
        Self::with_chipset(cfg, Chipset::St)
    }

    pub fn with_chipset(cfg: &Config, chipset: Chipset) -> Result<Self, String> {
        let (base, size) = (chipset.rom_base(), chipset.rom_size());
        if cfg.rom.len() != size {
            return Err(format!(
                "the {} takes a {size}-byte ({} KB) TOS image at ${base:06X}; this one has {} bytes{}",
                chipset.id(),
                size / 1024,
                cfg.rom.len(),
                if chipset != Chipset::Ste && cfg.rom.len() == 262_144 {
                    " (262144 bytes is a 256 KB image, for the STE, which maps it at $E00000)"
                } else if chipset == Chipset::Ste && cfg.rom.len() == ROM_SIZE {
                    " (196608 bytes is a 192 KB image, for the ST and Mega ST)"
                } else {
                    ""
                }
            ));
        }
        check_reset_pc(&cfg.rom, base, size)?;
        let mmu = Mmu::new(cfg.ram);
        let cpu_hz = (scheduler::crystal_hz(cfg.region) / scheduler::CPU_DIVIDER) as u64;
        let mut acias = Acias::new();
        if let Some(k) = acias.ikbd() {
            k.set_cycles_per_second(cpu_hz);
        }
        let mut mfp = Mfp::new();
        for (line, level) in gpip_inputs(cfg.monitor) {
            mfp.set_input(line, level);
        }
        let mut shifter = Shifter::new(cfg.region == crate::config::Region::Pal);
        shifter.reset_sync();
        shifter.set_mono(cfg.monitor == Monitor::Mono);
        shifter.set_ste(chipset == Chipset::Ste);
        let geometry = scheduler::geometry(shifter.sync_50hz(), cfg.monitor)?;
        let mut bus = Self {
            #[cfg(feature = "debug")]
            write_log: write_log::WriteLog::default(),
            ram: vec![0; mmu.ram_bytes()],
            mmu,
            rom: cfg.rom.clone(),
            chipset,
            ste: crate::ste::SteRegs::default(),
            stop: None,
            now: 0,
            sched: scheduler::Scheduler::new(),
            region: cfg.region,
            vbl_count: 0,
            last_vbl_at: 0,
            hbl_count: 0,
            geometry,
            line: 0,
            mfp_event: 0,
            frame: vec![0; (st_shifter::WIDTH * st_shifter::HEIGHT * 3) as usize],
            accurate: cfg.accuracy == crate::config::Accuracy::Accurate,
            borders: false,
            stall: 0,
            hbl_pending: false,
            vbl_pending: false,
            acked: false,
            mfp,
            shifter,
            acias,
            rs232: Rs232(Box::new(NullPeer)),
            printer: None,
            cartridge: None,
            dma: Dma::new(2),
            fdc_dirty: false,
            fdc_irq: false,
            acia_dirty: false,
            psg: Psg::new(cpu_hz),
            monitor: cfg.monitor,
            watch: crate::watch::WatchList::default(),
            cpu_hz,
            clock: MfpClock::new(scheduler::crystal_hz(cfg.region)),
            mfp_ticks: 0,
            mfp_dirty: false,
            pc: 0,
            io_log: Vec::new(),
            io_log_limit: cfg.io_log_limit,
        };
        // The first line ends one line time after power-on.
        bus.sched.schedule(
            bus.geometry.clocks_per_line as u64,
            scheduler::CLASS_VIDEO,
            scheduler::Event::LineEnd,
        );
        Ok(bus)
    }

    /// The SHA-1 of the TOS image: what a save state records, so it is only loaded on the same firmware.
    pub fn firmware_sha1(&self) -> [u8; 20] {
        crate::state::sha1_of(&self.rom)
    }

    /// The hardware as data; `None` while the machine is stopped (a stopped machine has nothing to resume).
    pub(crate) fn snapshot(&self) -> Option<BusState> {
        if self.stop.is_some() {
            return None;
        }
        Some(BusState {
            ram: self.ram.clone(),
            mmu: self.mmu.clone(),
            hbl_pending: self.hbl_pending,
            vbl_pending: self.vbl_pending,
            acked: self.acked,
            mfp: self.mfp.clone(),
            shifter: self.shifter.clone(),
            psg: self.psg.snapshot(),
            acias: [
                self.acias.ports[0].snapshot(),
                self.acias.ports[1].snapshot(),
            ],
            dma: self.dma.snapshot(),
            fdc_dirty: self.fdc_dirty,
            fdc_irq: self.fdc_irq,
            acia_dirty: self.acia_dirty,
            clock: self.clock,
            mfp_ticks: self.mfp_ticks,
            mfp_dirty: self.mfp_dirty,
            pc: self.pc,
        })
    }

    /// Takes the state in, after checking it fits this machine (the same RAM, the same memory configuration shape).
    /// On an error nothing has changed.
    pub(crate) fn restore(&mut self, s: BusState) -> Result<(), String> {
        if s.ram.len() != self.ram.len() {
            return Err(format!(
                "the state was made with {} bytes of RAM, this machine has {}",
                s.ram.len(),
                self.ram.len()
            ));
        }
        if s.mmu.ram_bytes() != self.mmu.ram_bytes() {
            return Err("the state's memory configuration does not fit this machine's RAM".into());
        }
        // Everything that can fail goes first: the DMA state is the one with a check (and it merges with the disks
        // now in the drives, so it works on this bus's own DMA chip).
        self.dma.restore(s.dma)?;
        self.ram = s.ram;
        self.mmu = s.mmu;
        self.hbl_pending = s.hbl_pending;
        self.vbl_pending = s.vbl_pending;
        self.acked = s.acked;
        self.mfp = s.mfp;
        self.shifter = s.shifter;
        // The monitor is configuration, not state: the picture window of the restored frame follows it.
        self.shifter.set_mono(self.monitor == Monitor::Mono);
        self.shifter.set_ste(self.chipset == Chipset::Ste);
        self.psg.restore(s.psg);
        let [kbd, midi] = s.acias;
        self.acias.ports[0].restore(kbd);
        self.acias.ports[1].restore(midi);
        self.fdc_dirty = s.fdc_dirty;
        self.fdc_irq = s.fdc_irq;
        self.acia_dirty = s.acia_dirty;
        self.clock = s.clock;
        self.mfp_ticks = s.mfp_ticks;
        self.mfp_dirty = s.mfp_dirty;
        self.pc = s.pc;
        self.stop = None;
        Ok(())
    }

    /// The level the CPU is shown after an instruction: none right after it took an interrupt, so the handler's first
    /// instruction runs before the next interrupt is taken, the highest pending source otherwise. [O] Hatari 2.6.1: a VBL
    /// that comes due while a line interrupt is taken waits for the line handler's first instruction (probes P09, P10 and
    /// P12: every fifth frame, the E-clock phase in which that happens, counts its lines as Hatari's 10 to 30 runs do only
    /// with it).
    pub fn interrupt_level(&mut self) -> u8 {
        if std::mem::take(&mut self.acked) {
            0
        } else {
            self.ipl()
        }
    }

    /// The interrupt level the GLUE and the MFP ask for: the highest one pending.
    pub fn ipl(&self) -> u8 {
        if self.mfp.irq() {
            MFP_LEVEL
        } else if self.vbl_pending {
            VBL_LEVEL
        } else if self.hbl_pending {
            HBL_LEVEL
        } else {
            0
        }
    }

    pub fn raise_hbl(&mut self) {
        self.hbl_pending = true;
    }

    pub fn raise_vbl(&mut self) {
        self.vbl_pending = true;
    }

    /// The Blitter was started: a blit that hogs the bus runs a burst now and the CPU waits for it; one that shares the bus
    /// takes its turns as the CPU's clocks pass (`blit_tick`, after every bus cycle in `accurate` mode, after every
    /// instruction in `fast`).
    fn start_blit(&mut self) {
        self.ste.blit_timing = crate::ste::BlitTiming {
            credit: 0,
            // [O] P34: a Blitter that shares the bus takes its first turn `BLIT_START_CYCLES` CPU bus cycles after it is
            // started (Hatari 2.6.1's loop counts follow the turns' phase only so), as the manual's restart note has it "a few
            // bus cycles" after BUSY.
            cpu: if self.accurate {
                BLIT_CPU_CYCLES - BLIT_START_CYCLES
            } else {
                BLIT_FAST_CPU_SLICE
            },
            mark: self.now + self.stall,
        };
        self.update_gpip3();
        if self.ste.blitter.hog() {
            self.blit_burst();
        }
    }

    /// One burst of the busy Blitter: words are run against a credit of bus clocks and the CPU is stalled for what they cost.
    fn blit_burst(&mut self) {
        let hog = self.ste.blitter.hog();
        let wc = self.ste.blitter.word_clocks();
        let budget = if hog {
            BLIT_HOG_BURST_CLOCKS
        } else {
            BLIT_BURST_CLOCKS
        };
        let timing = &mut self.ste.blit_timing;
        timing.credit = timing.credit.saturating_add(budget);
        let words = timing.credit / wc;
        let mut blitter = std::mem::take(&mut self.ste.blitter);
        let moved = blitter.run(&mut BlitPort(self), words);
        let busy = blitter.busy();
        self.ste.blitter = blitter;
        let work = if busy {
            self.ste.blit_timing.credit -= moved * wc;
            budget
        } else {
            self.ste.blit_timing.credit = 0;
            moved * wc
        };
        // [O] P34: handing the bus over costs 8 clocks a turn (2 in 64).
        let spent = u64::from(work) + if hog { 0 } else { u64::from(work / 32) };
        self.stall += spent;
        self.update_gpip3();
    }

    /// The CPU's time passes (`bus_cycles` of its bus cycles in `accurate` mode); a Blitter that shares the bus takes its
    /// burst each time the CPU has had its turn (a hogging one that outlasts its burst of a frame takes the next the same
    /// way).
    pub(crate) fn blit_tick(&mut self, bus_cycles: u64) {
        if !self.ste.blitter.busy() {
            return;
        }
        // A hogging blit longer than its burst of a frame lets the CPU have one bus cycle (4 clocks in `fast` mode) between
        // bursts: the manual has the CPU halted for the whole of it.
        let hog = self.ste.blitter.hog();
        let (gained, turn) = if self.accurate {
            (bus_cycles, if hog { 1 } else { BLIT_CPU_CYCLES })
        } else {
            (
                self.now.saturating_sub(self.ste.blit_timing.mark),
                if hog { 4 } else { BLIT_FAST_CPU_SLICE },
            )
        };
        let timing = &mut self.ste.blit_timing;
        // At most a few bursts come due at once, however long the CPU ran (and whatever a state said).
        timing.cpu = timing.cpu.saturating_add(gained).min(turn * 8);
        while self.ste.blit_timing.cpu >= turn && self.ste.blitter.busy() {
            self.ste.blit_timing.cpu -= turn;
            self.blit_burst();
        }
        self.ste.blit_timing.mark = self.now + self.stall;
    }

    /// [O] P34: GPIP line 3 is high while the Blitter is busy; its falling edge is the end of the blit (the "blitter done"
    /// interrupt of channel 3 of the B registers).
    fn update_gpip3(&mut self) {
        let busy = self.ste.blitter.busy();
        self.catch_up_mfp(self.now);
        self.mfp.set_input(3, busy);
        self.mfp_dirty = true;
    }

    /// The Blitter reached memory that has no fact (the I/O area, nothing fitted): the machine stops, as for the DMA.
    fn blitter_stop(&mut self, addr: u32, write: bool, value: u16) {
        if self.stop.is_none() {
            self.stop = Some(IoStop {
                reason: StopReason::NoFact,
                addr,
                size: Size::Word,
                write,
                value: u32::from(value),
                fc: FunctionCode::SUPERVISOR_DATA,
                at_cycle: self.now,
            });
        }
    }

    /// The MFP was changed from outside a bus cycle: its next timeout is worked out again.
    pub(crate) fn mfp_changed(&mut self) {
        self.mfp_dirty = true;
    }

    pub fn mfp_mut(&mut self) -> &mut Mfp {
        &mut self.mfp
    }

    pub fn mfp(&self) -> &Mfp {
        &self.mfp
    }

    /// The memory configuration register (`$FF8001`).
    pub fn mmu_config(&self) -> u8 {
        self.mmu.read_config()
    }

    pub fn shifter(&self) -> &Shifter {
        &self.shifter
    }

    pub fn psg(&self) -> &Psg {
        &self.psg
    }

    /// ACIA `n`: 0 keyboard, 1 MIDI.
    pub fn acia(&self, n: usize) -> &mc6850::Acia {
        &self.acias.ports[n].chip
    }

    /// The DMA chip's address counter.
    pub fn dma_address(&self) -> u32 {
        self.dma.address
    }

    /// The keyboard's and the MIDI port's ACIA.
    pub fn acia_chips(&self) -> [&mc6850::Acia; 2] {
        let [keyboard, midi] = &self.acias.ports;
        [&keyboard.chip, &midi.chip]
    }

    /// What the STE and Mega ST add, and which of it this machine has.
    pub fn ste(&self) -> (&crate::ste::SteRegs, Chipset) {
        (&self.ste, self.chipset)
    }

    pub fn dma(&self) -> &Dma {
        &self.dma
    }

    /// Advances the floppy controller to CPU cycle `target`, a byte time at a time while it works, moving each byte
    /// it offers through the DMA; then GPIP I5 follows its INTRQ.
    pub(crate) fn catch_up_fdc(&mut self, target: u64) {
        while self.dma.fdc_at < target {
            let gap = target - self.dma.fdc_at;
            let step = if self.dma.busy() {
                gap.min(FDC_BYTE_CYCLES)
            } else {
                gap.min(u32::MAX as u64)
            };
            self.dma.fdc.tick(step as u32);
            self.dma.fdc_at += step;
            if let Some(burst) = self.dma.service_drq() {
                self.dma_store(&burst, self.dma.fdc_at);
            }
            if self.dma.needs_burst() {
                let burst = self.dma_fetch(Dma::BURST_BYTES, self.dma.fdc_at);
                self.dma.load_burst(burst);
            }
            self.dma.service_write_drq();
        }
        if !self.dma.command_running() && self.dma.fdc.floppy.has_pending_track() {
            self.dma.fdc.floppy.commit_pending();
        }
        self.update_fdc_irq(target);
    }

    /// `n` bytes from memory at the DMA address for the FIFO (a write to disk): RAM, ROM and the cartridge are read, the
    /// I/O area or nonexistent memory has no fact and stops the machine.
    fn dma_fetch(&mut self, n: usize, at: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let addr = self.dma.address & 0xFF_FFFF;
            match self.region(addr) {
                Region::Io | Region::None => {
                    if self.stop.is_none() {
                        self.stop = Some(IoStop {
                            reason: StopReason::NoFact,
                            addr,
                            size: Size::Byte,
                            write: false,
                            value: 0,
                            fc: FunctionCode::SUPERVISOR_DATA,
                            at_cycle: at,
                        });
                    }
                    out.push(0);
                }
                _ => out.push(self.peek(addr)),
            }
            self.dma.address = (self.dma.address + 1) & 0xFF_FFFF;
        }
        self.dma_burst_stall();
        out
    }

    /// A FIFO burst to memory at the DMA address: RAM takes it, ROM and the cartridge ignore it ([H?] as CPU writes),
    /// the I/O area or nonexistent memory has no fact and stops the machine.
    fn dma_store(&mut self, bytes: &[u8], at: u64) {
        for &b in bytes {
            let addr = self.dma.address & 0xFF_FFFF;
            match self.region(addr) {
                Region::Ram(i) if self.stop.is_none() => self.ram[i] = b,
                Region::Ram(_) | Region::Rom(_) | Region::Cartridge(_) | Region::UnfittedRam => {}
                Region::Io | Region::None => {
                    if self.stop.is_none() {
                        self.stop = Some(IoStop {
                            reason: StopReason::NoFact,
                            addr,
                            size: Size::Byte,
                            write: true,
                            value: b as u32,
                            fc: FunctionCode::SUPERVISOR_DATA,
                            at_cycle: at,
                        });
                    }
                }
            }
            self.dma.address = (self.dma.address + 1) & 0xFF_FFFF;
        }
        self.dma_burst_stall();
    }

    /// `accurate`: a 16-byte DMA burst holds the bus, and the CPU with it, for `DMA_BURST_STALL` clocks.
    fn dma_burst_stall(&mut self) {
        if self.accurate {
            self.stall += crate::waits::DMA_BURST_STALL;
        }
    }

    /// GPIP I5 follows the FDC's INTRQ (active low), at CPU cycle `at`.
    /// Runs a complete ACSI command and moves its data through the DMA (the whole transfer at once: [H?] the
    /// document gives no timing). A transfer that would leave RAM is refused with the DMA error bit, and moves
    /// nothing.
    fn run_acsi(&mut self, target: u8, cdb: &[u8]) {
        use crate::acsi::Transfer;
        let outcome = self.dma.acsi.execute(target, cdb);
        let mut status = outcome.status;
        match outcome.transfer {
            Transfer::None => {}
            Transfer::ToHost(data) => {
                let n = data.len().min(self.dma.dma_bytes_left());
                match self.dma_ram_range(n) {
                    Some(places) => {
                        for (place, byte) in places.into_iter().zip(&data) {
                            self.ram[place] = *byte;
                        }
                        self.dma.acsi_moved(n);
                    }
                    None => self.dma.set_error(),
                }
            }
            Transfer::Discard(bytes) => {
                let n = bytes.min(self.dma.dma_bytes_left());
                match self.dma_ram_range(n) {
                    Some(_) if n == bytes => self.dma.acsi_moved(n),
                    _ => self.dma.set_error(),
                }
            }
            Transfer::FromHost { target, lba, bytes } => {
                let n = bytes.min(self.dma.dma_bytes_left());
                match self.dma_ram_range(n) {
                    Some(places) if n == bytes => {
                        let data: Vec<u8> = places.into_iter().map(|p| self.ram[p]).collect();
                        self.dma.acsi_moved(n);
                        status = self.dma.acsi.finish_write(target, lba, &data);
                    }
                    Some(_) => {
                        // The sector count is short of the blocks the command asked for: nothing is written.
                        self.dma.set_error();
                    }
                    None => self.dma.set_error(),
                }
            }
        }
        self.dma.acsi.complete(status);
    }

    /// The RAM offsets of the `n` bytes from the DMA address, or `None` when any of them is outside installed RAM.
    fn dma_ram_range(&self, n: usize) -> Option<Vec<usize>> {
        let start = self.dma.address & 0xFF_FFFF;
        (0..n as u32)
            .map(|k| {
                let a = start + k;
                (a < RAM_DECODE_END)
                    .then(|| self.mmu.translate(a))
                    .flatten()
            })
            .collect()
    }

    fn update_fdc_irq(&mut self, at: u64) {
        let irq = self.dma.fdc.intrq() || self.dma.acsi.irq();
        if irq != self.fdc_irq {
            self.fdc_irq = irq;
            self.catch_up_mfp(at);
            self.mfp.set_input(5, !irq);
            self.mfp_dirty = true;
        }
    }

    /// The drive selects and side follow PSG port A.
    fn update_drive_select(&mut self) {
        let port_a = self.psg.port_a();
        self.dma
            .fdc
            .with_floppy_now(|drives, phase| drives.set_port_a(port_a, phase));
    }

    /// GPIP I4 follows the ACIAs' shared IRQ line, at CPU cycle `at`.
    pub(crate) fn update_acia_irq(&mut self, at: u64) {
        self.catch_up_mfp(at);
        self.mfp.set_input(4, self.acias.gpip_level());
        self.mfp_dirty = true;
    }

    /// MFP ticks so far.
    pub fn mfp_ticks(&self) -> u64 {
        self.mfp_ticks
    }

    pub(crate) fn mfp_clock(&self) -> MfpClock {
        self.clock
    }

    /// Advances the MFP to CPU clock `cycle` (never backwards).
    pub(crate) fn catch_up_mfp(&mut self, cycle: u64) {
        // The DMA sound only matters to the MFP while it plays (frame ends, GPIP 7); its audio is brought up to date by the
        // sound registers and by draining.
        if self.ste.dma.playing() {
            self.run_dma(cycle);
        }
        self.advance_mfp(cycle);
    }

    /// Advances the DMA sound to `cycle` (STE): audio samples are taken, frames played, and frame ends reach the MFP.
    pub(crate) fn run_dma(&mut self, cycle: u64) {
        if !self.chipset.is_ste() {
            return;
        }
        let mut dma = std::mem::take(&mut self.ste.dma);
        let mut events = Vec::new();
        let line_start = self.shifter.line_start();
        dma.advance(
            cycle,
            self.cpu_hz,
            line_start,
            &|a| self.peek(a),
            &mut events,
        );
        self.ste.dma = dma;
        self.deliver_sound_events(events);
    }

    /// Frame ends pulse timer A's input; the end of playing moves GPIP line 7.
    fn deliver_sound_events(&mut self, events: Vec<(u64, crate::dmasound::SoundEvent)>) {
        use crate::dmasound::SoundEvent;
        for (at, event) in events {
            self.advance_mfp(at);
            match event {
                SoundEvent::FrameEnd => {
                    self.mfp.timer_input(mc68901::TimerAb::A, true);
                    self.mfp.timer_input(mc68901::TimerAb::A, false);
                    self.mfp_dirty = true;
                }
                SoundEvent::Stopped => self.update_gpip7(),
            }
        }
    }

    /// [O] P29: GPIP line 7 is the monitor detect, inverted while the DMA sound plays.
    fn update_gpip7(&mut self) {
        let idle = self.monitor == Monitor::Colour;
        self.mfp.set_input(7, idle != self.ste.dma.playing());
        self.mfp_dirty = true;
    }

    fn advance_mfp(&mut self, cycle: u64) {
        let target = self.clock.ticks_at(cycle);
        if target > self.mfp_ticks {
            self.mfp.tick(target - self.mfp_ticks);
            self.mfp_ticks = target;
        }
        self.pump_rs232(cycle);
    }

    /// Moves the characters the USART has finished to the RS-232 peer and, when the receiver is free, the peer's
    /// next one into the receiver.
    fn pump_rs232(&mut self, at: u64) {
        while let Some(byte) = self.mfp.usart_take_tx() {
            self.rs232.0.receive(byte, at);
        }
        if self.mfp.usart_can_receive()
            && let Some((_, byte)) = self.rs232.0.next_byte(at)
        {
            self.mfp.usart_rx_begin(byte);
        }
    }

    /// The Centronics strobe (*Internals* p.59 and pp.88-89: PSG port A bit 5, a low pulse; the data lines are port
    /// B). [H?] the byte is taken when the strobe line falls between two driven states of port A: a port A that
    /// only now becomes an output does not strobe the printer.
    fn printer_strobe(&mut self, before: Option<u8>) {
        let (Some(was), Some(now)) = (before, self.psg.port_a_driven()) else {
            return;
        };
        if was & PRINTER_STROBE != 0
            && now & PRINTER_STROBE == 0
            && let Some(printer) = &mut self.printer
            && let Some(data) = self.psg.port_b_driven()
        {
            printer.write(data);
        }
    }

    /// Puts a ROM cartridge in the slot, or takes it out (`None`). The image is the user's file: any length up to
    /// 128 KB is accepted, and TOS decides whether it is a cartridge it runs (*Internals* ROM listing, p.273: the `$ABCDEF42`
    /// application header it scans for at `$FA0000`).
    pub fn set_cartridge(&mut self, image: Option<Vec<u8>>) -> Result<(), String> {
        if let Some(bytes) = &image {
            if bytes.is_empty() {
                return Err("the cartridge image is empty".to_string());
            }
            if bytes.len() > CARTRIDGE_BYTES {
                return Err(format!(
                    "a cartridge is at most {CARTRIDGE_BYTES} bytes (128 KB); this image is {}",
                    bytes.len()
                ));
            }
        }
        self.cartridge = image;
        Ok(())
    }

    pub fn cartridge(&self) -> Option<&[u8]> {
        self.cartridge.as_deref()
    }

    /// Connects a printer: its output file takes the bytes strobed out, and BUSY (GPIP I0) reads low. Without a
    /// printer BUSY stays high, as a printer that is off line.
    pub fn attach_printer(&mut self, sink: FileSink) {
        self.printer = Some(sink);
        self.mfp.set_input(0, false);
        self.mfp_dirty = true;
    }

    /// Connects `peer` to the MFP's serial line.
    pub fn attach_rs232_peer(&mut self, peer: Box<dyn SerialPeer + Send>) {
        self.rs232 = Rs232(peer);
    }

    /// The completed I/O accesses so far (at most `io_log_limit`).
    pub fn io_log(&self) -> &[IoAccess] {
        &self.io_log
    }

    /// The logged accesses, removed (the limit then applies to the next ones).
    pub fn take_io_log(&mut self) -> Vec<IoAccess> {
        std::mem::take(&mut self.io_log)
    }

    fn log_io(&mut self, addr: u32, size: Size, write: bool, value: u32) {
        if (self.io_log.len() as u32) < self.io_log_limit {
            self.io_log.push(IoAccess {
                pc: self.pc,
                addr,
                size,
                write,
                value,
            });
        }
    }

    /// The first unimplemented I/O access, if there was one.
    pub fn stop(&self) -> Option<&IoStop> {
        self.stop.as_ref()
    }

    pub(crate) fn region(&self, addr: u32) -> Region {
        let addr = addr & 0xFF_FFFF;
        if addr < 8 {
            Region::Rom(addr as usize)
        } else if addr < RAM_DECODE_END {
            match self.mmu.translate(addr) {
                Some(i) => Region::Ram(i),
                None => Region::UnfittedRam,
            }
        } else if CARTRIDGE.contains(&addr) {
            Region::Cartridge((addr - CARTRIDGE.start) as usize)
        } else if (self.chipset.rom_base()
            ..self.chipset.rom_base() + self.chipset.rom_size() as u32)
            .contains(&addr)
        {
            Region::Rom((addr - self.chipset.rom_base()) as usize)
        } else if addr >= IO_BASE {
            Region::Io
        } else {
            Region::None
        }
    }

    /// A byte as the debugger sees it: no device side effects, I/O reads `$FF`.
    pub fn peek(&self, addr: u32) -> u8 {
        match self.region(addr) {
            Region::Ram(i) => self.ram[i],
            Region::Rom(i) => self.rom[i],
            Region::Cartridge(i) => self.cartridge_byte(i),
            _ => 0xFF,
        }
    }

    /// Stores a byte for the debugger and program loading: RAM only.
    pub fn poke(&mut self, addr: u32, value: u8) -> bool {
        match self.region(addr) {
            Region::Ram(i) => {
                self.ram[i] = value;
                true
            }
            _ => false,
        }
    }

    /// One I/O access through the decode table. `Err` is a bus error; a stop answers `$FF` per byte.
    fn io(
        &mut self,
        addr: u32,
        size: Size,
        write: bool,
        value: u32,
        fc: FunctionCode,
    ) -> Result<u32, BusFault> {
        let ff = match size {
            Size::Byte => 0xFF,
            Size::Word => 0xFFFF,
            Size::Long => unreachable!("the 68000 has a 16-bit bus"),
        };
        // After a stop the rest of the stopped instruction runs on invented values: it must reach no device and
        // no log line.
        if self.stop.is_some() {
            return Ok(ff);
        }
        let reason = match io::decode_for(self.chipset, addr, size) {
            Decode::BusError => return Err(BusFault),
            Decode::Device(Device::Mfp) => {
                self.catch_up_mfp(self.now);
                // Internals pp.60-61: register n at $FFFA01 + 2n.
                let reg = ((addr - 0xFF_FA01) / 2) as u8;
                let v = if write {
                    self.mfp.write(reg, value as u8);
                    self.mfp_dirty = true;
                    // The timer control registers (A, B, C and D): the prescaler starts at this clock.
                    if self.accurate && matches!(reg, 12..=14) {
                        self.clock.restart_at(self.now, self.mfp_ticks);
                    }
                    value
                } else {
                    self.mfp.read(reg) as u32
                };
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::Shifter) => {
                let word = size == Size::Word;
                let v = if write
                    && self.shifter.is_ste()
                    && matches!(addr, 0xFF_8205 | 0xFF_8207 | 0xFF_8209)
                {
                    self.write_video_counter(addr, value as u8);
                    value
                } else if write {
                    self.shifter.write_at(addr, word, value as u16, self.now);
                    value
                } else if matches!(addr, 0xFF_8205 | 0xFF_8207 | 0xFF_8209) {
                    let counter = self.video_counter();
                    (counter >> (8 * ((0xFF_8209 - addr) / 2))) & 0xFF
                } else {
                    self.shifter.read(addr, word).unwrap_or(0xFFFF) as u32
                };
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::Psg) => {
                self.psg.catch_up(self.now);
                let v = if write {
                    self.catch_up_fdc(self.now);
                    let before = self.psg.port_a_driven();
                    self.psg.write(addr, value as u8);
                    self.update_drive_select();
                    self.printer_strobe(before);
                    value
                } else {
                    self.psg.read(addr) as u32
                };
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::Dma)
                if !(addr == 0xFF_8604
                    && !write
                    && self.dma.hdc_selected()
                    && !self.dma.acsi.has_status()) =>
            {
                let now = self.now;
                self.catch_up_fdc(now);
                let v = match (addr, write) {
                    // With the HDC selected a read is the completion status of the last ACSI command.
                    (0xFF_8604, false) if self.dma.hdc_selected() => {
                        0xFF00 | self.dma.acsi.take_status().unwrap_or(0xFF) as u32
                    }
                    (0xFF_8604, false) => self.dma.read_data() as u32,
                    (0xFF_8604, true) if self.dma.acsi_command_mode() => {
                        let first = self.dma.acsi_first_byte();
                        if let Some((target, cdb)) = self.dma.acsi.command_byte(first, value as u8)
                        {
                            self.run_acsi(target, &cdb);
                        }
                        value
                    }
                    (0xFF_8604, true) => {
                        self.dma.write_data(value as u16);
                        value
                    }
                    (0xFF_8606, false) => self.dma.status() as u32,
                    (0xFF_8606, true) => {
                        self.dma.write_mode(value as u16);
                        value
                    }
                    // $FF8609, $FF860B, $FF860D: address high, mid, low.
                    (a, false) => self.dma.address_byte((a - 0xFF_8609) / 2) as u32,
                    (a, true) => {
                        self.dma.set_address_byte((a - 0xFF_8609) / 2, value as u8);
                        value
                    }
                };
                if addr == 0xFF_8604 {
                    self.dma.bus = v as u8;
                }
                self.fdc_dirty = true;
                self.update_fdc_irq(now);
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            // [H?] an HDC (ACSI) read with nothing connected.
            Decode::Device(Device::Dma) => StopReason::NoFact,
            Decode::Device(Device::Acia) => {
                // Internals p.62: control/status at $FFFC00 and $FFFC04, data at $FFFC02 and $FFFC06.
                let port = ((addr - 0xFF_FC00) / 4) as usize;
                let rs = addr & 2 != 0;
                let now = self.now;
                let v = if write {
                    self.acias.ports[port].write(rs, value as u8, now);
                    value
                } else {
                    self.acias.ports[port].read(rs, now) as u32
                };
                self.acia_dirty = true;
                self.update_acia_irq(now);
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::Mmu) => {
                let v = if write {
                    self.mmu.write_config(value as u8);
                    value
                } else {
                    self.mmu.read_config() as u32
                };
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::SteSound) => {
                let word = size == Size::Word;
                self.run_dma(self.now);
                let v = self.ste.sound(addr, word, write.then_some(value), self.now);
                if write {
                    let mut events = Vec::new();
                    self.ste.dma.prefetch(self.now, &mut events);
                    self.deliver_sound_events(events);
                    self.update_gpip7();
                }
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::SteJoy) => {
                let word = size == Size::Word;
                // [O] P31: some addresses of the area bus-error.
                let Some(v) = self.ste.joy(addr, word, write.then_some(value)) else {
                    return Err(BusFault);
                };
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::Blitter) => {
                let word = size == Size::Word;
                let off = (addr - 0xFF_8A00) as usize;
                let v = if write {
                    if self.ste.blitter.write(off, word, value as u16) {
                        self.start_blit();
                    }
                    value
                } else {
                    u32::from(self.ste.blitter.read(off, word))
                };
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Device(Device::Rtc) => {
                let word = size == Size::Word;
                let v =
                    self.ste
                        .rtc
                        .access(addr, word, write.then_some(value), self.now, self.cpu_hz);
                self.log_io(addr, size, write, v);
                return Ok(v);
            }
            Decode::Open => {
                self.log_io(addr, size, write, if write { value } else { ff });
                return Ok(ff);
            }
            Decode::NoFact => StopReason::NoFact,
        };
        if self.stop.is_none() {
            // The stopping access is logged only when it is a write: a read's value would be invented.
            if write {
                self.log_io(addr, size, write, value);
            }
            self.stop = Some(IoStop {
                reason,
                addr,
                size,
                write,
                value,
                fc,
                at_cycle: self.now,
            });
        }
        Ok(ff)
    }

    /// A byte of the cartridge window: the image, then [H?] `$FF` past its end or with no cartridge (an open bus).
    fn cartridge_byte(&self, i: usize) -> u8 {
        self.cartridge
            .as_ref()
            .and_then(|c| c.get(i))
            .copied()
            .unwrap_or(0xFF)
    }

    fn byte(&self, region: &Region) -> u8 {
        match *region {
            Region::Ram(i) => self.ram[i],
            Region::Rom(i) => self.rom[i],
            Region::Cartridge(i) => self.cartridge_byte(i),
            _ => 0xFF,
        }
    }

    fn user_refused(addr: u32, fc: FunctionCode) -> bool {
        let addr = addr & 0xFF_FFFF;
        !fc.is_supervisor() && !(SUPERVISOR_ONLY_BELOW..IO_BASE).contains(&addr)
    }
}

/// The Blitter's view of memory: RAM, ROM and the cartridge are read, RAM is written, ROM and the cartridge ignore a write
/// ([H?] as for the CPU), the I/O area and nonexistent memory stop the machine.
struct BlitPort<'a>(&'a mut StBus);

impl blitter::BlitBus for BlitPort<'_> {
    fn read_word(&mut self, addr: u32) -> u16 {
        let addr = addr & 0xFF_FFFE;
        let (hi, lo) = (self.0.region(addr), self.0.region(addr + 1));
        if matches!(hi, Region::Io | Region::None) {
            self.0.blitter_stop(addr, false, 0);
            return 0;
        }
        u16::from_be_bytes([self.0.byte(&hi), self.0.byte(&lo)])
    }

    fn write_word(&mut self, addr: u32, value: u16) {
        let addr = addr & 0xFF_FFFE;
        match self.0.region(addr) {
            Region::Ram(_) if self.0.stop.is_some() => {}
            Region::Ram(i) => {
                let [a, b] = value.to_be_bytes();
                self.0.ram[i] = a;
                if let Some(slot) = self.0.ram.get_mut(i + 1) {
                    *slot = b;
                }
            }
            Region::Rom(_) | Region::Cartridge(_) | Region::UnfittedRam => {}
            Region::Io | Region::None => self.0.blitter_stop(addr, true, value),
        }
    }
}

impl M68kBus for StBus {
    fn read(&mut self, addr: u32, size: Size, fc: FunctionCode) -> Result<u32, BusFault> {
        let result = self.read_access(addr, size, fc);
        // Instruction fetches (function codes 2 and 6) are not data accesses: a watch on code does not trip on running it.
        #[cfg(feature = "debug")]
        if fc.0 & 3 != 2 {
            write_log::reads::note(addr, size.bytes(), 0xFF_FFFF);
        }
        #[cfg(feature = "debug")]
        if !self.watch.is_empty()
            && fc.0 & 3 != 2
            && let Ok(v) = result
        {
            self.watch_check(addr, size, false, v, fc);
        }
        result
    }

    /// In program space, but data all the same: a watch sees it.
    #[cfg(feature = "debug")]
    fn read_program_operand(
        &mut self,
        addr: u32,
        size: Size,
        fc: FunctionCode,
    ) -> Result<u32, BusFault> {
        write_log::reads::note(addr, size.bytes(), 0xFF_FFFF);
        let result = self.read(addr, size, fc);
        if !self.watch.is_empty()
            && let Ok(v) = result
        {
            self.watch_check(addr, size, false, v, fc);
        }
        result
    }

    fn write(
        &mut self,
        addr: u32,
        size: Size,
        value: u32,
        fc: FunctionCode,
    ) -> Result<(), BusFault> {
        let result = self.write_access(addr, size, value, fc);
        #[cfg(feature = "debug")]
        if !self.watch.is_empty() && result.is_ok() {
            self.watch_check(addr, size, true, value, fc);
        }
        result
    }

    fn sync(&mut self, internal_clocks: u32) {
        if self.accurate {
            self.pass(internal_clocks);
        }
    }

    /// HBL and VBL are autovectored (VPA); the MFP puts its vector on the bus, and with nothing to give the cycle
    /// ends as spurious.
    fn iack(&mut self, level: u8) -> IackResponse {
        self.acked = true;
        if self.accurate {
            let wait = self.iack_wait_clocks();
            self.pass(wait);
            self.run_events(self.now);
            // The acknowledge is one of the CPU's bus cycles for a Blitter sharing the bus ([O] P34: 11 numbers outside
            // Hatari's 30 runs with it, 17 without).
            self.blit_tick(1);
        }
        self.iack_cycle(level)
    }

    /// The RESET instruction: [D] the MFP's RESET input (MC68901 §2.2.3). Other devices keep their state until a
    /// source says the line reaches them.
    fn reset_devices(&mut self) {
        self.catch_up_mfp(self.now);
        self.mfp.reset();
        self.mfp_dirty = true;
    }
}

impl StBus {
    /// Sets the memory watchpoints.
    pub fn set_watch(&mut self, list: crate::watch::WatchList) {
        self.watch = list;
    }

    /// A watched access ended: the machine stops with it as its report (the first stop stays).
    #[cfg(feature = "debug")]
    fn watch_check(&mut self, addr: u32, size: Size, write: bool, value: u32, fc: FunctionCode) {
        let bytes = if size == Size::Word { 2 } else { 1 };
        if self.stop.is_none() && self.watch.hit(addr, bytes, write).is_some() {
            self.stop = Some(IoStop {
                reason: StopReason::Watch,
                addr: addr & 0xFF_FFFF,
                size,
                write,
                value,
                fc,
                at_cycle: self.now,
            });
        }
    }

    /// A cycle that ends in a bus error lasts `BUS_ERROR_EXTRA` clocks longer.
    fn fault_extra<T>(result: &Result<T, BusFault>) -> u32 {
        if result.is_err() {
            crate::waits::BUS_ERROR_EXTRA
        } else {
            0
        }
    }

    fn read_access(&mut self, addr: u32, size: Size, fc: FunctionCode) -> Result<u32, BusFault> {
        if !self.accurate {
            return self.read_cycle(addr, size, fc);
        }
        let wait = self.wait_clocks(addr, size, false);
        let start = self.begin_cycle(wait, false);
        let result = self.read_cycle(addr, size, fc);
        self.end_cycle(start, Self::fault_extra(&result));
        result
    }

    fn write_access(
        &mut self,
        addr: u32,
        size: Size,
        value: u32,
        fc: FunctionCode,
    ) -> Result<(), BusFault> {
        #[cfg(feature = "debug")]
        self.log_write(addr, value);
        if !self.accurate {
            return self.write_cycle(addr, size, value, fc);
        }
        let wait = self.wait_clocks(addr, size, true);
        let start = self.begin_cycle(wait, true);
        let result = self.write_cycle(addr, size, value, fc);
        self.end_cycle(start, Self::fault_extra(&result));
        result
    }

    fn read_cycle(&mut self, addr: u32, size: Size, fc: FunctionCode) -> Result<u32, BusFault> {
        if Self::user_refused(addr, fc) {
            return Err(BusFault);
        }
        let region = self.region(addr);
        Ok(match region {
            Region::None => return Err(BusFault),
            Region::Io => self.io(addr & 0xFF_FFFF, size, false, 0, fc)?,
            _ => match size {
                Size::Byte => self.byte(&region) as u32,
                Size::Word => {
                    let lo = self.region(addr.wrapping_add(1));
                    u16::from_be_bytes([self.byte(&region), self.byte(&lo)]) as u32
                }
                Size::Long => unreachable!("the 68000 has a 16-bit bus"),
            },
        })
    }

    fn write_cycle(
        &mut self,
        addr: u32,
        size: Size,
        value: u32,
        fc: FunctionCode,
    ) -> Result<(), BusFault> {
        if Self::user_refused(addr, fc) {
            return Err(BusFault);
        }
        match self.region(addr) {
            Region::None => return Err(BusFault),
            Region::Io => {
                self.io(addr & 0xFF_FFFF, size, true, value, fc)?;
            }
            // Nor RAM (see `io`).
            Region::Ram(_) if self.stop.is_some() => {}
            Region::Ram(i) => match size {
                Size::Byte => self.ram[i] = value as u8,
                Size::Word => {
                    self.ram[i] = (value >> 8) as u8;
                    if let Some(b) = self.ram.get_mut(i + 1) {
                        *b = value as u8;
                    }
                }
                Size::Long => unreachable!("the 68000 has a 16-bit bus"),
            },
            // [H] *Internals* p.96: "a write access to these addresses creates a bus error. The GLUE takes care of
            // this."
            Region::Cartridge(_) => return Err(BusFault),
            Region::Rom(_) | Region::UnfittedRam => {}
        }
        Ok(())
    }

    fn iack_cycle(&mut self, level: u8) -> IackResponse {
        match level {
            MFP_LEVEL => {
                self.catch_up_mfp(self.now);
                match self.mfp.iack() {
                    Some(v) => IackResponse::Vector(v),
                    None => IackResponse::Spurious,
                }
            }
            VBL_LEVEL => {
                self.vbl_pending = false;
                IackResponse::Autovector
            }
            HBL_LEVEL => {
                self.hbl_pending = false;
                IackResponse::Autovector
            }
            _ => IackResponse::Spurious,
        }
    }
}

/// The GPIP lines' levels from the outside world (`docs/hardware-facts.md`, "Timing and interrupts"): I7 mono detect
/// ([H] Internals p.61, low = mono), I5 FDC/HDC idle high and I0 Centronics BUSY high ([O] the `$A1` Hatari reads
/// with a colour monitor); I1-I4 and I6 low ([O] same read).
fn gpip_inputs(monitor: Monitor) -> [(u8, bool); 8] {
    [
        (0, true),
        (1, false),
        (2, false),
        (3, false),
        (4, false),
        (5, true),
        (6, false),
        (7, monitor == Monitor::Colour),
    ]
}
