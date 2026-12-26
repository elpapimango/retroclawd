//! Pure helpers for the files the hotkey actions write (screenshots and quick
//! save states): paths, slot stepping and a UTC timestamp. No IO here, so
//! the naming rules are unit-tested directly; `emu_thread` does the writing.

use std::path::{Path, PathBuf};

/// Number of quick-save slots (`0..SLOT_COUNT`).
pub const SLOT_COUNT: u8 = 10;

/// `slot` moved by `delta`, wrapping around `0..SLOT_COUNT`.
pub fn step_slot(slot: u8, delta: i8) -> u8 {
    let count = i16::from(SLOT_COUNT);
    (i16::from(slot) + i16::from(delta)).rem_euclid(count) as u8
}

/// `<dir>/<machine>-slot<N>.state`
pub fn state_path(dir: &Path, machine_id: &str, slot: u8) -> PathBuf {
    dir.join(format!("{}-slot{slot}.state", file_safe(machine_id)))
}

/// Where the state of a slot is read from: `state_path`, or the file the same machine wrote under its id from before the rename
/// (`c64-slot1.state` for `commodore-c64`), when only that one is there. Saving always uses the new name.
pub fn saved_state_path(dir: &Path, tag: &str, slot: u8) -> PathBuf {
    let path = state_path(dir, tag, slot);
    if path.exists() {
        return path;
    }
    app_config::RENAMED_MACHINES
        .iter()
        .filter_map(|(old, new)| {
            let rest = tag.strip_prefix(new)?;
            (rest.is_empty() || rest.starts_with('-'))
                .then(|| state_path(dir, &format!("{old}{rest}"), slot))
        })
        .find(|old| old.exists())
        .unwrap_or(path)
}

/// `<dir>/<machine>-<YYYYMMDD>-<HHMMSS>.png` (UTC), with `-2`, `-3`... added
/// by `unique_path` if two screenshots land in the same second.
pub fn screenshot_path(dir: &Path, machine_id: &str, unix_secs: u64) -> PathBuf {
    let (y, mo, d, h, mi, s) = utc_from_unix(unix_secs);
    dir.join(format!(
        "{}-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}.png",
        file_safe(machine_id)
    ))
}

/// `<machine>-<YYYYMMDD>-<HHMMSS>.<extension>` (UTC): the name a "save"
/// dialog proposes.
pub fn timestamped_name(machine_id: &str, unix_secs: u64, extension: &str) -> String {
    let (y, mo, d, h, mi, s) = utc_from_unix(unix_secs);
    format!(
        "{}-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}.{extension}",
        file_safe(machine_id)
    )
}

/// `path` itself if nothing is there, else `name-2.ext`, `name-3.ext`, ...
pub fn unique_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2u32..)
        .map(|n| path.with_file_name(format!("{stem}-{n}{ext}")))
        .find(|candidate| !candidate.exists())
        .expect("an unused file name exists")
}

/// The name a screenshot or quick-save state file carries for a game: the file stem of what was loaded (`Game.zip#disk.d64` ->
/// `disk`, `https://host/p/Jet%20Set.tap?x=1` -> `Jet_Set`), so two games on one machine do not share save slots. `None` when
/// the source has no usable name.
pub fn game_stem(source: &str) -> Option<String> {
    let name = match source
        .split_once(".zip#")
        .or_else(|| source.split_once(".ZIP#"))
    {
        Some((_, entry)) => entry,
        None => source.split(['?', '#']).next().unwrap_or(source),
    };
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = name.replace("%20", " ");
    let stem = Path::new(&name).file_stem()?.to_string_lossy().into_owned();
    let stem: String = file_safe(stem.trim()).chars().take(60).collect();
    (!stem.trim_matches('_').is_empty()).then_some(stem)
}

/// The name of what was loaded, for people: the file's name without its extension. `None` when there is none.
pub fn media_title(source: &str) -> Option<String> {
    let name = match source
        .split_once(".zip#")
        .or_else(|| source.split_once(".ZIP#"))
    {
        Some((_, entry)) if entry != "*" => entry,
        Some((archive, _)) => &format!("{archive}.zip"),
        None => source,
    };
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = Path::new(name).file_stem()?.to_string_lossy();
    let name = name.trim();
    (!name.is_empty() && !name.starts_with("romm:")).then(|| name.to_string())
}

