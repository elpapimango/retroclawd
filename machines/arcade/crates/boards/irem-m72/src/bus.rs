//! The main processor's memory and ports (facts I2-I22).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use upd71059::Upd71059;

use crate::config::{Config, Family, Samples};
use crate::mcu::SHARED;
use crate::sound::Sound;

/// What a 4 KB page of the address space is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    /// ROM, or nothing, which reads as 0.
    Rom,
    Work,
    /// A tile layer's RAM.
    Map(usize),
    Palette(usize),
    Sprites,
    /// The M82's second set of sprites, and its scroll values by line.
    Sprites2,
    LineScroll,
    /// All of the Z80's memory, on the M72.
    SoundRam,
    /// RAM shared with the 8751.
    Shared,
    /// Registers of the later boards that the M72 has as ports.
    RasterLine,
    SpriteCopy,
}

/// What the raster register holds at power-on: no line has this number.
const NO_LINE: i16 = -1;

const PAGES: usize = 256;
const PAGE_BITS: u32 = 12;
const WORK: usize = 0x4000;
/// Words of a palette: red, green and blue for 256 colours each, with a gap after each.
const PALETTE: usize = 0x600;
/// Address line 9 of a palette is not connected.
const PALETTE_GAP: usize = 0x100;
pub(crate) const SPRITE_WORDS: usize = 0x200;

/// What the running board has of its game: the ROM and where everything is.
#[derive(Clone)]
pub(crate) struct Layout {
    pub(crate) rom: Arc<Vec<u8>>,
    pages: Arc<[Page; PAGES]>,
    family: Family,
    v35: bool,
    /// Where the unknown 8751 sends the main processor.
    simulated: Option<(u16, u16)>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            rom: Arc::default(),
            pages: Arc::new([Page::Rom; PAGES]),
            family: Family::M72,
            v35: false,
            simulated: None,
        }
    }
}

