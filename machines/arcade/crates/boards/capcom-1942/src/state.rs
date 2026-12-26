//! The board's state as bytes. The ROMs are not in it: a state goes back into a board built from the same game.

use crate::{Capcom1942, LINE_CLOCKS, LINES, MASTER_HZ};

/// Far above what a state is.
const LIMIT: usize = 1 << 20;

fn config() -> impl bincode::config::Config {
    bincode::config::standard().with_limit::<LIMIT>()
}

impl Capcom1942 {
    pub fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(self, config()).expect("the board's state encodes")
    }

    /// Takes over a saved state. The bytes are untrusted: nothing changes unless all of them check out.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (mut new, used): (Capcom1942, usize) =
            bincode::serde::decode_from_slice(bytes, config())
                .map_err(|e| format!("damaged state: {e}"))?;
        let b = &new.bus;
        let s = &new.sound;
        let fits = used == bytes.len()
            && b.ram.len() == self.bus.ram.len()
            && b.sprite_ram.len() == self.bus.sprite_ram.len()
            && b.fg_ram.len() == self.bus.fg_ram.len()
            && b.bg_ram.len() == self.bus.bg_ram.len()
            && b.rom_bank < 4
            && b.palette_bank < 4
            && s.ram.len() == self.sound.ram.len()
            && s.ay.iter().all(|ay| ay.check_state().is_ok())
            && s.owes(new.clock, MASTER_HZ)
            && u64::from(new.line) < LINES
            && new.next_line_at.wrapping_sub(new.clock).wrapping_sub(1) < LINE_CLOCKS;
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
