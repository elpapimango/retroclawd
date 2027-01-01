//! Which machine a file is for, and how that machine takes it.
//!
//! A file's type narrows the machines down; when more than one is left the contents decide, then the name of the folder
//! the file is in, then the first machine of the list (the most common one for that type).

use std::io::Read;
use std::path::{Path, PathBuf};

use host::dialogs::{FileKind, extensions_for};
use host::launch::is_p00_extension;

/// How a machine takes a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The machine's `rom` file: a console's cartridge.
    Rom,
    /// The path itself, as this text option: a CD image, or a zip that is a set of ROMs.
    Path(&'static str),
    Disk,
    Tape,
    Snapshot,
    Cartridge,
    Program,
}

/// What `extensions_for` (disks, tapes, snapshots) does not say. First machine first where several take a type.
const TYPES: &[(&str, Slot, &[&str])] = &[
    ("nintendo-nes", Slot::Rom, &["nes"]),
    ("nintendo-snes", Slot::Rom, &["sfc", "smc"]),
    ("nintendo-game-boy", Slot::Rom, &["gb"]),
    ("nintendo-game-boy-color", Slot::Rom, &["gbc", "gb"]),
    (
        "sega-genesis",
        Slot::Rom,
        &["md", "gen", "smd", "68k", "bin"],
    ),
    ("sega-master-system", Slot::Rom, &["sms", "bin"]),
    ("sega-game-gear", Slot::Rom, &["gg", "bin"]),
    ("sega-sg-1000", Slot::Rom, &["sg", "bin"]),
    ("sega-sc-3000", Slot::Rom, &["sc", "sg", "bin"]),
    ("sega-32x", Slot::Rom, &["32x", "bin"]),
    ("sega-cd", Slot::Path("disc"), &["cue", "chd", "iso", "m3u"]),
    (
        "nec-pc-engine-cd",
        Slot::Path("disc"),
        &["cue", "chd", "iso", "m3u"],
    ),
    (
        "amiga-cd32",
        Slot::Path("disc"),
        &["cue", "chd", "iso", "m3u"],
    ),
    ("nec-pc-engine", Slot::Rom, &["pce", "sgx", "bin"]),
    ("atari-2600", Slot::Rom, &["a26", "bin", "rom"]),
    ("atari-5200", Slot::Rom, &["a52", "bin"]),
    ("atari-7800", Slot::Rom, &["a78", "bin"]),
    ("atari-lynx", Slot::Rom, &["lnx", "lyx"]),
    ("colecovision", Slot::Rom, &["col", "rom", "bin"]),
    ("msx", Slot::Rom, &["rom", "mx1", "bin"]),
    ("amstrad-gx4000", Slot::Rom, &["cpr"]),
    ("amstrad-cpc6128plus", Slot::Rom, &["cpr"]),
    ("amstrad-cpc464plus", Slot::Rom, &["cpr"]),
    ("arcade", Slot::Path("rom"), &["zip"]),
    ("snk-neo-geo", Slot::Path("rom"), &["zip"]),
    ("snk-neo-geo-mvs", Slot::Path("rom"), &["zip"]),
    ("commodore-c64", Slot::Program, &["prg", "p00"]),
    ("commodore-c128", Slot::Program, &["prg", "p00"]),
    ("commodore-vic20", Slot::Program, &["prg", "p00"]),
    ("commodore-pet", Slot::Program, &["prg", "p00"]),
    ("commodore-cbm-8032", Slot::Program, &["prg", "p00"]),
    ("atari-st", Slot::Program, &["tos", "ttp", "prg"]),
    ("atari-mega-st", Slot::Program, &["tos", "ttp", "prg"]),
    ("atari-ste", Slot::Program, &["tos", "ttp", "prg"]),
    ("atari-800xl", Slot::Program, &["xex"]),
    ("atari-800", Slot::Program, &["xex"]),
    ("atari-65xe", Slot::Program, &["xex"]),
    ("atari-130xe", Slot::Program, &["xex"]),
    ("commodore-c64", Slot::Cartridge, &["crt"]),
    (
        "commodore-vic20",
        Slot::Cartridge,
        &["crt", "a0", "20", "40", "60"],
    ),
    ("atari-st", Slot::Cartridge, &["stc"]),
    ("atari-mega-st", Slot::Cartridge, &["stc"]),
    ("atari-ste", Slot::Cartridge, &["stc"]),
    // a +D or DISCiPLE disk: `extensions_for` lists the types as snapshots too
    ("sinclair-zx-spectrum", Slot::Disk, &["mgt", "img"]),
    ("sinclair-zx-spectrum-128", Slot::Disk, &["mgt", "img"]),
    ("sinclair-zx-spectrum-2a3", Slot::Disk, &["mgt", "img"]),
    ("atari-800xl", Slot::Cartridge, &["car"]),
    ("atari-800", Slot::Cartridge, &["car"]),
    ("atari-65xe", Slot::Cartridge, &["car"]),
    ("atari-130xe", Slot::Cartridge, &["car"]),
];