/// What the picture is made from.
#[derive(Clone, Serialize, Deserialize)]
pub struct VideoRam {
    /// The foreground's and the background's map.
    pub(crate) maps: [Vec<u16>; 2],
    /// The colours of the sprites and of the tiles.
    pub(crate) palettes: [Vec<u16>; 2],
    pub(crate) sprites: Vec<u16>,
    /// The sprites as they were at the last copy, which are the ones shown.
    pub(crate) shown: Vec<u16>,
    pub(crate) sprites2: Vec<u16>,
    pub(crate) line_scroll: Vec<u16>,
    /// The scroll registers of the two layers.
    pub(crate) scroll_x: [u16; 2],
    pub(crate) scroll_y: [u16; 2],
    pub(crate) flip: bool,
    pub(crate) off: bool,
    pub(crate) scrolls_by_line: bool,
    pub(crate) wide: u16,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Bus {
    #[serde(skip)]
    pub(crate) layout: Layout,
    pub(crate) work: Vec<u8>,
    pub video: VideoRam,
    pub sound: Sound,
    /// RAM in place of the one shared with an 8751 whose program is not known.
    simulated: Vec<u8>,
    pub pic: Upd71059,
    /// The line of the raster interrupt; most values never come.
    pub(crate) raster: i16,
    /// The raster interrupt's line, for the V35.
    pub(crate) raster_active: bool,
    /// The interrupt controller, or the raster interrupt's line, has changed.
    pub(crate) lines_changed: bool,
    /// Main clocks since power-on, at the start of the instruction that runs.
    pub(crate) clock: u64,
    /// How far the sound side has been run.
    sound_at: u64,
    /// The writes of this side to the chips; the board merges its two.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
    #[serde(skip)]
    pub(crate) inputs: [u16; 2],
    #[serde(skip)]
    pub(crate) dips: u16,
}

impl VideoRam {
    /// The registers a debugger shows: the foreground's scroll values, the background's, and the switches.
    pub fn registers(&self) -> [u16; 5] {
        let switches = [self.flip, self.off, self.scrolls_by_line].map(u16::from);
        [
            self.scroll_x[0],
            self.scroll_y[0],
            self.scroll_x[1],
            self.scroll_y[1],
            switches[0] | switches[1] << 1 | switches[2] << 2,
        ]
    }
}

fn set_byte(word: &mut u16, addr: u32, value: u8) {
    let mut bytes = word.to_le_bytes();
    bytes[(addr & 1) as usize] = value;
    *word = u16::from_le_bytes(bytes);
}

fn merge(word: &mut u16, value: u16, mask: u16) {
    *word = *word & !mask | value & mask;
}

fn palette_index(at: usize) -> Option<usize> {
    let index = at & !PALETTE_GAP;
    (index < PALETTE).then_some(index)
}

impl Bus {
    pub(crate) fn new(rom: Arc<Vec<u8>>, config: &Config, sound: Sound) -> Bus {
        let mut pages = [Page::Rom; PAGES];
        let mut put = |at: u32, len: u32, page: Page| {
            let first = (at >> PAGE_BITS) as usize;
            pages[first..first + (len >> PAGE_BITS) as usize].fill(page);
        };
        put(config.work, WORK as u32, Page::Work);
        for n in 0..2 {
            let wide = config.family == Family::M82 && n == 1;
            let len = if wide { 0x1_0000 } else { 0x4000 };
            put(config.maps[n], len, Page::Map(n));
            put(config.palettes[n], 0x1000, Page::Palette(n));
        }
        put(0xC_0000, 0x1000, Page::Sprites);
        match config.family {
            Family::M72 => {
                put(0xE_0000, 0x1_0000, Page::SoundRam);
                if config.samples != Samples::None {
                    put(0xB_0000, 0x1000, Page::Shared);
                }
            }
            Family::M81 => {}
            Family::M82 => {
                put(0xA_0000, 0x1000, Page::LineScroll);
                put(0xC_8000, 0x1000, Page::Sprites2);
                put(0xE_0000, 0x1000, Page::RasterLine);
                put(0xE_C000, 0x1000, Page::SpriteCopy);
            }
            Family::M84 => {
                put(0xB_0000, 0x1000, Page::RasterLine);
                put(0xB_C000, 0x1000, Page::SpriteCopy);
            }
        }
        let simulated = match config.samples {
            Samples::Simulated { jump, .. } => Some(jump),
            _ => None,
        };
        let map = |words: usize| vec![0; words];
        Bus {
            layout: Layout {
                rom,
                pages: Arc::new(pages),
                family: config.family,
                v35: config.v35,
                simulated,
            },
            work: vec![0; WORK],
            video: VideoRam {
                maps: [
                    map(0x2000),
                    map(if config.family == Family::M82 {
                        0x8000
                    } else {
                        0x2000
                    }),
                ],
                palettes: [map(PALETTE), map(PALETTE)],
                sprites: map(SPRITE_WORDS),
                shown: map(SPRITE_WORDS),
                sprites2: map(SPRITE_WORDS),
                line_scroll: map(SPRITE_WORDS),
                scroll_x: [0; 2],
                scroll_y: [0; 2],
                flip: false,
                off: false,
                scrolls_by_line: false,
                wide: 0,
            },
            sound,
            simulated: vec![0; if simulated.is_some() { SHARED } else { 0 }],
            pic: Upd71059::new(),
            raster: NO_LINE,
            raster_active: false,
            lines_changed: false,
            clock: 0,
            sound_at: 0,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
            inputs: [0xFFFF; 2],
            dips: 0xFFFF,
        }
    }

    /// Takes what a state does not hold from the same board.
    pub(crate) fn attach(&mut self, other: &Bus) {
        self.layout = other.layout.clone();
        self.inputs = other.inputs;
        self.dips = other.dips;
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
        self.sound.attach(&other.sound);
    }

    /// Whether the values are ones the board `other` can hold.
    pub(crate) fn fits(&self, other: &Bus) -> bool {
        let sizes = |bus: &Bus| {
            let video = &bus.video;
            [
                bus.work.len(),
                bus.simulated.len(),
                video.maps[0].len(),
                video.maps[1].len(),
                video.palettes[0].len(),
                video.palettes[1].len(),
                video.sprites.len(),
                video.shown.len(),
                video.sprites2.len(),
                video.line_scroll.len(),
            ]
        };
        sizes(self) == sizes(other)
            && self.pic.valid()
            && self.sound.fits(&other.sound)
            && self.sound_at <= self.clock
            // the sound side is never left behind by a whole frame
            && self.clock - self.sound_at <= crate::FRAME_CLOCKS
    }

