//! Save states: everything that changes while the machine runs, tied to its cartridge and start-up ROM.

use machine_shell::Resampler;
use machine_shell::envelope::{Label, contents, open, seal};
use serde::{Deserialize, Serialize};
use sm83::Cpu;

use crate::apu::Apu;
use crate::ppu::Ppu;
use crate::{DMA_IDLE, GameBoy, Io, cart};

#[derive(Serialize, Deserialize)]
struct Payload {
    cpu: Cpu,
    ppu: Ppu,
    apu: Apu,
    io: Io,
    cart: cart::State,
    sound: [Resampler; 2],
}

fn label(m: &GameBoy) -> Label<'static> {
    let boot = m.sys.boot_rom.as_deref().unwrap_or_default();
    Label {
        machine: "gameboy",
        schema: 1,
        contents: contents(&[m.sys.cart.rom(), boot, &[m.sys.model as u8]]),
    }
}

impl GameBoy {
    pub fn save_state(&self) -> Vec<u8> {
        let s = &self.sys;
        seal(
            label(self),
            &Payload {
                cpu: self.cpu,
                ppu: s.ppu.clone(),
                apu: s.apu.clone(),
                io: s.io.clone(),
                cart: s.cart.state.clone(),
                sound: s.sound.clone(),
            },
        )
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let p: Payload = open(label(self), bytes)?;
        let s = &mut self.sys;
        let damaged = |what: String| format!("the state file is damaged: {what}");
        p.ppu.check_state(&s.ppu).map_err(damaged)?;
        p.apu.check_state().map_err(damaged)?;
        s.cart.check_state(&p.cart).map_err(damaged)?;
        for (new, now) in p.sound.iter().zip(&s.sound) {
            new.check_state(now).map_err(damaged)?;
        }
        let io = &p.io;
        if io.ram.len() != s.io.ram.len()
            || io.high.len() != s.io.high.len()
            || io.dma_next > DMA_IDLE
            || io.ram_bank > 7
            || io.hdma_on && io.hdma_left == 0
        {
            return Err(damaged(
                "the machine's registers are out of range".to_string(),
            ));
        }
        let hidden = s.ppu.hidden_layers;
        self.cpu = p.cpu;
        (s.ppu, s.apu, s.io, s.cart.state, s.sound) = (p.ppu, p.apu, p.io, p.cart, p.sound);
        s.ppu.hidden_layers = hidden;
        Ok(())
    }
}
