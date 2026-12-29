//! The cabinet's controls (fact I10). Every switch closes to ground, so a pressed one reads 0.

/// The input port and the bit of the control `key`; `None` for a name the cabinet does not have.
pub(crate) fn find(key: &str) -> Option<(usize, u32)> {
    let system = ["Start1", "Start2", "Coin1", "Coin2", "Service"];
    if let Some(bit) = system.iter().position(|name| *name == key) {
        return Some((1, bit as u32));
    }
    let player = match key.get(..4)? {
        "Joy1" => 0,
        "Joy2" => 8,
        _ => return None,
    };
    let names = ["Right", "Left", "Down", "Up", "D", "C", "B", "A"];
    let bit = names.iter().position(|name| *name == &key[4..])?;
    Some((0, player + bit as u32))
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn the_controls_are_where_the_cabinet_has_them() {
        assert_eq!(find("Joy1Right"), Some((0, 0)));
        assert_eq!(find("Joy1A"), Some((0, 7)));
        assert_eq!(find("Joy2D"), Some((0, 12)));
        assert_eq!(find("Coin1"), Some((1, 2)));
        for odd in ["", "Joy", "Joy1", "Joy3A", "Joy1E", "Joyé", "Coin3"] {
            assert_eq!(find(odd), None, "{odd}");
        }
    }
}
