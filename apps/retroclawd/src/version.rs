//! Version, build number and git commit of retroclawd itself and of the machine adapters it found (`--version`, the help text, the
//! `--list-adapters` listing and the overlay's version panel).
//!
//! The host is stamped by its own `build.rs`; an adapter carries the same stamp as its descriptor's `version` string (see the
//! `build-info` crate in the shared repository), so each reports the commit of the repository it was built in -- the host's, or its
//! machine adapter's. An adapter built without the stamp shows only its plain version.

use build_info::{BuildInfo, Info};

use crate::adapter_bridge::{StartupAdapterReport, StartupReport};

/// What this executable was built from.
pub(crate) const HOST: BuildInfo = build_info::build_info!();

pub(crate) fn host_line() -> String {
    format!("retroclawd {HOST}")
}

/// `retroclawd.cpc.machine` -> `cpc`: the middle of an adapter id, for the short lines.
fn short_id(id: &str) -> &str {
    id.strip_prefix("retroclawd.")
        .and_then(|rest| rest.strip_suffix(".machine"))
        .unwrap_or(id)
}

/// `cpc 0.1.0 build 98 (b7c8d9e0f1, 2026-10-17)`.
pub(crate) fn adapter_line(adapter: &StartupAdapterReport) -> String {
    format!(
        "{} {}",
        short_id(&adapter.adapter_id),
        Info::parse(&adapter.adapter_version)
    )
}

/// The host line, then one line per machine adapter found (`--version`, the top of `--help`).
pub(crate) fn summary(report: Option<&StartupReport>) -> String {
    let mut out = host_line();
    out.push('\n');
    match report {
        Some(report) if !report.adapters.is_empty() => {
            out.push_str("machines:\n");
            for adapter in &report.adapters {
                out.push_str(&format!("  {}\n", adapter_line(adapter)));
            }
        }
        Some(_) => out.push_str("machines: (none found)\n"),
        None => {}
    }
    out
}

/// The overlay's version panel: the host and the adapter that serves `machine_id`.
pub(crate) fn overlay_text(machine_id: &str, report: Option<&StartupReport>) -> String {
    let mut out = format!("{}\n", host_line());
    let adapter = report.and_then(|r| {
        r.adapters
            .iter()
            .find(|p| p.machine_ids.iter().any(|id| id == machine_id))
    });
    match adapter {
        Some(adapter) => out.push_str(&format!("adapter {}\n", adapter_line(adapter))),
        None => out.push_str(&format!("adapter for {machine_id}: unknown\n")),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(id: &str, version: &str, machines: &[&str]) -> StartupAdapterReport {
        StartupAdapterReport {
            adapter_id: id.to_string(),
            adapter_version: version.to_string(),
            source: "x".to_string(),
            machine_ids: machines.iter().map(|m| m.to_string()).collect(),
        }
    }

    fn report() -> StartupReport {
        StartupReport {
            adapters: vec![
                adapter(
                    "retroclawd.cpc.machine",
                    "0.1.0+98.b7c8d9e0f1.2026-10-17",
                    &["amstrad-cpc464", "amstrad-cpc6128"],
                ),
                adapter("retroclawd.old.machine", "0.1.0", &["old"]),
            ],
            profiles: Vec::new(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn the_host_is_stamped_with_a_version_and_a_build_number() {
        let line = host_line();
        assert!(line.starts_with("retroclawd 0."), "{line}");
        assert!(line.contains(" build "), "{line}");
        assert_eq!(HOST.version, env!("CARGO_PKG_VERSION"));
        // Built inside this git repository: the commit is a real hash, not the fallback.
        assert_ne!(HOST.commit, "unknown", "no git commit was stamped");
    }

    #[test]
    fn adapter_lines_read_the_stamp_and_tolerate_a_plain_version() {
        let report = report();
        assert_eq!(
            adapter_line(&report.adapters[0]),
            "cpc 0.1.0 build 98 (b7c8d9e0f1, 2026-10-17)"
        );
        assert_eq!(adapter_line(&report.adapters[1]), "old 0.1.0");
        let text = summary(Some(&report));
        assert!(text.contains("machines:\n  cpc 0.1.0 build 98"), "{text}");
        assert!(
            summary(Some(&StartupReport {
                adapters: Vec::new(),
                profiles: Vec::new(),
                warnings: Vec::new()
            }))
            .contains("(none found)")
        );
    }

    #[test]
    fn the_overlay_names_the_adapter_that_serves_the_machine() {
        let report = report();
        let text = overlay_text("amstrad-cpc6128", Some(&report));
        assert!(text.contains("adapter cpc 0.1.0 build 98"), "{text}");
        assert!(
            overlay_text("sinclair-zx81", Some(&report))
                .contains("adapter for sinclair-zx81: unknown")
        );
    }
}