/// The machine asked first for a type several machines take as a disk, tape or snapshot.
const FIRST: &[&str] = &[
    "sinclair-zx-spectrum",
    "sinclair-zx-spectrum-128",
    "sinclair-zx81",
    "amstrad-cpc6128",
    "amstrad-cpc464",
    "commodore-c64",
    "atari-800xl",
    "atari-st",
    "amiga-500",
    "sharp-x68000",
];

/// Types `extensions_for` offers that are too general to claim for a whole core.
const TOO_GENERAL: [&str; 1] = ["wav"];

/// How `machine` takes a file of type `extension`.
pub fn slot_for(machine: &str, extension: &str) -> Option<Slot> {
    let extension = if is_p00_extension(extension) {
        "p00"
    } else {
        extension
    };
    let listed = TYPES
        .iter()
        .find(|(m, _, types)| *m == machine && types.contains(&extension));
    if let Some((_, slot, _)) = listed {
        return Some(*slot);
    }
    // a snapshot before a tape: a ZX81 `.p` is both, and the first needs no LOAD
    [
        (FileKind::Snapshot, Slot::Snapshot),
        (FileKind::Disk, Slot::Disk),
        (FileKind::Tape, Slot::Tape),
    ]
    .into_iter()
    .find(|(kind, _)| extensions_for(*kind, machine).contains(&extension))
    .map(|(_, slot)| slot)
}

/// Every file type some machine of `machines` takes, for the frontend's file browser.
pub fn extensions(machines: &[&str]) -> Vec<String> {
    let mut all: Vec<String> = TYPES
        .iter()
        .filter(|(m, _, _)| machines.contains(m))
        .flat_map(|(_, _, types)| types.iter())
        .chain(machines.iter().flat_map(|m| {
            [FileKind::Snapshot, FileKind::Disk, FileKind::Tape]
                .into_iter()
                .flat_map(move |kind| extensions_for(kind, m).iter())
        }))
        .filter(|e| !TOO_GENERAL.contains(e))
        .map(ToString::to_string)
        .collect();
    all.extend(["zip", "7z", "m3u"].map(String::from));
    all.sort();
    all.dedup();
    all
}

