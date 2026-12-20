//! How the picture reaches the screen (`--present-mode`), and how a mode is chosen from what the graphics driver offers.

/// What the user asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum PresentChoice {
    /// Mailbox where the driver has it (triple buffering: the newest finished frame is shown, no tearing, little lag), else
    /// Fifo; with `--no-vsync`, Immediate first.
    #[default]
    Auto,
    /// Classic vsync with a queue of frames: smooth, one or two frames of lag.
    Fifo,
    /// Triple buffering: no tearing, little lag; falls back to Fifo.
    Mailbox,
    /// No vsync: lowest lag, tears unless the screen is variable-refresh (G-Sync, FreeSync); falls back to Mailbox.
    Immediate,
}

#[cfg_attr(not(feature = "frontend-wgpu"), allow(dead_code))]
/// A mode the drivers know, as far as this choice needs: kept apart from wgpu so the rule can be tested and shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Fifo,
    Mailbox,
    Immediate,
}

#[cfg_attr(not(feature = "frontend-wgpu"), allow(dead_code))]
/// Picks the mode to use among `available` (Fifo is always there).
pub fn choose(choice: PresentChoice, no_vsync: bool, available: &[Mode]) -> Mode {
    let has = |m| available.contains(&m);
    let first = |order: &[Mode]| {
        order
            .iter()
            .copied()
            .find(|m| has(*m))
            .unwrap_or(Mode::Fifo)
    };
    match (choice, no_vsync) {
        (PresentChoice::Fifo, _) => Mode::Fifo,
        (PresentChoice::Mailbox, _) => first(&[Mode::Mailbox]),
        (PresentChoice::Immediate, _) | (PresentChoice::Auto, true) => {
            first(&[Mode::Immediate, Mode::Mailbox])
        }
        (PresentChoice::Auto, false) => first(&[Mode::Mailbox]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_prefers_mailbox_and_no_vsync_prefers_immediate() {
        let all = [Mode::Fifo, Mode::Mailbox, Mode::Immediate];
        assert_eq!(choose(PresentChoice::Auto, false, &all), Mode::Mailbox);
        assert_eq!(choose(PresentChoice::Auto, true, &all), Mode::Immediate);
        assert_eq!(choose(PresentChoice::Fifo, true, &all), Mode::Fifo);
    }

    #[test]
    fn a_missing_mode_falls_back() {
        let no_tearing = [Mode::Fifo, Mode::Mailbox];
        assert_eq!(
            choose(PresentChoice::Immediate, false, &no_tearing),
            Mode::Mailbox
        );
        assert_eq!(
            choose(PresentChoice::Auto, true, &no_tearing),
            Mode::Mailbox
        );
        assert_eq!(
            choose(PresentChoice::Mailbox, false, &[Mode::Fifo]),
            Mode::Fifo
        );
    }
}
