//! Boards and hand-held devices that a CPC may have plugged in: the Multiface Two, light guns and a light pen, a printer, the mouse
//! of the SYMBiFACE II and the Net4CPC (`crate::net4cpc`). Facts from Caprice32, konCePCja and MAME (`CREDITS.md`).

use crate::crtc::CharClock;
use crate::net4cpc::Net4Cpc;
use crate::raster::{HSYNC_TO_WINDOW_CHARS, VSYNC_TO_WINDOW_LINES, WINDOW_HEIGHT, WINDOW_WIDTH};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// What the host's mouse moves, besides the AMX mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    /// Amstrad Magnum Phaser: no line for its trigger. While it is up, bit 7 of writes to `&FBFE` reaches the CRTC's LPEN pin.
    MagnumPhaser,
    /// Trojan Light Phazer: the trigger is joystick 1's fire button.
    TrojanPhazer,
    /// A light pen held against the screen.
    LightPen,
    /// The PS/2 mouse of a SYMBiFACE II.
    Symbiface,
}

/// Characters between the beam passing the sensor and the address the CRTC keeps: Caprice32's value, found with the guns' games.
const LATCH_DELAY_CHARS: u16 = 4;
/// Bytes of the mouse's queue; motion beyond it is lost.
const FIFO_BYTES: usize = 64;
/// A printer's output kept for the host.
const PRINTED_LIMIT: usize = 16 << 20;

#[derive(Debug, Clone, Default)]
pub(crate) struct Peripherals {
    pointer: Option<Pointer>,
    /// Where the gun points, in the picture.
    aim: (i32, i32),
    trigger: bool,
    /// Last bit 7 written to `&FBFE`.
    phaser_line: bool,
    /// Characters since HSYNC began, lines since VSYNC began.
    beam: (usize, usize),
    syncs: (bool, bool),
    fifo: VecDeque<u8>,
    buttons: u8,
    /// `Some` with a printer: what it was sent, and the strobe's last state.
    printer: Option<(Vec<u8>, bool)>,
    pub(crate) multiface: Option<Multiface>,
    pub(crate) net4cpc: Option<Arc<Mutex<Net4Cpc>>>,
}

impl Peripherals {
    pub(crate) fn set_pointer(&mut self, pointer: Option<Pointer>) {
        self.pointer = pointer;
        self.aim = (WINDOW_WIDTH as i32 / 2, WINDOW_HEIGHT as i32 / 2);
    }

    pub(crate) fn motion(&mut self, dx: i8, dy: i8) {
        match self.pointer {
            Some(Pointer::Symbiface) => {
                self.queue_motion(0x40, i32::from(dx));
                self.queue_motion(0x80, -i32::from(dy));
            }
            Some(_) => {
                let (width, height) = (WINDOW_WIDTH as i32, WINDOW_HEIGHT as i32);
                self.aim.0 = (self.aim.0 + i32::from(dx) * 2).clamp(0, width - 1);
                self.aim.1 = (self.aim.1 + i32::from(dy)).clamp(0, height - 1);
            }
            None => {}
        }
    }

    /// Two bits say what follows, six are the signed count.
    fn queue_motion(&mut self, kind: u8, mut counts: i32) {
        while counts != 0 {
            let step = counts.clamp(-32, 31);
            self.queue(kind | (step & 0x3F) as u8);
            counts -= step;
        }
    }

    fn queue(&mut self, byte: u8) {
        if self.fifo.len() < FIFO_BYTES {
            self.fifo.push_back(byte);
        }
    }

    pub(crate) fn button(&mut self, button: crate::amx_mouse::MouseButton, pressed: bool) {
        use crate::amx_mouse::MouseButton;
        match self.pointer {
            Some(Pointer::Symbiface) => {
                let bit = match button {
                    MouseButton::Left => 1,
                    MouseButton::Right => 2,
                    MouseButton::Middle => 4,
                };
                let buttons = if pressed {
                    self.buttons | bit
                } else {
                    self.buttons & !bit
                };
                if buttons != self.buttons {
                    self.buttons = buttons;
                    self.queue(0xC0 | buttons);
                }
            }
            Some(_) if button == MouseButton::Left => self.trigger = pressed,
            _ => {}
        }
    }

    /// Joystick lines the gun holds low on matrix line 9.
    pub(crate) fn line9_mask(&self) -> u8 {
        if self.pointer == Some(Pointer::TrojanPhazer) && self.trigger {
            !0x10
        } else {
            0xFF
        }
    }