/// What a folder is called, in lower case, and the machine it means. The first line that fits wins, so the longer names
/// come first. Written for the names of RetroArch's databases, No-Intro, EmulationStation and RomM.
const FOLDERS: &[(&[&str], &str)] = &[
    (&["32x"], "sega-32x"),
    (
        &["sega cd", "mega-cd", "mega cd", "segacd", "megacd"],
        "sega-cd",
    ),
    (&["mega drive", "megadrive", "genesis"], "sega-genesis"),
    (&["game gear", "gamegear"], "sega-game-gear"),
    (
        &["master system", "mastersystem", "mark iii"],
        "sega-master-system",
    ),
    (&["sc-3000", "sc3000"], "sega-sc-3000"),
    (&["sg-1000", "sg1000"], "sega-sg-1000"),
    (
        &["game boy color", "gameboy color", "gameboy-color"],
        "nintendo-game-boy-color",
    ),
    (&["game boy", "gameboy"], "nintendo-game-boy"),
    (
        &["super nintendo", "super famicom", "snes"],
        "nintendo-snes",
    ),
    (&["nintendo entertainment", "famicom"], "nintendo-nes"),
    (
        &[
            "pc engine cd",
            "turbografx-cd",
            "turbografx cd",
            "pcenginecd",
            "pc-engine-cd",
        ],
        "nec-pc-engine-cd",
    ),
    (
        &["pc engine", "turbografx", "pcengine", "supergrafx"],
        "nec-pc-engine",
    ),
    (&["neo geo", "neogeo", "neo-geo"], "snk-neo-geo"),
    (&["colecovision"], "colecovision"),
    (&["msx"], "msx"),
    (&["2600"], "atari-2600"),
    (&["5200"], "atari-5200"),
    (&["7800"], "atari-7800"),
    (&["lynx"], "atari-lynx"),
    (&["atari ste"], "atari-ste"),
    (&["atari st", "atarist"], "atari-st"),
    (&["130xe"], "atari-130xe"),
    (&["65xe"], "atari-65xe"),
    (
        &["800xl", "atari 8-bit", "atari800", "atari 800"],
        "atari-800xl",
    ),
    (&["cd32"], "amiga-cd32"),
    (&["amiga 1200", "amiga1200"], "amiga-1200"),
    (&["amiga"], "amiga-500"),
    (&["gx4000"], "amstrad-gx4000"),
    (&["cpc 464", "cpc464"], "amstrad-cpc464"),
    (&["cpc 664", "cpc664"], "amstrad-cpc664"),
    (&["amstrad", "cpc"], "amstrad-cpc6128"),
    (
        &["c128", "commodore 128", "commodore - 128"],
        "commodore-c128",
    ),
    (&["vic-20", "vic20", "vic 20"], "commodore-vic20"),
    (&["commodore - pet", "commodore pet"], "commodore-pet"),
    (&["commodore 64", "commodore - 64", "c64"], "commodore-c64"),
    (
        &["spectrum +3", "spectrum 2a", "plus3"],
        "sinclair-zx-spectrum-2a3",
    ),
    (&["spectrum 128", "spectrum128"], "sinclair-zx-spectrum-128"),
    (&["spectrum"], "sinclair-zx-spectrum"),
    (&["zx81", "zx 81"], "sinclair-zx81"),
    (&["zx80", "zx 80"], "sinclair-zx80"),
    (&["x68030"], "sharp-x68030"),
    (&["x68000", "x68k"], "sharp-x68000"),
];

