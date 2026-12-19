//! Reverse debugging by checkpoints and replay (issue 106).
//!
//! Saving a full machine state before every instruction costs far too much memory, and free running saved nothing. Instead
//! the debugger counts every instruction it runs and keeps (a) a checkpoint, a saved state, every `CHECKPOINT_EVERY`
//! instructions, in a ring limited by bytes, and (b) a log of everything that reached the machine from outside between
//! instructions (frame interrupts, key events, pokes, register writes), each tagged with the instruction count it came at.
//! Stepping back by `n` restores the newest checkpoint at or before the target and runs the machine forward again to the
//! target, applying the logged events at the same counts. The machine is deterministic, so it lands in the state it had.
//! Anything that reaches the machine and is not logged (a mouse event, a media change, a state load, a reset) ends the
//! timeline: it is cleared, since a replay could no longer be trusted.

use std::collections::VecDeque;

use crate::adapter_bridge::HostedMachine;
use machine::{Addr, Machine};

/// Instructions between two checkpoints.
const CHECKPOINT_EVERY: u64 = 50_000;
/// The checkpoints may hold this many bytes of saved states (the newest one is always kept).
const CHECKPOINT_BYTES: usize = 256 * 1024 * 1024;
/// A long replay leaves a checkpoint this many instructions before its target, so the next step back is short.
const NEAR: u64 = 1_000;
/// The most events kept; the oldest go first (and checkpoints before them stop being usable).
const MAX_EVENTS: usize = 1_000_000;

/// Something that reached the machine between two instructions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// The frame interrupt a running frame starts with.
    Interrupt,
    Key {
        name: String,
        pressed: bool,
    },
    Poke {
        addr: Addr,
        bytes: Vec<u8>,
    },
    SetPc(Addr),
    SetRegister {
        name: String,
        value: u64,
    },
}

struct Checkpoint {
    /// Instructions run when it was taken.
    instr: u64,
    /// Events logged when it was taken: the state already includes them.
    events: u64,
    state: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Timeline {
    /// Instructions run since the timeline began.
    instr: u64,
    checkpoints: VecDeque<Checkpoint>,
    bytes: usize,
    /// `(instruction count, event)`, in order; `dropped` events before the first one were discarded.
    events: VecDeque<(u64, Event)>,
    dropped: u64,
}

impl Timeline {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Forgets everything: the machine changed in a way a replay cannot repeat.
    pub(crate) fn clear(&mut self) {
        self.instr = 0;
        self.checkpoints.clear();
        self.bytes = 0;
        self.events.clear();
        self.dropped = 0;
    }

    /// How many instructions back a step back can reach.
    pub(crate) fn depth(&self) -> u64 {
        self.checkpoints
            .front()
            .map_or(0, |c| self.instr.saturating_sub(c.instr))
    }

    /// Instructions run so far (the timeline's position).
    #[cfg(test)]
    pub(crate) fn position(&self) -> u64 {
        self.instr
    }

    /// Logs something done to the machine now. Call it right after doing it.
    pub(crate) fn log(&mut self, event: Event) {
        self.events.push_back((self.instr, event));
        if self.events.len() > MAX_EVENTS {
            self.events.pop_front();
            self.dropped += 1;
            // A checkpoint that needs the dropped event can no longer be replayed from.
            while self
                .checkpoints
                .front()
                .is_some_and(|c| c.events < self.dropped)
            {
                self.drop_oldest_checkpoint();
            }
        }
    }

    fn drop_oldest_checkpoint(&mut self) {
        if let Some(c) = self.checkpoints.pop_front() {
            self.bytes -= c.state.len();
        }
    }

    /// Takes a checkpoint when the newest is `CHECKPOINT_EVERY` instructions old (or there is none). Call it before an
    /// instruction runs.
    pub(crate) fn before_step(&mut self, machine: &HostedMachine) {
        let due = self
            .checkpoints
            .back()
            .is_none_or(|c| self.instr - c.instr >= CHECKPOINT_EVERY);
        if due {
            self.checkpoint(machine);
        }
        self.instr += 1;
    }

