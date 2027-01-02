//! Arcade ROM sets: which games are known, and which of them a zip holds. A file is found by its checksum and size, never
//! by its name, and names from the zip are not used as paths. The zip is untrusted input.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{Cursor, Read};
use std::sync::OnceLock;

/// The most entries a zip may hold.
pub const MAX_ENTRIES: usize = 256;
/// The largest zip file read for a game set: a set may be stored without compression.
pub const MAX_ZIP: u64 = MAX_BYTES;
/// The most a zip may expand to. The largest set is a parent with all its clones in one zip (`sfa3`, 64 MB and a little).
pub const MAX_BYTES: u64 = 128 << 20;

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct RomFile {
    pub name: String,
    pub region: String,
    pub offset: u32,
    pub size: u32,
    pub crc: u32,
    #[serde(default)]
    pub load: Load,
}

/// How a file's bytes go into its region, from `offset` on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Load {
    /// One after the other.
    #[default]
    Plain,
    /// Every second byte: one of the two ROMs of a 16-bit bus.
    Byte16,
    /// One after the other with the two bytes of each word exchanged.
    Swap16,
    /// Two bytes of every eight: one of four word-wide ROMs.
    Word64,
    /// One byte of every eight.
    Byte64,
    /// Two bytes of every eight, the file's second megabyte four bytes on from the first: two word-wide ROMs in one.
    Halves64,
    /// The first 32 KB as they are, the rest from 64 KB on: a Z80 program with its banks above its address space.
    Banked,
}

impl Load {
    /// Where byte `i` of the file goes, counted from the file's offset.
    fn at(self, i: usize) -> usize {
        match self {
            Load::Plain => i,
            Load::Byte16 => 2 * i,
            Load::Swap16 => i ^ 1,
            Load::Word64 => 8 * (i / 2) + i % 2,
            Load::Byte64 => 8 * i,
            Load::Halves64 => 4 * (i >> 20) + Load::Word64.at(i & 0xF_FFFF),
            Load::Banked if i < 0x8000 => i,
            Load::Banked => i + 0x8000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Game {
    pub name: String,
    pub title: String,
    pub board: String,
    /// The game this is a clone of, as MAME names it.
    #[serde(default)]
    pub parent: Option<String>,
    pub files: Vec<RomFile>,
}

#[derive(Debug)]
pub struct GameSet<'a> {
    pub game: &'a Game,
    pub regions: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SetError {
    Zip(String),
    TooLarge,
    Unknown,
    Missing { game: String, files: Vec<String> },
}

impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SetError::Zip(e) => write!(f, "not a readable zip: {e}"),
            SetError::TooLarge => write!(
                f,
                "too large for a game set (at most {MAX_ENTRIES} files, {MAX_BYTES} bytes)"
            ),
            SetError::Unknown => write!(f, "not a known arcade game"),
            SetError::Missing { game, files } => write!(
                f,
                "looks like {game}, but these files are missing or differ: {}",
                files.join(", ")
            ),
        }
    }
}

impl std::error::Error for SetError {}

/// The size of a board's region; a region it does not name is as long as its files reach.
pub fn region_size(board: &str, region: &str) -> usize {
    match (board, region) {
        ("capcom-1942", "maincpu") => 0x20000,
        // the graphics PAL can name a tile past the ROMs, and so can the program an address
        ("capcom-cps1", "gfx") => 0x40_0000,
        ("capcom-cps1", "maincpu") => 0x10_0000,
        ("capcom-cps2", "maincpu") => 0x40_0000,
        ("capcom-cps2", "audiocpu") => 0x5_0000,
        ("irem-m72", "maincpu") => 0x10_0000,
        ("irem-m72", "sprites") => 0x8_0000,
        _ => 0,
    }
}

/// What the bytes of a region that no file covers read as.
fn region_fill(board: &str) -> u8 {
    match board {
        "capcom-cps1" | "capcom-cps2" | "irem-m72" | "cave-68000" => 0,
        _ => 0xFF,
    }
}

const TABLES: [&str; 5] = [
    include_str!("../../../../games/capcom-1942.toml"),
    include_str!("../../../../games/capcom-cps1.toml"),
    include_str!("../../../../games/capcom-cps2.toml"),
    include_str!("../../../../games/irem-m72.toml"),
    include_str!("../../../../games/cave-68000.toml"),
];

#[derive(serde::Deserialize)]
struct Table {
    game: Vec<Game>,
}

