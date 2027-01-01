//! The board's state as bytes. The ROMs are not in it: a state goes back into a board built from the same game.

use crate::{Cave, FRAME};

/// Far above what a state is: 300 KB of memories, a picture of sprites and a second of sound.
const LIMIT: usize = 1 << 22;

fn config() -> impl bincode::config::Config {
    bincode::config::standard()
        .with_fixed_int_encoding()
        .with_limit::<LIMIT>()
}

impl Cave {
    pub fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(self, config()).expect("the board's state encodes")
    }

    /// Takes over a saved state. The bytes are untrusted: nothing changes unless all of them check out.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (mut new, used): (Cave, usize) = bincode::serde::decode_from_slice(bytes, config())
            .map_err(|e| format!("damaged state: {e}"))?;
        // 2^53 clocks are 17 years: up to there none wraps
        let fits = new.clock < 1 << 53 && {
            let now = new.clock;
            let next = |at: u64| at > now && at - now <= 2 * FRAME;
            used == bytes.len()
                && [new.frame_ends, new.sprites_at, new.bus.vblank_starts]
                    .into_iter()
                    .all(next)
                && new.reset_at.is_none_or(next)
                && new.sprites.len() == self.sprites.len()
                && new.bus.attach(&self.bus, now)
        };
        if !fits {
            return Err("damaged state: values out of range".to_string());
        }
        new.fixed = self.fixed.clone();
        new.hurry = self.hurry;
        *self = new;
        Ok(())
    }
}
