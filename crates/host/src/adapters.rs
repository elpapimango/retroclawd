//! The machine adapters linked into this program, selected by cargo features.

use adapter_api::MachineAdapter;

// `rcda`, `rcdc` and `rcdh` hold machines of one kind whatever else the features link: cargo features only add up, so a
// `--features variant-arcade` without `--no-default-features` has every machine's crate too. What these leave out is
// never called, and the linker drops it.
const ONE_KIND: bool = cfg!(any(
    feature = "variant-arcade",
    feature = "variant-console",
    feature = "variant-home"
));
const HOME: bool = !ONE_KIND || cfg!(feature = "variant-home");
const CONSOLE: bool = !ONE_KIND || cfg!(feature = "variant-console");
/// Whether this program has the arcade machines.
pub(crate) const ARCADE: bool = !ONE_KIND || cfg!(feature = "variant-arcade");

#[cfg(any(
    all(feature = "variant-arcade", feature = "variant-console"),
    all(feature = "variant-arcade", feature = "variant-home"),
    all(feature = "variant-console", feature = "variant-home")
))]
compile_error!("rcda, rcdc and rcdh are separate programs: build them one at a time");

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

/// What a machine is, for `--list-machines`: the programs `rcdh`, `rcdc` and `rcda` each link machines of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineKind {
    Home,
    Console,
    Arcade,
}

impl MachineKind {
    pub const ALL: [MachineKind; 3] =
        [MachineKind::Home, MachineKind::Console, MachineKind::Arcade];

    fn heading(self) -> &'static str {
        match self {
            MachineKind::Home => "home computers",
            MachineKind::Console => "consoles",
            MachineKind::Arcade => "arcade",
        }
    }
}

/// Whether this program has the machine: one adapter gives the Neo Geo console and arcade board, and a program with
/// machines of one kind has only its own.
pub fn offered(id: &str) -> bool {
    match id {
        "snk-neo-geo" => !cfg!(feature = "variant-arcade"),
        "snk-neo-geo-mvs" => !cfg!(feature = "variant-console"),
        _ => true,
    }
}

/// The machine a name means in this program: `neogeo` and `snk-neo-geo` are the arcade board in `rcda`, which has no console.
pub fn machine_named(name: &str) -> String {
    let id = app_config::canonical_machine_id(name);
    if id == "snk-neo-geo" && !offered(&id) {
        "snk-neo-geo-mvs".to_string()
    } else {
        id
    }
}

