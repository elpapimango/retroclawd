//! The 68000's side of the board: ROM, RAM, the video chips' memories and registers, the interrupt's causes, the
//! controls, the EEPROM and the way to the sound side (facts V1-V6, V30-V39).

use std::collections::BTreeMap;
use std::sync::Arc;

use eeprom_93c46::Eeprom93c46;
use m68k::{BusFault, FunctionCode, IackResponse, Size};
use m68000_irq::BusCycles;
use serde::{Deserialize, Serialize};

use crate::config::{Area, Cabinet, TileMemory};
use crate::sound::Sound;
use crate::video::TILE_MEMORY;
use crate::wait::Traces;
use crate::{CPU_HZ, FRAME};

/// Words of a 64 KB page.
const PAGE: usize = 0x8000;
pub(crate) const SPRITE_REGISTERS: usize = 64;

/// Whether the picture is made of this word.
fn is_drawn(area: Option<Area>, at: usize) -> bool {
    match area {
        Some(Area::Sprites | Area::Tiles(_) | Area::TileRegisters(_) | Area::Palette) => true,
        Some(Area::SpriteRegisters) => at != reg::SOUND,
        _ => false,
    }
}

/// The clocks of a bus cycle: a read of the causes sees them as they stood when its cycle began (V4).
const BUS_CYCLE: u64 = 4;

/// How long the vertical blank flag stands.
const BLANK_FLAG: u64 = 2000 * 16;

/// The sprite chip's registers that do something else, as word indices.
mod reg {
    /// Reading this one of the interrupt's causes takes the vertical blank's away.
    pub const VBLANK_TAKEN: usize = 2;
    pub const SOUND_FLAGS: usize = 0x6C / 2;
    pub const SOUND: usize = 0x6E / 2;
}
/// The EEPROM's port.
mod line {
    pub const SELECT: u8 = 0x02;
    pub const CLOCK: u8 = 0x04;
    pub const DATA: u8 = 0x08;
    /// The coin slots, shut while their bit is 0.
    pub const COINS: [u8; 2] = [0x40, 0x80];
}
/// The EEPROM's output in the second input port.
const EEPROM_OUT: u16 = 0x0800;
/// A coin in the port of its player.
const COIN: u16 = 0x0100;

