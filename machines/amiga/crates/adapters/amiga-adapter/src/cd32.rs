//! What the CD32's profile has instead of the computers': two pads, a disc, an extended ROM and a save memory; no keyboard and no floppy.

use std::path::PathBuf;

use adapter_api::{
    DebugValue, MachineKeyInfo, MachineOptionInfo, MachineOptionKind, MediaKind, NamedValue,
};
use amiga::JoyBits;
use amiga::cd32::pad;
use amiga::machine::Amiga;

use crate::option;

/// Where the save memory is kept when `backup_ram` names no file: one file, as the console has one memory for every game.
pub(crate) const DEFAULT_BACKUP: &str = "saves/amiga-cd32-backup.bin";

pub(crate) fn media_kinds() -> Vec<MediaKind> {
    vec![MediaKind::Other("disc-path".to_string())]
}

pub(crate) fn options() -> Vec<MachineOptionInfo> {
    vec![
        option(
            "disc",
            MachineOptionKind::Text,
            None,
            false,
            "The CD: a .chd, a .cue sheet or an .iso (also in a .zip, or romm:<id>); without one the CD player starts",
        ),
        option(
            "rom_kickstart",
            MachineOptionKind::File,
            None,
            true,
            "Kickstart 3.1 (40.60) of the CD32, 512 KiB",
        ),
        option(
            "rom_extended",
            MachineOptionKind::File,
            None,
            true,
            "The CD32's extended ROM (40.60), 512 KiB",
        ),
        option(
            "cd_speed",
            MachineOptionKind::Enum {
                choices: vec!["drive".to_string(), "double".to_string()],
            },
            Some(DebugValue::Text("drive".to_string())),
            false,
            "drive: single or double speed as the game asks; double: always double, so some games load faster",
        ),
        option(
            "backup_ram",
            MachineOptionKind::Text,
            None,
            false,
            "File of the 1 KiB save memory (default saves/amiga-cd32-backup.bin), written at exit when it changed; none: no file",
        ),
        adapter_api::ExecutionMode::option(
            "accurate (the default) times the 68EC020's cache and bus and the drive; fast uses a flat estimate and a drive at double speed",
        ),
    ]
}

/// One control of a pad: a direction or a button.
#[derive(Clone, Copy)]
enum Control {
    Direction(u8),
    Button(u8),
}
use Control::{Button, Direction};

/// The controls and the host keys that press the first pad's: arrows, X red, Z blue, S yellow, A green, Q reverse, W forward, Enter play.
const CONTROLS: [(&str, Control, &[&str]); 11] = [
    ("Up", Direction(JoyBits::UP), &["up", "arrowup"]),
    ("Down", Direction(JoyBits::DOWN), &["down", "arrowdown"]),
    ("Left", Direction(JoyBits::LEFT), &["left", "arrowleft"]),
    ("Right", Direction(JoyBits::RIGHT), &["right", "arrowright"]),
    ("Red", Button(pad::RED), &["x", "keyx"]),
    ("Blue", Button(pad::BLUE), &["z", "keyz"]),
    ("Yellow", Button(pad::YELLOW), &["s", "keys"]),
    ("Green", Button(pad::GREEN), &["a", "keya"]),
    ("Reverse", Button(pad::REVERSE), &["q", "keyq"]),
    ("Forward", Button(pad::FORWARD), &["w", "keyw"]),
    ("Play", Button(pad::PLAY), &["enter", "return"]),
];

pub(crate) fn key_names() -> Vec<MachineKeyInfo> {
    (1..=2)
        .flat_map(|n| {
            CONTROLS.iter().map(move |(name, _, aliases)| {
                let aliases = if n == 1 { *aliases } else { &[] };
                MachineKeyInfo::with_aliases(&format!("Joy{n}{name}"), aliases)
            })
        })
        .collect()
}

/// Presses or releases a control by its name (`Joy1Red`). The first pad is in the console's port 2 and the second in port 1, which is a
/// mouse port until that pad is used.
pub(crate) fn key(m: &mut Amiga, name: &str, pressed: bool) -> bool {
    let find = |prefix: &str| {
        let (head, tail) = name.split_at_checked(prefix.len())?;
        if !head.eq_ignore_ascii_case(prefix) {
            return None;
        }
        CONTROLS
            .iter()
            .find(|(n, ..)| n.eq_ignore_ascii_case(tail))
            .map(|(_, c, _)| *c)
    };
    let Some((port, control)) = find("Joy1")
        .map(|c| (1u8, c))
        .or_else(|| find("Joy2").map(|c| (0, c)))
    else {
        return false;
    };
    let mut directions = m.joystick_bits(port.into()).0;
    let mut buttons = m.pad_buttons(port.into());
    let (held, bit) = match control {
        Direction(b) => (&mut directions, b),
        Button(b) => (&mut buttons, b),
    };
    *held = if pressed { *held | bit } else { *held & !bit };
    m.pad(port, JoyBits(directions), buttons);
    true
}

/// The text of an option, when it is given.
fn text<'a>(options: &'a [NamedValue], key: &str) -> Option<&'a str> {
    options.iter().find_map(|o| match (&o.key, &o.value) {
        (k, DebugValue::Text(t)) if k == key && !t.is_empty() => Some(t.as_str()),
        _ => None,
    })
}

pub(crate) fn always_double(options: &[NamedValue]) -> Result<bool, String> {
    match text(options, "cd_speed") {
        None | Some("drive") => Ok(false),
        Some("double") => Ok(true),
        Some(other) => Err(format!("option cd_speed: {other}: must be drive or double")),
    }
}

/// The save memory's file and what was in it.
pub(crate) struct Backup {
    path: PathBuf,
    loaded: Vec<u8>,
}

/// Puts the disc in and fills the save memory from its file.
pub(crate) fn equip(m: &mut Amiga, options: &[NamedValue]) -> Result<Option<Backup>, String> {
    if let Some(path) = text(options, "disc") {
        let disc = amiga::Disc::open(std::path::Path::new(path))
            .map_err(|e| format!("option disc: {path}: {e}"))?;
        m.set_disc(Some(disc));
    }
    let path = match text(options, "backup_ram") {
        Some("none") => return Ok(None),
        other => PathBuf::from(other.unwrap_or(DEFAULT_BACKUP)),
    };
    match std::fs::read(&path) {
        Ok(bytes) => m
            .load_nvram(&bytes)
            .map_err(|e| format!("option backup_ram: {}: {e}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("option backup_ram: {}: {e}", path.display())),
    }
    let loaded = m.nvram().map(<[u8]>::to_vec).unwrap_or_default();
    Ok(Some(Backup { path, loaded }))
}

impl Backup {
    /// Writes the save memory to its file when it differs from what was read (to a temporary file, then renamed).
    pub(crate) fn save(&self, m: &Amiga) {
        let Some(now) = m.nvram().filter(|now| *now != self.loaded) else {
            return;
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            let temp = self.path.with_extension("tmp");
            std::fs::write(&temp, now)?;
            std::fs::rename(&temp, &self.path)
        };
        if let Err(e) = write() {
            eprintln!(
                "amiga-cd32: could not write the save memory to {}: {e}",
                self.path.display()
            );
        }
    }
}