/// `<machine>` or, with a game, `<machine>-<game>`: what the file names above start with.
pub fn game_tag(machine_id: &str, game: Option<&str>) -> String {
    match game {
        Some(game) => format!("{}-{}", file_safe(machine_id), file_safe(game)),
        None => file_safe(machine_id),
    }
}

/// Machine ids are already file-name friendly (`zx-spectrum-128`); keep
/// anything unexpected from becoming a path separator.
fn file_safe(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Seconds since the Unix epoch to a UTC calendar time (Howard Hinnant's
/// civil-from-days algorithm; no time-zone data needed or available here).
pub fn utc_from_unix(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, mi, s) = (
        (rem / 3600) as u32,
        ((rem % 3600) / 60) as u32,
        (rem % 60) as u32,
    );
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, h, mi, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_saved_under_the_old_machine_id_is_still_found() {
        let dir = std::env::temp_dir().join(format!("rc-oldslot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("c64-Elite-slot2.state");
        std::fs::write(&old, b"x").unwrap();
        assert_eq!(saved_state_path(&dir, "commodore-c64-Elite", 2), old);
        let new = dir.join("commodore-c64-Elite-slot2.state");
        std::fs::write(&new, b"y").unwrap();
        assert_eq!(saved_state_path(&dir, "commodore-c64-Elite", 2), new);
        assert_eq!(
            saved_state_path(&dir, "atari-st", 2),
            dir.join("atari-st-slot2.state")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unix_time_converts_to_utc_calendar_time() {
        assert_eq!(utc_from_unix(0), (1970, 1, 1, 0, 0, 0));
        // 2000-03-01 00:00:00 UTC, right after a leap day.
        assert_eq!(utc_from_unix(951_868_800), (2000, 3, 1, 0, 0, 0));
        // 2024-02-29 12:34:56 UTC
        assert_eq!(utc_from_unix(1_709_210_096), (2024, 2, 29, 12, 34, 56));
        // 2026-10-10 00:00:00 UTC
        assert_eq!(utc_from_unix(1_791_590_400), (2026, 10, 10, 0, 0, 0));
    }

    #[test]
    fn unique_path_skips_existing_files() {
        let dir = std::env::temp_dir().join(format!("rc-host-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("shot.png");
        assert_eq!(unique_path(first.clone()), first);
        std::fs::write(&first, b"x").unwrap();
        assert_eq!(unique_path(first.clone()), dir.join("shot-2.png"));
        std::fs::write(dir.join("shot-2.png"), b"x").unwrap();
        assert_eq!(unique_path(first), dir.join("shot-3.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_game_is_named_by_the_stem_of_what_was_loaded() {
        assert_eq!(
            game_stem("roms/Jet Set Willy.tap").as_deref(),
            Some("Jet_Set_Willy")
        );
        assert_eq!(game_stem("C:\\games\\Elite.d64").as_deref(), Some("Elite"));
        assert_eq!(game_stem("pack.zip#disks/Zak.d81").as_deref(), Some("Zak"));
        assert_eq!(
            game_stem("https://x.org/p/Jet%20Set.tap?v=1").as_deref(),
            Some("Jet_Set")
        );
        assert_eq!(game_stem("pack.zip").as_deref(), Some("pack"));
        assert_eq!(game_stem("").as_deref(), None);
        assert_eq!(game_stem("../..").as_deref(), None);
    }

    #[test]
    fn a_title_keeps_the_file_name_as_it_is() {
        for (source, title) in [
            ("roms/Alien Storm (World).md", Some("Alien Storm (World)")),
            ("C:\\games\\Pok\u{e9} #1.d64", Some("Pok\u{e9} #1")),
            ("pack.zip#disks/Zak.d81", Some("Zak")),
            ("roms/kof98.zip#*", Some("kof98")),
            ("romm:7161", None),
            ("", None),
        ] {
            assert_eq!(media_title(source).as_deref(), title, "{source}");
        }
    }
}
