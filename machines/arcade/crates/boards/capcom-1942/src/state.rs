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
            // 2^62 clocks are tens of thousands of years: beyond that the counters could wrap
            && new.clock < 1 << 62
            && new.next_line_at > new.clock
            && new.next_line_at - new.clock <= LINE_CLOCKS;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Capcom1942 {
        let regions = [
            ("maincpu", 0x20000),
            ("audiocpu", 0x4000),
            ("gfx1", 0x2000),
            ("gfx2", 0xC000),
            ("gfx3", 0x10000),
            ("palproms", 0x300),
            ("charprom", 0x100),
            ("tileprom", 0x100),
            ("sprprom", 0x100),
            ("irqprom", 0x100),
        ]
        .into_iter()
        .map(|(n, len)| (n.to_string(), vec![0u8; len]))
        .collect();
        Capcom1942::new(&regions).unwrap()
    }

    #[test]
    fn a_state_cannot_bring_its_own_latch_writes() {
        let mut crafted = board();
        crafted.bus.latch_writes.push((7, 0));
        let mut m = board();
        if m.load_state(&crafted.save_state()).is_ok() {
            m.step();
        }
    }

    #[test]
    fn a_state_with_an_impossible_clock_is_refused() {
        let mut crafted = board();
        crafted.clock = u64::MAX - 10;
        crafted.sound.clock = crafted.clock;
        crafted.next_line_at = crafted.clock.wrapping_add(100);
        assert!(board().load_state(&crafted.save_state()).is_err());
    }

    /// The buttons and switches are the cabinet's, not the game's: a state saved while a direction was held must not
    /// leave it held.
    #[test]
    fn loading_keeps_the_buttons_and_switches_as_they_are() {
        let mut saved = board();
        saved.set_key("Joy1Left", true);
        let state = saved.save_state();
        let mut m = board();
        m.set_dips(0x37, 0xDF);
        m.set_key("Joy1A", true);
        m.load_state(&state).unwrap();
        assert_eq!(
            (m.peek(0xC001), m.peek(0xC003), m.peek(0xC004)),
            (0xEF, 0x37, 0xDF)
        );
    }
}