fn by_folder(path: &Path, candidates: &[&'static str]) -> Option<&'static str> {
    path.ancestors().skip(1).take(3).find_map(|folder| {
        let name = folder.file_name()?.to_string_lossy().to_lowercase();
        if let Some(exact) = candidates.iter().find(|m| **m == name) {
            return Some(*exact);
        }
        FOLDERS
            .iter()
            .filter(|(names, _)| names.iter().any(|n| name.contains(n)))
            .find_map(|(_, machine)| candidates.iter().find(|c| *c == machine).copied())
    })
}

/// The machines that take `extension`, the likeliest first.
fn candidates(extension: &str, machines: &[&'static str]) -> Vec<&'static str> {
    let rank = |m: &str| {
        TYPES
            .iter()
            .position(|(t, _, types)| *t == m && types.contains(&extension))
            .or_else(|| FIRST.iter().position(|f| *f == m).map(|n| TYPES.len() + n))
            .unwrap_or(usize::MAX)
    };
    let mut found: Vec<&'static str> = machines
        .iter()
        .copied()
        .filter(|m| slot_for(m, extension).is_some())
        .collect();
    found.sort_by_key(|m| rank(m));
    found
}

fn at(bytes: &[u8], offset: usize, text: &[u8]) -> bool {
    bytes.get(offset..).is_some_and(|b| b.starts_with(text))
}

fn byte(bytes: &[u8], offset: usize) -> u8 {
    bytes.get(offset).copied().unwrap_or(0)
}

fn holds(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|w| w == text)
}

/// The cartridge a raw dump (`.bin`, `.rom`) is, by what its machine looks for at the start.
fn cartridge(bytes: &[u8]) -> Option<&'static str> {
    if at(bytes, 0x100, b"SEGA 32X") || at(bytes, 0x3C0, b"MARS") {
        return Some("sega-32x");
    }
    if at(bytes, 0x100, b"SEGA") || at(bytes, 0x100, b" SEGA") {
        return Some("sega-genesis");
    }
    if let Some(offset) = [0x7FF0, 0x3FF0, 0x1FF0]
        .into_iter()
        .find(|o| at(bytes, *o, b"TMR SEGA"))
    {
        // regions 5 to 7 are the Game Gear's
        let handheld = (5..=7).contains(&(byte(bytes, offset + 15) >> 4));
        return Some(if handheld {
            "sega-game-gear"
        } else {
            "sega-master-system"
        });
    }
    if at(bytes, 1, b"ATARI7800") {
        return Some("atari-7800");
    }
    if at(bytes, 0, &[0xAA, 0x55]) || at(bytes, 0, &[0x55, 0xAA]) {
        return Some("colecovision");
    }
    if at(bytes, 0, b"AB") || at(bytes, 0x4000, b"AB") {
        return Some("msx");
    }
    atari_console(bytes)
}

/// A dump of an Atari console without a header, by the end of its ROM. A 7800 checks the eight bytes there before it starts
/// a cartridge: $FF, then the page the program begins on with 3 or 7 in the low half. A 2600 cartridge is small and its
/// reset vector points into the ROM, where address bit 12 is set.
fn atari_console(bytes: &[u8]) -> Option<&'static str> {
    let &[region, start, _, _, _, reset, ..] = bytes.last_chunk::<8>()?;
    if bytes.len().is_multiple_of(0x4000) && region == 0xFF && matches!(start & 15, 3 | 7) {
        return Some("atari-7800");
    }
    (bytes.len() <= 0x8000 && reset & 0x10 != 0).then_some("atari-2600")
}

/// The Spectrum a `.z80` was saved on.
fn z80_machine(b: &[u8]) -> &'static str {
    let (version1, length, hardware) = (byte(b, 6) | byte(b, 7) != 0, byte(b, 30), byte(b, 34));
    match hardware {
        _ if version1 => "sinclair-zx-spectrum",
        7 | 8 | 13 => "sinclair-zx-spectrum-2a3",
        3 if length == 23 => "sinclair-zx-spectrum-128",
        4..=6 | 9 | 12 => "sinclair-zx-spectrum-128",
        _ => "sinclair-zx-spectrum",
    }
}