/// The kind of a machine id. The Neo Geo has two: the console and the MVS arcade board. The GX4000 is the Amstrad's console and stays one wherever the Amstrad family is linked (`rcdh`).
pub fn machine_kind(id: &str) -> MachineKind {
    match id {
        "arcade" | "snk-neo-geo-mvs" => MachineKind::Arcade,
        "amiga-cd32"
        | "amstrad-gx4000"
        | "sega-genesis"
        | "sega-cd"
        | "sega-32x"
        | "sega-master-system"
        | "sega-game-gear"
        | "sega-sg-1000"
        | "sega-sc-3000"
        | "snk-neo-geo"
        | "nec-pc-engine"
        | "nec-pc-engine-cd"
        | "nintendo-nes"
        | "nintendo-snes"
        | "nintendo-game-boy"
        | "nintendo-game-boy-color"
        | "colecovision"
        | "atari-5200"
        | "atari-2600"
        | "atari-7800"
        | "atari-lynx" => MachineKind::Console,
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
    if HOME {
        adapters.push(zx81_adapter_impl::adapter());
        adapters.push(zx_spectrum_adapter_impl::adapter());
    }
    #[cfg(feature = "amstrad")]
    if HOME {
        adapters.push(cpc_adapter_impl::adapter());
    }
    #[cfg(feature = "commodore")]
    if HOME {
        adapters.push(c64_adapter_impl::adapter());
        adapters.push(c128_adapter_impl::adapter());
        adapters.push(vic20_adapter_impl::adapter());
        adapters.push(pet_adapter_impl::adapter());
    }
    #[cfg(feature = "atari")]
    if HOME {
        adapters.push(atari_st_adapter_impl::adapter());
        adapters.push(atari_8bit_adapter_impl::adapter());
    }
    #[cfg(feature = "atari-consoles")]
    if CONSOLE {
        adapters.push(atari_8bit_adapter_impl::console_adapter());
        adapters.push(atari_console_adapter_impl::adapter());
    }
    #[cfg(feature = "amiga")]
    if HOME {
        adapters.push(amiga_adapter_impl::adapter());
    }
    #[cfg(feature = "sharp")]
    if HOME {
        adapters.push(x68000_adapter_impl::adapter());
    }
    #[cfg(feature = "snk")]
    if CONSOLE || ARCADE {
        adapters.push(neogeo_adapter_impl::adapter());
    }
    #[cfg(feature = "arcade-boards")]
    if ARCADE {
        adapters.push(arcade_adapter_impl::adapter());
    }
    #[cfg(feature = "sega")]
    if CONSOLE {
        adapters.push(sega_adapter_impl::adapter());
        adapters.push(sms_adapter_impl::adapter());
    }
    #[cfg(feature = "nec")]
    if CONSOLE {
        adapters.push(pcengine_adapter_impl::adapter());
    }
    #[cfg(feature = "nintendo")]
    if CONSOLE {
        adapters.push(nes_adapter_impl::adapter());
    }
    #[cfg(feature = "nintendo")]
    if CONSOLE {
        adapters.push(snes_adapter_impl::adapter());
        adapters.push(gameboy_adapter_impl::adapter());
    }
    #[cfg(feature = "coleco")]
    if CONSOLE {
        adapters.push(coleco_adapter_impl::adapter());
    }
    #[cfg(feature = "msx")]
    if HOME {
        adapters.push(msx_adapter_impl::adapter());
    }
    adapters
}

/// The `firmware.toml` of every adapter in this build: which ROM file fills which machine option, and where
/// `--firmware auto` finds it.
#[allow(clippy::vec_init_then_push)] // every push is behind a cargo feature
pub fn firmware_manifests() -> Vec<(&'static str, &'static str)> {
    let mut manifests: Vec<(&'static str, &'static str)> = Vec::new();
    #[cfg(feature = "sinclair")]
    if HOME {
        manifests.push((
            "machines/sinclair/firmware.toml",
            include_str!("../../../machines/sinclair/firmware.toml"),
        ));
    }
    #[cfg(feature = "amstrad")]
    if HOME {
        manifests.push((
            "machines/amstrad/firmware.toml",
            include_str!("../../../machines/amstrad/firmware.toml"),
        ));
    }
    #[cfg(feature = "commodore")]
    if HOME {
        manifests.push((
            "machines/commodore/firmware.toml",
            include_str!("../../../machines/commodore/firmware.toml"),
        ));
    }
    #[cfg(any(feature = "atari", feature = "atari-consoles"))]
    if HOME || CONSOLE {
        manifests.push((
            "machines/atari/firmware.toml",
            include_str!("../../../machines/atari/firmware.toml"),
        ));
    }
    #[cfg(feature = "amiga")]
    if HOME {
        manifests.push((
            "machines/amiga/firmware.toml",
            include_str!("../../../machines/amiga/firmware.toml"),
        ));
    }
    #[cfg(feature = "sharp")]
    if HOME {
        manifests.push((
            "machines/sharp/firmware.toml",
            include_str!("../../../machines/sharp/firmware.toml"),
        ));
    }
    #[cfg(feature = "snk")]
    if CONSOLE || ARCADE {
        manifests.push((
            "machines/snk/firmware.toml",
            include_str!("../../../machines/snk/firmware.toml"),
        ));
    }
    #[cfg(feature = "sega")]
    if CONSOLE {
        manifests.push((
            "machines/sega/firmware.toml",
            include_str!("../../../machines/sega/firmware.toml"),
        ));
    }
    #[cfg(feature = "nec")]
    if CONSOLE {
        manifests.push((
            "machines/nec/firmware.toml",
            include_str!("../../../machines/nec/firmware.toml"),
        ));
    }
    #[cfg(feature = "nintendo")]
    if CONSOLE {
        manifests.push((
            "machines/nintendo/firmware.toml",
            include_str!("../../../machines/nintendo/firmware.toml"),
        ));
    }
    #[cfg(feature = "coleco")]
    if CONSOLE {
        manifests.push((
            "machines/coleco/firmware.toml",
            include_str!("../../../machines/coleco/firmware.toml"),
        ));
    }
    #[cfg(feature = "msx")]
    if HOME {
        manifests.push((
            "machines/msx/firmware.toml",
            include_str!("../../../machines/msx/firmware.toml"),
        ));
    }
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
    fn the_neo_geo_is_a_console_and_an_arcade_board() {
        assert_eq!(machine_kind("snk-neo-geo"), MachineKind::Console);
        assert_eq!(machine_kind("snk-neo-geo-mvs"), MachineKind::Arcade);
        let named = if cfg!(feature = "variant-arcade") {
            "snk-neo-geo-mvs"
        } else {
            "snk-neo-geo"
        };
        assert_eq!(machine_named("neogeo"), named);
        assert_eq!(machine_named("mvs"), "snk-neo-geo-mvs");
        assert_eq!(machine_kind("atari-st"), MachineKind::Home);
    }

    #[test]
    fn a_single_kind_program_has_machines_of_its_kind_only() {
        let kind = if cfg!(feature = "variant-arcade") {
            MachineKind::Arcade
        } else if cfg!(feature = "variant-console") {
            MachineKind::Console
        } else if cfg!(feature = "variant-home") {
            MachineKind::Home
        } else {
            return;
        };
        let report = crate::adapter_bridge::startup_report().expect("the machines start");
        let ids: Vec<&str> = report
            .profiles
            .iter()
            .map(|p| p.machine_id.as_str())
            // the GX4000 comes with the CPC and the CD32 with the Amiga, the test machine with the tests
            .filter(|id| {
                !["amstrad-gx4000", "amiga-cd32"].contains(id)
                    && *id != test_adapter_impl::MACHINE_ID
            })
            .collect();
        assert!(!ids.is_empty());
        for id in ids {
            assert_eq!(machine_kind(id), kind, "{id}");
        }
        assert_eq!(!crate::arcade_games::names().is_empty(), ARCADE);
    }
}
