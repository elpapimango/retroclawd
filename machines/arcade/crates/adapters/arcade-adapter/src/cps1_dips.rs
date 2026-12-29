//! The DIP switches of the CPS1 titles, as MAME 0.289 lists them (fact C59), under names that can be typed. A bank and
//! mask may be there twice: what such a switch means depends on another one.

use crate::boards::Dip;

/// The test switch is not a DIP switch: it is its own input.
const SERVICE: Dip = ("service", 3, 0x01, &[("off", 0), ("on", 1)]);

/// A switch that is on when its bit is 0.
macro_rules! switch {
    ($name:expr, $bank:expr, $mask:expr) => {
        ($name, $bank, $mask, &[("off", $mask), ("on", 0)])
    };
}

/// The coin switches of the CPS1 games (fact C6), for coin A; coin B has the same three bits higher up.
macro_rules! coins {
    ($shift:expr) => {
        &[
            ("4c1c", 1 << $shift),
            ("3c1c", 2 << $shift),
            ("2c1c", 3 << $shift),
            ("2c1c-continue", 0),
            ("1c1c", 7 << $shift),
            ("1c2c", 6 << $shift),
            ("1c3c", 5 << $shift),
            ("1c4c", 4 << $shift),
        ]
    };
}

/// The same for the games without a price for going on.
macro_rules! coins_to_6 {
    ($shift:expr) => {
        &[
            ("4c1c", 0),
            ("3c1c", 1 << $shift),
            ("2c1c", 2 << $shift),
            ("1c1c", 7 << $shift),
            ("1c2c", 6 << $shift),
            ("1c3c", 5 << $shift),
            ("1c4c", 4 << $shift),
            ("1c6c", 3 << $shift),
        ]
    };
}

/// The switches most CPS1 titles share around their own: the coin slots first, then these after theirs.
macro_rules! cps1_dips {
    ($($own:expr),* $(,)?) => {
        &[
            ("coin_a", 0, 0x07, coins!(0)),
            ("coin_b", 0, 0x38, coins!(3)),
            ("two_coins_to_start", 0, 0x40, &[("off", 0x40), ("on", 0)]),
            $($own,)*
            ("free_play", 2, 0x04, &[("off", 0x04), ("on", 0)]),
            ("flip", 2, 0x10, &[("off", 0x10), ("on", 0)]),
            ("demo_sound", 2, 0x20, &[("off", 0x20), ("on", 0)]),
            ("continue", 2, 0x40, &[("no", 0x40), ("yes", 0)]),
            ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
            SERVICE,
        ]
    };
}

/// Eight difficulty steps counting down from 7.
const EIGHT_STEPS: &[(&str, u8)] = &[
    ("1", 7),
    ("2", 6),
    ("3", 5),
    ("4", 4),
    ("5", 3),
    ("6", 2),
    ("7", 1),
    ("8", 0),
];

/// The same steps as some games number them.
const FROM_0_TO_7: &[(&str, u8)] = &[
    ("0", 7),
    ("1", 6),
    ("2", 5),
    ("3", 4),
    ("4", 3),
    ("5", 2),
    ("6", 1),
    ("7", 0),
];

/// Eight steps with the fourth where all switches are off.
const EIGHT_STEPS_FROM_4: &[(&str, u8)] = &[
    ("1", 4),
    ("2", 5),
    ("3", 6),
    ("4", 7),
    ("5", 3),
    ("6", 2),
    ("7", 1),
    ("8", 0),
];

/// A title's own switches and the third bank's usual ones after them.
macro_rules! with_usual {
    ($($own:expr),* $(,)?) => {
        &[
            $($own,)*
            switch!("free_play", 2, 0x04),
            switch!("freeze", 2, 0x08),
            switch!("flip", 2, 0x10),
            switch!("demo_sound", 2, 0x20),
            ("continue", 2, 0x40, &[("no", 0x40), ("yes", 0)]),
            ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
            SERVICE,
        ]
    };
}

/// For the boards without DIP switches, whose test menu is reached all the same.
pub(crate) const NO_SWITCHES: &[Dip] = &[SERVICE];