/// The machine a file's own header names.
pub fn by_contents(extension: &str, b: &[u8]) -> Option<&'static str> {
    match extension {
        "bin" | "rom" => cartridge(b),
        "gb" => Some(if byte(b, 0x143) & 0x80 != 0 {
            "nintendo-game-boy-color"
        } else {
            "nintendo-game-boy"
        }),
        "prg" => Some(match (byte(b, 0), byte(b, 1)) {
            (0x60, 0x1A) => "atari-st",
            (0x01, 0x04) => "commodore-pet",
            (0x01, 0x10 | 0x12) => "commodore-vic20",
            (0x01, 0x1C) => "commodore-c128",
            _ => "commodore-c64",
        }),
        "crt" => Some(if at(b, 0, b"VIC20") {
            "commodore-vic20"
        } else {
            "commodore-c64"
        }),
        "tap" if at(b, 0, b"C64-TAPE-RAW") => Some(match byte(b, 13) {
            1 => "commodore-vic20",
            _ => "commodore-c64",
        }),
        "tap" => Some("sinclair-zx-spectrum"),
        "cas" => Some(if at(b, 0, b"FUJI") {
            "atari-800xl"
        } else {
            "msx"
        }),
        "sna" if at(b, 0, b"MV - SNA") => Some(match byte(b, 0x6D) {
            0 if byte(b, 0x10) >= 2 => "amstrad-cpc464",
            1 => "amstrad-cpc664",
            4 => "amstrad-cpc6128plus",
            5 => "amstrad-cpc464plus",
            6 => "amstrad-gx4000",
            _ => "amstrad-cpc6128",
        }),
        "sna" => Some(if b.len() > 49_179 {
            "sinclair-zx-spectrum-128"
        } else {
            "sinclair-zx-spectrum"
        }),
        "z80" => Some(z80_machine(b)),
        "szx" => Some(match byte(b, 6) {
            0 | 1 => "sinclair-zx-spectrum",
            4..=6 => "sinclair-zx-spectrum-2a3",
            _ => "sinclair-zx-spectrum-128",
        }),
        "tzx" => Some("sinclair-zx-spectrum"),
        "cdt" => Some("amstrad-cpc464"),
        "trd" | "scl" => Some("sinclair-zx-spectrum-128"),
        // the sectors of a CPC disk are numbered from $41 or $C1, a +3's from 1
        "dsk" | "edsk" if at(b, 0, b"MV - CPC") || at(b, 0, b"EXTENDED") => {
            Some(if byte(b, 0x11A) >= 0x41 {
                "amstrad-cpc6128"
            } else {
                "sinclair-zx-spectrum-2a3"
            })
        }
        _ => None,
    }
}

/// The console a CD is for, by the first sectors of its first data track.
fn by_disc(path: &Path) -> Option<&'static str> {
    let first = disc::discs_of(path).ok()?.into_iter().next()?;
    let mut disc = disc::Disc::open(&first).ok()?;
    let starts: Vec<u32> = disc.tracks().iter().map(|t| t.start_lba).collect();
    let mut sector = [0u8; disc::USER_SECTOR];
    for start in starts.into_iter().take(3) {
        if disc.read_user(start, &mut sector).is_err() {
            continue; // music
        }
        if at(&sector, 0, b"SEGADISCSYSTEM") || at(&sector, 0, b"SEGABOOTDISC") {
            return Some("sega-cd");
        }
        if disc.read_user(start + 1, &mut sector).is_ok() && holds(&sector, b"PC Engine CD-ROM") {
            return Some("nec-pc-engine-cd");
        }
        // an ISO 9660 disc whose system area names the computer
        if disc.read_user(start + 16, &mut sector).is_ok()
            && at(&sector, 1, b"CD001")
            && (at(&sector, 8, b"CDTV") || at(&sector, 8, b"AMIGA"))
        {
            return Some("amiga-cd32");
        }
    }
    None
}

/// The names in a zip, in lower case.
fn zip_names(path: &Path) -> Vec<String> {
    std::fs::File::open(path)
        .ok()
        .and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).ok())
        .map(|zip| zip.file_names().map(str::to_lowercase).collect())
        .unwrap_or_default()
}

/// Whether the names are those of a Neo Geo cartridge: a program ROM and a pair of sprite ROMs.
fn is_neo_geo_set(names: &[String]) -> bool {
    let has = |part: &str| {
        names.iter().any(|n| {
            let n = n.rsplit('/').next().unwrap_or(n);
            n.ends_with(&format!(".{part}"))
                || n.contains(&format!("-{part}."))
                || n.contains(&format!("_{part}."))
        })
    };
    (has("p1") || has("p1k") || has("pg1") || has("ep1")) && has("c1")
}