/// Every game that ships with the program.
pub fn games() -> &'static [Game] {
    static GAMES: OnceLock<Vec<Game>> = OnceLock::new();
    GAMES.get_or_init(|| {
        TABLES
            .iter()
            .flat_map(|t| toml::from_str::<Table>(t).expect("shipped game table").game)
            .collect()
    })
}

/// Every parent with the names of its clones, both in alphabetical order.
pub fn families() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut families: Vec<_> = games()
        .iter()
        .filter(|g| g.parent.is_none())
        .map(|parent| {
            let mut clones: Vec<_> = games()
                .iter()
                .filter(|g| g.parent.as_ref() == Some(&parent.name))
                .map(|g| g.name.as_str())
                .collect();
            clones.sort_unstable();
            (parent.name.as_str(), clones)
        })
        .collect();
    families.sort_unstable();
    families
}

/// How well a game is known to run: set by hand in `games/status.toml` after it was checked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Status {
    /// `untested`, `working`, `imperfect` or `broken`.
    pub status: String,
    /// What was done to check it.
    #[serde(default)]
    pub checked: String,
    #[serde(default)]
    pub note: String,
}

/// The games somebody checked.
pub fn statuses() -> &'static BTreeMap<String, Status> {
    static STATUSES: OnceLock<BTreeMap<String, Status>> = OnceLock::new();
    STATUSES.get_or_init(|| {
        toml::from_str(include_str!("../../../../games/status.toml")).expect("shipped status list")
    })
}

pub fn status(game: &str) -> Status {
    statuses().get(game).cloned().unwrap_or(Status {
        status: "untested".into(),
        checked: String::new(),
        note: String::new(),
    })
}

/// The table of every known game, as `machines/arcade/docs/games.md` holds it.
pub fn list_markdown() -> String {
    let mut out = String::from(
        "# Arcade games\n\nWritten by `RC_UPDATE=1 cargo test -p arcade-set` from `games/*.toml`; do not edit by hand.\n\n\
         | Game | Title | Board | Status | Checked | Note |\n|---|---|---|---|---|---|\n",
    );
    for g in games() {
        let s = status(&g.name);
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} | {} |\n",
            g.name, g.title, g.board, s.status, s.checked, s.note
        ));
    }
    out
}

pub fn load(zip: &[u8]) -> Result<GameSet<'static>, SetError> {
    load_from(games(), zip)
}

fn bad(e: impl fmt::Display) -> SetError {
    SetError::Zip(e.to_string())
}