pub(crate) const WILLOW: &[Dip] = &[
    ("coin_a", 0, 0x07, coins!(0)),
    ("coin_b", 0, 0x38, coins!(3)),
    (
        "cabinet",
        0,
        0xC0,
        &[("upright", 0xC0), ("upright-2p", 0x80), ("cocktail", 0)],
    ),
    (
        "difficulty",
        1,
        0x07,
        &[
            ("1", 4),
            ("2", 5),
            ("3", 6),
            ("4", 7),
            ("5", 3),
            ("6", 2),
            ("7", 1),
            ("8", 0),
        ],
    ),
    (
        "nando_speed",
        1,
        0x18,
        &[
            ("slow", 0x10),
            ("normal", 0x18),
            ("fast", 0x08),
            ("very-fast", 0),
        ],
    ),
    ("magic_continue", 1, 0x80, &[("off", 0x80), ("on", 0)]),
    ("lives", 2, 0x03, &[("1", 2), ("2", 3), ("3", 1), ("4", 0)]),
    (
        "vitality",
        2,
        0x0C,
        &[("2", 0), ("3", 0x0C), ("4", 0x08), ("5", 0x04)],
    ),
    ("flip", 2, 0x10, &[("off", 0x10), ("on", 0)]),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    // "test" boots into the game's test menu
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const COUNTER_ATTACK1941: &[Dip] = cps1_dips![
    ("difficulty", 1, 0x07, EIGHT_STEPS),
    (
        "level_up",
        1,
        0x18,
        &[
            ("more-slowly", 0x18),
            ("slowly", 0x10),
            ("quickly", 0x08),
            ("more-quickly", 0),
        ],
    ),
    (
        "bullet_speed",
        1,
        0x60,
        &[
            ("very-slow", 0x60),
            ("slow", 0x40),
            ("fast", 0x20),
            ("very-fast", 0),
        ],
    ),
    ("vitality", 1, 0x80, &[("3", 0x80), ("4", 0)]),
];

pub(crate) const FINAL_FIGHT: &[Dip] = cps1_dips![
    ("difficulty_1", 1, 0x07, EIGHT_STEPS),
    (
        "difficulty_2",
        1,
        0x18,
        &[
            ("easy", 0x18),
            ("normal", 0x10),
            ("hard", 0x08),
            ("hardest", 0)
        ],
    ),
    (
        "bonus",
        1,
        0x60,
        &[
            ("100k", 0x60),
            ("200k", 0x40),
            ("100k-200k", 0x20),
            ("none", 0)
        ],
    ),
    ("lives", 2, 0x03, &[("1", 0), ("2", 3), ("3", 2), ("4", 1)]),
];

pub(crate) const STREET_FIGHTER2: &[Dip] = cps1_dips![("difficulty", 1, 0x07, EIGHT_STEPS)];

pub(crate) const FORGOTTEN: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    ("demo_sound", 0, 0x40, &[("off", 0), ("on", 0x40)]),
    switch!("flip", 0, 0x80),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    ("mode", 1, 0x40, &[("game", 0x40), ("test", 0)]),
    switch!("freeze", 1, 0x80),
];

pub(crate) const FORGOTTEN_JAPAN: &[Dip] = &[
    ("difficulty", 0, 0x07, FROM_0_TO_7),
    ("mode", 0, 0x80, &[("game", 0x80), ("test", 0)]),
    (
        "coin_a",
        1,
        0x07,
        &[
            ("4c1c", 0),
            ("3c1c", 0x01),
            ("2c1c", 0x02),
            ("1c1c", 0x07),
            ("2c2c", 0x06),
            ("1c3c", 0x05),
            ("1c4c", 0x04),
            ("1c6c", 0x03),
        ],
    ),
    (
        "coin_b",
        1,
        0x38,
        &[
            ("4c1c", 0),
            ("3c1c", 0x08),
            ("2c1c", 0x10),
            ("1c1c", 0x38),
            ("2c2c", 0x30),
            ("1c3c", 0x28),
            ("1c4c", 0x20),
            ("1c6c", 0x18),
        ],
    ),
    switch!("speed_up", 1, 0x40),
    switch!("flip", 1, 0x80),
    switch!("slow_motion", 2, 0x01),
    switch!("slowest_motion", 2, 0x02),
    (
        "freeze",
        2,
        0xC0,
        &[("off", 0xC0), ("on", 0x40), ("on-cross", 0)],
    ),
];

