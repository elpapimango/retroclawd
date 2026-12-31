//! Save states: everything that changes while the machine runs, tied to its BIOS and cartridges.

use ay_3_8910::Ay3_8910;
use machine_shell::Resampler;
use machine_shell::envelope::{Label, contents, open, seal};
use serde::{Deserialize, Serialize};
use sms_vdp::Vdp;
use z80::Cpu;

use crate::cart::{Cart, CartState};
use crate::tape::Position;
use crate::{CLOCK_HZ, LINE_CYCLES, Msx, RAM_SIZE};

#[derive(Serialize, Deserialize)]
struct Payload {
    cpu: Cpu,
    vdp: Vdp,
    psg: Ay3_8910,
    psg_clock: u32,
    sound: Resampler,
    ram: Vec<u8>,
    carts: [Option<CartState>; 2],
    /// The tape's CRC and where it is.
    tape: Option<(u32, Position)>,
    slots: u8,
    port_c: u8,
    ppi_mode: u8,
    line: u16,
    line_cycle: u32,
}

fn label(m: &Msx) -> Label<'static> {
    let rom = |n: usize| m.sys.carts[n].as_ref().map_or(&[][..], Cart::rom);
    Label {
        machine: "msx1",
        schema: 1,
        contents: contents(&[&m.sys.bios, rom(0), rom(1), &[m.sys.tv as u8]]),
    }
}

impl Msx {
    pub fn save_state(&self) -> Vec<u8> {
        let s = &self.sys;
        let cart = |n: usize| s.carts[n].as_ref().map(|c| c.state.clone());
        seal(
            label(self),
            &Payload {
                cpu: self.cpu,
                vdp: s.vdp.clone(),
                psg: s.psg.clone(),
                psg_clock: s.psg_clock,
                sound: s.sound.clone(),
                ram: s.ram.clone(),
                carts: [cart(0), cart(1)],
                tape: s.tape.as_ref().map(|t| (t.crc, t.position)),
                slots: s.slots,
                port_c: s.port_c,
                ppi_mode: s.ppi_mode,
                line: s.line,
                line_cycle: s.line_cycle,
            },
        )
    }

    /// The tape is not in the state: its position is taken when the same tape is in the recorder, else the recorder stays as it is.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let p: Payload = open(label(self), bytes)?;
        let s = &mut self.sys;
        let damaged = |what: String| format!("the state file is damaged: {what}");
        p.vdp.check_state().map_err(|e| damaged(e.0.to_string()))?;
        if p.vdp.model() != s.vdp.model() {
            return Err(damaged("another video chip".to_string()));
        }
        p.psg.check_state().map_err(damaged)?;
        p.sound.check_state(&s.sound).map_err(damaged)?;
        for (cart, state) in s.carts.iter().zip(&p.carts) {
            match (cart, state) {
                (None, None) => {}
                (Some(cart), Some(state)) => cart.check_state(state).map_err(damaged)?,
                _ => return Err(damaged("the cartridges do not fit".to_string())),
            }
        }
        if p.ram.len() != RAM_SIZE
            || p.psg_clock > 1
            || p.line >= s.tv.lines()
            || p.line_cycle >= LINE_CYCLES
        {
            return Err(damaged(
                "the machine's position is out of range".to_string(),
            ));
        }
        if let (Some(tape), Some((crc, position))) = (&mut s.tape, p.tape)
            && tape.crc == crc
        {
            if !tape.check(&position, CLOCK_HZ) {
                return Err(damaged("the tape's position".to_string()));
            }
            tape.position = position;
        }
        self.cpu = p.cpu;
        for (cart, state) in s.carts.iter_mut().zip(p.carts) {
            if let (Some(cart), Some(state)) = (cart, state) {
                cart.state = state;
            }
        }
        (s.vdp, s.psg, s.psg_clock, s.sound, s.ram) = (p.vdp, p.psg, p.psg_clock, p.sound, p.ram);
        (s.slots, s.port_c, s.ppi_mode, s.line, s.line_cycle) =
            (p.slots, p.port_c, p.ppi_mode, p.line, p.line_cycle);
        Ok(())
    }
}
