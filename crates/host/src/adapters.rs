//! The machine adapters linked into this program, selected by cargo features.

use adapter_api::MachineAdapter;

#[cfg(all(
    feature = "variant-arcade",
    any(
        feature = "sinclair",
        feature = "amstrad",
        feature = "commodore",
        feature = "atari",
        feature = "amiga",
        feature = "sharp",
        feature = "atari-consoles",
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
        feature = "amiga",
        feature = "sharp"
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
        feature = "nintendo",
        feature = "atari-consoles"
    )
))]
compile_error!(
    "rcdh is the home-computer-only program: build it with --no-default-features --features variant-home"
);

// The single-kind programs are players, like rcd: all debugging is rcdd's.
#[cfg(all(
    feature = "debug",
    any(
        feature = "variant-arcade",
        feature = "variant-console",
        feature = "variant-home"
    )
))]
compile_error!("rcda, rcdc and rcdh have no debug build: debug with rcdd");

/// What a machine is, for `--list-machine`: the programs `rcdh`, `rcdc` and `rcda` each link machines of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineKind {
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
pub fn machine_kind(id: &str) -> MachineKind {
    match id {
        "arcade" => MachineKind::Arcade,
        "snk-neo-geo" if cfg!(feature = "variant-arcade") => MachineKind::Arcade,
        "amiga-cd32" | "amstrad-gx4000" | "sega-genesis" | "sega-cd" | "sega-32x"
        | "sega-master-system" | "sega-game-gear" | "sega-sg-1000" | "sega-sc-3000"
        | "snk-neo-geo" | "nec-pc-engine" | "nec-pc-engine-cd" | "nintendo-nes"
        | "nintendo-snes" | "atari-5200" | "atari-2600" | "atari-7800" | "atari-lynx" => {
            MachineKind::Console
        }
        _ => MachineKind::Home,
    }
}

/// The machine ids grouped by kind (home computers, consoles, arcade; a kind with no machine is left out), in the order
/// given inside each group.
pub fn group_by_kind<'a>(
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

/// Every machine adapter this build contains.
#[allow(unused_mut, clippy::vec_init_then_push)]
pub fn all() -> Vec<&'static dyn MachineAdapter> {
    let mut adapters: Vec<&'static dyn MachineAdapter> = Vec::new();
    #[cfg(feature = "sinclair")]
    {
        adapters.push(zx81_adapter_impl::adapter());
        adapters.push(zx_spectrum_adapter_impl::adapter());
    }
    #[cfg(feature = "amstrad")]
    adapters.push(cpc_adapter_impl::adapter());
    #[cfg(feature = "commodore")]
    {
        adapters.push(c64_adapter_impl::adapter());
        adapters.push(c128_adapter_impl::adapter());
        adapters.push(vic20_adapter_impl::adapter());
    }
    #[cfg(feature = "atari")]
    {
        adapters.push(atari_st_adapter_impl::adapter());
        adapters.push(atari_8bit_adapter_impl::adapter());
    }
    #[cfg(feature = "atari-consoles")]
    {
        adapters.push(atari_8bit_adapter_impl::console_adapter());
        adapters.push(atari_console_adapter_impl::adapter());
    }
    #[cfg(feature = "amiga")]
    adapters.push(amiga_adapter_impl::adapter());
    #[cfg(feature = "sharp")]
    adapters.push(x68000_adapter_impl::adapter());
    #[cfg(feature = "snk")]
    adapters.push(neogeo_adapter_impl::adapter());
    #[cfg(feature = "arcade-boards")]
    adapters.push(arcade_adapter_impl::adapter());
    #[cfg(feature = "sega")]
    {
        adapters.push(sega_adapter_impl::adapter());
        adapters.push(sms_adapter_impl::adapter());
    }
    #[cfg(feature = "nec")]
    adapters.push(pcengine_adapter_impl::adapter());
    #[cfg(feature = "nintendo")]
    adapters.push(nes_adapter_impl::adapter());
    #[cfg(feature = "nintendo")]
    adapters.push(snes_adapter_impl::adapter());
    adapters
}

/// The `firmware.toml` of every adapter in this build: which ROM file fills which machine option, and where
/// `--firmware auto` finds it.
#[allow(clippy::vec_init_then_push)] // every push is behind a cargo feature
pub fn firmware_manifests() -> Vec<(&'static str, &'static str)> {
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
    #[cfg(any(feature = "atari", feature = "atari-consoles"))]
    manifests.push((
        "machines/atari/firmware.toml",
        include_str!("../../../machines/atari/firmware.toml"),
    ));
    #[cfg(feature = "amiga")]
    manifests.push((
        "machines/amiga/firmware.toml",
        include_str!("../../../machines/amiga/firmware.toml"),
    ));
    #[cfg(feature = "sharp")]
    manifests.push((
        "machines/sharp/firmware.toml",
        include_str!("../../../machines/sharp/firmware.toml"),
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
    #[cfg(feature = "nintendo")]
    manifests.push((
        "machines/nintendo/firmware.toml",
        include_str!("../../../machines/nintendo/firmware.toml"),
    ));
    manifests
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machines_are_listed_by_kind_in_their_own_order() {
        let groups = group_by_kind([
            "commodore-c64",
            "sega-genesis",
            "sinclair-zx81",
            "amstrad-gx4000",
            "amiga-500",
            "sega-cd",
        ]);
        assert_eq!(
            groups,
            vec![
                (
                    "home computers",
                    vec!["commodore-c64", "sinclair-zx81", "amiga-500"]
                ),
                (
                    "consoles",
                    vec!["sega-genesis", "amstrad-gx4000", "sega-cd"]
                ),
            ]
        );
    }

    #[test]
    fn a_kind_without_a_machine_has_no_heading() {
        assert_eq!(
            group_by_kind(["nec-pc-engine", "nintendo-nes"]),
            vec![("consoles", vec!["nec-pc-engine", "nintendo-nes"])]
        );
        assert!(group_by_kind([]).is_empty());
    }

    #[test]
    fn the_arcade_machine_has_the_arcade_heading() {
        assert_eq!(group_by_kind(["arcade"]), vec![("arcade", vec!["arcade"])]);
    }

    #[test]
    fn the_neo_geo_is_a_console_except_in_the_arcade_program() {
        let expected = if cfg!(feature = "variant-arcade") {
            MachineKind::Arcade
        } else {
            MachineKind::Console
        };
        assert_eq!(machine_kind("snk-neo-geo"), expected);
        assert_eq!(machine_kind("atari-st"), MachineKind::Home);
    }
}