pub(crate) const GHOULS: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    (
        "cabinet",
        0,
        0xC0,
        &[("upright", 0xC0), ("upright-2p", 0x80), ("cocktail", 0)],
    ),
    ("difficulty", 1, 0x07, EIGHT_STEPS_FROM_4),
    (
        "bonus",
        1,
        0x30,
        &[
            ("10-30-30", 0x20),
            ("20-50-70", 0x10),
            ("30-60-70", 0x30),
            ("40-70-80", 0),
        ],
    ),
    (
        "lives",
        2,
        0x03,
        &[("3", 0x03), ("4", 0x02), ("5", 0x01), ("6", 0)],
    ),
    switch!("flip", 2, 0x10),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const GHOULS_USA: &[Dip] = &[
    (
        "start_level",
        0,
        0x0F,
        &[
            ("1-1", 0x0F),
            ("1-2", 0x0E),
            ("2-1", 0x0D),
            ("2-2", 0x0C),
            ("3-1", 0x0B),
            ("3-2", 0x0A),
            ("4-1", 0x09),
            ("4-2", 0x08),
            ("5-1", 0x07),
            ("5-2", 0x06),
            ("6", 0x05),
        ],
    ),
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("invulnerability", 0, 0x10),
    switch!("slow_motion", 0, 0x20),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    (
        "cabinet",
        0,
        0xC0,
        &[("upright", 0xC0), ("upright-2p", 0x80), ("cocktail", 0)],
    ),
    (
        "start_weapon",
        1,
        0x07,
        &[
            ("spear", 0x07),
            ("knife", 0x06),
            ("torch", 0x05),
            ("sword", 0x04),
            ("axe", 0x03),
            ("shield", 0x02),
            ("super-weapon", 0x01),
        ],
    ),
    ("difficulty", 1, 0x07, EIGHT_STEPS_FROM_4),
    (
        "armor_on_new_life",
        1,
        0x38,
        &[
            ("golden-armor", 0x18),
            ("silver-armor", 0x30),
            ("young-man", 0x28),
            ("old-man", 0x20),
            ("unset", 0x08),
        ],
    ),
    (
        "bonus",
        1,
        0x30,
        &[
            ("10-30-30", 0x20),
            ("20-50-70", 0x10),
            ("30-60-70", 0x30),
            ("40-70-80", 0),
        ],
    ),
    switch!("freeze", 1, 0x80),
    (
        "lives",
        2,
        0x03,
        &[("2", 0), ("3", 0x03), ("4", 0x02), ("5", 0x01)],
    ),
    switch!("flip", 2, 0x10),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const DAIMAKAIMURA_RESALE: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    (
        "cabinet",
        0,
        0xC0,
        &[("upright", 0xC0), ("upright-2p", 0x80), ("cocktail", 0)],
    ),
    ("difficulty", 1, 0x07, EIGHT_STEPS_FROM_4),
    (
        "bonus",
        1,
        0x30,
        &[
            ("10-30-30", 0x20),
            ("20-50-70", 0x10),
            ("30-60-70", 0x30),
            ("40-70-80", 0),
        ],
    ),
    switch!("freeze", 1, 0x80),
    (
        "start_level",
        2,
        0x0F,
        &[
            ("1-1-3-lives", 0x0F),
            ("1-2-4-lives", 0x0E),
            ("2-1-5-lives", 0x0D),
            ("2-2-6-lives", 0x0C),
            ("3-1-3-lives", 0x0B),
            ("3-2-4-lives", 0x0A),
            ("4-1-5-lives", 0x09),
            ("4-2-6-lives", 0x08),
            ("5-1-3-lives", 0x07),
            ("5-2-4-lives", 0x06),
            ("6-5-lives", 0x05),
            ("6-6-lives", 0x04),
        ],
    ),
    switch!("flip", 2, 0x10),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const STRIDER: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    (
        "cabinet",
        0,
        0xC0,
        &[("upright", 0xC0), ("upright-2p", 0x80), ("cocktail", 0)],
    ),
    ("difficulty", 1, 0x07, EIGHT_STEPS_FROM_4),
    (
        "bonus",
        1,
        0x30,
        &[
            ("20-40-60", 0x30),
            ("30-50-70", 0x20),
            ("20-60", 0x10),
            ("30-60", 0),
        ],
    ),
    (
        "difficulty_after_death",
        1,
        0xC0,
        &[("-3", 0xC0), ("-1", 0), ("default", 0x80)],
    ),
    (
        "lives",
        2,
        0x03,
        &[("2", 0), ("3", 0x03), ("4", 0x02), ("5", 0x01)],
    ),
    switch!("freeze", 2, 0x04),
    switch!("free_play", 2, 0x08),
    switch!("flip", 2, 0x10),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const STRIDER_USA: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    (
        "cabinet",
        0,
        0xC0,
        &[("upright", 0xC0), ("upright-2p", 0x80), ("cocktail", 0)],
    ),
    ("difficulty", 1, 0x07, EIGHT_STEPS_FROM_4),
    switch!("two_coins_to_start", 1, 0x08),
    (
        "bonus",
        1,
        0x30,
        &[
            ("20-40-60", 0x30),
            ("30-50-70", 0x20),
            ("20-60", 0x10),
            ("30-60", 0),
        ],
    ),
    (
        "difficulty_after_death",
        1,
        0xC0,
        &[("-3", 0xC0), ("-1", 0), ("default", 0x80)],
    ),
    (
        "lives",
        2,
        0x03,
        &[("2", 0), ("3", 0x03), ("4", 0x02), ("5", 0x01)],
    ),
    switch!("freeze", 2, 0x04),
    switch!("free_play", 2, 0x08),
    switch!("flip", 2, 0x10),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const DYNASTY_WARS: &[Dip] = &[
    ("coin_a", 0, 0x07, coins!(0)),
    ("coin_b", 0, 0x38, coins!(3)),
    switch!("free_play", 0, 0x80),
    ("difficulty", 1, 0x07, EIGHT_STEPS_FROM_4),
    switch!("freeze", 2, 0x01),
    switch!("turbo_mode", 2, 0x02),
    switch!("flip", 2, 0x10),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const UN_SQUADRON: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins!(0)),
    ("coin_b", 0, 0x38, coins!(3)),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "damage",
        1,
        0x18,
        &[
            ("small", 0x10),
            ("normal", 0x18),
            ("big", 0x08),
            ("biggest", 0)
        ]
    ),
];

