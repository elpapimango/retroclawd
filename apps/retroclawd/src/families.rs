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
    families.push(sega_family_impl::family());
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
