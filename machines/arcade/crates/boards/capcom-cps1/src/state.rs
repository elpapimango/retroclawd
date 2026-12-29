//! The board's state as bytes. The ROMs are not in it: a state goes back into a board built from the same game.

use crate::{AUDIO_LINES, Cps1, LINES, QSOUND_TICKS, SoundSide, Z80_HZ};

/// Far above what a state is: 350 KB of RAM and the chips.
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
        // a state saved in the middle of a frame has the Z80 behind by up to `AUDIO_LINES` lines, and by a few more
        // where the line number starts again at 0
        let most_owed = (new.cabinet.line_clocks() * u64::from(2 * AUDIO_LINES) * Z80_HZ) as i64;
        let fits = used == bytes.len()
            // 2^62 clocks are thousands of years: beyond that the counters could wrap
            && new.clock < 1 << 62
            && new.bus.fits(&self.bus, new.clock)
            && match (&new.sound, &self.sound) {
                (SoundSide::Fm(new), SoundSide::Fm(_)) => new.fits(),
                (SoundSide::QSound(sound), SoundSide::QSound(other)) => {
                    sound.fits(other, new.clock * QSOUND_TICKS)
                }
                _ => false,
            }
            && u64::from(new.line) < LINES
            // the Z80 is never left far behind or ahead, or it would run for ever
            && (-(64 * new.clock_hz() as i64)..=most_owed).contains(&new.audio_owed)
            && new.next_line_at > new.clock
            && new.next_line_at - new.clock <= new.cabinet.line_clocks()
            && new.raster_at.is_none_or(|at| at <= new.next_line_at + new.cabinet.line_clocks());
        if !fits {
            return Err("damaged state: values out of range".to_string());
        }
        new.bus.attach(&self.bus);
        match (&mut new.sound, &self.sound) {
            (SoundSide::Fm(new), SoundSide::Fm(old)) => new.attach(old),
            (SoundSide::QSound(new), SoundSide::QSound(old)) => new.attach(old),
            _ => {}
        }
        new.video = self.video.clone();
        *self = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A debugger can stop the board, and save it, anywhere in a frame.
    #[test]
    fn a_state_saved_at_any_line_loads() {
        let regions = [
            ("maincpu", 0x10_0000),
            ("audiocpu", 0x1_8000),
            ("oki", 0x4_0000),
            ("gfx", 0x60_0000),
            ("dsp", 0x2000),
            ("qsound", 2),
        ]
        .map(|(name, len)| (name.to_string(), vec![0; len]))
        .into();
        for game in ["ffight", "wof", "forgottn", "pang3", "ganbare"] {
            let mut machine = Cps1::new(game, &regions).unwrap();
            let mut line = machine.line;
            // a full frame of one board, and the first lines of the others, which differ in their parts only
            for _ in 0..if game == "ffight" { LINES } else { 53 } {
                while machine.line == line {
                    machine.step();
                }
                line = machine.line;
                let state = machine.save_state();
                machine.load_state(&state).unwrap();
            }
            // it is not taken by a board with other parts
            for other in ["willow", "dino", "pang3", "ganbare", "forgottn"] {
                let mut other = Cps1::new(other, &regions).unwrap();
                let same = other.cabinet.title == machine.cabinet.title
                    || (game, other.cabinet.title) == ("ffight", crate::Title::Willow);
                let taken = other.load_state(&machine.save_state()).is_ok();
                assert!(taken == same, "{game} {:?}", other.cabinet.title);
            }
        }
    }
}