pub(crate) const MERCS: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("two_coins_to_start", 0, 0x40),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    ("coin_slots", 1, 0x08, &[("1", 0), ("3", 0x08)]),
    ("play_mode", 1, 0x10, &[("2p", 0), ("3p", 0x10)]),
    switch!("freeze", 2, 0x08),
    switch!("flip", 2, 0x10),
    switch!("demo_sound", 2, 0x20),
    ("continue", 2, 0x40, &[("no", 0x40), ("yes", 0)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
];

pub(crate) const MEGA_TWINS: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "lives",
        1,
        0x38,
        &[("1", 0x10), ("2", 0x18), ("3", 0x08), ("4", 0)]
    ),
];

pub(crate) const MAGIC_SWORD: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    switch!("two_coins_to_start", 0, 0x40),
    ("vitality_loss", 1, 0x07, EIGHT_STEPS),
    (
        "enemy_strength",
        1,
        0x38,
        &[
            ("1", 0x20),
            ("2", 0x28),
            ("3", 0x30),
            ("4", 0x38),
            ("5", 0x18),
            ("6", 0x10),
            ("7", 0x08),
            ("8", 0)
        ]
    ),
    switch!("stage_select", 1, 0x40),
    (
        "vitality_packs",
        2,
        0x03,
        &[("1", 0), ("2", 0x03), ("3", 0x02), ("4", 0x01)]
    ),
];

