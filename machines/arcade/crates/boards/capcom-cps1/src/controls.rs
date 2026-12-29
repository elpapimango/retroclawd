//! The controls of the cabinets (facts C6 and C54).

/// How a cabinet's controls are wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controls {
    /// Up to three buttons for each of two players; the third and fourth have two.
    Sticks { players: u8, buttons: u8 },
    /// Two players with six buttons each.
    Fighter,
    /// Four players with three buttons each.
    Wrestlers,
    /// Two players with four buttons and no stick.
    Quiz,
    /// Forgotten Worlds: a stick, a button and a dial to aim with for each of two players.
    Dials,
    /// Magical Pumpkin: three buttons and a handle with four positions.
    Handle,
    /// The CPS Changer: two pads with six buttons, start and select.
    Console,
}

/// What a control does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Closes the switch at a bit of an input port.
    Switch(usize, u32),
    /// Turns the dial of a player (0 or 1), to the right or to the left.
    Dial(usize, bool),
    /// Moves the handle one position on or back.
    Handle(bool),
}

impl Controls {
    pub(crate) fn players(self) -> u8 {
        match self {
            Controls::Sticks { players, .. } => players,
            Controls::Wrestlers => 4,
            Controls::Handle => 1,
            _ => 2,
        }
    }

    /// The control `key` names; `None` for one the cabinet does not have.
    pub(crate) fn find(self, key: &str) -> Option<Action> {
        if key == "Service" {
            return (self != Controls::Console).then_some(Action::Switch(0, 2));
        }
        let player_of = |digit: &str| {
            let player: u8 = digit.parse().ok()?;
            (1..=self.players())
                .contains(&player)
                .then(|| usize::from(player - 1))
        };
        // of players 3 and 4, everything is on a port of their own
        if let Some(rest) = key.strip_prefix("Start") {
            return player_of(rest).map(|player| match player {
                0 | 1 => Action::Switch(0, 4 + player as u32),
                _ => Action::Switch(player, 7),
            });
        }
        if let Some(rest) = key.strip_prefix("Coin") {
            return player_of(rest).map(|player| match player {
                // the select buttons of the console
                0 | 1 if self == Controls::Console => Action::Switch(0, 2 + player as u32),
                0 | 1 => Action::Switch(0, player as u32),
                _ => Action::Switch(player, 6),
            });
        }
        if let Some(rest) = key.strip_prefix("Dial") {
            let (digit, way) = rest.split_at_checked(1)?;
            let player = player_of(digit).filter(|_| self == Controls::Dials)?;
            return match way {
                "Right" => Some(Action::Dial(player, true)),
                "Left" => Some(Action::Dial(player, false)),
                _ => None,
            };
        }
        let (digit, control) = key.strip_prefix("Joy")?.split_at_checked(1)?;
        let player = player_of(digit)?;
        let at = |bit: u32| {
            Some(match player {
                0 | 1 => Action::Switch(1, player as u32 * 8 + bit),
                _ => Action::Switch(player, bit),
            })
        };
        if let Some(way) = ["Right", "Left", "Down", "Up"]
            .iter()
            .position(|w| *w == control)
        {
            return match self {
                Controls::Quiz => None,
                Controls::Handle if way < 2 => Some(Action::Handle(way == 0)),
                Controls::Handle => None,
                _ => at(way as u32),
            };
        }
        let &[letter] = control.as_bytes() else {
            return None;
        };
        let button = u32::from(letter.checked_sub(b'A')?);
        match (self, button) {
            (Controls::Sticks { buttons, .. }, _) => {
                let most = if player < 2 { buttons } else { 2 };
                (button < u32::from(most)).then_some(())?;
                at(4 + button)
            }
            (Controls::Dials, 0) => at(4),
            (Controls::Fighter, 0..3) => at(4 + button),
            // the kicks
            (Controls::Fighter, 3..6) => Some(Action::Switch(2, player as u32 * 4 + button - 3)),
            (Controls::Wrestlers, 0..2) => at(4 + button),
            // two players to each half of the second port
            (Controls::Wrestlers, 2) => {
                let bit = player as u32 % 2 * 8 + 6 + player as u32 / 2;
                Some(Action::Switch(1, bit))
            }
            (Controls::Quiz | Controls::Console, 0..4) => at(4 + button),
            (Controls::Console, 4) => Some(Action::Switch(0, player as u32)),
            (Controls::Console, 5) => Some(Action::Switch(0, 6 + player as u32)),
            (Controls::Handle, 0..3) => at([5, 4, 6][button as usize]),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::{Dial, Handle, Switch};

    #[test]
    fn the_controls_are_where_the_cabinet_has_them() {
        let two = Controls::Sticks {
            players: 2,
            buttons: 3,
        };
        assert_eq!(two.find("Joy1Right"), Some(Switch(1, 0)));
        assert_eq!(two.find("Joy2C"), Some(Switch(1, 14)));
        assert_eq!(two.find("Start2"), Some(Switch(0, 5)));
        assert_eq!(two.find("Joy1D"), None);
        assert_eq!(two.find("Coin3"), None);
        let four = Controls::Sticks {
            players: 4,
            buttons: 3,
        };
        assert_eq!(four.find("Joy3B"), Some(Switch(2, 5)));
        assert_eq!(four.find("Joy3C"), None);
        assert_eq!(four.find("Coin4"), Some(Switch(3, 6)));
        assert_eq!(four.find("Start3"), Some(Switch(2, 7)));
        assert_eq!(Controls::Fighter.find("Joy2E"), Some(Switch(2, 5)));
        let third = |player| Controls::Wrestlers.find(&format!("Joy{player}C"));
        assert_eq!(
            [1, 2, 3, 4].map(third),
            [6, 14, 7, 15].map(|bit| Some(Switch(1, bit)))
        );
        assert_eq!(Controls::Quiz.find("Joy2D"), Some(Switch(1, 15)));
        assert_eq!(Controls::Quiz.find("Joy1Up"), None);
        assert_eq!(Controls::Dials.find("Dial2Left"), Some(Dial(1, false)));
        assert_eq!(two.find("Dial1Left"), None);
        assert_eq!(Controls::Handle.find("Joy1Right"), Some(Handle(true)));
        assert_eq!(Controls::Handle.find("Joy1A"), Some(Switch(1, 5)));
        assert_eq!(Controls::Console.find("Joy2F"), Some(Switch(0, 7)));
        assert_eq!(Controls::Console.find("Coin1"), Some(Switch(0, 2)));
        for odd in [
            "", "Joy", "Joy1", "Joy0A", "Joy1Ax", "Joy1é", "Coin", "Start9",
        ] {
            assert_eq!(four.find(odd), None, "{odd}");
        }
    }
}