/// A file the player picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    /// As the host's loaders take it: a path, or `archive.zip#entry`.
    pub source: String,
    /// The type of what is inside.
    pub extension: String,
}

fn extension_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// What `source` is: a zip that is no set of its own stands for the file in it.
pub fn inspect(source: &str) -> Result<Content, String> {
    let (base, entry) = file_loader::split_entry_selector(source);
    let content = |extension| Content {
        source: source.to_string(),
        extension,
    };
    if let Some(entry) = entry.filter(|e| e != "*") {
        return Ok(content(extension_of(&entry)));
    }
    let outer = extension_of(base);
    if outer == "7z" {
        return Ok(content(host::inputs::extension(source)));
    }
    if outer != "zip" {
        return Ok(content(outer));
    }
    let names = zip_names(Path::new(base));
    let inner = |wanted: &[&str]| {
        names
            .iter()
            .map(|n| extension_of(n))
            .find(|e| wanted.contains(&e.as_str()))
    };
    if let Some(disc) = inner(&["cue", "chd", "iso"]) {
        return Ok(Content {
            source: host::media_set::resolve(base)?,
            extension: disc,
        });
    }
    let files: Vec<&String> = names.iter().filter(|n| !n.ends_with('/')).collect();
    if let [only] = files[..]
        && extension_of(only) != "zip"
    {
        return Ok(content(extension_of(only)));
    }
    Ok(content(outer))
}