pub(crate) const CARRIER_AIR_WING: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    switch!("two_coins_to_start", 0, 0x40),
    ("enemy_strength", 1, 0x07, EIGHT_STEPS),
    (
        "player_strength",
        1,
        0x18,
        &[
            ("easy", 0x10),
            ("normal", 0x18),
            ("hard", 0x08),
            ("hardest", 0)
        ]
    ),
];

pub(crate) const NEMO: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    switch!("two_coins_to_start", 0, 0x40),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "life_bar",
        1,
        0x18,
        &[("minimum", 0), ("medium", 0x18), ("maximum", 0x08)]
    ),
    (
        "lives",
        2,
        0x03,
        &[("1", 0x02), ("2", 0x03), ("3", 0x01), ("4", 0)]
    ),
];

pub(crate) const THREE_WONDERS: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    switch!("two_coins_to_start", 0, 0x40),
    switch!("free_play", 0, 0x7F),
    switch!("freeze", 0, 0x80),
    (
        "lives_midnight_wanderers",
        1,
        0x03,
        &[("1", 0x03), ("2", 0x02), ("3", 0x01), ("5", 0)],
    ),
    (
        "difficulty_midnight_wanderers",
        1,
        0x0C,
        &[
            ("easy", 0x0C),
            ("normal", 0x08),
            ("hard", 0x04),
            ("hardest", 0),
        ],
    ),
    (
        "lives_chariot",
        1,
        0x30,
        &[("1", 0x30), ("2", 0x20), ("3", 0x10), ("5", 0)],
    ),
    (
        "difficulty_chariot",
        1,
        0xC0,
        &[
            ("easy", 0xC0),
            ("normal", 0x80),
            ("hard", 0x40),
            ("hardest", 0),
        ],
    ),
    (
        "lives_dont_pull",
        2,
        0x03,
        &[("1", 0x03), ("2", 0x02), ("3", 0x01), ("5", 0)],
    ),
    (
        "difficulty_dont_pull",
        2,
        0x0C,
        &[
            ("easy", 0x0C),
            ("normal", 0x08),
            ("hard", 0x04),
            ("hardest", 0),
        ],
    ),
    switch!("flip", 2, 0x10),
    switch!("demo_sound", 2, 0x20),
    ("continue", 2, 0x40, &[("no", 0x40), ("yes", 0)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const KING_OF_DRAGONS: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_slots", 0, 0x08, &[("1", 0), ("3", 0x08)]),
    ("play_mode", 0, 0x10, &[("2p", 0), ("3p", 0x10)]),
    switch!("two_coins_to_start", 0, 0x40),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "lives",
        1,
        0x38,
        &[
            ("1", 0x30),
            ("2", 0x38),
            ("3", 0x28),
            ("4", 0x20),
            ("5", 0x18),
            ("6", 0x10),
            ("7", 0x08),
            ("8", 0)
        ]
    ),
    (
        "bonus",
        1,
        0xC0,
        &[
            ("80k-400k", 0x80),
            ("160k-450k", 0x40),
            ("200k-450k", 0xC0),
            ("none", 0)
        ]
    ),
];

pub(crate) const KING_OF_DRAGONS_FIRST: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_slots", 0, 0x08, &[("1", 0), ("3", 0x08)]),
    ("play_mode", 0, 0x10, &[("2p", 0), ("3p", 0x10)]),
    switch!("two_coins_to_start", 0, 0x40),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "lives",
        1,
        0x38,
        &[
            ("1", 0x30),
            ("2", 0x38),
            ("3", 0x28),
            ("4", 0x20),
            ("5", 0x18),
            ("6", 0x10),
            ("7", 0x08),
            ("8", 0)
        ]
    ),
    (
        "bonus",
        1,
        0xC0,
        &[
            ("80k-400k", 0x80),
            ("100k-450k", 0xC0),
            ("160k-450k", 0x40),
            ("none", 0)
        ]
    ),
];

