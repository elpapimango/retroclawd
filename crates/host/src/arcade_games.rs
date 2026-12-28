//! What the host asks of the arcade game tables before the machine starts: a game's settings are chosen by its name.

/// Every game's name, as in `machines/arcade/games/*.toml`; none in a build without the arcade boards.
#[cfg(feature = "arcade-boards")]
pub fn names() -> Vec<&'static str> {
    arcade_set::games()
        .iter()
        .map(|game| game.name.as_str())
        .collect()
}

/// The game in the zip `source` names (a path or `romm:<id>`), found by checksum as the machine finds it. `None` when
/// there is no such zip or no known game in it: the machine reports that when it loads it.
#[cfg(feature = "arcade-boards")]
pub fn identify(source: &str) -> Option<&'static str> {
    let path = match crate::romm::parse_source(source) {
        Some(item) => crate::romm::fetch(item.ok()?).ok()?,
        None => source.into(),
    };
    let zip = std::fs::read(path).ok()?;
    let set = arcade_set::load(&zip).ok()?;
    Some(set.game.name.as_str())
}

#[cfg(not(feature = "arcade-boards"))]
pub fn names() -> Vec<&'static str> {
    Vec::new()
}

#[cfg(not(feature = "arcade-boards"))]
pub fn identify(_source: &str) -> Option<&'static str> {
    None
}