    /// Follows the beam by one character; the address to latch when it passes the sensor.
    pub(crate) fn beam(&mut self, clock: &CharClock) -> Option<u16> {
        let aimed = match self.pointer? {
            Pointer::Symbiface => return None,
            Pointer::LightPen => true,
            Pointer::MagnumPhaser | Pointer::TrojanPhazer => self.trigger,
        };
        let (hsync, vsync) = std::mem::replace(&mut self.syncs, (clock.hsync, clock.vsync));
        if clock.vsync && !vsync {
            self.beam.1 = 0;
        } else if clock.c0 == 0 {
            self.beam.1 += 1;
        }
        if clock.hsync && !hsync {
            self.beam.0 = 0;
        } else {
            self.beam.0 += 1;
        }
        let at = (
            self.aim.0 as usize / 16 + HSYNC_TO_WINDOW_CHARS,
            self.aim.1 as usize + VSYNC_TO_WINDOW_LINES,
        );
        (aimed && clock.display && self.beam == at).then(|| latched(clock.ma))
    }

    /// An I/O write any of them may see; `true` when the Magnum Phaser strobes LPEN.
    pub(crate) fn write_io(&mut self, port: u16, value: u8) -> bool {
        // A12 low: the printer's latch, bit 7 the strobe (inverted on the way out).
        if port & 0x1000 == 0
            && let Some((printed, strobe)) = &mut self.printer
        {
            let now = value & 0x80 != 0;
            if now && !*strobe && printed.len() < PRINTED_LIMIT {
                printed.push(value & 0x7F);
            }
            *strobe = now;
        }
        if let Some(multiface) = &mut self.multiface {
            multiface.write_io(port, value);
        }
        if port & 0xFFFC == 0xFD20
            && let Some(net) = &self.net4cpc
        {
            net.lock()
                .unwrap_or_else(|e| e.into_inner())
                .write(port as u8 & 3, value);
        }
        if port == 0xFBFE && self.pointer == Some(Pointer::MagnumPhaser) {
            let now = value & 0x80 != 0;
            return now && !std::mem::replace(&mut self.phaser_line, now) && !self.trigger;
        }
        false
    }

    pub(crate) fn read_io(&mut self, port: u16) -> Option<u8> {
        if matches!(port, 0xFD10 | 0xFD18) && self.pointer == Some(Pointer::Symbiface) {
            return Some(self.fifo.pop_front().unwrap_or(0));
        }
        if port & 0xFFFC == 0xFD20
            && let Some(net) = &self.net4cpc
        {
            return Some(
                net.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .read(port as u8 & 3),
            );
        }
        None
    }

    pub(crate) fn plug_printer(&mut self) {
        self.printer = Some((Vec::new(), false));
    }

    pub(crate) fn printed(&self) -> Option<&[u8]> {
        self.printer.as_ref().map(|(printed, _)| &printed[..])
    }
}

/// The address the CRTC keeps when LPEN rises at the character `ma`.
pub(crate) fn latched(ma: u16) -> u16 {
    ma.wrapping_add(LATCH_DELAY_CHARS) & 0x3FFF
}

/// Size of the Multiface's ROM and of its RAM.
pub const MULTIFACE_ROM_SIZE: usize = 0x2000;

/// The Multiface Two: 8K of ROM at `&0000` and 8K of RAM at `&2000`, paged in by its red button's NMI or by a write to `&FEE8` and
/// out by one to `&FEEA`. It keeps the last writes to the write-only chips in its RAM, where its ROM looks for them.
#[derive(Debug, Clone)]
pub(crate) struct Multiface {
    rom: Vec<u8>,
    pub(crate) state: MultifaceState,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct MultifaceState {
    ram: Vec<u8>,
    paged: bool,
    /// After a session `&FEE8` does nothing until a reset, so that a program cannot find it.
    hidden: bool,
    session: Session,
}

/// The ROM runs through `&0065` when it starts and just before it returns to the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Session {
    None,
    /// The button is pressed, the NMI not taken.
    Pressed,
    Entered,
    Menu,
    Leaving,
}

impl Multiface {
    pub(crate) fn new(rom: Vec<u8>) -> Result<Self, String> {
        if rom.len() != MULTIFACE_ROM_SIZE {
            return Err(format!(
                "the Multiface Two's ROM is {MULTIFACE_ROM_SIZE} bytes, not {}",
                rom.len()
            ));
        }
        Ok(Self {
            rom,
            state: MultifaceState {
                ram: vec![0; MULTIFACE_ROM_SIZE],
                paged: false,
                hidden: false,
                session: Session::None,
            },
        })
    }

    pub(crate) fn restore(&mut self, state: MultifaceState) -> Result<(), String> {
        if state.ram.len() != MULTIFACE_ROM_SIZE {
            return Err("the save state's Multiface RAM has a wrong size".to_string());
        }
        self.state = state;
        Ok(())
    }

