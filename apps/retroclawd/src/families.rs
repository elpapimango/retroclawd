//! The machine families linked into this program, selected by cargo features.

use family_api::MachineFamily;

#[cfg(all(
    feature = "variant-arcade",
    any(
        feature = "sinclair",
        feature = "amstrad",
        feature = "commodore",
        feature = "atari",
        feature = "amiga",
        feature = "sega",
        feature = "nec",
        feature = "nintendo"
    )
))]
compile_error!(
    "rcda is the arcade-only program: build it with --no-default-features --features variant-arcade"
);
#[cfg(all(
    feature = "variant-console",
    any(
        feature = "sinclair",
        feature = "amstrad",
        feature = "commodore",
        feature = "atari",
        feature = "amiga"
    )
))]
compile_error!(
    "rcdc is the console-only program: build it with --no-default-features --features variant-console"
);
#[cfg(all(
    feature = "variant-home",
    any(
        feature = "sega",
        feature = "snk",
        feature = "nec",
        feature = "nintendo"
    )
))]
compile_error!(
    "rcdh is the home-computer-only program: build it with --no-default-features --features variant-home"
);

/// What a machine is, for `--list-machine`: the programs `rcdh`, `rcdc` and `rcda` each link machines of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MachineKind {
    Home,
    Console,
    Arcade,
}

impl MachineKind {
    const ALL: [MachineKind; 3] = [MachineKind::Home, MachineKind::Console, MachineKind::Arcade];

    fn heading(self) -> &'static str {
        match self {
            MachineKind::Home => "home computers",
            MachineKind::Console => "consoles",
            MachineKind::Arcade => "arcade",
        }
    }
}

/// The kind of a machine id. The Neo Geo is the AES console, except in `rcda` (the arcade program), where it is the MVS
/// arcade board; the GX4000 is the Amstrad's console and stays one wherever the Amstrad family is linked (`rcdh`).
pub(crate) fn machine_kind(id: &str) -> MachineKind {
    match id {
        "neogeo" if cfg!(feature = "variant-arcade") => MachineKind::Arcade,
        "gx4000" | "sega-genesis" | "sega-cd" | "sega-master-system" | "sega-game-gear"
        | "neogeo" | "pcengine" | "pcengine-cd" | "nes" | "snes" => MachineKind::Console,
        _ => MachineKind::Home,
    }
}

/// The machine ids grouped by kind (home computers, consoles, arcade; a kind with no machine is left out), in the order
/// given inside each group.
pub(crate) fn group_by_kind<'a>(
    ids: impl IntoIterator<Item = &'a str>,
) -> Vec<(&'static str, Vec<&'a str>)> {
    let ids: Vec<&str> = ids.into_iter().collect();
    MachineKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let group: Vec<&str> = ids
                .iter()
                .copied()
                .filter(|id| machine_kind(id) == kind)
                .collect();
            (!group.is_empty()).then(|| (kind.heading(), group))
        })
        .collect()
}

/// Every machine family this build contains.
#[allow(unused_mut, clippy::vec_init_then_push)]
pub(crate) fn all() -> Vec<&'static dyn MachineFamily> {
    let mut families: Vec<&'static dyn MachineFamily> = Vec::new();
    #[cfg(feature = "sinclair")]
    {
        families.push(zx81_family_impl::family());
        families.push(zx_spectrum_family_impl::family());
    }
    #[cfg(feature = "amstrad")]
    families.push(cpc_family_impl::family());
    #[cfg(feature = "commodore")]
    {
        families.push(c64_family_impl::family());
        families.push(c128_family_impl::family());
        families.push(vic20_family_impl::family());
    }
    #[cfg(feature = "atari")]
    {
        families.push(atari_st_family_impl::family());
        families.push(atari_8bit_family_impl::family());
    }
    #[cfg(feature = "amiga")]
    families.push(amiga_family_impl::family());
    #[cfg(feature = "snk")]
    families.push(neogeo_family_impl::family());
    #[cfg(feature = "sega")]
    {
        families.push(sega_family_impl::family());
        families.push(sms_family_impl::family());
    }
    #[cfg(feature = "nec")]
    families.push(pcengine_family_impl::family());
    #[cfg(feature = "nintendo")]
    families.push(nes_family_impl::family());
    #[cfg(feature = "nintendo")]
    families.push(snes_family_impl::family());
    families
}

/// The `firmware.toml` of every family in this build: which ROM file fills which machine option, and where
/// `--firmware auto` finds it.
#[allow(clippy::vec_init_then_push)] // every push is behind a cargo feature
pub(crate) fn firmware_manifests() -> Vec<(&'static str, &'static str)> {
    let mut manifests: Vec<(&'static str, &'static str)> = Vec::new();
    #[cfg(feature = "sinclair")]
    manifests.push((
        "machines/sinclair/firmware.toml",
        include_str!("../../../machines/sinclair/firmware.toml"),
    ));
    #[cfg(feature = "amstrad")]
    manifests.push((
        "machines/amstrad/firmware.toml",
        include_str!("../../../machines/amstrad/firmware.toml"),
    ));
    #[cfg(feature = "commodore")]
    manifests.push((
        "machines/commodore/firmware.toml",
        include_str!("../../../machines/commodore/firmware.toml"),
    ));
    #[cfg(feature = "atari")]
    manifests.push((
        "machines/atari/firmware.toml",
        include_str!("../../../machines/atari/firmware.toml"),
    ));
    #[cfg(feature = "amiga")]
    manifests.push((
        "machines/amiga/firmware.toml",
        include_str!("../../../machines/amiga/firmware.toml"),
    ));
    #[cfg(feature = "snk")]
    manifests.push((
        "machines/snk/firmware.toml",
        include_str!("../../../machines/snk/firmware.toml"),
    ));
    #[cfg(feature = "sega")]
    manifests.push((
        "machines/sega/firmware.toml",
        include_str!("../../../machines/sega/firmware.toml"),
    ));
    #[cfg(feature = "nec")]
    manifests.push((
        "machines/nec/firmware.toml",
        include_str!("../../../machines/nec/firmware.toml"),
    ));
    manifests
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machines_are_listed_by_kind_in_their_own_order() {
        let groups = group_by_kind([
            "c64",
            "sega-genesis",
            "zx81",
            "gx4000",
            "amiga-500",
            "sega-cd",
        ]);
        assert_eq!(
            groups,
            vec![
                ("home computers", vec!["c64", "zx81", "amiga-500"]),
                ("consoles", vec!["sega-genesis", "gx4000", "sega-cd"]),
            ]
        );
    }

    #[test]
    fn a_kind_without_a_machine_has_no_heading() {
        assert_eq!(
            group_by_kind(["pcengine", "nes"]),
            vec![("consoles", vec!["pcengine", "nes"])]
        );
        assert!(group_by_kind([]).is_empty());
    }

    #[test]
    fn the_neo_geo_is_a_console_except_in_the_arcade_program() {
        let expected = if cfg!(feature = "variant-arcade") {
            MachineKind::Arcade
        } else {
            MachineKind::Console
        };
        assert_eq!(machine_kind("neogeo"), expected);
        assert_eq!(machine_kind("atari-st"), MachineKind::Home);
    }
}