pub(crate) const CAPTAIN_COMMANDO: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("two_coins_to_start", 0, 0x40),
    ("difficulty_1", 1, 0x07, EIGHT_STEPS),
    (
        "difficulty_2",
        1,
        0x18,
        &[
            ("easy", 0x18),
            ("normal", 0x10),
            ("hard", 0x08),
            ("hardest", 0)
        ]
    ),
    (
        "play_mode",
        1,
        0xC0,
        &[("1p", 0x40), ("2p", 0xC0), ("3p", 0x80), ("4p", 0)]
    ),
    (
        "lives",
        2,
        0x03,
        &[("1", 0), ("2", 0x03), ("3", 0x02), ("4", 0x01)]
    ),
];

pub(crate) const KNIGHTS_OF_THE_ROUND: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("two_coins_to_start", 0, 0x40),
    ("enemy_attack_frequency", 1, 0x07, EIGHT_STEPS),
    (
        "enemy_attack_power",
        1,
        0x38,
        &[
            ("1", 0),
            ("2", 0x08),
            ("3", 0x10),
            ("4", 0x38),
            ("5", 0x30),
            ("6", 0x28),
            ("7", 0x20),
            ("8", 0x18)
        ]
    ),
    ("coin_slots", 1, 0x40, &[("1", 0), ("3", 0x40)]),
    ("play_mode", 1, 0x80, &[("2p", 0), ("3p", 0x80)]),
    (
        "lives",
        2,
        0x03,
        &[("1", 0), ("2", 0x03), ("3", 0x02), ("4", 0x01)]
    ),
];

pub(crate) const VARTH: &[Dip] = with_usual![
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_b", 0, 0x38, coins_to_6!(3)),
    switch!("two_coins_to_start", 0, 0x40),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "bonus",
        1,
        0x18,
        &[
            ("600k-1400k", 0x18),
            ("600k-2000k-4500k", 0x10),
            ("1200k-3500k", 0x08),
            ("2000k", 0)
        ]
    ),
    (
        "lives",
        2,
        0x03,
        &[("1", 0x02), ("2", 0x01), ("3", 0x03), ("4", 0)]
    ),
];