    /// The red button. `true` when it raises the NMI: not while its own menu runs.
    pub(crate) fn press(&mut self) -> bool {
        let state = &mut self.state;
        let free = !state.paged && state.session == Session::None;
        if free {
            state.session = Session::Pressed;
        }
        free
    }

    pub(crate) fn reset(&mut self) {
        self.state.paged = false;
        self.state.hidden = false;
        self.state.session = Session::None;
    }

    /// The CPU is about to fetch an instruction at `pc`.
    pub(crate) fn fetch(&mut self, pc: u16) {
        let state = &mut self.state;
        state.session = match (pc, state.session) {
            (0x0066, Session::Pressed) => {
                state.paged = true;
                state.hidden = false;
                Session::Entered
            }
            (0x0065, Session::Entered) if state.paged => Session::Menu,
            (0x0065, Session::Menu) if state.paged => Session::Leaving,
            (_, session) => session,
        };
    }

    pub(crate) fn read(&self, address: u16) -> Option<u8> {
        if !self.state.paged {
            return None;
        }
        match address {
            0x0000..=0x1FFF => Some(self.rom[usize::from(address)]),
            0x2000..=0x3FFF => Some(self.state.ram[usize::from(address & 0x1FFF)]),
            _ => None,
        }
    }

    /// `true` when the byte went into its RAM.
    pub(crate) fn write(&mut self, address: u16, value: u8) -> bool {
        let taken = self.state.paged && matches!(address, 0x2000..=0x3FFF);
        if taken {
            self.state.ram[usize::from(address & 0x1FFF)] = value;
        }
        taken
    }