    /// Takes a checkpoint now unless one is already there for this instruction count.
    pub(crate) fn checkpoint(&mut self, machine: &HostedMachine) {
        if self.checkpoints.back().is_some_and(|c| {
            c.instr == self.instr && c.events == self.dropped + self.events.len() as u64
        }) {
            return;
        }
        let state = machine.save_state();
        self.bytes += state.len();
        self.checkpoints.push_back(Checkpoint {
            instr: self.instr,
            events: self.dropped + self.events.len() as u64,
            state,
        });
        while self.bytes > CHECKPOINT_BYTES && self.checkpoints.len() > 1 {
            self.drop_oldest_checkpoint();
        }
        // Events before the oldest checkpoint can never be replayed again.
        let keep_from = self.checkpoints.front().map_or(0, |c| c.events);
        while self.dropped < keep_from {
            self.events.pop_front();
            self.dropped += 1;
        }
    }

    /// Puts the machine back to the latest earlier instruction count at which `hit` is true (before that instruction runs),
    /// looking at the newest history first. Nothing changes when there is none.
    pub(crate) fn back_until(
        &mut self,
        machine: &mut HostedMachine,
        hit: &mut dyn FnMut(&HostedMachine) -> bool,
    ) -> Result<(), String> {
        let mut limit = self.instr;
        let mut found = None;
        let mut scanned = false;
        for at in (0..self.checkpoints.len()).rev() {
            let start = self.checkpoints[at].instr;
            if start >= limit {
                continue;
            }
            scanned = true;
            machine.load_state(&self.checkpoints[at].state)?;
            let mut next = (self.checkpoints[at].events - self.dropped) as usize;
            let mut now = start;
            let mut last = None;
            while now < limit {
                while let Some((when, event)) = self.events.get(next) {
                    if *when != now {
                        break;
                    }
                    apply(machine, event);
                    next += 1;
                }
                if hit(machine) {
                    last = Some(now);
                }
                machine.step();
                now += 1;
            }
            if last.is_some() {
                found = last;
                break;
            }
            limit = start;
        }
        if !scanned {
            return Err("no reverse history available".to_string());
        }
        match found {
            Some(at) => self.back(machine, self.instr - at),
            None => {
                // The scan moved the machine: put it back where it was.
                self.back(machine, 0)?;
                Err("no earlier breakpoint hit in the reverse history".to_string())
            }
        }
    }