pub(crate) const CAPCOM_WORLD2: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("two_coins_to_start", 0, 0x40),
    switch!("extended_test_mode", 0, 0x80),
    (
        "difficulty",
        1,
        0x07,
        &[
            ("0", 0x06),
            ("1", 0x05),
            ("2", 0x04),
            ("3", 0x03),
            ("4", 0x02),
        ],
    ),
    ("extend", 1, 0x18, &[("n", 0x18), ("e", 0x10), ("d", 0)]),
    (
        "lives",
        1,
        0xE0,
        &[("1", 0), ("2", 0x80), ("3", 0xE0), ("4", 0xA0), ("5", 0xC0)],
    ),
    switch!("free_play", 2, 0x04),
    switch!("freeze", 2, 0x08),
    switch!("flip", 2, 0x10),
    switch!("demo_sound", 2, 0x20),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const QUIZ_AND_DRAGONS: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("two_coins_to_start", 0, 0x40),
    (
        "difficulty",
        1,
        0x07,
        &[
            ("easiest", 0x06),
            ("easy", 0x05),
            ("normal", 0x04),
            ("hard", 0x03),
            ("hardest", 0x02),
        ],
    ),
    (
        "wisdom_questions",
        1,
        0x18,
        &[
            ("easy", 0x18),
            ("normal", 0x10),
            ("hard", 0x08),
            ("hardest", 0),
        ],
    ),
    (
        "lives",
        1,
        0xE0,
        &[
            ("1", 0x60),
            ("2", 0x80),
            ("3", 0xA0),
            ("4", 0xC0),
            ("5", 0xE0),
        ],
    ),
    switch!("free_play", 2, 0x04),
    switch!("freeze", 2, 0x08),
    switch!("flip", 2, 0x10),
    ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const QUIZ_AND_DRAGONS_JAPAN: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("two_coins_to_start", 0, 0x40),
    (
        "difficulty",
        1,
        0x07,
        &[
            ("0", 0x07),
            ("1", 0x06),
            ("2", 0x05),
            ("3", 0x04),
            ("4", 0x03),
        ],
    ),
    ("lives", 1, 0xE0, &[("1", 0xA0), ("2", 0xC0), ("3", 0xE0)]),
    switch!("free_play", 2, 0x04),
    switch!("freeze", 2, 0x08),
    switch!("flip", 2, 0x10),
    switch!("demo_sound", 2, 0x20),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const QUIZ_TONOSAMA2: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    switch!("two_coins_to_start", 0, 0x40),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "lives",
        1,
        0xE0,
        &[
            ("1", 0x60),
            ("2", 0x80),
            ("3", 0xE0),
            ("4", 0xA0),
            ("5", 0xC0),
        ],
    ),
    switch!("infinite_lives", 2, 0x02),
    switch!("free_play", 2, 0x04),
    switch!("freeze", 2, 0x08),
    switch!("flip", 2, 0x10),
    switch!("demo_sound", 2, 0x20),
    ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const PNICKIES_JAPAN: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    ("coin_slots", 0, 0x08, &[("1", 0x08), ("2", 0)]),
    ("difficulty", 1, 0x07, FROM_0_TO_7),
    (
        "vs_play_mode",
        1,
        0xC0,
        &[
            ("1-games", 0xC0),
            ("3-games", 0x80),
            ("5-games", 0x40),
            ("7-games", 0),
        ],
    ),
    switch!("freeze", 2, 0x08),
    switch!("flip", 2, 0x10),
    switch!("demo_sound", 2, 0x20),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const GULUNPA: &[Dip] = &[
    ("coin_a", 0, 0x07, coins_to_6!(0)),
    (
        "coin_slots",
        0,
        0x18,
        &[
            ("1-common", 0x18),
            ("2-common", 0),
            ("2-common-b", 0x10),
            ("2-common-c", 0x08),
        ],
    ),
    (
        "difficulty",
        1,
        0x07,
        &[
            ("1", 0x07),
            ("2", 0x06),
            ("3", 0x05),
            ("4", 0x04),
            ("5", 0x03),
            ("6", 0x02),
            ("7", 0x01),
            ("8", 0),
        ],
    ),
    switch!("freeze", 2, 0x08),
    switch!("flip", 2, 0x10),
    switch!("demo_sound", 2, 0x20),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const MEGA_MAN: &[Dip] = &[
    (
        "coin_a",
        0,
        0x1F,
        &[
            ("9c1c", 0x0F),
            ("8c1c", 0x10),
            ("7c1c", 0x11),
            ("6c1c", 0x12),
            ("5c1c", 0x13),
            ("4c1c", 0x14),
            ("3c1c", 0x15),
            ("2c1c", 0x16),
            ("2c1c-continue", 0x0E),
            ("1c1c", 0x1F),
            ("1c2c", 0x1E),
            ("1c3c", 0x1D),
            ("1c4c", 0x1C),
            ("1c5c", 0x1B),
            ("1c6c", 0x1A),
            ("1c7c", 0x19),
            ("1c8c", 0x18),
            ("1c9c", 0x17),
            ("free", 0x0D),
        ],
    ),
    (
        "coin_slots",
        0,
        0x60,
        &[
            ("1-common", 0x20),
            ("2-common", 0x60),
            ("2-individual", 0x40),
        ],
    ),
    (
        "difficulty",
        1,
        0x03,
        &[
            ("easy", 0x03),
            ("normal", 0x02),
            ("hard", 0x01),
            ("hardest", 0),
        ],
    ),
    (
        "time",
        1,
        0x0C,
        &[("100", 0x0C), ("90", 0x08), ("70", 0x04), ("60", 0)],
    ),
    ("voice", 1, 0x40, &[("off", 0), ("on", 0x40)]),
    switch!("flip", 2, 0x01),
    ("demo_sound", 2, 0x02, &[("off", 0), ("on", 0x02)]),
    ("continue", 2, 0x04, &[("no", 0), ("yes", 0x04)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const ROCKMAN_JAPAN: &[Dip] = &[
    (
        "coin_a",
        0,
        0x1F,
        &[
            ("9c1c", 0x0F),
            ("8c1c", 0x10),
            ("7c1c", 0x11),
            ("6c1c", 0x12),
            ("5c1c", 0x13),
            ("4c1c", 0x14),
            ("3c1c", 0x15),
            ("2c1c", 0x16),
            ("2c1c-continue", 0x0E),
            ("1c1c", 0x1F),
            ("1c2c", 0x1E),
            ("1c3c", 0x1D),
            ("1c4c", 0x1C),
            ("1c5c", 0x1B),
            ("1c6c", 0x1A),
            ("1c7c", 0x19),
            ("1c8c", 0x18),
            ("1c9c", 0x17),
            ("free", 0x0D),
        ],
    ),
    (
        "coin_slots",
        0,
        0x60,
        &[
            ("1-common", 0x20),
            ("2-common", 0x60),
            ("2-individual", 0x40),
        ],
    ),
    (
        "difficulty",
        1,
        0x03,
        &[
            ("easy", 0x03),
            ("normal", 0x02),
            ("hard", 0x01),
            ("hardest", 0),
        ],
    ),
    (
        "time",
        1,
        0x0C,
        &[("100", 0x0C), ("90", 0x08), ("70", 0x04), ("60", 0)],
    ),
    switch!("flip", 2, 0x01),
    ("demo_sound", 2, 0x02, &[("off", 0), ("on", 0x02)]),
    ("continue", 2, 0x04, &[("no", 0), ("yes", 0x04)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const POKONYAN: &[Dip] = &[
    (
        "coin_a",
        0,
        0x03,
        &[("4c1c", 0), ("3c1c", 0x01), ("2c1c", 0x03), ("1c1c", 0x02)],
    ),
    (
        "demo_sound",
        1,
        0x03,
        &[
            ("off", 0),
            ("every-4", 0x01),
            ("every-2", 0x02),
            ("on", 0x03),
        ],
    ),
    ("prize_mode", 1, 0x04, &[("not-used", 0), ("used", 0x04)]),
    switch!("credit_mode", 1, 0x08),
    ("max_stage", 1, 0x10, &[("2", 0), ("3", 0x10)]),
    switch!("card_check", 1, 0x20),
    switch!("body_check", 2, 0x02),
    switch!("screen_stop", 2, 0x08),
    switch!("flip", 2, 0x10),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const GANBARE: &[Dip] = &[
    (
        "medal_setup",
        0,
        0x01,
        &[("1-medal-1-credit", 0x01), ("dont-use", 0)],
    ),
    ("coin_setup", 0, 0x02, &[("100-yen", 0x02), ("10-yen", 0)]),
    (
        "change_setup",
        0,
        0x1C,
        &[
            ("12", 0x04),
            ("11", 0),
            ("10", 0x1C),
            ("8", 0x18),
            ("7", 0x14),
            ("6", 0x10),
            ("5", 0x0C),
            ("no-change", 0x08),
        ],
    ),
    (
        "ten_yen_setup",
        0,
        0x60,
        &[
            ("1c1c", 0x60),
            ("2c1c", 0x40),
            ("3c1c", 0x20),
            ("dont-use", 0),
        ],
    ),
    (
        "payout_setup",
        0,
        0x80,
        &[("credit-mode", 0x80), ("payout-mode", 0)],
    ),
    (
        "payout_rate_setup",
        1,
        0x07,
        &[
            ("90%", 0x01),
            ("85%", 0),
            ("80%", 0x07),
            ("75%", 0x06),
            ("70%", 0x05),
            ("65%", 0x04),
            ("60%", 0x03),
            ("55%", 0x02),
        ],
    ),
    (
        "demo_sound",
        2,
        0x03,
        &[
            ("on", 0x03),
            ("every-second-sound", 0x02),
            ("every-third-sound", 0x01),
            ("off", 0),
        ],
    ),
    ("clear_ram", 2, 0x40, &[("no", 0x40), ("yes", 0)]),
    ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
    SERVICE,
];

pub(crate) const EEPROM: &[Dip] = &[switch!("freeze", 2, 0x08), SERVICE];