    fn write_io(&mut self, port: u16, value: u8) {
        let state = &mut self.state;
        match port {
            0xFEE8 if !state.hidden => state.paged = true,
            0xFEEA => {
                state.paged = false;
                if state.session == Session::Leaving {
                    state.session = Session::None;
                    state.hidden = true;
                }
            }
            _ => {}
        }
        // Where its ROM reads each chip's last value, as addresses with its RAM paged in.
        let mut keep = |address: u16| state.ram[usize::from(address & 0x1FFF)] = value;
        if port & 0xC000 == 0x4000 {
            match value >> 6 {
                0 => keep(0x3FCF),
                1 => {
                    let pen = state.ram[0x1FCF];
                    let cell = if pen & 0x10 != 0 {
                        0x1FDF
                    } else {
                        0x1F90 | usize::from(pen & 0x0F)
                    };
                    state.ram[cell] = value;
                }
                2 => keep(0x3FEF),
                _ => {}
            }
        }
        let mut keep = |address: u16| state.ram[usize::from(address & 0x1FFF)] = value;
        if port & 0x8000 == 0 && value >> 6 == 3 {
            keep(0x3FFF);
        }
        // The 8255's mode, not its bit set and reset of port C.
        if port & 0x0B00 == 0x0300 && value & 0x80 != 0 {
            keep(0x37FF);
        }
        if port & 0x2000 == 0 {
            keep(0x3AAC);
        }
        match port & 0x4300 {
            0x0000 => keep(0x3CFF),
            0x0100 => {
                let register = usize::from(state.ram[0x1CFF] & 0x0F);
                state.ram[0x1DB0 | register] = value;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amx_mouse::MouseButton;
    use crate::{Cpc, Model};
    use machine::{Bus, Machine};

    /// The firmware's screen (40 x 25, R12/R13 = &3000), the CPU looping in RAM.
    fn cpc() -> Cpc {
        let mut cpc = Cpc::new(vec![0; crate::ROM_IMAGE_SIZE_464], Model::Cpc464).unwrap();
        let registers = [63, 40, 46, 0x8E, 38, 0, 25, 30, 0, 7, 0, 0, 0x30, 0];
        for (register, value) in registers.into_iter().enumerate() {
            cpc.bus.write_io(0xBC00, register as u8);
            cpc.bus.write_io(0xBD00, value);
        }
        cpc.load(0x8000, &[0xF3, 0x18, 0xFE]);
        cpc.set_pc(0x8000);
        cpc
    }

    fn frames(cpc: &mut Cpc, count: u32) {
        let mut left = count * 79_872;
        while left > 0 {
            left = left.saturating_sub(cpc.step());
        }
    }

    fn pen_address(cpc: &mut Cpc) -> u16 {
        let mut read = |register| {
            cpc.bus.write_io(0xBC00, register);
            u16::from(cpc.bus.read_io(0xBF00))
        };
        read(16) << 8 | read(17)
    }

    #[test]
    fn a_light_pen_gives_the_address_under_it() {
        let mut cpc = cpc();
        cpc.set_pointer(Some(Pointer::LightPen));
        frames(&mut cpc, 3);
        // The middle of the picture: column 24 of 48, 4 of them border; line 144, 44 of them border.
        assert_eq!(pen_address(&mut cpc), 0x3000 + 12 * 40 + 20 + 4);
        cpc.mouse_motion(16, 8);
        frames(&mut cpc, 1);
        assert_eq!(pen_address(&mut cpc), 0x3000 + 13 * 40 + 22 + 4);
    }

    #[test]
    fn the_guns_show_their_triggers() {
        let mut cpc = cpc();
        cpc.set_pointer(Some(Pointer::MagnumPhaser));
        frames(&mut cpc, 3);
        assert_eq!(pen_address(&mut cpc), 0, "nothing until the trigger");
        let strobe = |cpc: &mut Cpc| {
            cpc.bus.write_io(0xFBFE, 0);
            cpc.bus.write_io(0xFBFE, 0x80);
            pen_address(cpc)
        };
        assert_ne!(strobe(&mut cpc), 0, "up: the port reaches LPEN");
        cpc.mouse_button(MouseButton::Left, true);
        frames(&mut cpc, 2);
        let aimed = 0x3000 + 12 * 40 + 24;
        assert_eq!(pen_address(&mut cpc), aimed);
        assert_eq!(strobe(&mut cpc), aimed, "down: it does not");

        cpc.set_pointer(Some(Pointer::TrojanPhazer));
        assert_eq!(cpc.bus.peripherals.line9_mask(), 0xEF);
        cpc.mouse_button(MouseButton::Left, false);
        assert_eq!(cpc.bus.peripherals.line9_mask(), 0xFF);
    }

    #[test]
    fn the_symbiface_mouse_queues_what_changed() {
        let mut cpc = cpc();
        cpc.set_pointer(Some(Pointer::Symbiface));
        cpc.mouse_motion(40, 3);
        cpc.mouse_button(MouseButton::Right, true);
        let bytes = [(); 5].map(|()| cpc.bus.read_io(0xFD10));
        assert_eq!(bytes, [0x40 | 31, 0x40 | 9, 0x80 | 0x3D, 0xC2, 0]);
    }

    #[test]
    fn the_printer_takes_a_byte_a_strobe() {
        let mut cpc = cpc();
        let busy = |cpc: &mut Cpc| cpc.bus.read_io(0xF500) & 0x40 != 0;
        cpc.bus.write_io(0xF700, 0x82);
        assert!(busy(&mut cpc), "without a printer");
        cpc.attach_printer();
        assert!(!busy(&mut cpc));
        for byte in *b"OK\r" {
            for value in [byte, byte | 0x80, byte] {
                cpc.bus.write_io(0xEF00, value);
            }
        }
        assert_eq!(cpc.printed(), Some(&b"OK\r"[..]));
    }

    #[test]
    fn the_multiface_pages_in_for_its_nmi_and_hides_afterwards() {
        let mut rom = vec![0; MULTIFACE_ROM_SIZE];
        // &0065: RET; &0066: CALL &0065, CALL &0065, JP &2000
        rom[0x65..0x70].copy_from_slice(&[0xC9, 0xCD, 0x65, 0, 0xCD, 0x65, 0, 0xC3, 0, 0x20, 0]);
        let mut cpc = cpc();
        cpc.attach_multiface(rom.clone()).unwrap();
        cpc.bus.write_io(0x7F00, 0x10);
        cpc.bus.write_io(0x7F00, 0x54);
        cpc.bus.write_io(0xDF00, 7);
        cpc.bus.write_io(0xFEE8, 0);
        assert_eq!(cpc.read_memory(0x3FDF), 0x54, "the border's ink");
        assert_eq!(cpc.read_memory(0x3AAC), 7);
        // LD BC,&FEEA; OUT (C),C in its RAM leaves; the RET is the program's own memory.
        for (n, byte) in [0x01, 0xEA, 0xFE, 0xED, 0x49].into_iter().enumerate() {
            cpc.bus.write(0x2000 + n as u16, byte);
        }
        cpc.bus.write_io(0xFEEA, 0);
        cpc.bus.write_io(0x7F00, 0x8D);
        cpc.load(0x2005, &[0xED, 0x45]);
        cpc.cpu.sp = 0xBFF0;
        assert!(cpc.press_multiface());
        cpc.step();
        cpc.step();
        let saved = cpc.save_state();
        assert_eq!(cpc.read_memory(0x66), 0xCD);
        for _ in 0..12 {
            cpc.step();
        }
        assert_eq!(cpc.pc(), 0x8001, "back in the program");
        cpc.bus.write_io(0xFEE8, 0);
        assert_ne!(cpc.read_memory(0x66), 0xCD, "hidden");

        let mut other = self::cpc();
        assert!(other.load_state(&saved).is_err());
        other.attach_multiface(rom).unwrap();
        other.load_state(&saved).unwrap();
        assert_eq!(other.read_memory(0x66), 0xCD);
    }
}
