//! The DIP switches of the games on Irem's M72 boards, as MAME 0.289 lists them (fact I11), under names that can be
//! typed. How the coin switches are read depends on `coin_mode`: with mode 1 `coinage` counts, with mode 2 `coin_a`
//! and `coin_b`, which are the same switches.

use irem_m72::Title;

use crate::boards::Dip;

type Values = &'static [(&'static str, u8)];

const LIVES: Dip = ("lives", 0, 0x03, &[("2", 2), ("3", 3), ("4", 1), ("5", 0)]);
const FLIP: Dip = ("flip", 1, 0x01, &[("off", 0x01), ("on", 0)]);

/// A switch that is on when its bit is 0.
macro_rules! switch {
    ($name:expr, $bank:expr, $mask:expr) => {
        ($name, $bank, $mask, &[("off", $mask), ("on", 0)])
    };
}

/// The prices all games have, with the value 1 named by the game; the switches are bits 4-7 of a bank.
macro_rules! coinage {
    ($($one:expr, $name:expr)?) => {
        &[
            ("6c1c", 0xA0),
            ("5c1c", 0xB0),
            ("4c1c", 0xC0),
            ("3c1c", 0xD0),
            $(($name, $one),)?
            ("2c1c", 0xE0),
            ("3c2c", 0x30),
            ("4c3c", 0x20),
            ("1c1c", 0xF0),
            ("2c3c", 0x40),
            ("1c2c", 0x90),
            ("1c3c", 0x80),
            ("1c4c", 0x70),
            ("1c5c", 0x60),
            ("1c6c", 0x50),
            ("free", 0),
        ]
    };
}

/// The older games swap two of them and have another one.
const OLD_COINAGE: Values = &[
    ("6c1c", 0xA0),
    ("5c1c", 0xB0),
    ("4c1c", 0xC0),
    ("3c1c", 0xD0),
    ("8c3c", 0x10),
    ("2c1c", 0xE0),
    ("5c3c", 0x20),
    ("3c2c", 0x30),
    ("1c1c", 0xF0),
    ("2c3c", 0x40),
    ("1c2c", 0x90),
    ("1c3c", 0x80),
    ("1c4c", 0x70),
    ("1c5c", 0x60),
    ("1c6c", 0x50),
    ("free", 0),
];
const COIN_A: Values = &[("5c1c", 0), ("3c1c", 0x10), ("2c1c", 0x20), ("1c1c", 0x30)];
const COIN_B: Values = &[("1c2c", 0xC0), ("1c3c", 0x80), ("1c5c", 0x40), ("1c6c", 0)];

/// The coin switches in bank `$bank`, and the switch that says how they are read.
macro_rules! dips {
    ($bank:expr, $coinage:expr, $mode:expr; $($own:expr),* $(,)?) => {
        &[
            LIVES,
            ("coin_mode", 1, $mode, &[("1", $mode), ("2", 0)]),
            ("coinage", $bank, 0xF0, $coinage),
            ("coin_a", $bank, 0x30, COIN_A),
            ("coin_b", $bank, 0xC0, COIN_B),
            FLIP,
            $($own),*
        ]
    };
}

const DIFFICULTY: Values = &[
    ("easy", 0x08),
    ("normal", 0x0C),
    ("hard", 0x04),
    ("hardest", 0),
];
const DIFFICULTY_FROM_VERY_EASY: Values = &[
    ("very_easy", 0),
    ("easy", 0x08),
    ("normal", 0x0C),
    ("hard", 0x04),
];

const CABINET: Dip = ("cabinet", 1, 0x02, &[("upright", 0), ("cocktail", 0x02)]);
const CONTINUE: Dip = ("continue", 1, 0x10, &[("yes", 0x10), ("no", 0)]);
const STOP: Dip = switch!("screen_stop", 1, 0x20);
const INVULNERABLE: Dip = switch!("invulnerability", 1, 0x40);
const SERVICE: Dip = switch!("service", 1, 0x80);

const R_TYPE_DIFFICULTY: Dip = ("difficulty", 1, 0x08, &[("normal", 0x08), ("hard", 0)]);
const R_TYPE_BONUS: Dip = (
    "bonus",
    0,
    0x08,
    &[("50-150-250-400-600", 0), ("100-200-350-500-700", 0x08)],
);

