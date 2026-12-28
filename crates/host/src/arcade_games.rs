//! What the host asks of the arcade game tables before the machine starts: a game's settings are chosen by its name.

#[cfg(feature = "arcade-boards")]
use crate::adapters::ARCADE;

/// Every game's name, as in `machines/arcade/games/*.toml`; none in a program without the arcade boards.
#[cfg(feature = "arcade-boards")]
pub fn names() -> Vec<&'static str> {
    if !ARCADE {
        return Vec::new();
    }
    arcade_set::games()
        .iter()
        .map(|game| game.name.as_str())
        .collect()
}

/// Every parent game with the names of its clones, in the order of the tables; none in a program without the arcade boards.
#[cfg(feature = "arcade-boards")]
pub fn families() -> Vec<(&'static str, Vec<&'static str>)> {
    if !ARCADE {
        return Vec::new();
    }
    arcade_set::families()
}

/// The game in the zip `source` names (a path or `romm:<id>`), found by checksum as the machine finds it. `None` when
/// there is no such zip or no known game in it: the machine reports that when it loads it.
#[cfg(feature = "arcade-boards")]
pub fn identify(source: &str) -> Option<&'static str> {
    use std::io::Read;
    if !ARCADE {
        return None;
    }
    let path = match crate::romm::parse_source(source) {
        Some(item) => crate::romm::fetch(item.ok()?).ok()?,
        None => source.into(),
    };
    // no more than the machine would read, whatever the file is
    let mut zip = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(arcade_set::MAX_ZIP + 1)
        .read_to_end(&mut zip)
        .ok()?;
    if zip.len() as u64 > arcade_set::MAX_ZIP {
        return None;
    }
    let set = arcade_set::load(&zip).ok()?;
    Some(set.game.name.as_str())
}

#[cfg(not(feature = "arcade-boards"))]
pub fn names() -> Vec<&'static str> {
    Vec::new()
}

#[cfg(not(feature = "arcade-boards"))]
pub fn families() -> Vec<(&'static str, Vec<&'static str>)> {
    Vec::new()
}

#[cfg(not(feature = "arcade-boards"))]
pub fn identify(_source: &str) -> Option<&'static str> {
    None
}