/// The machine `content` is for, out of `machines`.
pub fn detect(content: &Content, machines: &[&'static str]) -> Result<&'static str, String> {
    let (base, _) = file_loader::split_entry_selector(&content.source);
    let path = Path::new(base);
    let extension = content.extension.as_str();
    let found = candidates(extension, machines);
    let accept = |m: &'static str| found.contains(&m).then_some(m);
    let named = || by_folder(path, &found);
    match extension {
        "zip" => {
            if host::arcade_games::identify(base).is_some() {
                return accept("arcade").ok_or_else(|| nothing(extension));
            }
            if is_neo_geo_set(&zip_names(path)) {
                return named()
                    .or_else(|| accept("snk-neo-geo"))
                    .or_else(|| accept("snk-neo-geo-mvs"))
                    .ok_or_else(|| nothing(extension));
            }
            Err(
                "the zip is no arcade game this core knows, and holds more than one file: unpack it, or choose the \
                 machine in the core options"
                    .to_string(),
            )
        }
        "m3u" => {
            let first = playlist(&content.source)?
                .into_iter()
                .next()
                .ok_or("the playlist is empty")?;
            let first = inspect(&first)?;
            if first.extension == "m3u" {
                return Err("a playlist cannot hold another playlist".into());
            }
            detect(&first, machines)
        }
        "cue" | "chd" | "iso" => by_disc(path)
            .and_then(accept)
            .or_else(named)
            .or_else(|| found.first().copied())
            .ok_or_else(|| nothing(extension)),
        _ if found.len() > 1 => {
            let bytes = host::inputs::load(&content.source)?;
            Ok(by_contents(extension, &bytes.bytes)
                .and_then(|m| refine(m, named(), &found))
                .or_else(named)
                .unwrap_or(found[0]))
        }
        _ => found.first().copied().ok_or_else(|| nothing(extension)),
    }
}

/// The contents name a family's usual machine; a folder named after another machine of the same make is more exact.
fn refine(
    by_contents: &'static str,
    by_folder: Option<&'static str>,
    found: &[&'static str],
) -> Option<&'static str> {
    let make = |m: &str| m.split('-').next().map(str::to_string);
    by_folder
        .filter(|f| make(f) == make(by_contents) && !exact(by_contents))
        .or_else(|| found.contains(&by_contents).then_some(by_contents))
}

/// Machines only named when the file says so itself.
fn exact(machine: &str) -> bool {
    machine.starts_with("sega-") || machine.starts_with("nintendo-")
}

fn nothing(extension: &str) -> String {
    format!("no machine of this core takes a .{extension} file")
}

/// Whether `file` is on a network share or a device, in any way Windows writes one, other than the share its playlist is on
/// (which the player opened).
fn leaves_computer(file: &Path, playlist: &Path) -> bool {
    use std::path::{Component, Prefix};
    let place = |path: &Path| match path.components().next() {
        Some(Component::Prefix(p)) if !matches!(p.kind(), Prefix::Disk(_)) => Some(
            p.as_os_str()
                .to_string_lossy()
                .replace('/', "\\")
                .to_lowercase(),
        ),
        _ => None,
    };
    // the object manager's own names, which are no prefix to the standard library
    let plain = file.to_string_lossy().replace('/', "\\");
    let refused = match place(file) {
        Some(place_of_file) => place(playlist) != Some(place_of_file),
        // two separators that are no prefix to the standard library may still be one to Windows
        None => plain.starts_with("\\\\"),
    };
    refused || plain.contains("\\??\\")
}

/// The files of an `.m3u`, or the file itself.
pub fn playlist(source: &str) -> Result<Vec<String>, String> {
    if !host::playlist::is_playlist(source) {
        return Ok(vec![source.to_string()]);
    }
    let mut text = Vec::new();
    std::fs::File::open(source)
        .map_err(|e| format!("{source}: {e}"))?
        .take(1 << 20)
        .read_to_end(&mut text)
        .map_err(|e| format!("{source}: {e}"))?;
    // RetroArch's playlists may add a label: `disk.adf|Disk 1`
    let text: String = String::from_utf8_lossy(&text)
        .lines()
        .map(|l| l.split('|').next().unwrap_or(l).to_string() + "\n")
        .collect();
    let files: Vec<PathBuf> = host::playlist::parse_m3u(&text, source)?;
    for file in &files {
        let name = file.to_string_lossy();
        // opening one would send the player's Windows name and password hash to a server the playlist chose
        if leaves_computer(file, Path::new(source)) || name.contains("://") {
            return Err(format!("the playlist names a network path: {name}"));
        }
    }
    Ok(files
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_headerless_atari_cartridge_is_known_by_its_last_bytes() {
        let mut rom = vec![0u8; 0x4000];
        rom[0x3FF8..].copy_from_slice(&[0xFF, 0xC7, 0, 0xC0, 0, 0xC0, 0, 0xC0]);
        assert_eq!(by_contents("bin", &rom), Some("atari-7800"));
        let mut rom = vec![0u8; 0x1000];
        rom[0xFF8..].copy_from_slice(&[0, 0, 0, 0xF0, 0, 0xF0, 0, 0xF0]);
        assert_eq!(by_contents("bin", &rom), Some("atari-2600"));
        assert_eq!(by_contents("bin", &[0u8; 0x80000]), None);
    }

    fn machines() -> Vec<&'static str> {
        crate::options::profiles()
            .iter()
            .map(|p| p.machine_id.as_str())
            .collect()
    }

    #[test]
    fn every_name_in_the_tables_is_a_machine() {
        let machines = machines();
        for name in TYPES
            .iter()
            .map(|t| t.0)
            .chain(FIRST.iter().copied())
            .chain(FOLDERS.iter().map(|f| f.1))
        {
            assert!(machines.contains(&name), "{name}");
        }
    }

    /// A machine no file type leads to could only be started empty.
    #[test]
    fn every_machine_takes_some_file() {
        for machine in machines() {
            assert!(
                extensions(&[machine])
                    .iter()
                    .any(|e| slot_for(machine, e).is_some()),
                "{machine}"
            );
        }
    }

    #[test]
    fn contents_pick_between_machines_with_the_same_file_type() {
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x108].copy_from_slice(b"SEGA MEG");
        assert_eq!(by_contents("bin", &rom), Some("sega-genesis"));
        let mut rom = vec![0u8; 0x8000];
        rom[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
        rom[0x7FFF] = 0x4C;
        assert_eq!(by_contents("bin", &rom), Some("sega-master-system"));
        rom[0x7FFF] = 0x6C;
        assert_eq!(by_contents("bin", &rom), Some("sega-game-gear"));
        assert_eq!(by_contents("rom", b"AB\0\x40"), Some("msx"));
        assert_eq!(by_contents("prg", &[1, 8]), Some("commodore-c64"));
        assert_eq!(by_contents("prg", &[0x60, 0x1A]), Some("atari-st"));
        let mut dsk = vec![0u8; 0x200];
        dsk[..8].copy_from_slice(b"EXTENDED");
        dsk[0x11A] = 0xC1;
        assert_eq!(by_contents("dsk", &dsk), Some("amstrad-cpc6128"));
        dsk[0x11A] = 1;
        assert_eq!(by_contents("dsk", &dsk), Some("sinclair-zx-spectrum-2a3"));
    }

    #[test]
    fn the_folder_decides_when_the_contents_do_not() {
        let all = machines();
        let found = candidates("bin", &all);
        let folder = |p: &str| by_folder(Path::new(p), &found);
        assert_eq!(folder("roms/Atari - 2600/x.bin"), Some("atari-2600"));
        assert_eq!(folder("roms/ColecoVision/A-Z/x.bin"), Some("colecovision"));
        assert_eq!(folder("roms/sega-game-gear/x.bin"), Some("sega-game-gear"));
        assert_eq!(folder("roms/stuff/x.bin"), None);
        // a folder of a machine that does not take the type says nothing
        assert_eq!(folder("roms/amiga/x.bin"), None);
    }

    #[test]
    fn a_playlist_gives_files_and_refuses_the_network() {
        let dir = std::env::temp_dir().join(format!("rc-lr-m3u-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let list = dir.join("game.m3u");
        std::fs::write(&list, "#EXTM3U\na.adf|Disk 1\nb.adf\n").unwrap();
        let files = playlist(&list.to_string_lossy()).unwrap();
        assert_eq!(files.len(), 2);
        assert!(files[0].ends_with("a.adf"), "{files:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn every_spelling_of_a_network_path_is_refused() {
        let dir = std::env::temp_dir().join(format!("rc-lr-unc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let list = dir.join("game.m3u");
        for entry in [
            r"\\server\share\a.adf",
            "//server/share/a.adf",
            r"/\server\share\a.adf",
            r"\/server/share/a.adf",
            r"\\?\UNC\server\share\a.adf",
            r"\\.\UNC\server\share\a.adf",
            r"\??\UNC\server\share\a.adf",
            "ftp://server/a.adf",
        ] {
            std::fs::write(&list, format!("a.adf\n{entry}\n")).unwrap();
            let files = playlist(&list.to_string_lossy());
            assert!(files.is_err(), "{entry}: {files:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();

        // a playlist on the player's own share names files there
        let list = Path::new(r"\\nas\games\x.m3u");
        assert!(!leaves_computer(Path::new(r"//NAS/games/a.adf"), list));
        assert!(leaves_computer(Path::new(r"\\other\games\a.adf"), list));
        for odd in [
            "//server//share/a.adf",
            "///server/share/a.adf",
            r"\\/server\share\a.adf",
            "//server",
        ] {
            for list in [r"games\x.m3u", r"C:\games\x.m3u", r"\\nas\games\x.m3u"] {
                assert!(
                    leaves_computer(Path::new(odd), Path::new(list)),
                    "{odd} in {list}"
                );
            }
        }
        assert!(!leaves_computer(
            Path::new("C:/games/a.adf"),
            Path::new("x.m3u")
        ));
        assert!(!leaves_computer(
            Path::new("games/a.adf"),
            Path::new("x.m3u")
        ));
    }
}