    /// Runs the sound side up to the main processor.
    pub(crate) fn run_sound(&mut self) {
        let behind = self.clock - self.sound_at;
        if behind > 0 {
            #[cfg(feature = "debug")]
            {
                self.sound.log_until = self.clock;
            }
            self.sound.run(behind);
            self.sound_at = self.clock;
        }
    }

    /// A byte as the main processor reads it, without side effects.
    pub(crate) fn peek(&self, addr: u32) -> u8 {
        let addr = addr & 0xF_FFFF;
        let at = (addr & 0xFFF) as usize;
        let of =
            |words: &[u16], index: usize| words.get(index).map_or(0, |w| w.to_le_bytes()[at & 1]);
        match self.layout.pages[(addr >> PAGE_BITS) as usize] {
            Page::Rom => self.layout.rom[addr as usize],
            Page::Work => self.work[addr as usize % WORK],
            Page::Map(n) => {
                let map = &self.video.maps[n];
                of(map, addr as usize / 2 % map.len())
            }
            // the five bits of a colour are on the low data lines
            Page::Palette(n) => match palette_index(at / 2) {
                Some(index) => of(&self.video.palettes[n], index) | [0xE0, 0xFF][at & 1],
                None => 0,
            },
            Page::Sprites => of(&self.video.sprites, at / 2),
            Page::Sprites2 => of(&self.video.sprites2, at / 2),
            Page::LineScroll => of(&self.video.line_scroll, at / 2),
            Page::SoundRam => self.sound.ram(addr as u16),
            Page::Shared => match (self.layout.simulated, self.sound.mcu()) {
                (Some(_), _) => self.simulated[at],
                (None, Some(mcu)) => mcu.shared(at),
                _ => 0,
            },
            Page::RasterLine | Page::SpriteCopy => 0,
        }
    }

    fn write_byte(&mut self, addr: u32, value: u8) {
        let addr = addr & 0xF_FFFF;
        let at = (addr & 0xFFF) as usize;
        let video = &mut self.video;
        let words = match self.layout.pages[(addr >> PAGE_BITS) as usize] {
            Page::Rom => return,
            Page::Work => {
                self.work[addr as usize % WORK] = value;
                return;
            }
            Page::Map(n) => {
                let map = &mut video.maps[n];
                let index = addr as usize / 2 % map.len();
                set_byte(&mut map[index], addr, value);
                return;
            }
            Page::Palette(n) => {
                if let Some(index) = palette_index(at / 2) {
                    set_byte(&mut video.palettes[n][index], addr, value);
                }
                return;
            }
            Page::Sprites => &mut video.sprites,
            Page::Sprites2 => &mut video.sprites2,
            Page::LineScroll => &mut video.line_scroll,
            Page::SoundRam => {
                if !self.sound.in_reset() {
                    self.run_sound();
                }
                self.sound.set_ram(addr as u16, value);
                return;
            }
            Page::Shared => {
                self.write_shared(at, value);
                return;
            }
            Page::RasterLine => {
                #[cfg(feature = "debug")]
                self.log_write(crate::LOG_VIDEO, addr, value.into());
                if at < 2 {
                    self.set_raster(u16::from(value) << (8 * at));
                }
                return;
            }
            Page::SpriteCopy => {
                #[cfg(feature = "debug")]
                self.log_write(crate::LOG_VIDEO, addr, value.into());
                if at == 0 {
                    self.copy_sprites();
                }
                return;
            }
        };
        if let Some(word) = words.get_mut(at / 2) {
            set_byte(word, addr, value);
        }
    }

    fn write_shared(&mut self, at: usize, value: u8) {
        if self.layout.simulated.is_some() {
            // what the start-up test wants to read back
            self.simulated[at] = !value;
            return;
        }
        self.run_sound();
        if let Some(mcu) = self.sound.mcu_mut() {
            mcu.set_shared(at, value);
        }
    }

