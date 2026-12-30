//! The Game Genie (Codemasters / Galoob) and the Action Replay (Datel) as hardware: a cartridge with a program of its own and
//! a socket on top for the game (fact H15). Its program shows first, asks for codes, writes them into the device's registers
//! and hands the machine over to the game, whose words the device then replaces as they are read.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    GameGenie,
    ActionReplay,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheatCart {
    kind: Kind,
    #[serde(skip)]
    rom: Vec<u8>,
    regs: [u16; 32],
    /// The game answers at the bottom of memory, no longer the device's own program.
    game: bool,
    /// The switch on the Action Replay's side.
    on: bool,
}

impl CheatCart {
    /// Recognises the device by its 32 KB program.
    pub fn new(rom: Vec<u8>) -> Result<Self, String> {
        let kind = if rom.len() == 0x8000 && rom[0x120..0x130] == *b"ACTION REPLAY   " {
            Kind::ActionReplay
        } else if rom.len() == 0x1_0000 {
            return Err(
                "a PRO Action Replay is not supported, only the Game Genie and the first Action Replay (32768 bytes)"
                    .to_string(),
            );
        } else if rom.len() == 0x8000 {
            Kind::GameGenie
        } else {
            return Err(format!(
                "the program of a Game Genie or an Action Replay is 32768 bytes, this file has {}",
                rom.len()
            ));
        };
        Ok(Self {
            kind,
            rom,
            regs: [0; 32],
            game: false,
            on: true,
        })
    }

    /// Takes the state of `saved`, keeping this device's program.
    pub fn adopt(&mut self, mut saved: CheatCart) {
        saved.rom = std::mem::take(&mut self.rom);
        *self = saved;
    }

    pub fn same_kind(&self, other: &CheatCart) -> bool {
        self.kind == other.kind
    }

    /// The reset line: the device's program shows again. The Action Replay with its switch on stays out of the way, so that a
    /// game can be reset with its codes in place.
    pub fn reset(&mut self) {
        if self.kind == Kind::GameGenie || !self.on {
            self.game = false;
            self.regs[0] &= !0x0700;
        }
    }

    /// Flips the Action Replay's switch; the new position.
    pub fn flip_switch(&mut self) -> Option<bool> {
        (self.kind == Kind::ActionReplay).then(|| {
            self.on = !self.on;
            self.on
        })
    }

    /// What the device puts on the bus at `addr` in place of the game.
    pub fn read(&self, addr: u32) -> Option<u8> {
        if !self.game && addr < 0x1_0000 {
            if self.kind == Kind::GameGenie && self.regs[0] & 0x0200 != 0 {
                return Some(half(self.regs[(addr as usize >> 1) & 31], addr));
            }
            return Some(self.rom[addr as usize & 0x7FFF]);
        }
        let active = match self.kind {
            Kind::GameGenie => self.regs[0] & 0x0100 != 0,
            Kind::ActionReplay => self.on && self.game,
        };
        if !active {
            return None;
        }
        // where two codes name one address, the later one holds
        (0..6)
            .rev()
            .filter_map(|n| self.code(n))
            .find(|(at, _)| *at == addr & !1)
            .map(|(_, data)| half(data, addr))
    }

    /// Code `n` as address and word, if the device has it switched in.
    fn code(&self, n: usize) -> Option<(u32, u16)> {
        let r = &self.regs;
        match self.kind {
            Kind::GameGenie => (r[0] & 1 << n != 0).then(|| {
                let at = 2 + n * 3;
                (
                    (u32::from(r[at] & 0x3F) << 16 | u32::from(r[at + 1])) & !1,
                    r[at + 2],
                )
            }),
            // register 3 is the switch-over, so the first code sits apart from the others
            Kind::ActionReplay => [0, 4, 7, 10].get(n).map(|&at| {
                (
                    (u32::from(r[at + 1]) | u32::from(r[at + 2] & 0x3F00) << 8) << 1,
                    r[at],
                )
            }),
        }
    }

    /// A write to the cartridge area; `true` when the device took it.
    pub fn write(&mut self, addr: u32, value: u16, word: bool) -> bool {
        match self.kind {
            Kind::GameGenie if addr < 0x1_0000 && self.regs[0] & 0x0100 == 0 => {
                let n = (addr as usize >> 1) & 31;
                self.regs[n] = match (word, addr & 1) {
                    (true, _) => value,
                    (false, 0) => self.regs[n] & 0x00FF | value << 8,
                    (false, _) => self.regs[n] & 0xFF00 | value & 0xFF,
                };
                if n == 0 {
                    self.game = self.regs[0] & 0x0400 != 0;
                } else if n == 1 {
                    self.regs[1] |= 1;
                }
                true
            }
            Kind::ActionReplay if (0x1_0000..0x2_0000).contains(&addr) => {
                let n = (addr as usize & 0xFFFF) >> 1;
                if word && n <= 12 {
                    self.regs[n] = value;
                    if self.regs[3] == 0xFFFF {
                        self.game = true;
                    }
                }
                true
            }
            _ => false,
        }
    }
}

fn half(word: u16, addr: u32) -> u8 {
    word.to_be_bytes()[(addr & 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_genie_shows_its_program_then_the_game_with_its_codes() {
        let mut d = CheatCart::new(vec![0x55; 0x8000]).unwrap();
        assert_eq!(d.read(0x9000), Some(0x55));
        assert_eq!(d.read(0x1_0000), None);
        for (n, v) in [(2, 0x0001), (3, 0x2344), (4, 0xBEEF)] {
            assert!(d.write(n * 2, v, true));
        }
        d.write(0, 0x0200, true);
        assert_eq!((d.read(8), d.read(9)), (Some(0xBE), Some(0xEF)));
        // the byte lanes write their half alone; the high one locks
        d.write(1, 0x01, false);
        d.write(0, 0x05, false);
        assert_eq!(
            (d.read(0x1_2344), d.read(0x1_2345)),
            (Some(0xBE), Some(0xEF))
        );
        assert_eq!(d.read(0), None);
        assert!(!d.write(8, 0, true), "locked");
        d.reset();
        assert_eq!(d.read(0), Some(0x55));
        assert_eq!(d.read(0x1_2344), None);
    }

    #[test]
    fn an_action_replay_switches_over_and_obeys_its_switch() {
        let mut rom = vec![0x55; 0x8000];
        rom[0x120..0x130].copy_from_slice(b"ACTION REPLAY   ");
        let mut d = CheatCart::new(rom).unwrap();
        for (n, v) in [(4, 0xBEEF), (5, 0x91A2), (6, 0x0000), (3, 0xFFFF)] {
            assert!(d.write(0x1_0000 + n * 2, v, true));
        }
        assert_eq!(d.read(0x1_2344), Some(0xBE));
        assert_eq!(d.flip_switch(), Some(false));
        assert_eq!(d.read(0x1_2344), None);
        assert!(
            CheatCart::new(vec![0; 0x1_0000])
                .unwrap_err()
                .contains("PRO")
        );
        assert!(CheatCart::new(vec![0; 100]).is_err());
    }
}
