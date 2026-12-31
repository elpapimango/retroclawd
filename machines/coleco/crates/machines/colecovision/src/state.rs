//! Save states: everything that changes while the machine runs, tied to its BIOS and cartridge.

use machine_shell::Resampler;
use machine_shell::envelope::{Label, contents, open, seal};
use serde::{Deserialize, Serialize};
use sms_vdp::Vdp;
use sn76489::{Psg, Variant};
use z80::Cpu;

use crate::{Cart, ColecoVision, LINE_CYCLES, PSG_STEP, RAM_SIZE};

#[derive(Serialize, Deserialize)]
struct Payload {
    cpu: Cpu,
    vdp: Vdp,
    psg: Psg,
    sound: Resampler,
    ram: Vec<u8>,
    bank: u8,
    sticks: bool,
    line: u16,
    line_cycle: u32,
    psg_clocks: u32,
    nmi_line: bool,
}

fn label(m: &ColecoVision) -> Label<'static> {
    let cart = m.sys.cart.as_ref().map_or(&[][..], Cart::rom);
    Label {
        machine: "colecovision",
        schema: 1,
        contents: contents(&[&m.sys.bios, cart, &[m.sys.tv as u8]]),
    }
}

impl ColecoVision {
    pub fn save_state(&self) -> Vec<u8> {
        let s = &self.sys;
        seal(
            label(self),
            &Payload {
                cpu: self.cpu,
                vdp: s.vdp.clone(),
                psg: s.psg.clone(),
                sound: s.sound.clone(),
                ram: s.ram.to_vec(),
                bank: s.cart.as_ref().map_or(0, |c| c.bank),
                sticks: s.sticks,
                line: s.line,
                line_cycle: s.line_cycle,
                psg_clocks: s.psg_clocks,
                nmi_line: s.nmi_line,
            },
        )
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut p: Payload = open(label(self), bytes)?;
        let s = &mut self.sys;
        let damaged = |what: String| format!("the state file is damaged: {what}");
        p.vdp.check_state().map_err(|e| damaged(e.0.to_string()))?;
        if p.vdp.model() != s.vdp.model() {
            return Err(damaged("another video chip".to_string()));
        }
        p.psg.validate().map_err(damaged)?;
        p.sound.check_state(&s.sound).map_err(damaged)?;
        let banks = s.cart.as_ref().map_or(1, |c| c.banks().max(1));
        let ram: [u8; RAM_SIZE] = p
            .ram
            .try_into()
            .map_err(|_| damaged("the RAM's size".to_string()))?;
        if usize::from(p.bank) >= banks
            || p.line >= s.tv.lines()
            || p.line_cycle >= LINE_CYCLES
            || p.psg_clocks >= PSG_STEP
        {
            return Err(damaged(
                "the machine's position is out of range".to_string(),
            ));
        }
        self.cpu = p.cpu;
        p.psg.set_variant(Variant::Ti);
        (s.vdp, s.psg, s.sound, s.ram) = (p.vdp, p.psg, p.sound, ram);
        (s.sticks, s.line, s.line_cycle, s.psg_clocks, s.nmi_line) =
            (p.sticks, p.line, p.line_cycle, p.psg_clocks, p.nmi_line);
        if let Some(cart) = &mut s.cart {
            cart.bank = p.bank;
        }
        Ok(())
    }
}
