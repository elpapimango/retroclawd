//! The switches of the games on the Cave board. Only Thunder Heroes has DIP switches, as MAME 0.289 lists them (fact
//! V39); the others keep their settings in the EEPROM, made in the test menu.

use crate::boards::Dip;

/// The test switch, which opens the test menu.
macro_rules! service {
    () => {
        ("service", 2, 0x01, &[("off", 0), ("on", 1)])
    };
}

pub(crate) const EEPROM: &[Dip] = &[service!()];

pub(crate) const THUNDER_HEROES: &[Dip] = &[
    ("flip", 0, 0x01, &[("off", 0x01), ("on", 0)]),
    ("demo_sounds", 0, 0x02, &[("off", 0), ("on", 0x02)]),
    ("language", 0, 0x04, &[("english", 0), ("chinese", 0x04)]),
    (
        "coinage",
        0,
        0x38,
        &[
            ("4c1c", 0x08),
            ("3c1c", 0x10),
            ("2c1c", 0x20),
            // one coin continues
            ("2c1c-1c", 0),
            ("1c1c", 0x38),
            ("2c3c", 0x18),
            ("1c2c", 0x30),
            ("1c3c", 0x28),
        ],
    ),
    ("free_play", 0, 0x40, &[("off", 0x40), ("on", 0)]),
    ("continue", 0, 0x80, &[("off", 0), ("on", 0x80)]),
    (
        "lives",
        1,
        0x03,
        &[("1", 0x01), ("2", 0), ("3", 0x03), ("4", 0x02)],
    ),
    ("bonus_life", 1, 0x04, &[("off", 0), ("on", 0x04)]),
    (
        "damage",
        1,
        0x18,
        &[("0", 0x18), ("1", 0x10), ("2", 0x08), ("3", 0)],
    ),
    (
        "difficulty",
        1,
        0xC0,
        &[
            ("easy", 0x80),
            ("medium", 0xC0),
            ("hard", 0x40),
            ("hardest", 0),
        ],
    ),
    service!(),
];