/// What a game's cabinet adds to the board; not in a state.
#[derive(Clone)]
struct Wiring {
    cabinet: &'static Cabinet,
    pages: [Option<Area>; 256],
    rom: Arc<Vec<u16>>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Bus {
    #[serde(skip)]
    wiring: Option<Wiring>,
    ram: Vec<u16>,
    pub(crate) sprite_ram: Vec<u16>,
    /// The tile chips' memories: 16 K words each, and as many again where the chip does not see them.
    pub(crate) tiles: [Vec<u16>; 3],
    pub(crate) tile_registers: [[u16; 3]; 3],
    palette: Vec<u16>,
    words: [u16; 3],
    pub(crate) sprite_registers: Vec<u16>,
    pub(crate) eeprom: Eeprom93c46,
    /// The coin slots that are shut.
    shut: [bool; 2],
    /// When the vertical blank asked for the interrupt that stands.
    pub(crate) vblank_request: Option<u64>,
    /// When the next vertical blank starts, and up to when the flag of the last one stands.
    pub(crate) vblank_starts: u64,
    pub(crate) flag_ends: u64,
    /// When the picture or the sprites are drawn next, and the instruction's writes that come after it (V4).
    pub(crate) next_drawing: u64,
    late_writes: Vec<(u32, u16, u16)>,
    pub(crate) sound: Sound,
    pub(crate) cycles: BusCycles,
    /// An interrupt was acknowledged in this instruction.
    pub(crate) acknowledged: bool,
    /// A command went to the sound CPU in this instruction.
    pub(crate) sent: bool,
    /// What the 68000 did since this was last taken.
    #[serde(skip)]
    pub(crate) traces: Traces,
    /// The input ports, 1 for a control held, and the DIP switches, 0 for one that is on.
    #[serde(skip)]
    pub(crate) held: [u16; 2],
    #[serde(skip)]
    pub(crate) dips: u16,
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
}

fn words(bytes: &[u8]) -> Vec<u16> {
    let (pairs, _) = bytes.as_chunks::<2>();
    pairs.iter().map(|&b| u16::from_be_bytes(b)).collect()
}

impl Bus {
    pub(crate) fn new(
        cabinet: &'static Cabinet,
        regions: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Bus, String> {
        let program = regions
            .get("maincpu")
            .and_then(|r| r.get(..cabinet.rom * 2))
            .ok_or("the game's program is too short")?;
        let mut pages = [None; 256];
        for (range, area) in cabinet.pages {
            pages[usize::from(range.start)..usize::from(range.end)].fill(Some(*area));
        }
        let mut eeprom = Eeprom93c46::new(CPU_HZ);
        if cabinet.eeprom {
            let contents = regions.get("eeprom").map(|r| words(r)).unwrap_or_default();
            if !eeprom.restore(&contents) {
                return Err("the game's EEPROM contents have a wrong length".to_string());
            }
        }
        Ok(Bus {
            wiring: Some(Wiring {
                cabinet,
                pages,
                rom: Arc::new(words(program)),
            }),
            ram: vec![0; PAGE],
            sprite_ram: vec![0; PAGE],
            tiles: std::array::from_fn(|_| vec![0; 2 * TILE_MEMORY]),
            tile_registers: [[0; 3]; 3],
            palette: vec![0; PAGE],
            words: [0; 3],
            sprite_registers: vec![0; SPRITE_REGISTERS],
            eeprom,
            shut: [false; 2],
            vblank_request: None,
            vblank_starts: u64::MAX,
            flag_ends: 0,
            next_drawing: u64::MAX,
            late_writes: Vec::new(),
            sound: Sound::new(&cabinet.sound, regions)?,
            cycles: BusCycles::default(),
            acknowledged: false,
            sent: false,
            traces: Traces::default(),
            held: [0; 2],
            dips: 0xFFFF,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
        })
    }

    /// Takes what a loaded state does not hold from the running board's bus; `false` when the state does not fit it.
    pub(crate) fn attach(&mut self, other: &Bus, now: u64) -> bool {
        self.wiring = other.wiring.clone();
        self.held = other.held;
        self.dips = other.dips;
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
        [&self.ram, &self.sprite_ram, &self.palette]
            .iter()
            .all(|m| m.len() == PAGE)
            && self.tiles.iter().all(|m| m.len() == 2 * TILE_MEMORY)
            && self.sprite_registers.len() == SPRITE_REGISTERS
            && self.eeprom.valid(16, now)
            && self.sound.attach(&other.sound, now)
    }

    fn wiring(&self) -> &Wiring {
        self.wiring
            .as_ref()
            .expect("only a state being read has none")
    }

    pub(crate) fn cabinet(&self) -> &'static Cabinet {
        self.wiring().cabinet
    }

    /// The palette's colours.
    pub(crate) fn colours(&self) -> &[u16] {
        &self.palette[self.cabinet().palette.clone()]
    }

