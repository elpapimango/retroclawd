//! The board's state as bytes. The ROMs are not in it: a state goes back into a board built from the same game.

use crate::{Cps2, LINE, LINES, MASTER_HZ, bus::OBJECT_BANK};

/// Far above what a state is: 320 KB of RAM and the chips.
const LIMIT: usize = 1 << 21;

fn config() -> impl bincode::config::Config {
    bincode::config::standard().with_limit::<LIMIT>()
}

impl Cps2 {
    pub fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(self, config()).expect("the board's state encodes")
    }

    /// Takes over a saved state. The bytes are untrusted: nothing changes unless all of them check out.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (mut new, used): (Cps2, usize) = bincode::serde::decode_from_slice(bytes, config())
            .map_err(|e| format!("damaged state: {e}"))?;
        // 2^30 seconds are 34 years: up to there no clock wraps
        let fits = new.clock < 1 << 53 && {
            let now = new.now();
            let next = |at: u64| at > now && at - now <= LINE;
            used == bytes.len()
                && u64::from(new.line) < LINES
                && next(new.next_line)
                && new
                    .raster_at
                    .is_none_or(|at| at > now && at - now <= MASTER_HZ)
                && new.latched.objects.len() == OBJECT_BANK
                && new.bus.fits(now)
                && new.sound.fits(&self.sound, now)
        };
        if !fits {
            return Err("damaged state: values out of range".to_string());
        }
        new.bus.attach(&self.bus);
        new.sound.attach(&self.sound);
        new.fixed = self.fixed.clone();
        if let Some(fixed) = &mut new.fixed {
            fixed.video.restart();
        }
        *self = new;
        Ok(())
    }
}
