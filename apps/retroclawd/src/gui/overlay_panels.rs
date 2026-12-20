//! Which `--show-overlay` panels are on (shared by every front end: the flag is parsed before any window opens).

/// Which `--show-overlay` panels are enabled -- parsed from the flag's
/// optional colon-separated value (`--show-overlay cpu:mem:tape`), or
/// `cpu`-only when the flag is given with no value at all (clap's
/// `default_missing_value`, see `main.rs`'s own `show_overlay` field).
/// `all` is a shorthand enabling every panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OverlayPanels {
    pub(crate) cpu: bool,
    pub(crate) memory: bool,
    pub(crate) disk: bool,
    pub(crate) tape: bool,
    /// The retroclawd and adapter version, build number and commit (the `version` hotkey flips it).
    pub(crate) version: bool,
}

impl OverlayPanels {
    /// Parses `--show-overlay`'s value. `all` enables every panel; any
    /// other value is a `:`-delimited list of `cpu`/`mem`(or `memory`)/
    /// `disk`/`tape` tokens (case-insensitive; blank tokens from a stray
    /// leading/trailing/doubled `:` are silently skipped, not an error).
    /// An unrecognized token is a clean `Err` -- same "fail before the
    /// window opens" convention `--shader`'s own path validation already
    /// uses (see `main.rs`'s call site).
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    pub(crate) fn parse(spec: &str) -> Result<Self, String> {
        if spec.eq_ignore_ascii_case("all") {
            return Ok(Self {
                cpu: true,
                memory: true,
                disk: true,
                tape: true,
                version: true,
            });
        }
        let mut panels = Self::default();
        for token in spec.split(':') {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            match token.to_ascii_lowercase().as_str() {
                "cpu" => panels.cpu = true,
                "mem" | "memory" => panels.memory = true,
                "disk" => panels.disk = true,
                "tape" => panels.tape = true,
                "version" => panels.version = true,
                other => {
                    return Err(format!(
                        "unknown --show-overlay panel {other:?} (expected cpu, mem, disk, tape, version, or all)"
                    ));
                }
            }
        }
        Ok(panels)
    }

    /// Whether any panel needing the comparatively expensive memory
    /// hex-window read + `GetChipSnapshots` adapter round trip is enabled
    /// -- `cpu` alone (the default, bare `--show-overlay`) never needs
    /// either, so `emu_thread::tick`'s throttled fetch stays skipped.
    #[cfg_attr(not(feature = "frontend-bevy"), allow(dead_code))]
    pub(crate) fn needs_overlay_data(self) -> bool {
        self.memory || self.disk || self.tape
    }
}