    /// The time at which the interrupt that stands was asked for.
    pub(crate) fn interrupt(&self) -> Option<u64> {
        match (self.vblank_request, self.sound.interrupt()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Starts the vertical blank when it is time: the program may look for it in the middle of an instruction (V4).
    pub(crate) fn update_vblank(&mut self, now: u64) {
        if now >= self.vblank_starts {
            self.vblank_request.get_or_insert(self.vblank_starts);
            self.flag_ends = self.vblank_starts + BLANK_FLAG;
            self.vblank_starts += FRAME;
        }
    }

    /// The word of a tile chip's memory that an offset in its page reaches.
    fn tile_word(&self, layer: usize, at: usize) -> usize {
        match self.cabinet().layers[layer].memory {
            TileMemory::Whole => at,
            TileMemory::Small => 0x2000 + at % 0x2000,
        }
    }

    fn is_palette(&self, at: usize) -> bool {
        let cabinet = self.cabinet();
        cabinet.palette_page_is_ram || cabinet.palette.contains(&at)
    }

    /// The causes of the interrupt, a 0 for each that asks, and the vertical blank flag in the first word.
    fn causes(&self, at: usize) -> u16 {
        let blank =
            u16::from(at == 0 && self.cycles.now() >= self.flag_ends.saturating_add(BUS_CYCLE))
                << 2;
        2 | u16::from(self.vblank_request.is_none()) | blank
    }

    fn input(&self, at: usize) -> u16 {
        let cabinet = self.cabinet();
        match at.checked_sub(cabinet.inputs) {
            Some(port @ (0 | 1)) => {
                let mut held = self.held[port];
                if self.shut[port] {
                    held &= !COIN;
                }
                if cabinet.eeprom && port == 1 && !self.eeprom.output(self.cycles.now()) {
                    held |= EEPROM_OUT;
                }
                !held
            }
            Some(2) if cabinet.controls.has_dips() => self.dips,
            _ => 0,
        }
    }

    fn area(&self, addr: u32) -> (Option<Area>, usize) {
        let page = self.wiring().pages[(addr >> 16 & 0xFF) as usize];
        (page, (addr & 0xFFFF) as usize / 2)
    }

    fn rom(&self, addr: u32) -> u16 {
        let at = (addr & 0xFF_FFFF) as usize / 2;
        self.wiring().rom.get(at).copied().unwrap_or(0)
    }

    pub(crate) fn is_rom(&self, addr: u32) -> bool {
        matches!(self.area(addr).0, Some(Area::Rom))
    }

    /// The word at an even address, without side effects.
    pub(crate) fn word(&self, addr: u32) -> u16 {
        let (area, at) = self.area(addr);
        match area {
            Some(Area::Rom) => self.rom(addr),
            Some(Area::Ram) => self.ram[at],
            Some(Area::Sprites) => self.sprite_ram[at],
            Some(Area::Tiles(n)) => self.tiles[n][self.tile_word(n, at)],
            Some(Area::TileRegisters(n)) => self.tile_registers[n].get(at).copied().unwrap_or(0),
            Some(Area::Palette) if self.is_palette(at) => self.palette[at],
            Some(Area::SpriteRegisters) => match (at, &self.sound) {
                (0..4, _) => self.causes(at),
                (reg::SOUND_FLAGS, Sound::Z80(side)) => {
                    u16::from(side.hardware.answers.is_empty()) << 1
                }
                (reg::SOUND, Sound::Z80(side)) => side
                    .hardware
                    .answers
                    .front()
                    .copied()
                    .unwrap_or(0xFF)
                    .into(),
                _ => 0,
            },
            Some(Area::Inputs) => self.input(at),
            Some(Area::Ymz) => match &self.sound {
                Sound::Ymz(side) if at < 2 => side.peek(at == 1).into(),
                _ => 0,
            },
            Some(Area::Word(n)) if at == 0 => self.words[n],
            _ => 0,
        }
    }

    /// A word as the 68000 reads it, with what a read does.
    fn read_word(&mut self, addr: u32) -> u16 {
        let (area, at) = self.area(addr);
        // nearly all reads are of these two
        match area {
            Some(Area::Ram) => return self.ram[at],
            Some(Area::Rom) => return self.rom(addr),
            _ => self.traces.outside = true,
        }
        let now = self.cycles.now();
        match (area, &mut self.sound) {
            (Some(Area::SpriteRegisters), sound) => {
                if at >= 4 {
                    sound.run(now);
                }
                self.update_vblank(now.saturating_sub(BUS_CYCLE));
                let value = self.word(addr);
                match (at, &mut self.sound) {
                    (reg::VBLANK_TAKEN, _) => self.vblank_request = None,
                    (reg::SOUND, Sound::Z80(side)) => {
                        side.take_answer(now);
                    }
                    _ => {}
                }
                value
            }
            (Some(Area::Ymz), Sound::Ymz(side)) if at < 2 => side.read(at == 1, now).into(),
            _ => self.word(addr),
        }
    }

    /// A memory's word for writing; `None` where there is none.
    fn memory(&mut self, area: Option<Area>, at: usize) -> Option<&mut u16> {
        match area? {
            Area::Ram => Some(&mut self.ram[at]),
            Area::Sprites => Some(&mut self.sprite_ram[at]),
            Area::Tiles(n) => {
                let at = self.tile_word(n, at);
                Some(&mut self.tiles[n][at])
            }
            Area::Palette if self.is_palette(at) => Some(&mut self.palette[at]),
            Area::Word(n) if at == 0 => Some(&mut self.words[n]),
            _ => None,
        }
    }

    /// Writes a byte of RAM for a debugger; `false` anywhere else.
    pub(crate) fn poke(&mut self, addr: u32, value: u8) -> bool {
        let (area, at) = self.area(addr);
        let Some(word) = self.memory(area, at) else {
            return false;
        };
        let mut bytes = word.to_be_bytes();
        bytes[(addr & 1) as usize] = value;
        *word = u16::from_be_bytes(bytes);
        true
    }

    /// Writes the bytes `mask` selects of the word at an even address. What the picture is made of waits when it is
    /// drawn before this bus cycle begins.
    fn put(&mut self, addr: u32, value: u16, mask: u16) {
        let (area, at) = self.area(addr);
        if let Some(Area::Ram) = area {
            let word = &mut self.ram[at];
            let new = *word & !mask | value & mask;
            self.traces.changes += u32::from(new != *word);
            *word = new;
            return;
        }
        self.traces.outside = true;
        if self.cycles.now() >= self.next_drawing.saturating_add(BUS_CYCLE) && is_drawn(area, at) {
            self.late_writes.push((addr, value, mask));
        } else {
            self.store(area, at, value, mask);
        }
    }

    /// Does the writes that waited for the picture.
    pub(crate) fn finish_writes(&mut self) {
        for (addr, value, mask) in std::mem::take(&mut self.late_writes) {
            let (area, at) = self.area(addr);
            self.store(area, at, value, mask);
        }
    }

    fn store(&mut self, area: Option<Area>, at: usize, value: u16, mask: u16) {
        let merge = |r: &mut u16| *r = *r & !mask | value & mask;
        if let Some(word) = self.memory(area, at) {
            merge(word);
            return;
        }
        let now = self.cycles.now();
        match area {
            Some(Area::TileRegisters(n)) => {
                if let Some(register) = self.tile_registers[n].get_mut(at) {
                    merge(register);
                }
            }
            Some(Area::SpriteRegisters) if at < SPRITE_REGISTERS => {
                merge(&mut self.sprite_registers[at]);
                if at == reg::SOUND
                    && let Sound::Z80(side) = &mut self.sound
                {
                    side.send(value, now);
                    self.sent = true;
                }
            }
            Some(Area::Eeprom) if at == 0 && mask & 0xFF00 != 0 => {
                let lines = (value >> 8) as u8;
                let [select, clock, data] =
                    [line::SELECT, line::CLOCK, line::DATA].map(|bit| lines & bit != 0);
                self.eeprom.set_lines(select, clock, data, now);
                if self.cabinet().coin_locks {
                    self.shut = line::COINS.map(|bit| lines & bit == 0);
                }
            }
            Some(Area::Ymz) if at < 2 && mask & 0xFF != 0 => {
                if let Sound::Ymz(side) = &mut self.sound {
                    side.write(at == 1, value as u8, now);
                }
            }
            _ => {}
        }
    }

    #[cfg(feature = "debug")]
    fn log_write(&mut self, addr: u32, size: Size, value: u32) {
        let (area, at) = self.area(addr);
        let chip = match area {
            Some(Area::SpriteRegisters) if at == reg::SOUND => {
                // the same log as the sound side's, which is merged with this one
                if matches!(self.sound, Sound::Z80(_)) {
                    crate::sound::log::SOUND_IO
                } else {
                    crate::LOG_SPRITES
                }
            }
            Some(Area::SpriteRegisters) => crate::LOG_SPRITES,
            Some(Area::TileRegisters(n)) => crate::LOG_LAYER + n as u8,
            Some(Area::Eeprom) => crate::LOG_EEPROM,
            Some(Area::Ymz) => crate::sound::log::YMZ,
            _ => return,
        };
        let mask = if size == Size::Byte { 0xFF } else { 0xFFFF };
        self.write_log
            .push(chip, self.cycles.now(), addr & 0xFF_FFFF, value & mask);
    }
}

impl m68k::Bus for Bus {
    #[cfg(feature = "debug")]
    write_log::note_program_operands!();

    fn read(&mut self, addr: u32, size: Size, fc: FunctionCode) -> Result<u32, BusFault> {
        #[cfg(feature = "debug")]
        if fc.0 & 3 != 2 {
            write_log::reads::note(addr, size.bytes(), 0xFF_FFFF);
        }
        #[cfg(not(feature = "debug"))]
        let _ = fc;
        self.cycles.access();
        let word = self.read_word(addr);
        Ok(u32::from(match size {
            Size::Byte if addr & 1 == 0 => word >> 8,
            Size::Byte => word & 0xFF,
            _ => word,
        }))
    }

    fn write(
        &mut self,
        addr: u32,
        size: Size,
        value: u32,
        _fc: FunctionCode,
    ) -> Result<(), BusFault> {
        self.cycles.access();
        #[cfg(feature = "debug")]
        self.log_write(addr, size, value);
        let value = value as u16;
        match size {
            Size::Byte if addr & 1 == 0 => self.put(addr, value << 8, 0xFF00),
            Size::Byte => self.put(addr, value & 0xFF, 0x00FF),
            _ => self.put(addr, value, 0xFFFF),
        }
        Ok(())
    }

    fn sync(&mut self, internal_clocks: u32) {
        self.cycles.internal(internal_clocks);
    }

    /// The request stands until the program reads the causes (V5).
    fn iack(&mut self, _level: u8) -> IackResponse {
        self.acknowledged = true;
        IackResponse::Autovector
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYER_2_LOOK: u32 = 0xB0_0004;
    const CAUSES: u32 = 0x80_0000;

    fn bus() -> Bus {
        let cabinet = crate::config::cabinet("ddonpach").unwrap();
        let regions = [("maincpu", 0x10_0000), ("eeprom", 128), ("ymz", 0x100)]
            .map(|(name, length)| (name.to_string(), vec![0; length]));
        Bus::new(cabinet, &regions.into_iter().collect()).unwrap()
    }

    /// Runs one bus cycle that begins at `clock`.
    fn cycle<T>(bus: &mut Bus, clock: u64, run: impl FnOnce(&mut Bus) -> T) -> T {
        bus.cycles.begin(clock);
        bus.cycles.access();
        run(bus)
    }

    #[test]
    fn a_write_that_begins_after_the_picture_is_drawn_waits_for_the_next_one() {
        let mut bus = bus();
        bus.next_drawing = 1000;
        cycle(&mut bus, 999, |b| b.put(LAYER_2_LOOK, 1, 0xFFFF));
        assert_eq!(bus.tile_registers[2][2], 1);
        cycle(&mut bus, 1000, |b| b.put(LAYER_2_LOOK, 3, 0xFFFF));
        assert_eq!(bus.tile_registers[2][2], 1);
        // the program's own RAM is no part of the picture
        cycle(&mut bus, 1000, |b| b.put(0x10_0000, 7, 0xFFFF));
        assert_eq!(bus.ram[0], 7);
        bus.finish_writes();
        assert_eq!(bus.tile_registers[2][2], 3);
    }

    #[test]
    fn the_vertical_blank_flag_follows_the_clock_of_the_read() {
        let mut bus = bus();
        bus.vblank_starts = 1000;
        let mut read = |clock| cycle(&mut bus, clock, |b| b.read_word(CAUSES));
        assert_eq!(read(999), 7);
        assert_eq!(read(1000), 2);
        // the cause stands until it is taken, the flag ends by itself
        assert_eq!(read(1000 + BLANK_FLAG - 1), 2);
        assert_eq!(read(1000 + BLANK_FLAG), 6);
    }
}
