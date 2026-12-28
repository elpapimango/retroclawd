//! What differs between the games: their cabinets (fact P11).

/// How the controls are wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controls {
    /// Up to three buttons for each of up to four players.
    Sticks { players: u8, buttons: u8 },
    /// Two players with six buttons each; `ticket` for the versions with a ticket dispenser, which is never empty.
    Fighter { ticket: bool },
}

impl Controls {
    pub(crate) fn players(self) -> u8 {
        match self {
            Controls::Sticks { players, .. } => players,
            Controls::Fighter { .. } => 2,
        }
    }

    /// The input port and the bit of a control by its name; `None` for one the cabinet does not have.
    pub(crate) fn find(self, key: &str) -> Option<(usize, u32)> {
        if key == "Service" {
            return Some((2, 2));
        }
        let player_of = |digit: &str| {
            let player = digit
                .parse()
                .ok()
                .filter(|p| (1..=self.players()).contains(p))?;
            Some(u32::from(player - 1))
        };
        if let Some(rest) = key.strip_prefix("Start") {
            return Some((2, 8 + player_of(rest)?));
        }
        if let Some(rest) = key.strip_prefix("Coin") {
            return Some((2, 12 + player_of(rest)?));
        }
        let (digit, control) = key.strip_prefix("Joy")?.split_at_checked(1)?;
        let player = player_of(digit)?;
        // two players to a port, eight bits each
        let at = |bit: u32| Some(((player / 2) as usize, player % 2 * 8 + bit));
        match control {
            "Right" => return at(0),
            "Left" => return at(1),
            "Down" => return at(2),
            "Up" => return at(3),
            _ => {}
        }
        let button = u32::from(*control.as_bytes().first()?).checked_sub(u32::from(b'A'))?;
        if control.len() != 1 {
            return None;
        }
        match self {
            Controls::Sticks { buttons, .. } if button < u32::from(buttons) => at(4 + button),
            Controls::Fighter { .. } if button < 3 => at(4 + button),
            // the kicks, with the second player's last one where a third coin slot would be
            Controls::Fighter { .. } if (player, button) == (1, 5) => Some((2, 14)),
            Controls::Fighter { .. } if button < 6 => Some((1, player * 4 + button - 3)),
            _ => None,
        }
    }

    /// The input bits that are coin slots, all on the third port.
    pub(crate) fn coins(self) -> u16 {
        ((1 << self.players()) - 1) << 12
    }

    /// The input bits that read 0 with nothing pressed.
    pub(crate) fn always_held(self) -> [u16; 3] {
        match self {
            Controls::Fighter { ticket: true } => [0, 0x2000, 0],
            _ => [0; 3],
        }
    }
}

#[derive(Debug)]
pub struct Cabinet {
    /// The monitor stands on its side: the picture is turned a quarter turn to the left.
    pub vertical: bool,
    pub controls: Controls,
}

const TWO_BUTTONS: Controls = Controls::Sticks {
    players: 2,
    buttons: 2,
};

const fn upright(controls: Controls) -> Cabinet {
    Cabinet {
        vertical: false,
        controls,
    }
}

static SHOOTER: Cabinet = upright(TWO_BUTTONS);
static VERTICAL_SHOOTER: Cabinet = Cabinet {
    vertical: true,
    controls: TWO_BUTTONS,
};
static THREE_PLAYERS: Cabinet = upright(Controls::Sticks {
    players: 3,
    buttons: 3,
});
static FIGHTER: Cabinet = upright(Controls::Fighter { ticket: false });
static FIGHTER_WITH_TICKETS: Cabinet = upright(Controls::Fighter { ticket: true });

/// The cabinet of a game, by its MAME set name.
pub(crate) fn cabinet(game: &str) -> Option<&'static Cabinet> {
    Some(match game {
        "19xx" | "19xxu" | "19xxa" | "19xxar1" | "19xxj" | "19xxjr1" | "19xxjr2" | "19xxh"
        | "19xxb" => &VERTICAL_SHOOTER,
        "1944" | "1944j" | "1944u" | "gigawing" | "gigawingj" | "gigawinga" | "gigawingh"
        | "gigawingb" => &SHOOTER,
        "avsp" | "avspu" | "avspj" | "avspa" | "avsph" => &THREE_PLAYERS,
        "sfa2" | "sfa2u" | "sfa2ur1" | "sfz2j" | "sfz2jr1" | "sfz2a" | "sfz2b" | "sfz2br1"
        | "sfz2h" | "sfz2n" | "sfz2al" | "sfz2alr1" | "sfz2alj" | "sfz2alh" | "sfz2alb"
        | "sfa3" | "sfa3u" | "sfa3ur1" | "sfa3us" | "sfz3j" | "sfz3jr1" | "sfz3jr2" | "sfz3a"
        | "sfz3ar1" => &FIGHTER,
        "sfa3h" | "sfa3hr1" | "sfa3b" => &FIGHTER_WITH_TICKETS,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controls_are_where_the_cabinet_has_them() {
        let shooter = TWO_BUTTONS;
        assert_eq!(shooter.find("Joy1A"), Some((0, 4)));
        assert_eq!(shooter.find("Joy2Up"), Some((0, 11)));
        assert_eq!(shooter.find("Joy1C"), None);
        assert_eq!(shooter.find("Joy3Up"), None);
        assert_eq!(shooter.find("Coin2"), Some((2, 13)));
        let fighter = Controls::Fighter { ticket: true };
        assert_eq!(fighter.find("Joy1D"), Some((1, 0)));
        assert_eq!(fighter.find("Joy2E"), Some((1, 5)));
        assert_eq!(fighter.find("Joy2F"), Some((2, 14)));
        assert_eq!(fighter.coins(), 0x3000);
        let three = THREE_PLAYERS.controls;
        assert_eq!(three.find("Joy3C"), Some((1, 6)));
        assert_eq!(three.find("Start3"), Some((2, 10)));
        assert_eq!(three.coins(), 0x7000);
        for odd in ["", "Joy", "Joy1", "Joy0A", "Joy1Ax", "Coin", "Start9"] {
            assert_eq!(three.find(odd), None, "{odd}");
        }
    }
}
