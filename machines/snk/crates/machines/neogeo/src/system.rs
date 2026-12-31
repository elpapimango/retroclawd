//! The two processors and the bus together, advanced in master clocks (24 MHz): the 68000 at master / 2, the Z80 at
//! master / 6 (fact N4), the Z80 run lazily up to the 68000's clock.

use crate::video::{self, Sources, SpriteLayout};
use crate::{Bus, FRAME_LINES, LINE_CLOCKS};
use m68k::m68000::Cpu;
use std::io::Read;

const Z80_DIVIDER: u64 = 6;
/// The first line of the picture: 8 lines of sync and 16 of border come before it (fact N20).
const FIRST_LINE: u64 = 24;

/// The graphics data that is not in the bus: the board's fix tiles and the cartridge's S and C ROMs.
#[derive(Clone)]
pub struct Graphics {
    pub sfix: std::sync::Arc<Vec<u8>>,
    /// The vertical shrink table, `000-lo.lo` of the system set.
    pub lo: std::sync::Arc<Vec<u8>>,
    pub s: std::sync::Arc<Vec<u8>>,
    pub c: std::sync::Arc<Vec<u8>>,
    /// How the cartridge picks one of the banks of an `s` of more than 128 KiB (fact N54).
    pub fix_banks: neo_set::carts::FixBanks,
}

/// The 68000 BIOS files tried in order when none is asked for (fact N2): first the one FinalBurn Neo runs.
const BIOS_CHOICES: [&str; 6] = [
    "sp-s3.sp1",
    "sp-s2.sp1",
    "sp-u2.sp1",
    "sp-e.sp1",
    "uni-bios_3_3.rom",
    "uni-bios_4_0.rom",
];

/// The console's (AES): SNK's two, then the Universe BIOS, which owners fit in consoles and which finds out for itself where it
/// runs (fact N60). An MVS BIOS on a console would wait for a calendar chip that is not there.
const CONSOLE_BIOS_CHOICES: [&str; 6] = [
    "neo-epo.bin",
    "neo-po.bin",
    "uni-bios_4_0.rom",
    "uni-bios_3_3.rom",
    "uni-bios_3_2.rom",
    "uni-bios_3_1.rom",
];

/// Master clocks in a frame (fact N20).
pub const FRAME_CLOCKS: u64 = crate::LINE_CLOCKS * crate::FRAME_LINES;

#[derive(Clone)]
pub struct NeoGeo {
    pub graphics: Graphics,
    pub cpu: Cpu,
    pub z80: z80::Cpu,
    pub bus: Bus,
    /// Master clocks the Z80 has run up to.
    pub(crate) z80_clock: u64,
    pub(crate) nmi_was_high: bool,
    /// A debugging aid: with `trace_nth_nmi` set, the Z80 program counters from the entry of that NMI on (up to 600).
    pub trace_nth_nmi: Option<usize>,
    pub z80_trace: Vec<u16>,
    nmis: usize,
    /// The picture, 320 x 224 as 0x00RRGGBB: each line is drawn when the beam reaches it (fact N66).
    picture: Vec<u32>,
    /// The lines since power-on that are drawn or passed.
    lines_done: u64,
}

/// What the picture is drawn from at this moment.
fn sources<'a>(bus: &'a Bus, graphics: &'a Graphics) -> Sources<'a> {
    let bank = usize::from(bus.latch & 0x80 == 0) * crate::PALETTE_RAM;
    // a console shows the cartridge's fix tiles whatever the latch says
    let cart_fix = (bus.latch & 0x20 != 0 || bus.console) && !graphics.s.is_empty();
    Sources {
        #[cfg(feature = "debug")]
        hidden_layers: bus.hidden_layers,
        vram: &bus.vram,
        palette: &bus.palette[bank..bank + crate::PALETTE_RAM],
        fix: if cart_fix {
            &graphics.s
        } else {
            &graphics.sfix
        },
        fix_banks: if cart_fix {
            graphics.fix_banks
        } else {
            neo_set::carts::FixBanks::None
        },
        sprites: &graphics.c,
        layout: SpriteLayout::default(),
        lo: &graphics.lo,
        anim: bus.anim,
        shadow: bus.latch & 1 != 0,
    }
}

