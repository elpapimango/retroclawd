//! Save states: everything that changes while the machine runs, the disk with it, tied to the ROMs and the model.

use c64_tape::TapePosition;
use d64::D64;
use machine_shell::Resampler;
use machine_shell::envelope::{Label, contents, open, seal};
use mos6502::Cpu;
use pia_6520::{Pia, PiaControlState};
use serde::{Deserialize, Serialize};
use via6522::Via;

use crate::ieee::Device;
use crate::video::Crtc;
use crate::{Pet, Shifter};

#[derive(Serialize, Deserialize)]
struct Payload {
    cpu: Cpu,
    irq_poll_mask: Option<bool>,
    ram: Vec<u8>,
    screen: Vec<u8>,
    pia1: (Pia, PiaControlState),
    pia2: (Pia, PiaControlState),
    via: Via,
    crtc: Crtc,
    shifter: Shifter,
    sound: Resampler,
    /// The number of pulses of the tape, and where it is.
    tape: Option<(usize, TapePosition)>,
    disk: Option<Vec<u8>>,
    device: Device,
    line: u16,
    line_clock: u32,
}

fn label(m: &Pet) -> Label<'static> {
    let r = &m.sys.roms;
    let model = [m.sys.model as u8];
    Label {
        machine: "pet",
        schema: 1,
        contents: contents(&[&r.basic, &r.editor, &r.kernal, &r.characters, &model]),
    }
}

impl Pet {
    pub fn save_state(&self) -> Vec<u8> {
        let s = &self.sys;
        let pia = |p: &Pia| (p.clone(), p.save_control());
        seal(
            label(self),
            &Payload {
                cpu: self.cpu,
                irq_poll_mask: self.cpu.irq_poll_mask(),
                ram: s.ram.clone(),
                screen: s.screen.clone(),
                pia1: pia(&s.pia1),
                pia2: pia(&s.pia2),
                via: s.via.clone(),
                crtc: s.crtc,
                shifter: s.shifter,
                sound: s.sound.clone(),
                tape: s
                    .tape
                    .as_ref()
                    .map(|t| (t.playback_state().pulses, t.dump_state())),
                disk: s.disk.as_ref().map(D64::to_bytes),
                device: s.device.clone(),
                line: s.line,
                line_clock: s.line_clock,
            },
        )
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut p: Payload = open(label(self), bytes)?;
        let s = &mut self.sys;
        let damaged = |what: String| format!("the state file is damaged: {what}");
        if p.ram.len() != s.ram.len() {
            return Err(format!(
                "the state is of a machine with {} KB of RAM",
                p.ram.len() >> 10
            ));
        }
        if p.screen.len() != s.screen.len() || p.crtc.selected > 31 || !p.device.is_valid() {
            return Err(damaged("the machine's memory or drive".to_string()));
        }
        p.sound.check_state(&s.sound).map_err(damaged)?;
        for (pia, control) in [&mut p.pia1, &mut p.pia2] {
            pia.validate().map_err(damaged)?;
            control.validate(pia).map_err(damaged)?;
            pia.restore_control(control).map_err(damaged)?;
        }
        if p.shifter.running()
            && !(1..=p.shifter.bit_clocks().max(2 * 257)).contains(&p.shifter.clocks)
        {
            return Err(damaged("the sound's position".to_string()));
        }
        let geometry = if s.model.has_crtc() {
            p.crtc.geometry()
        } else {
            crate::DISCRETE
        };
        if p.line > geometry.lines || p.line_clock > 256 {
            return Err(damaged("the raster's position".to_string()));
        }
        let disk = match &p.disk {
            Some(bytes) => {
                Some(D64::parse(bytes).map_err(|e| damaged(format!("the disk: {e:?}")))?)
            }
            None => None,
        };
        // another tape in the recorder stays where it is
        if let (Some(tape), Some((pulses, position))) = (&mut s.tape, p.tape)
            && tape.playback_state().pulses == pulses
        {
            tape.validate_state(&position)
                .map_err(|e| damaged(e.to_string()))?;
            tape.restore_state(position);
        }
        self.cpu = p.cpu;
        self.cpu.restore_irq_poll_mask(p.irq_poll_mask);
        (s.ram, s.screen, s.pia1, s.pia2, s.via) = (p.ram, p.screen, p.pia1.0, p.pia2.0, p.via);
        (s.crtc, s.shifter, s.sound, s.disk, s.device) =
            (p.crtc, p.shifter, p.sound, disk, p.device);
        (s.line, s.line_clock) = (p.line, p.line_clock);
        self.program = None;
        Ok(())
    }
}