    /// Things that come before a read of memory: the sound side is brought up to one that can see it.
    fn before_read(&mut self, page: Page, addr: u32) {
        match page {
            Page::SoundRam if !self.sound.in_reset() => self.run_sound(),
            Page::Shared => match self.layout.simulated {
                // the last byte the program looks at before it calls the code the 8751 leaves for it
                Some((segment, offset)) if addr & 0xFFF == 0xFFB => {
                    self.simulated[0] = 0xEA;
                    self.simulated[1..3].copy_from_slice(&offset.to_le_bytes());
                    self.simulated[3..5].copy_from_slice(&segment.to_le_bytes());
                }
                Some(_) => {}
                None => self.run_sound(),
            },
            _ => {}
        }
    }

    fn copy_sprites(&mut self) {
        self.video.shown.copy_from_slice(&self.video.sprites);
    }

    /// Sets the line of the raster interrupt, and withdraws one that waits.
    fn set_raster(&mut self, value: u16) {
        self.raster = (value & 0x1FF) as i16 - 128;
        self.pic.set_line(2, false);
        self.raster_active = false;
        self.lines_changed = true;
    }

    /// The control register: coin counters, flip, blanking and the Z80's reset.
    fn control(&mut self, value: u8) {
        self.video.flip = (value & 4 != 0) != (self.dips & 0x100 == 0);
        self.video.off = value & 8 != 0;
        if self.layout.family == Family::M72 {
            let reset = value & 0x10 == 0;
            if reset != self.sound.in_reset() {
                self.run_sound();
                self.sound.set_reset(reset);
            }
        }
    }

    fn input(&mut self, port: u16) -> u16 {
        match port {
            0x00 => self.inputs[0],
            0x02 => self.inputs[1],
            0x04 => self.dips,
            0x40 | 0x42 if !self.layout.v35 => {
                self.lines_changed = true;
                u16::from(self.pic.read((port >> 1 & 1) as u8))
            }
            _ => 0,
        }
    }

    /// A port of the V30, or a byte or word of the two registers in its memory.
    #[cfg(feature = "debug")]
    fn log_write(&mut self, chip: u8, at: u32, value: u16) {
        self.write_log.push(chip, self.clock, at, value.into());
    }

    fn output(&mut self, port: u16, value: u16, mask: u16) {
        #[cfg(feature = "debug")]
        {
            let chip = match port {
                0x40 | 0x42 => crate::LOG_PIC,
                0x04 | 0x06 | 0x80..=0x8F => crate::LOG_VIDEO,
                _ => crate::LOG_IO,
            };
            // a byte of the high half has the odd address
            let (at, value) = if mask == 0xFF00 {
                (port + 1, value >> 8)
            } else {
                (port, value & mask)
            };
            self.log_write(chip, at.into(), value);
        }
        let low = (mask & 0xFF != 0).then_some(value as u8);
        let registers = matches!(self.layout.family, Family::M72 | Family::M81);
        let video = &mut self.video;
        match (port, low) {
            (0x00, Some(command)) => {
                self.run_sound();
                self.sound.command(command);
            }
            (0x02, Some(value)) => self.control(value),
            (0x04, Some(_)) if registers => self.copy_sprites(),
            (0x06, _) if registers => self.set_raster(value & mask),
            (0x40 | 0x42, Some(value)) if !self.layout.v35 => {
                self.pic.write((port >> 1 & 1) as u8, value);
                self.lines_changed = true;
            }
            (0x80, _) => merge(&mut video.scroll_y[0], value, mask),
            (0x82, _) => merge(&mut video.scroll_x[0], value, mask),
            (0x84, _) => merge(&mut video.scroll_y[1], value, mask),
            (0x86, _) => merge(&mut video.scroll_x[1], value, mask),
            (0x8C, _) if self.layout.family == Family::M82 => {
                merge(&mut video.wide, value, mask);
            }
            (0x8E, _) if self.layout.family == Family::M82 && mask & 0xFF00 != 0 => {
                video.scrolls_by_line = value & 0xFF00 != 0;
            }
            (0xC0, Some(value)) if self.layout.family == Family::M72 => {
                self.run_sound();
                self.sound.name_sample(value);
            }
            _ => {}
        }
    }