pub fn load_from<'a>(games: &'a [Game], zip: &[u8]) -> Result<GameSet<'a>, SetError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(zip)).map_err(bad)?;
    if zip.len() > MAX_ENTRIES {
        return Err(SetError::TooLarge);
    }
    let mut total = 0u64;
    let mut have: HashMap<(u32, u64), usize> = HashMap::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(bad)?;
        total = total.saturating_add(entry.size());
        have.insert((entry.crc32(), entry.size()), i);
    }
    if total > MAX_BYTES {
        return Err(SetError::TooLarge);
    }
    let key = |f: &RomFile| (f.crc, u64::from(f.size));
    let found = |g: &Game| {
        g.files
            .iter()
            .filter(|f| have.contains_key(&key(f)))
            .count()
    };
    // the complete game with the most files; `rev` so that a tie goes to the first in the table
    let complete = games
        .iter()
        .rev()
        .filter(|g| found(g) == g.files.len())
        .max_by_key(|g| g.files.len());
    let Some(game) = complete else {
        return Err(match games.iter().rev().max_by_key(|g| found(g)) {
            Some(g) if found(g) > 0 => SetError::Missing {
                game: g.name.clone(),
                files: g
                    .files
                    .iter()
                    .filter(|f| !have.contains_key(&key(f)))
                    .map(|f| f.name.clone())
                    .collect(),
            },
            _ => SetError::Unknown,
        });
    };
    let mut regions: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for f in &game.files {
        let entry = zip.by_index(have[&key(f)]).map_err(bad)?;
        let mut data = Vec::new();
        // reading to the end makes the zip crate check the checksum the entry claims
        entry
            .take(u64::from(f.size) + 1)
            .read_to_end(&mut data)
            .map_err(bad)?;
        if data.len() != f.size as usize {
            return Err(SetError::Zip(format!(
                "{} is not the size it claims",
                f.name
            )));
        }
        let region = regions
            .entry(f.region.clone())
            .or_insert_with(|| vec![region_fill(&game.board); region_size(&game.board, &f.region)]);
        let at = f.offset as usize;
        // the last byte of an interleaved file is the furthest; a swapped one of odd length reaches one further
        let end = at
            + (0..data.len())
                .rev()
                .take(2)
                .map(|i| f.load.at(i) + 1)
                .max()
                .unwrap_or(0);
        if region.len() < end {
            region.resize(end, region_fill(&game.board));
        }
        for (i, &byte) in data.iter().enumerate() {
            region[at + f.load.at(i)] = byte;
        }
    }
    Ok(GameSet { game, regions })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn file(name: &str, offset: u32, data: &[u8]) -> RomFile {
        RomFile {
            name: name.into(),
            region: "maincpu".into(),
            offset,
            size: data.len() as u32,
            crc: crc32fast::hash(data),
            load: Load::Plain,
        }
    }

    fn game(name: &str, files: Vec<RomFile>) -> Game {
        Game {
            name: name.into(),
            title: name.into(),
            board: "test".into(),
            parent: None,
            files,
        }
    }

    #[test]
    fn a_family_is_a_parent_with_its_clones_in_alphabetical_order() {
        let families = families();
        let willow = families.iter().find(|f| f.0 == "willow").unwrap();
        assert_eq!(willow.1, ["willowj", "willowu", "willowuo"]);
        assert!(families.is_sorted());
        // every game is named once, so no clone's parent is missing from the tables
        let named: usize = families.iter().map(|f| 1 + f.1.len()).sum();
        assert_eq!(named, games().len());
    }

    #[test]
    fn files_land_at_their_offsets_and_gaps_read_ff() {
        let g = [game("g", vec![file("a", 0, &[1, 2]), file("b", 4, &[3])])];
        let set = load_from(&g, &zip_of(&[("a", &[1, 2]), ("b", &[3])])).unwrap();
        assert_eq!(set.regions["maincpu"], [1, 2, 0xFF, 0xFF, 3]);
    }

    #[test]
    fn interleaved_files_fill_their_lanes() {
        let parts: [(&str, &[u8], Load, u32); 4] = [
            ("even", &[1, 2], Load::Byte16, 0),
            ("odd", &[11, 12], Load::Byte16, 1),
            ("swapped", &[21, 22], Load::Swap16, 4),
            ("wide", &[31, 32, 33, 34], Load::Word64, 6),
        ];
        let files = parts
            .iter()
            .map(|&(name, data, load, offset)| RomFile {
                load,
                ..file(name, offset, data)
            })
            .collect();
        let zip: Vec<(&str, &[u8])> = parts.iter().map(|p| (p.0, p.1)).collect();
        let g = [game("g", files)];
        let set = load_from(&g, &zip_of(&zip)).unwrap();
        assert_eq!(
            set.regions["maincpu"],
            [
                1, 11, 2, 12, 22, 21, 31, 32, 255, 255, 255, 255, 255, 255, 33, 34
            ]
        );
    }

    #[test]
    fn a_file_is_found_by_checksum_not_name() {
        let g = [game("g", vec![file("a", 0, &[1, 2])])];
        let set = load_from(&g, &zip_of(&[("../renamed.bin", &[1, 2])])).unwrap();
        assert_eq!(set.game.name, "g");
    }

    #[test]
    fn a_missing_file_names_the_closest_game_and_the_file() {
        let g = [
            game("far", vec![file("x", 0, &[9]), file("y", 1, &[8])]),
            game(
                "near",
                vec![file("a", 0, &[1]), file("b", 1, &[2]), file("c", 2, &[3])],
            ),
        ];
        let err = load_from(&g, &zip_of(&[("a", &[1]), ("b", &[2])])).unwrap_err();
        assert_eq!(
            err,
            SetError::Missing {
                game: "near".into(),
                files: vec!["c".into()]
            }
        );
        let none = load_from(&g, &zip_of(&[("z", &[7])])).unwrap_err();
        assert_eq!(none, SetError::Unknown);
    }

    #[test]
    fn the_fullest_match_wins_and_a_tie_goes_to_the_first() {
        let g = [
            game("parent", vec![file("a", 0, &[1])]),
            game("clone", vec![file("b", 0, &[2])]),
            game("bigger", vec![file("a", 0, &[1]), file("c", 1, &[3])]),
        ];
        let both = zip_of(&[("b", &[2]), ("a", &[1])]);
        assert_eq!(load_from(&g, &both).unwrap().game.name, "parent");
        let three = zip_of(&[("a", &[1]), ("b", &[2]), ("c", &[3])]);
        assert_eq!(load_from(&g, &three).unwrap().game.name, "bigger");
    }

    #[test]
    fn an_oversized_zip_is_refused() {
        let names: Vec<String> = (0..=MAX_ENTRIES).map(|i| i.to_string()).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &[0u8][..])).collect();
        assert_eq!(
            load_from(&[], &zip_of(&files)).unwrap_err(),
            SetError::TooLarge
        );
        assert!(matches!(
            load_from(&[], b"not a zip").unwrap_err(),
            SetError::Zip(_)
        ));
        let claims = |size: u64| {
            let mut zip = zip_of(&[("a", &[0])]);
            let directory = zip.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
            zip[directory + 24..directory + 28].copy_from_slice(&(size as u32).to_le_bytes());
            load_from(&[], &zip).unwrap_err()
        };
        assert_eq!(claims(MAX_BYTES), SetError::Unknown);
        assert_eq!(claims(MAX_BYTES + 1), SetError::TooLarge);
    }

    #[test]
    fn every_family_fits_in_one_zip() {
        for (parent, clones) in families() {
            let files: std::collections::BTreeSet<(u32, u32)> = games()
                .iter()
                .filter(|g| g.name == parent || clones.contains(&g.name.as_str()))
                .flat_map(|g| &g.files)
                .map(|f| (f.crc, f.size))
                .collect();
            let bytes: u64 = files.iter().map(|&(_, size)| u64::from(size)).sum();
            assert!(
                files.len() <= MAX_ENTRIES,
                "{parent}: {} files",
                files.len()
            );
            assert!(bytes <= MAX_BYTES, "{parent}: {bytes} bytes");
        }
    }

    #[test]
    fn the_shipped_table_holds_these_games() {
        let names: Vec<&str> = games().iter().map(|g| g.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "1942",
                "1942a",
                "1942b",
                "1942w",
                "1942h",
                "willow",
                "willowu",
                "willowuo",
                "willowj",
                "1941",
                "1941r1",
                "1941u",
                "1941j",
                "ffight",
                "ffighta",
                "ffightu",
                "ffightu1",
                "ffightua",
                "ffightub",
                "ffightuc",
                "ffightj",
                "ffightj1",
                "ffightj2",
                "ffightj3",
                "ffightj4",
                "sf2",
                "sf2ea",
                "sf2eb",
                "sf2ed",
                "sf2ee",
                "sf2ef",
                "sf2em",
                "sf2en",
                "sf2ua",
                "sf2ub",
                "sf2uc",
                "sf2ud",
                "sf2ue",
                "sf2uf",
                "sf2ug",
                "sf2uh",
                "sf2ui",
                "sf2uk",
                "sf2um",
                "sf2j",
                "sf2j17",
                "sf2ja",
                "sf2jc",
                "sf2jf",
                "sf2jh",
                "sf2jl",
                "sf2ce",
                "sf2ceea",
                "sf2ceec",
                "sf2ceua",
                "sf2ceub",
                "sf2ceuc",
                "sf2cet",
                "sf2ceja",
                "sf2cejb",
                "sf2cejc",
                "sf2hf",
                "sf2hfu",
                "sf2hfj",
                "forgottn",
                "forgottna",
                "forgottnu",
                "forgottnue",
                "forgottnuc",
                "forgottnua",
                "forgottnuaa",
                "forgottnj",
                "lostwrld",
                "lostwrldo",
                "ghouls",
                "ghoulsu",
                "daimakai",
                "daimakair",
                "strider",
                "striderua",
                "striderj",
                "striderjr",
                "dynwar",
                "dynwara",
                "dynwarj",
                "dynwarjr",
                "unsquad",
                "area88",
                "area88r",
                "mercs",
                "mercsu",
                "mercsur1",
                "mercsj",
                "mtwins",
                "chikij",
                "msword",
                "mswordr1",
                "mswordu",
                "mswordj",
                "cawing",
                "cawingr1",
                "cawingu",
                "cawingur1",
                "cawingj",
                "cawingjr",
                "nemo",
                "nemor1",
                "nemoj",
                "3wonders",
                "3wondersr1",
                "3wondersu",
                "wonder3",
                "kod",
                "kodr1",
                "kodr2",
                "kodu",
                "kodj",
                "kodja",
                "captcomm",
                "captcommr1",
                "captcommu",
                "captcommj",
                "captcommjr1",
                "knights",
                "knightsu",
                "knightsj",
                "knightsja",
                "varth",
                "varthr1",
                "varthu",
                "varthj",
                "varthjr",
                "cworld2j",
                "cworld2ja",
                "cworld2jb",
                "qad",
                "qadjr",
                "qtono2j",
                "pnickj",
                "gulunpa",
                "megaman",
                "megamana",
                "rockmanj",
                "pokonyan",
                "mpumpkin",
                "ganbare",
                "pang3",
                "pang3r1",
                "pang3j",
                "wof",
                "wofr1",
                "wofu",
                "wofa",
                "wofj",
                "dino",
                "dinou",
                "dinoa",
                "dinoj",
                "punisher",
                "punisheru",
                "punisherh",
                "punisherj",
                "slammast",
                "slammastu",
                "mbomberj",
                "mbombrd",
                "mbombrdj",
                "sfzch",
                "sfach",
                "sfzbch",
                "wofch",
                "19xx",
                "19xxu",
                "19xxa",
                "19xxar1",
                "19xxj",
                "19xxjr1",
                "19xxjr2",
                "19xxh",
                "19xxb",
                "gigawing",
                "gigawingj",
                "gigawinga",
                "gigawingh",
                "gigawingb",
                "sfa2",
                "sfa2u",
                "sfa2ur1",
                "sfz2j",
                "sfz2jr1",
                "sfz2a",
                "sfz2b",
                "sfz2br1",
                "sfz2h",
                "sfz2n",
                "sfz2al",
                "sfz2alr1",
                "sfz2alj",
                "sfz2alh",
                "sfz2alb",
                "sfa3",
                "sfa3u",
                "sfa3ur1",
                "sfa3us",
                "sfa3h",
                "sfa3hr1",
                "sfa3b",
                "sfz3j",
                "sfz3jr1",
                "sfz3jr2",
                "sfz3a",
                "sfz3ar1",
                "1944",
                "1944j",
                "1944u",
                "avsp",
                "avspu",
                "avspj",
                "avspa",
                "avsph",
                "airduel",
                "airduelm72",
                "airdueljm72",
                "airduelu",
                "dbreed",
                "dbreedm72",
                "dbreedjm72",
                "hharry",
                "hharryu",
                "dkgensan",
                "dkgensana",
                "dkgensanm72",
                "dkgensanm82",
                "imgfight",
                "imgfightj",
                "ltswords",
                "kengo",
                "kengoj",
                "nspirit",
                "nspiritj",
                "rtype",
                "rtypej",
                "rtypejp",
                "rtypeu",
                "rtype2",
                "rtype2j",
                "rtype2jc",
                "ddonpach",
                "ddonpachj",
                "ddonpacha",
                "agallet",
                "agalletu",
                "agalletj",
                "agalletk",
                "agallett",
                "agalleth",
                "agalleta",
                "agalletau",
                "agalletaj",
                "agalletak",
                "agalletat",
                "agalletah",
                "hotdogst",
                "theroes",
                "theroesa",
            ]
        );
        assert_eq!(region_size("capcom-1942", "maincpu"), 0x20000);
    }

    #[test]
    fn a_banked_program_leaves_room_above_its_first_half() {
        let at = [0, 0x7FFF, 0x8000, 0x1_FFFF].map(|i| Load::Banked.at(i));
        assert_eq!(at, [0, 0x7FFF, 0x1_0000, 0x2_7FFF]);
    }

    /// The owner's sets, when `RC_ARCADE_ROMS` names the folder of non-merged zips.
    #[test]
    fn every_known_set_loads() {
        let Ok(dir) = std::env::var("RC_ARCADE_ROMS") else {
            return;
        };
        for g in games() {
            let zip = std::fs::read(format!("{dir}/{}.zip", g.name)).unwrap();
            assert_eq!(load(&zip).unwrap().game.name, g.name);
        }
    }

    #[test]
    fn a_game_nobody_checked_is_untested_and_every_status_names_a_game() {
        assert_eq!(status("1942").status, "working");
        assert_eq!(status("no-such-game").status, "untested");
        for name in statuses().keys() {
            assert!(games().iter().any(|g| &g.name == name), "{name}");
        }
    }

    /// `RC_UPDATE=1 cargo test -p arcade-set` writes the list.
    #[test]
    fn the_list_of_games_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/games.md");
        if std::env::var_os("RC_UPDATE").is_some() {
            std::fs::write(path, list_markdown()).unwrap();
        }
        let written = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        assert_eq!(written, list_markdown());
    }
}
