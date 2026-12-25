//! NEC uPD72065 floppy disk controller (a CMOS uPD765A with standby and software reset commands) and its four drives, from the
//! data sheets: DMA and programmed transfers, multi-track and multi-sector runs, terminal count, write, format, read ID, seeks.
//!
//! Time is in microseconds. A 2HD disk turns 360 times a minute and gives a byte every 16 us. A sector is found where the disk's
//! rotation brings it. The gaps are those of the ordinary eight-sector format, scaled to what a track holds.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use x68k_floppy::{Floppy, Sector};

pub const UNITS: usize = 4;
/// Microseconds a byte and a turn take.
const BYTE_US: u32 = 16;
const TURN_US: u32 = 166_667;
/// Index hole to the first ID field, ID field to the data field, and the two CRC bytes, in bytes.
const GAP_INDEX: u32 = 146;
const ID_TO_DATA: u32 = 60;
const CRC: u32 = 2;

const ST0_ABNORMAL: u8 = 0x40;
const ST0_SEEK_END: u8 = 0x20;
const ST0_NOT_READY: u8 = 0x08;
const ST1_END_OF_CYLINDER: u8 = 0x80;
const ST1_DATA_ERROR: u8 = 0x20;
const ST1_OVERRUN: u8 = 0x10;
const ST1_NO_DATA: u8 = 0x04;
const ST1_NOT_WRITABLE: u8 = 0x02;
const ST1_MISSING_MARK: u8 = 0x01;
const ST2_CONTROL_MARK: u8 = 0x40;
const ST2_DATA_ERROR: u8 = 0x20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Read { deleted: bool },
    ReadTrack,
    Write { deleted: bool },
    Format,
    ReadId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Stage {
    /// The disk turns towards the sector (its place in the track), or towards the point where the search gives up.
    Search(Option<u8>),
    /// Bytes go over, one every `BYTE_US`.
    Data,
    /// The CRC passes and the sector is judged.
    Tail,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Run {
    kind: Kind,
    stage: Stage,
    mt: bool,
    skip: bool,
    unit: u8,
    head: u8,
    c: u8,
    h: u8,
    r: u8,
    n: u8,
    eot: u8,
    st1: u8,
    st2: u8,
    index: u8,
    buffer: Vec<u8>,
    pos: usize,
    /// Terminal count has come: the run ends after this sector.
    tc: bool,
    fill: u8,
    timer: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
enum Phase {
    #[default]
    Idle,
    Command(Vec<u8>),
    Execute(Box<Run>),
    Result(Vec<u8>),
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Drive {
    cylinder: u8,
    pcn: u8,
    /// Where a seek goes and the time to its next step.
    target: Option<(u8, u32)>,
    recalibrate: bool,
    /// ST0 of a finished seek, until Sense Interrupt Status takes it.
    done: Option<u8>,
    ready: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Fdc {
    disks: [Option<Floppy>; UNITS],
    dirty: [bool; UNITS],
    drives: [Drive; UNITS],
    phase: Phase,
    /// Microseconds since the index hole.
    angle: u32,
    srt: u8,
    hut: u8,
    hlt: u8,
    /// The drive whose head is loaded and the time it stays so after a command.
    loaded: Option<(u8, u32)>,
    dma: bool,
    drq: bool,
    int: bool,
}

/// Parameter bytes after the command byte; `None` for a code the chip does not know.
fn parameters(cmd: u8) -> Option<usize> {
    Some(match cmd {
        0x34..=0x36 => 0,
        _ => match cmd & 0x1F {
            0x02 | 0x05 | 0x06 | 0x09 | 0x0C => 8,
            0x03 | 0x0F => 2,
            0x04 | 0x07 | 0x0A => 1,
            0x08 => 0,
            0x0D => 5,
            _ => return None,
        },
    })
}

impl Fdc {
    #[must_use]
    pub fn new() -> Self {
        Self {
            dma: true,
            ..Self::default()
        }
    }

    /// The RESET pin: the command in progress is dropped, the drives keep their heads.
    pub fn reset(&mut self) {
        self.phase = Phase::Idle;
        self.drq = false;
        self.int = false;
        for d in &mut self.drives {
            d.target = None;
            d.done = None;
        }
    }

    /// A command that was using the drive ends as the ready line falls.
    fn disk_gone(&mut self, unit: usize) {
        match std::mem::take(&mut self.phase) {
            Phase::Execute(run) if usize::from(run.unit) == unit => {
                self.finish(*run, ST0_ABNORMAL | ST0_NOT_READY)
            }
            other => self.phase = other,
        }
    }

    /// Whether a deserialized controller is in a state it can reach.
    #[must_use]
    pub fn valid(&self) -> bool {
        let phase = match &self.phase {
            Phase::Idle => true,
            Phase::Command(bytes) => bytes
                .first()
                .is_some_and(|c| parameters(*c).is_some_and(|n| bytes.len() <= n)),
            Phase::Result(bytes) => (1..=7).contains(&bytes.len()),
            Phase::Execute(run) => {
                run.unit < UNITS as u8
                    && run.head < 2
                    && run.timer < 4 * TURN_US
                    && run.buffer.len() <= 0x1_0000
            }
        };
        phase
            && self.angle < TURN_US
            && self.srt < 16
            && self
                .drives
                .iter()
                .all(|d| usize::from(d.cylinder) <= x68k_floppy::MAX_CYLINDERS)
            && self.disks.iter().flatten().all(Floppy::valid)
    }

    pub fn insert(&mut self, unit: usize, disk: Floppy) {
        self.disk_gone(unit);
        self.disks[unit] = Some(disk);
        self.dirty[unit] = false;
    }

    pub fn eject(&mut self, unit: usize) -> Option<Floppy> {
        self.disk_gone(unit);
        self.dirty[unit] = false;
        self.disks[unit].take()
    }

    #[must_use]
    pub fn disk(&self, unit: usize) -> Option<&Floppy> {
        self.disks[unit].as_ref()
    }

    pub fn disk_mut(&mut self, unit: usize) -> Option<&mut Floppy> {
        self.disks[unit].as_mut()
    }

    /// The program wrote to the disk since it was inserted or last marked saved.
    #[must_use]
    pub fn dirty(&self, unit: usize) -> bool {
        self.dirty[unit]
    }

    pub fn mark_saved(&mut self, unit: usize) {
        self.dirty[unit] = false;
    }

    /// The drive's ready line: a disk is in and turns.
    pub fn set_ready(&mut self, unit: usize, ready: bool) {
        self.drives[unit].ready = ready;
    }

    #[must_use]
    pub fn cylinder(&self, unit: usize) -> u8 {
        self.drives[unit].cylinder
    }

    #[must_use]
    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Idle => "idle",
            Phase::Command(_) => "command",
            Phase::Execute(_) => "execution",
            Phase::Result(_) => "result",
        }
    }

    /// The INT output.
    #[must_use]
    pub fn irq(&self) -> bool {
        self.int
    }

    /// The DRQ output: a byte waits to be moved.
    #[must_use]
    pub fn drq(&self) -> bool {
        self.drq && self.dma
    }

    /// The main status register.
    #[must_use]
    pub fn status(&self) -> u8 {
        let seeking = (0..UNITS)
            .filter(|&u| self.drives[u].target.is_some() || self.drives[u].done.is_some())
            .fold(0, |v, u| v | 1 << u);
        seeking
            | match &self.phase {
                Phase::Idle => 0x80,
                Phase::Command(_) => 0x90,
                Phase::Result(_) => 0xD0,
                Phase::Execute(_) if self.dma => 0x10,
                Phase::Execute(run) => {
                    let reads = matches!(run.kind, Kind::Read { .. } | Kind::ReadTrack);
                    0x30 | if self.drq { 0x80 } else { 0 } | if reads { 0x40 } else { 0 }
                }
            }
    }

    /// The data register: result bytes, or data in a programmed transfer.
    pub fn read_data(&mut self) -> u8 {
        match &mut self.phase {
            Phase::Result(bytes) => {
                self.int = false;
                let v = bytes.remove(0);
                if bytes.is_empty() {
                    self.phase = Phase::Idle;
                }
                v
            }
            Phase::Execute(_) if !self.dma => self.take_byte(),
            _ => 0xFF,
        }
    }

    pub fn write_data(&mut self, v: u8) {
        match &mut self.phase {
            Phase::Idle => {
                if parameters(v) == Some(0) {
                    self.execute(&[v]);
                } else if parameters(v).is_some() {
                    self.phase = Phase::Command(vec![v]);
                } else {
                    self.phase = Phase::Result(vec![0x80]);
                }
            }
            Phase::Command(bytes) => {
                bytes.push(v);
                if Some(bytes.len() - 1) == parameters(bytes[0]) {
                    let bytes = std::mem::take(bytes);
                    self.phase = Phase::Idle;
                    self.execute(&bytes);
                }
            }
            Phase::Execute(_) if !self.dma => self.give_byte(v),
            _ => {}
        }
    }

    /// A DMA read cycle (DACK and RD).
    pub fn dma_read(&mut self) -> u8 {
        if self.dma { self.take_byte() } else { 0xFF }
    }

    /// A DMA write cycle.
    pub fn dma_write(&mut self, v: u8) {
        if self.dma {
            self.give_byte(v);
        }
    }

    /// The terminal count pin.
    pub fn terminal_count(&mut self) {
        if let Phase::Execute(run) = &mut self.phase {
            run.tc = true;
        }
    }

    fn take_byte(&mut self) -> u8 {
        self.drq = false;
        let Phase::Execute(run) = &self.phase else {
            return 0xFF;
        };
        run.pos
            .checked_sub(1)
            .and_then(|p| run.buffer.get(p))
            .copied()
            .unwrap_or(0xFF)
    }

    fn give_byte(&mut self, v: u8) {
        if let (true, Phase::Execute(run)) = (self.drq, &mut self.phase) {
            if let Some(b) = run.pos.checked_sub(1).and_then(|p| run.buffer.get_mut(p)) {
                *b = v;
            }
            self.drq = false;
        }
    }

    fn execute(&mut self, cmd: &[u8]) {
        let unit = cmd.get(1).copied().unwrap_or(0) & 3;
        let head = cmd.get(1).copied().unwrap_or(0) >> 2 & 1;
        let u = usize::from(unit);
        if (0x34..=0x36).contains(&cmd[0]) {
            if cmd[0] == 0x36 {
                self.reset();
            }
            return;
        }
        match cmd[0] & 0x1F {
            0x03 => {
                self.srt = cmd[1] >> 4;
                self.hut = cmd[1] & 15;
                self.hlt = cmd[2] >> 1;
                self.dma = cmd[2] & 1 == 0;
            }
            0x04 => {
                let d = &self.drives[u];
                let protect = self.disks[u].as_ref().is_some_and(|f| f.write_protected);
                let st3 = unit
                    | head << 2
                    | 0x08
                    | if d.cylinder == 0 { 0x10 } else { 0 }
                    | if d.ready { 0x20 } else { 0 }
                    | if protect { 0x40 } else { 0 };
                self.phase = Phase::Result(vec![st3]);
            }
            0x07 | 0x0F => {
                let recalibrate = cmd[0] & 0x1F == 7;
                let target = if recalibrate { 0 } else { cmd[2] };
                let step = self.step_us();
                let d = &mut self.drives[u];
                d.recalibrate = recalibrate;
                d.done = None;
                if d.ready {
                    d.target = Some((target, step));
                } else {
                    d.done = Some(ST0_ABNORMAL | ST0_SEEK_END | ST0_NOT_READY | unit);
                    self.int = true;
                }
            }
            0x08 => {
                let found = (0..UNITS).find_map(|u| {
                    self.drives[u]
                        .done
                        .take()
                        .map(|st0| (st0, self.drives[u].pcn))
                });
                self.int = self.drives.iter().any(|d| d.done.is_some());
                self.phase = Phase::Result(found.map_or(vec![0x80], |(st0, pcn)| vec![st0, pcn]));
            }
            code => {
                let kind = match code {
                    0x02 => Kind::ReadTrack,
                    0x05 => Kind::Write { deleted: false },
                    0x09 => Kind::Write { deleted: true },
                    0x0A => Kind::ReadId,
                    0x0C => Kind::Read { deleted: true },
                    0x0D => Kind::Format,
                    _ => Kind::Read { deleted: false },
                };
                let p = |i: usize| cmd.get(i).copied().unwrap_or(0);
                let mut run = Run {
                    kind,
                    stage: Stage::Search(None),
                    mt: cmd[0] & 0x80 != 0,
                    skip: cmd[0] & 0x20 != 0,
                    unit,
                    head,
                    c: p(2),
                    h: p(3),
                    r: p(4),
                    n: p(5),
                    eot: p(6),
                    st1: 0,
                    st2: 0,
                    index: 0,
                    buffer: Vec::new(),
                    pos: 0,
                    tc: false,
                    fill: p(5),
                    timer: 0,
                };
                let protect = self.disks[u].as_ref().is_some_and(|f| f.write_protected);
                if !self.drives[u].ready {
                    self.finish(run, ST0_ABNORMAL | ST0_NOT_READY);
                    return;
                }
                if protect && matches!(kind, Kind::Write { .. } | Kind::Format) {
                    run.st1 = ST1_NOT_WRITABLE;
                    self.finish(run, ST0_ABNORMAL);
                    return;
                }
                if kind == Kind::Format {
                    // N, SC, GPL, D: four ID bytes a sector come over the data path, from one index hole to the next
                    run.n = p(2);
                    run.eot = p(3);
                    run.buffer = vec![0; 4 * usize::from(run.eot)];
                    run.timer = TURN_US - self.angle;
                    run.stage = Stage::Search(Some(0));
                } else {
                    // HLT counts 2 ms steps and only when the head was up
                    let settle = if self.loaded.is_some_and(|l| l.0 == unit) {
                        0
                    } else {
                        u32::from(self.hlt) * 2000
                    };
                    self.search(&mut run, settle);
                }
                self.phase = Phase::Execute(Box::new(run));
            }
        }
    }

    fn step_us(&self) -> u32 {
        (16 - u32::from(self.srt)) * 1000
    }

    fn sectors(&self, run: &Run) -> &[Sector] {
        let u = usize::from(run.unit);
        self.disks[u].as_ref().map_or(&[], |f| {
            f.track(usize::from(self.drives[u].cylinder), usize::from(run.head))
        })
    }

    /// Microseconds from the index hole to the ID field of sector `index`.
    fn id_at(sectors: &[Sector], index: usize) -> u32 {
        let track = TURN_US / BYTE_US;
        let used: u32 = sectors
            .iter()
            .map(|s| s.data.len() as u32 + ID_TO_DATA + CRC)
            .sum();
        let gap = track.saturating_sub(GAP_INDEX + used) / (sectors.len() as u32 + 1);
        let before: u32 = sectors[..index]
            .iter()
            .map(|s| s.data.len() as u32 + ID_TO_DATA + CRC + gap)
            .sum();
        (GAP_INDEX + before) * BYTE_US % TURN_US
    }

    /// Looks for the run's sector from the head's place `delay` microseconds from now on.
    fn search(&self, run: &mut Run, delay: u32) {
        let sectors = self.sectors(run);
        let from = (self.angle + delay) % TURN_US;
        let wait = |index: usize| delay + (Self::id_at(sectors, index) + TURN_US - from) % TURN_US;
        let found = match run.kind {
            Kind::ReadId => (0..sectors.len()).min_by_key(|&i| wait(i)),
            Kind::ReadTrack => {
                (usize::from(run.index) < sectors.len()).then_some(usize::from(run.index))
            }
            _ => sectors
                .iter()
                .position(|s| (s.c, s.h, s.r, s.n) == (run.c, run.h, run.r, run.n)),
        };
        run.stage = Stage::Search(found.map(|i| i as u8));
        run.timer = match found {
            Some(i) => wait(i) + ID_TO_DATA * BYTE_US,
            // the index hole passes twice before the chip gives up
            None => delay + (TURN_US - from) + TURN_US,
        }
        .max(1);
    }

    /// Microseconds to the next thing the controller does by itself.
    #[must_use]
    pub fn next_event(&self) -> Option<u32> {
        let run = match &self.phase {
            Phase::Execute(run) => Some(run.timer),
            _ => None,
        };
        self.drives
            .iter()
            .filter_map(|d| d.target.map(|t| t.1))
            .chain(run)
            .min()
    }

    pub fn tick(&mut self, mut us: u32) {
        while us > 0 {
            let step = self.next_event().unwrap_or(us).clamp(1, us);
            us -= step;
            self.angle = (self.angle + step) % TURN_US;
            if let (Some(l), false) = (&mut self.loaded, matches!(self.phase, Phase::Execute(_))) {
                l.1 = l.1.saturating_sub(step);
                if l.1 == 0 {
                    self.loaded = None;
                }
            }
            for u in 0..UNITS {
                self.tick_seek(u, step);
            }
            if let Phase::Execute(run) = &mut self.phase {
                run.timer = run.timer.saturating_sub(step);
                if run.timer == 0 {
                    let Phase::Execute(run) = std::mem::take(&mut self.phase) else {
                        continue;
                    };
                    self.advance(*run);
                }
            }
        }
    }

    fn tick_seek(&mut self, u: usize, step: u32) {
        let step_us = self.step_us();
        let d = &mut self.drives[u];
        let Some((target, left)) = &mut d.target else {
            return;
        };
        *left = left.saturating_sub(step);
        if *left > 0 {
            return;
        }
        *left = step_us;
        let target = *target;
        if d.recalibrate {
            d.cylinder = d.cylinder.saturating_sub(1);
            d.pcn = d.cylinder;
        } else if d.pcn != target {
            let up = d.pcn < target;
            d.pcn = if up { d.pcn + 1 } else { d.pcn - 1 };
            d.cylinder = if up {
                (d.cylinder + 1).min(x68k_floppy::MAX_CYLINDERS as u8)
            } else {
                d.cylinder.saturating_sub(1)
            };
        }
        if d.pcn == target {
            d.target = None;
            d.done = Some(ST0_SEEK_END | u as u8);
            self.int = true;
        }
    }

    /// The run's timer has gone off.
    fn advance(&mut self, mut run: Run) {
        match run.stage {
            Stage::Search(None) => {
                run.st1 |= if self.sectors(&run).is_empty() {
                    ST1_MISSING_MARK
                } else {
                    ST1_NO_DATA
                };
                self.finish(run, ST0_ABNORMAL);
                return;
            }
            Stage::Search(Some(i)) => {
                run.index = i;
                run.pos = 0;
                run.stage = Stage::Data;
                let sector = self.sectors(&run).get(usize::from(i)).cloned();
                let sector = match (sector, run.kind) {
                    (Some(s), _) => s,
                    (None, Kind::Format) => Sector::default(),
                    (None, _) => {
                        // a seek has moved the head away during the search
                        run.st1 |= ST1_NO_DATA;
                        self.finish(run, ST0_ABNORMAL);
                        return;
                    }
                };
                match run.kind {
                    Kind::ReadId => {
                        let s = sector;
                        (run.c, run.h, run.r, run.n) = (s.c, s.h, s.r, s.n);
                        self.finish(run, 0);
                        return;
                    }
                    Kind::Format => {}
                    Kind::Write { .. } => run.buffer = vec![0; sector.data.len()],
                    Kind::Read { .. } | Kind::ReadTrack => {
                        let Sector {
                            data, bad, deleted, ..
                        } = sector;
                        let wrong_mark =
                            matches!(run.kind, Kind::Read { deleted: d } if d != deleted);
                        if wrong_mark && run.skip {
                            run.buffer = data;
                            run.timer = run.buffer.len() as u32 * BYTE_US;
                            run.stage = Stage::Tail;
                            self.phase = Phase::Execute(Box::new(run));
                            return;
                        }
                        if wrong_mark {
                            run.st2 |= ST2_CONTROL_MARK;
                        }
                        if bad {
                            run.st1 |= ST1_DATA_ERROR;
                            run.st2 |= ST2_DATA_ERROR;
                        }
                        run.buffer = data;
                    }
                }
                self.offer(&mut run);
            }
            Stage::Data => {
                if self.drq && !run.tc {
                    // the byte before was not moved in time
                    run.st1 |= ST1_OVERRUN;
                    self.drq = false;
                    self.finish(run, ST0_ABNORMAL);
                    return;
                }
                self.drq = false;
                if run.pos < run.buffer.len() {
                    self.offer(&mut run);
                } else {
                    run.stage = Stage::Tail;
                    run.timer = match run.kind {
                        Kind::Format => TURN_US - self.angle,
                        _ => CRC * BYTE_US,
                    };
                }
            }
            Stage::Tail => {
                self.end_of_sector(run);
                return;
            }
        }
        self.phase = Phase::Execute(Box::new(run));
    }

    /// Puts the next byte on offer, or asks for it; none after the terminal count.
    fn offer(&mut self, run: &mut Run) {
        run.pos += 1;
        run.timer = BYTE_US;
        self.drq = !run.tc;
    }

    fn end_of_sector(&mut self, mut run: Run) {
        let u = usize::from(run.unit);
        let cylinder = usize::from(self.drives[u].cylinder);
        let index = usize::from(run.index);
        match run.kind {
            Kind::Write { deleted } => {
                if let Some(s) = self.disks[u]
                    .as_mut()
                    .and_then(|f| f.track_mut(cylinder, usize::from(run.head)))
                    .and_then(|t| t.get_mut(index))
                    .filter(|s| s.data.len() == run.buffer.len())
                {
                    s.data.copy_from_slice(&run.buffer);
                    s.deleted = deleted;
                    s.bad = false;
                    self.dirty[u] = true;
                }
            }
            Kind::Format => {
                let ids = run.buffer.as_chunks::<4>().0.iter().map(|id| Sector {
                    c: id[0],
                    h: id[1],
                    r: id[2],
                    n: id[3],
                    deleted: false,
                    bad: false,
                    data: vec![run.fill; 128 << run.n.min(7)],
                });
                // the index hole ends the track: sectors past it are not laid down
                let fits = (TURN_US / BYTE_US) as usize / (128 << run.n.min(7));
                let ids: Vec<Sector> = ids.take(fits).collect();
                if let Some(t) = self.disks[u]
                    .as_mut()
                    .and_then(|f| f.track_mut(cylinder, usize::from(run.head)))
                {
                    *t = ids;
                    self.dirty[u] = true;
                }
                self.finish(run, 0);
                return;
            }
            _ => {}
        }
        let failed = run.st1 & ST1_DATA_ERROR != 0 && run.kind != Kind::ReadTrack;
        let stop = run.tc || failed || run.st2 & ST2_CONTROL_MARK != 0;
        let last = run.r == run.eot;
        let ended = last && !(run.mt && run.head == 0);
        if !failed {
            // the ID the next sector would have (data sheet, "C, H, R, N at the end of a command")
            if last {
                run.r = 1;
                if run.mt {
                    run.h ^= 1;
                    if run.head == 1 {
                        run.c = run.c.wrapping_add(1);
                    }
                } else {
                    run.c = run.c.wrapping_add(1);
                }
            } else {
                run.r = run.r.wrapping_add(1);
            }
        }
        if stop {
            self.finish(run, if failed { ST0_ABNORMAL } else { 0 });
        } else if ended {
            run.st1 |= ST1_END_OF_CYLINDER;
            self.finish(run, ST0_ABNORMAL);
        } else {
            if last {
                run.head = 1;
            }
            run.index += 1;
            self.search(&mut run, 0);
            self.phase = Phase::Execute(Box::new(run));
        }
    }

    fn finish(&mut self, run: Run, st0: u8) {
        // HUT counts 16 ms steps, 0 being the longest time
        let hut = if self.hut == 0 {
            16
        } else {
            u32::from(self.hut)
        };
        self.loaded = Some((run.unit, hut * 16_000));
        self.drq = false;
        self.int = true;
        self.phase = Phase::Result(vec![
            st0 | run.head << 2 | run.unit,
            run.st1,
            run.st2,
            run.c,
            run.h,
            run.r,
            run.n,
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk() -> Floppy {
        let bytes: Vec<u8> = (0..1_261_568usize)
            .map(|i| (i / 1024 % 251) as u8)
            .collect();
        Floppy::parse(Some("a.xdf"), &bytes).unwrap()
    }

    fn fdc() -> Fdc {
        let mut f = Fdc::new();
        f.insert(0, disk());
        f.set_ready(0, true);
        f
    }

    fn send(f: &mut Fdc, bytes: &[u8]) {
        for b in bytes {
            assert_eq!(f.status() & 0xC0, 0x80);
            f.write_data(*b);
        }
    }

    fn result(f: &mut Fdc) -> Vec<u8> {
        let mut v = Vec::new();
        while f.status() & 0x40 != 0 {
            v.push(f.read_data());
        }
        v
    }

    /// Reads with DMA until `count` bytes are over, then terminal count.
    fn read(f: &mut Fdc, cmd: &[u8], count: usize) -> Vec<u8> {
        send(f, cmd);
        let mut v = Vec::new();
        for _ in 0..4_000_000 {
            f.tick(1);
            if f.irq() {
                break;
            }
            if f.drq() {
                v.push(f.dma_read());
                if v.len() == count {
                    f.terminal_count();
                }
            }
        }
        assert!(f.irq());
        v
    }

    #[test]
    fn a_read_ends_with_the_next_sector_in_the_result() {
        let mut f = fdc();
        let v = read(&mut f, &[0x46, 0, 0, 0, 3, 3, 8, 0x35, 0xFF], 1024);
        assert!(v.len() == 1024 && v.iter().all(|&b| b == 2));
        assert_eq!(result(&mut f), [0, 0, 0, 0, 0, 4, 3]);
        assert!(!f.irq());
    }

    #[test]
    fn multi_track_goes_on_to_the_second_head() {
        let mut f = fdc();
        let v = read(&mut f, &[0xC6, 0, 0, 0, 8, 3, 8, 0x35, 0xFF], 2048);
        assert_eq!((v[0], v[1024]), (7, 8));
        assert_eq!(result(&mut f), [4, 0, 0, 0, 1, 2, 3]);
    }

    #[test]
    fn without_terminal_count_the_cylinder_ends() {
        let mut f = fdc();
        let v = read(&mut f, &[0x46, 0, 0, 0, 7, 3, 8, 0x35, 0xFF], usize::MAX);
        assert_eq!(v.len(), 2048);
        assert_eq!(result(&mut f)[..2], [0x40, 0x80]);
    }

    #[test]
    fn a_byte_not_taken_is_an_overrun() {
        let mut f = fdc();
        send(&mut f, &[0x46, 0, 0, 0, 1, 3, 8, 0x35, 0xFF]);
        f.tick(400_000);
        assert_eq!(result(&mut f)[..2], [0x40, 0x10]);
    }

    #[test]
    fn a_missing_sector_and_an_empty_drive_are_told_apart() {
        let mut f = fdc();
        send(&mut f, &[0x46, 0, 0, 0, 9, 3, 9, 0x35, 0xFF]);
        f.tick(400_000);
        assert_eq!(result(&mut f)[..2], [0x40, 0x04]);
        send(&mut f, &[0x46, 1, 0, 0, 1, 3, 8, 0x35, 0xFF]);
        assert_eq!(result(&mut f)[..2], [0x49, 0]);
    }

    #[test]
    fn a_seek_steps_at_the_specified_rate_and_is_sensed() {
        let mut f = fdc();
        send(&mut f, &[0x03, 0xD0, 0x02]);
        send(&mut f, &[0x0F, 0, 5]);
        assert_eq!(f.status(), 0x81);
        f.tick(14_999);
        assert!(!f.irq());
        f.tick(1);
        assert!(f.irq());
        send(&mut f, &[0x08]);
        assert_eq!(result(&mut f), [0x20, 5]);
        assert!(!f.irq());
        send(&mut f, &[0x08]);
        assert_eq!(result(&mut f), [0x80]);
    }

    #[test]
    fn a_written_sector_reads_back_and_marks_the_disk() {
        let mut f = fdc();
        send(&mut f, &[0x45, 0, 0, 0, 2, 3, 8, 0x35, 0xFF]);
        let mut n = 0;
        while !f.irq() {
            f.tick(1);
            if f.drq() {
                f.dma_write(0xA5);
                n += 1;
                if n == 100 {
                    f.terminal_count();
                }
            }
        }
        assert_eq!(result(&mut f)[..3], [0, 0, 0]);
        assert!(f.dirty(0));
        let s = &f.disk(0).unwrap().track(0, 0)[1].data;
        assert!(s[..100].iter().all(|&b| b == 0xA5) && s[100..].iter().all(|&b| b == 0));
        f.disk_mut(0).unwrap().write_protected = true;
        send(&mut f, &[0x45, 0, 0, 0, 2, 3, 8, 0x35, 0xFF]);
        assert_eq!(result(&mut f)[..2], [0x40, 0x02]);
    }

    #[test]
    fn format_lays_down_the_ids_it_is_given() {
        let mut f = fdc();
        send(&mut f, &[0x4D, 0, 3, 8, 0x74, 0xE5]);
        let ids: Vec<u8> = (1..=8).flat_map(|r| [0, 0, r, 3]).collect();
        let mut i = ids.iter();
        while !f.irq() {
            f.tick(1);
            if f.drq() {
                f.dma_write(*i.next().unwrap());
            }
        }
        assert_eq!(f.disk(0).unwrap().track(0, 0)[7].r, 8);
        assert!(
            f.disk(0).unwrap().track(0, 0)[0]
                .data
                .iter()
                .all(|&b| b == 0xE5)
        );
    }

    #[test]
    fn the_head_load_time_passes_once() {
        let mut f = fdc();
        send(&mut f, &[0x03, 0xDF, 0x10]); // 16 ms to load, 240 ms to unload
        let time = |f: &mut Fdc, r: u8| {
            send(f, &[0x46, 0, 0, 0, r, 3, r, 0x35, 0xFF]);
            let mut n = 0;
            while !f.irq() {
                f.tick(1);
                if f.drq() {
                    f.dma_read();
                    f.terminal_count();
                }
                n += 1;
            }
            result(f);
            n
        };
        f.tick(TURN_US - 1000);
        assert!(
            time(&mut f, 1) > TURN_US,
            "sector 1 passes while the head loads"
        );
        assert!(
            time(&mut f, 2) < 25_000,
            "the next sector is read as it comes"
        );
    }

    #[test]
    fn an_unknown_command_answers_80() {
        let mut f = fdc();
        send(&mut f, &[0x1E]);
        assert_eq!(result(&mut f), [0x80]);
    }
}
