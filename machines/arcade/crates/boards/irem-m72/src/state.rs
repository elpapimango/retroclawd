//! The board's state as bytes. The ROMs are not in it: a state goes back into a board built from the same game.

use crate::{LINE_CLOCKS, LINES, M72};

/// Far above what a state is: 200 KB of RAM and the chips.
const LIMIT: usize = 1 << 21;

fn config() -> impl bincode::config::Config {
    bincode::config::standard().with_limit::<LIMIT>()
}

impl M72 {
    pub fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(self, config()).expect("the board's state encodes")
    }

    /// Takes over a saved state. The bytes are untrusted: nothing changes unless all of them check out.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (mut new, used): (M72, usize) = bincode::serde::decode_from_slice(bytes, config())
            .map_err(|e| format!("damaged state: {e}"))?;
        let fits = used == bytes.len()
            // 2^62 clocks are thousands of years: beyond that the counters could wrap
            && new.bus.clock < 1 << 62
            && new.cpu.valid()
            && new.cpu.v35.is_some() == self.cpu.v35.is_some()
            && new.bus.fits(&self.bus)
            && u64::from(new.line) < LINES
            && new.next_line_at > new.bus.clock
            && new.next_line_at - new.bus.clock <= LINE_CLOCKS;
        if !fits {
            return Err("damaged state: values out of range".to_string());
        }
        new.bus.attach(&self.bus);
        new.game = self.game.clone();
        *self = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{LINES, M72, tests::regions};

    /// A debugger can stop the board, and save it, anywhere in a frame.
    #[test]
    fn a_state_saved_at_any_line_loads() {
        for game in [
            "rtype",
            "nspirit",
            "dbreedm72",
            "hharry",
            "airduel",
            "kengo",
        ] {
            let mut machine = M72::new(game, &regions()).unwrap();
            for _ in 0..if game == "nspirit" { 2 * LINES } else { 40 } {
                let line = machine.line;
                while machine.line == line {
                    machine.step();
                }
                let state = machine.save_state();
                machine.load_state(&state).unwrap();
            }
        }
    }

    #[test]
    fn a_state_with_impossible_values_or_from_another_board_is_refused() {
        let mut machine = M72::new("nspirit", &regions()).unwrap();
        let good = machine.clone();
        machine.next_line_at += 1 << 40;
        let bad = machine.save_state();
        machine = good;
        assert!(machine.load_state(&bad).is_err());
        assert!(machine.load_state(&[]).is_err());
        for other in ["hharry", "airduel", "rtype", "kengo"] {
            let other = M72::new(other, &regions()).unwrap();
            assert!(machine.load_state(&other.save_state()).is_err());
        }
    }

    /// Whatever a state holds, it is refused or the board goes on.
    #[test]
    fn a_state_with_any_byte_changed_does_not_stop_the_program() {
        for game in ["kengo", "nspirit"] {
            let mut machine = M72::new(game, &regions()).unwrap();
            for _ in 0..200 {
                machine.step();
            }
            let good = machine.save_state();
            // the processor comes first; the rest is mostly RAM
            for at in (0..1400)
                .step_by(13)
                .chain((1400..good.len()).step_by(29_999))
            {
                for value in [0x00, 0x7F, 0xFB, 0xFC, 0xFF] {
                    let mut bad = good.clone();
                    bad[at] = value;
                    if machine.load_state(&bad).is_ok() {
                        for _ in 0..20 {
                            machine.step();
                        }
                    }
                }
            }
        }
    }
}
