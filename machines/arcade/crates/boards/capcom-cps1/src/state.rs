//! The board's state as bytes. The ROMs are not in it: a state goes back into a board built from the same game.

use crate::{Cps1, LINES, Z80_HZ};

/// Far above what a state is: 320 KB of RAM and the chips.
const LIMIT: usize = 1 << 21;

fn config() -> impl bincode::config::Config {
    bincode::config::standard().with_limit::<LIMIT>()
}

impl Cps1 {
    pub fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(self, config()).expect("the board's state encodes")
    }

    /// Takes over a saved state. The bytes are untrusted: nothing changes unless all of them check out.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (mut new, used): (Cps1, usize) = bincode::serde::decode_from_slice(bytes, config())
            .map_err(|e| format!("damaged state: {e}"))?;
        new.cabinet = self.cabinet;
        let fits = used == bytes.len()
            && new.bus.fits()
            && new.sound.fits()
            && u64::from(new.line) < LINES
            // the Z80 is never left far behind or ahead, or it would run for ever
            && (-(64 * new.clock_hz() as i64)..=64 * Z80_HZ as i64).contains(&new.audio_owed)
            // 2^62 clocks are thousands of years: beyond that the counters could wrap
            && new.clock < 1 << 62
            && new.next_line_at > new.clock
            && new.next_line_at - new.clock <= new.cabinet.line_clocks();
        if !fits {
            return Err("damaged state: values out of range".to_string());
        }
        new.bus.attach(&self.bus);
        new.sound.attach(&self.sound);
        new.video = self.video.clone();
        *self = new;
        Ok(())
    }
}