impl NeoGeo {
    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.bus.hidden_layers = hidden;
    }

    #[cfg(feature = "debug")]
    pub fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.bus.write_log
    }

    /// The chips for the debugger's dumps.
    #[allow(clippy::type_complexity)] // name, fields, raw registers
    pub fn chip_dumps(&self) -> [(&'static str, Vec<(&'static str, u64)>, Vec<u8>); 2] {
        let l = &self.bus.lspc;
        [
            (
                "lspc",
                vec![
                    ("vram_address", l.vram_addr.into()),
                    ("vram_modulo", l.vram_mod.into()),
                    ("mode", l.mode.into()),
                    ("timer_high", l.timer_high.into()),
                    ("timer_low", l.timer_low.into()),
                    ("irq_ack", l.irq_ack.into()),
                    ("timer_stop", l.timer_stop.into()),
                ],
                Vec::new(),
            ),
            ("ym2610", Vec::new(), self.bus.sound.ym.register_file()),
        ]
    }

    /// Video memory and both palette banks as bytes (the video words big-endian).
    pub fn debug_space(&self, space: &str, addr: u64) -> Option<u8> {
        let a = addr as usize;
        match space {
            "z80" => Some(self.bus.sound.read(addr as u16)),
            "vram" => Some(self.bus.vram[(a / 2) % self.bus.vram.len()].to_be_bytes()[a & 1]),
            "palette" => Some(self.bus.palette[a % self.bus.palette.len()]),
            _ => None,
        }
    }

    /// Resets the 68000 from the vector table the bus shows at `$000000`.
    pub fn new(mut bus: Bus, graphics: Graphics) -> NeoGeo {
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        NeoGeo {
            graphics,
            cpu,
            z80: z80::Cpu::new(),
            bus,
            z80_clock: 0,
            nmi_was_high: false,
            trace_nth_nmi: None,
            z80_trace: Vec::new(),
            nmis: 0,
            picture: vec![0; video::WIDTH * video::HEIGHT],
            lines_done: 0,
        }
    }

    /// Builds the machine from the BIOS set (`neogeo.zip`) and a cartridge set (fact N2, N24): the arcade board, or with `console`
    /// the home console (fact N60).
    pub fn from_sets(bios_zip: &[u8], game_zip: &[u8], console: bool) -> Result<NeoGeo, String> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bios_zip))
            .map_err(|e| format!("rom_bios is not a readable zip: {e}"))?;
        let mut file = |name: &str| -> Option<Vec<u8>> {
            let mut data = Vec::new();
            zip.by_name(name)
                .ok()?
                .take(1 << 20)
                .read_to_end(&mut data)
                .ok()?;
            Some(data)
        };
        let choices = if console {
            &CONSOLE_BIOS_CHOICES
        } else {
            &BIOS_CHOICES
        };
        let bios = choices.iter().find_map(|n| file(n)).ok_or_else(|| {
            format!(
                "rom_bios holds none of the 68000 BIOS files this machine takes ({})",
                choices.join(", ")
            )
        })?;
        let mut sm1 = file("sm1.sm1").ok_or("rom_bios has no sm1.sm1 (the sound program)")?;
        let mut sfix = file("sfix.sfix").ok_or("rom_bios has no sfix.sfix (the fix tiles)")?;
        let lo = file("000-lo.lo").ok_or("rom_bios has no 000-lo.lo (the shrink table)")?;
        let set = neo_set::load(game_zip).map_err(|e| format!("the game set: {e}"))?;
        let bios = if set.bios.is_empty() || console {
            bios
        } else {
            set.bios
        };
        // a console has no fix tiles or sound program of its own: whatever the latch says, the cartridge's are used
        if console {
            if !set.m.is_empty() {
                sm1.clone_from(&set.m);
            }
            if !set.s.is_empty() {
                sfix.clone_from(&set.s);
            }
        }
        let graphics = Graphics {
            sfix: sfix.into(),
            lo: lo.into(),
            s: set.s.into(),
            c: set.c.into(),
            fix_banks: set.fix_banks,
        };
        let mut bus = Bus::new(bios, set.p, sm1, set.m);
        bus.board = set.board;
        bus.console = console;
        bus.ball = set.trackball.then_some([0; 2]);
        bus.sound.v_a = set.v_a.into();
        bus.sound.v_b = set.v_b.into();
        Ok(NeoGeo::new(bus, graphics))
    }

    /// The picture as RGB bytes, 320 x 224 (fact N29-N32).
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        let mut rgb = Vec::with_capacity(self.picture.len() * 3);
        for px in &self.picture {
            rgb.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        (video::WIDTH as u32, video::HEIGHT as u32, rgb)
    }

    /// The sound made since the last call: interleaved left and right at `ym2610::SAMPLE_RATE`, as floats (fact Y1).
    pub fn drain_audio(&mut self) -> Vec<f32> {
        let mut out = Vec::new();
        for (l, r) in self.bus.sound.ym.take_samples() {
            out.push(f32::from(l) / 32768.0);
            out.push(f32::from(r) / 32768.0);
        }
        out
    }

    /// A host key by name (`Joy1Up`, `Coin1`, `Start1`...); `false` for a name this machine does not have (fact N33).
    pub fn set_key(&mut self, name: &str, pressed: bool) -> bool {
        let bit = |mask: &mut u8, n: u8| {
            if pressed {
                *mask |= 1 << n;
            } else {
                *mask &= !(1 << n);
            }
        };
        let name = name.to_ascii_lowercase();
        let pad = |player: usize, button: &str| -> Option<u8> {
            let _ = player;
            ["up", "down", "left", "right", "a", "b", "c", "d"]
                .iter()
                .position(|b| *b == button)
                .map(|n| n as u8)
        };
        if let Some(rest) = name.strip_prefix("joy")
            && let Some(player) = rest.chars().next().and_then(|c| c.to_digit(10))
            && (1..=2).contains(&player)
            && let Some(n) = pad(player as usize, &rest[1..])
        {
            let held = &mut self.bus.pads[player as usize - 1];
            if pressed {
                *held &= !(1 << n);
            } else {
                *held |= 1 << n;
            }
            return true;
        }
        match name.as_str() {
            "coin1" => bit(&mut self.bus.pressed_a, 0),
            "coin2" => bit(&mut self.bus.pressed_a, 1),
            "service" => bit(&mut self.bus.pressed_a, 2),
            "start1" => bit(&mut self.bus.pressed_b, 0),
            "select1" => bit(&mut self.bus.pressed_b, 1),
            "start2" => bit(&mut self.bus.pressed_b, 2),
            "select2" => bit(&mut self.bus.pressed_b, 3),
            _ => return false,
        }
        true
    }

    /// Runs one 68000 instruction, then the Z80 up to the same time. Returns the master clocks that passed.
    pub fn step(&mut self) -> u64 {
        self.cpu.set_ipl(self.bus.ipl());
        self.bus.current_pc = self.cpu.pc;
        let clocks = u64::from(self.cpu.step(&mut self.bus)) * 2;
        self.bus.advance(clocks);
        self.draw_lines();
        self.catch_up_z80();
        if self.bus.watchdog_expired() {
            self.bus.watchdog_reset();
            self.cpu.reset(&mut self.bus);
            self.z80 = z80::Cpu::new();
            self.nmi_was_high = false;
        }
        clocks
    }

    /// Draws the lines the beam has reached since the last call.
    fn draw_lines(&mut self) {
        let now = self.bus.clock / LINE_CLOCKS;
        while self.lines_done <= now {
            let line = self.lines_done % FRAME_LINES;
            self.lines_done += 1;
            if let Some(y) = line.checked_sub(FIRST_LINE)
                && y < video::HEIGHT as u64
            {
                let at = y as usize * video::WIDTH;
                video::render_line(
                    &sources(&self.bus, &self.graphics),
                    y as usize,
                    &mut self.picture[at..at + video::WIDTH],
                );
            }
        }
    }

    /// Draws the whole picture from the memory as it is, after a state was loaded.
    pub(crate) fn redraw(&mut self) {
        self.lines_done = self.bus.clock / LINE_CLOCKS + 1;
        video::render(&sources(&self.bus, &self.graphics), &mut self.picture);
    }

    fn catch_up_z80(&mut self) {
        while self.z80_clock < self.bus.clock {
            if self.bus.sound.reset_requested {
                self.bus.sound.reset_requested = false;
                self.z80 = z80::Cpu::new();
                self.nmi_was_high = false;
            }
            // the NMI line is edge triggered
            let high = self.bus.sound.nmi_line();
            if high && !self.nmi_was_high {
                self.z80.request_nmi();
            }
            self.nmi_was_high = high;
            // the sound chip's interrupt is a level: asked for on every step while it is up (fact N38)
            if self.bus.sound.ym.irq() {
                self.z80.request_interrupt();
            }
            if self.z80.pc == 0x66 {
                self.nmis += 1;
            }
            if self.trace_nth_nmi == Some(self.nmis) && self.z80_trace.len() < 600 {
                self.z80_trace.push(self.z80.pc);
            }
            let t = self.z80.step(&mut self.bus);
            // the chip runs at 8 MHz, twice the Z80's clock
            let s = &mut self.bus.sound;
            let rom_b = if s.v_b.is_empty() { &s.v_a } else { &s.v_b };
            s.ym.advance(u32::from(t.max(1)) * 2, &s.v_a, rom_b);
            self.z80_clock += u64::from(t.max(1)) * Z80_DIVIDER;
        }
    }
}