const R_TYPE: &[Dip] = dips![0, OLD_COINAGE, 0x04;
    switch!("demo_sound", 0, 0x04), R_TYPE_BONUS, CABINET, R_TYPE_DIFFICULTY, CONTINUE, STOP,
    INVULNERABLE, SERVICE];
/// The prototype's switch for the demo sound works the other way round.
const R_TYPE_PROTOTYPE: &[Dip] = dips![0, OLD_COINAGE, 0x04;
    ("demo_sound", 0, 0x04, &[("off", 0), ("on", 0x04)]), R_TYPE_BONUS, CABINET, R_TYPE_DIFFICULTY,
    CONTINUE, STOP, INVULNERABLE, SERVICE];
const NINJA_SPIRIT: &[Dip] = dips![0, OLD_COINAGE, 0x04;
    ("difficulty", 0, 0x0C, DIFFICULTY), CABINET, switch!("demo_sound", 1, 0x08), CONTINUE, STOP,
    INVULNERABLE, SERVICE];
const IMAGE_FIGHT: &[Dip] = dips![0, OLD_COINAGE, 0x04;
    ("difficulty", 0, 0x0C, &[("normal", 0x0C), ("hard", 0x08), ("hardest", 0x04), ("debug", 0)]),
    CABINET, switch!("demo_sound", 1, 0x08), STOP, SERVICE];
const DRAGON_BREED: &[Dip] = dips![0, OLD_COINAGE, 0x04;
    ("difficulty", 0, 0x0C, DIFFICULTY_FROM_VERY_EASY), CABINET, switch!("demo_sound", 1, 0x08),
    CONTINUE, STOP, SERVICE];
const R_TYPE_2: &[Dip] = dips![0, OLD_COINAGE, 0x04;
    ("difficulty", 0, 0x0C, DIFFICULTY), ("demo_sound", 1, 0x02, &[("off", 0), ("on", 0x02)]),
    ("cabinet", 1, 0x18, &[("upright", 0x10), ("upright_2_players", 0), ("cocktail", 0x18)]),
    STOP, SERVICE];
const HAMMERIN_HARRY: &[Dip] = dips![1, coinage!(0x10, "2c1c-continue"), 0x08;
    ("difficulty", 0, 0x0C, DIFFICULTY_FROM_VERY_EASY),
    ("continue_limit", 0, 0x10, &[("yes", 0x10), ("no", 0)]),
    ("continue", 0, 0x20, &[("yes", 0x20), ("no", 0)]), switch!("demo_sound", 0, 0x40),
    switch!("service", 0, 0x80),
    ("cabinet", 1, 0x06, &[("upright", 0x04), ("upright_2_players", 0), ("cocktail", 0x06)])];
const AIR_DUEL: &[Dip] = dips![1, coinage!(), 0x08;
    ("difficulty", 0, 0x0C, DIFFICULTY_FROM_VERY_EASY), switch!("demo_sound", 0, 0x40),
    switch!("service", 0, 0x80)];
const KEN_GO: &[Dip] = dips![1, coinage!(0x10, "2c1c-continue"), 0x08;
    ("difficulty", 0, 0x0C, DIFFICULTY_FROM_VERY_EASY),
    ("continue", 0, 0x20, &[("yes", 0x20), ("no", 0)]), switch!("demo_sound", 0, 0x40),
    switch!("service", 0, 0x80)];

/// The switches of a title.
pub(crate) fn of(title: Title) -> &'static [Dip] {
    match title {
        Title::RType => R_TYPE,
        Title::RTypePrototype => R_TYPE_PROTOTYPE,
        Title::NinjaSpirit => NINJA_SPIRIT,
        Title::ImageFight => IMAGE_FIGHT,
        Title::DragonBreed => DRAGON_BREED,
        Title::RType2 => R_TYPE_2,
        Title::HammerinHarry => HAMMERIN_HARRY,
        Title::AirDuel => AIR_DUEL,
        Title::KenGo => KEN_GO,
    }
}