    /// Puts the machine `steps` instructions back. Nothing changes when it cannot.
    pub(crate) fn back(&mut self, machine: &mut HostedMachine, steps: u64) -> Result<(), String> {
        let target = self
            .instr
            .checked_sub(steps)
            .ok_or("no reverse history available")?;
        let at = self
            .checkpoints
            .iter()
            .rposition(|c| c.instr <= target)
            .ok_or("no reverse history available")?;
        machine.load_state(&self.checkpoints[at].state)?;
        // Later checkpoints and events belong to a future that will not happen again.
        while self.checkpoints.len() > at + 1 {
            if let Some(c) = self.checkpoints.pop_back() {
                self.bytes -= c.state.len();
            }
        }
        let mut next = self.checkpoints[at].events - self.dropped;
        let mut now = self.checkpoints[at].instr;
        let near = target.saturating_sub(NEAR);
        let leave_near = near > now + NEAR;
        loop {
            while let Some((when, event)) = self.events.get(next as usize) {
                if *when != now {
                    break;
                }
                apply(machine, event);
                next += 1;
            }
            if now == target {
                break;
            }
            if leave_near && now == near {
                let state = machine.save_state();
                self.bytes += state.len();
                self.checkpoints.push_back(Checkpoint {
                    instr: now,
                    events: self.dropped + next,
                    state,
                });
            }
            machine.step();
            now += 1;
        }
        self.events.truncate(next as usize);
        self.instr = target;
        // Side effects of the replayed instructions that nobody asked for.
        let _ = machine.take_frame_end();
        let _ = machine.take_port_hit();
        Ok(())
    }
}

/// Does to the machine what the event recorded.
pub(crate) fn apply(machine: &mut HostedMachine, event: &Event) {
    match event {
        Event::Interrupt => machine.request_interrupt(),
        Event::Key { name, pressed } => machine.key_event_name(name, *pressed),
        Event::Poke { addr, bytes } => {
            machine.load(*addr, bytes);
        }
        Event::SetPc(addr) => machine.set_pc(*addr),
        Event::SetRegister { name, value } => {
            let _ = machine.set_register(name, *value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adapter_api::MachineCreateRequest;

    fn stub() -> HostedMachine {
        crate::adapter_bridge::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine")
    }

    fn run(t: &mut Timeline, m: &mut HostedMachine, n: u64) {
        for _ in 0..n {
            t.before_step(m);
            m.step();
        }
    }

    /// Far from any checkpoint, back lands exactly where the machine was that many instructions ago.
    #[test]
    fn back_replays_from_the_checkpoint_to_the_exact_instruction() {
        let (mut t, mut m) = (Timeline::new(), stub());
        let start = m.pc();
        run(&mut t, &mut m, 120_000);
        assert_eq!(m.pc(), start.wrapping_add(120_000) & 0xFFFF);
        t.back(&mut m, 1).unwrap();
        assert_eq!(m.pc(), start.wrapping_add(119_999) & 0xFFFF);
        t.back(&mut m, 70_001).unwrap();
        assert_eq!(m.pc(), start.wrapping_add(49_998) & 0xFFFF);
        assert_eq!(t.position(), 49_998);
        // and forward again gives the same
        run(&mut t, &mut m, 2);
        assert_eq!(m.pc(), start.wrapping_add(50_000) & 0xFFFF);
    }

    /// An event logged at an instruction count happens again, at the same place, when the machine is replayed past it.
    #[test]
    fn logged_events_are_applied_again_at_their_instruction() {
        let (mut t, mut m) = (Timeline::new(), stub());
        run(&mut t, &mut m, 1000);
        m.set_pc(0x2000);
        t.log(Event::SetPc(0x2000));
        run(&mut t, &mut m, 500);
        assert_eq!(m.pc(), 0x2000 + 500);
        t.back(&mut m, 100).unwrap();
        assert_eq!(m.pc(), 0x2000 + 400);
        // before the event the original line is still there
        t.back(&mut m, 500).unwrap();
        assert_eq!(t.position(), 900);
        assert_eq!(m.pc(), 0x0100 + 900);
    }

    /// Reverse-continue lands on the latest earlier instruction a predicate accepts, however far back its checkpoint is.
    #[test]
    fn back_until_finds_the_latest_earlier_hit() {
        let (mut t, mut m) = (Timeline::new(), stub());
        let start = m.pc();
        run(&mut t, &mut m, 130_000);
        let now = m.pc();
        // The stub's pc counts up by one each instruction (and wraps at 16 bits): ask for the pc 60 000 instructions ago.
        let want = start.wrapping_add(70_000) & 0xFFFF;
        t.back_until(&mut m, &mut |machine| machine.pc() == want)
            .unwrap();
        assert_eq!(t.position(), 70_000);
        assert_eq!(m.pc(), want);
        // nothing earlier than the oldest history: the machine stays where it was
        let at = (t.position(), m.pc());
        assert!(t.back_until(&mut m, &mut |_| false).is_err());
        assert_eq!((t.position(), m.pc()), at);
        // the instruction the machine is at does not count as an earlier hit
        let _ = now;
        let (mut t, mut m) = (Timeline::new(), stub());
        run(&mut t, &mut m, 5);
        let here = m.pc();
        assert!(
            t.back_until(&mut m, &mut |machine| machine.pc() == here)
                .is_err()
        );
        assert_eq!(m.pc(), here);
    }

    #[test]
    fn nothing_changes_when_there_is_no_history_that_far_back() {
        let (mut t, mut m) = (Timeline::new(), stub());
        assert!(t.back(&mut m, 1).is_err());
        run(&mut t, &mut m, 10);
        let pc = m.pc();
        assert!(t.back(&mut m, 11).is_err());
        assert_eq!(m.pc(), pc);
        t.clear();
        assert!(t.back(&mut m, 1).is_err());
        assert_eq!(t.depth(), 0);
    }

    #[test]
    fn the_states_are_kept_within_their_byte_budget() {
        let (mut t, mut m) = (Timeline::new(), stub());
        run(&mut t, &mut m, CHECKPOINT_EVERY * 5 + 1);
        assert_eq!(t.checkpoints.len(), 6);
        // A long replay leaves a closer checkpoint behind, and a short one does not.
        t.back(&mut m, 40_000).unwrap();
        assert_eq!(t.checkpoints.len(), 6);
        let near = t.checkpoints.back().map(|c| c.instr).unwrap();
        assert_eq!(near, t.position() - NEAR);
        t.back(&mut m, 10).unwrap();
        assert_eq!(t.checkpoints.len(), 6);
        assert_eq!(
            t.bytes,
            t.checkpoints.iter().map(|c| c.state.len()).sum::<usize>()
        );
    }
}