    /// Writes a byte of RAM for a debugger; `false` anywhere else, where a write would be lost or would drive the
    /// hardware.
    pub(crate) fn poke(&mut self, addr: u32, value: u8) -> bool {
        let page = self.layout.pages[(addr as usize >> PAGE_BITS) % PAGES];
        let ram = !matches!(
            page,
            Page::Rom | Page::Shared | Page::RasterLine | Page::SpriteCopy
        );
        if ram {
            self.write_byte(addr, value);
        }
        ram
    }
}

impl v30::Bus for Bus {
    #[inline]
    fn read8(&mut self, addr: u32) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(addr, 1, 0xF_FFFF);
        let page = self.layout.pages[(addr >> PAGE_BITS) as usize % PAGES];
        self.before_read(page, addr);
        self.peek(addr)
    }

    fn write8(&mut self, addr: u32, value: u8) {
        self.write_byte(addr, value);
    }

    #[inline]
    fn read16(&mut self, addr: u32) -> u16 {
        #[cfg(feature = "debug")]
        write_log::reads::note(addr, 2, 0xF_FFFF);
        let page = self.layout.pages[(addr >> PAGE_BITS) as usize % PAGES];
        let word =
            |bytes: &[u8], at: usize| bytes[at..].first_chunk().map(|&b| u16::from_le_bytes(b));
        let near = match page {
            Page::Rom => word(&self.layout.rom, addr as usize),
            Page::Work => word(&self.work, addr as usize % WORK),
            _ => None,
        };
        near.unwrap_or_else(|| {
            u16::from_le_bytes([
                self.read8(addr),
                self.read8(addr.wrapping_add(1) & 0xF_FFFF),
            ])
        })
    }

    #[inline]
    fn write16(&mut self, addr: u32, value: u16) {
        let page = self.layout.pages[(addr >> PAGE_BITS) as usize % PAGES];
        match page {
            Page::Work if addr as usize % WORK < WORK - 1 => {
                let at = addr as usize % WORK;
                self.work[at..at + 2].copy_from_slice(&value.to_le_bytes());
            }
            Page::Map(n) if addr & 1 == 0 => {
                let map = &mut self.video.maps[n];
                let index = addr as usize / 2 % map.len();
                map[index] = value;
            }
            Page::RasterLine if addr & 0xFFF == 0 => {
                #[cfg(feature = "debug")]
                self.log_write(crate::LOG_VIDEO, addr, value);
                self.set_raster(value);
            }
            _ => {
                let [low, high] = value.to_le_bytes();
                self.write_byte(addr, low);
                self.write_byte(addr.wrapping_add(1), high);
            }
        }
    }

    #[inline]
    fn fetch8(&mut self, addr: u32) -> u8 {
        match self.layout.pages[(addr >> PAGE_BITS) as usize % PAGES] {
            Page::Rom => self.layout.rom[addr as usize],
            _ => self.read8(addr),
        }
    }

    fn in8(&mut self, port: u16) -> u8 {
        self.input(port & !1).to_le_bytes()[usize::from(port & 1)]
    }

    fn in16(&mut self, port: u16) -> u16 {
        if port & 1 == 0 {
            self.input(port)
        } else {
            u16::from_le_bytes([self.in8(port), self.in8(port.wrapping_add(1))])
        }
    }

    fn out8(&mut self, port: u16, value: u8) {
        let shift = 8 * (port & 1);
        self.output(port & !1, u16::from(value) << shift, 0xFF << shift);
    }

    fn out16(&mut self, port: u16, value: u16) {
        if port & 1 == 0 {
            self.output(port, value, 0xFFFF);
        } else {
            let [low, high] = value.to_le_bytes();
            self.out8(port, low);
            self.out8(port.wrapping_add(1), high);
        }
    }

    fn interrupt_vector(&mut self) -> u8 {
        self.lines_changed = true;
        self.pic.acknowledge()
    }
}
