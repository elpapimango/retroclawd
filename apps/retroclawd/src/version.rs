//! Version, build number and git commit of retroclawd itself and of the machine families it found (`--version`, the help text, the
//! `--list-families` listing and the overlay's version panel).
//!
//! The host is stamped by its own `build.rs`; a family carries the same stamp as its descriptor's `version` string (see the
//! `build-info` crate in the shared repository), so each reports the commit of the repository it was built in -- the host's, or its
//! machine family's. A family built without the stamp shows only its plain version.

use build_info::{BuildInfo, Info};

use crate::family_bridge::{StartupFamilyReport, StartupReport};

/// What this executable was built from.
pub(crate) const HOST: BuildInfo = build_info::build_info!();

pub(crate) fn host_line() -> String {
    format!("retroclawd {HOST}")
}

/// `retroclawd.cpc.machine` -> `cpc`: the middle of a family id, for the short lines.
fn short_id(id: &str) -> &str {
    id.strip_prefix("retroclawd.")
        .and_then(|rest| rest.strip_suffix(".machine"))
        .unwrap_or(id)
}

/// `cpc 0.1.0 build 98 (b7c8d9e0f1, 2026-10-17)`.
pub(crate) fn family_line(family: &StartupFamilyReport) -> String {
    format!(
        "{} {}",
        short_id(&family.family_id),
        Info::parse(&family.family_version)
    )
}

/// The host line, then one line per machine family found (`--version`, the top of `--help`).
pub(crate) fn summary(report: Option<&StartupReport>) -> String {
    let mut out = host_line();
    out.push('\n');
    match report {
        Some(report) if !report.families.is_empty() => {
            out.push_str("machines:\n");
            for family in &report.families {
                out.push_str(&format!("  {}\n", family_line(family)));
            }
        }
        Some(_) => out.push_str("machines: (none found)\n"),
        None => {}
    }
    out
}

/// The overlay's version panel: the host and the family that serves `machine_id`.
pub(crate) fn overlay_text(machine_id: &str, report: Option<&StartupReport>) -> String {
    let mut out = format!("{}\n", host_line());
    let family = report.and_then(|r| {
        r.families
            .iter()
            .find(|p| p.machine_ids.iter().any(|id| id == machine_id))
    });
    match family {
        Some(family) => out.push_str(&format!("family {}\n", family_line(family))),
        None => out.push_str(&format!("family for {machine_id}: unknown\n")),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn family(id: &str, version: &str, machines: &[&str]) -> StartupFamilyReport {
        StartupFamilyReport {
            family_id: id.to_string(),
            family_version: version.to_string(),
            source: "x".to_string(),
            machine_ids: machines.iter().map(|m| m.to_string()).collect(),
        }
    }

    fn report() -> StartupReport {
        StartupReport {
            families: vec![
                family(
                    "retroclawd.cpc.machine",
                    "0.1.0+98.b7c8d9e0f1.2026-10-17",
                    &["cpc464", "cpc6128"],
                ),
                family("retroclawd.old.machine", "0.1.0", &["old"]),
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
    fn family_lines_read_the_stamp_and_tolerate_a_plain_version() {
        let report = report();
        assert_eq!(
            family_line(&report.families[0]),
            "cpc 0.1.0 build 98 (b7c8d9e0f1, 2026-10-17)"
        );
        assert_eq!(family_line(&report.families[1]), "old 0.1.0");
        let text = summary(Some(&report));
        assert!(text.contains("machines:\n  cpc 0.1.0 build 98"), "{text}");
        assert!(
            summary(Some(&StartupReport {
                families: Vec::new(),
                profiles: Vec::new(),
                warnings: Vec::new()
            }))
            .contains("(none found)")
        );
    }

    #[test]
    fn the_overlay_names_the_family_that_serves_the_machine() {
        let report = report();
        let text = overlay_text("cpc6128", Some(&report));
        assert!(text.contains("family cpc 0.1.0 build 98"), "{text}");
        assert!(overlay_text("zx81", Some(&report)).contains("family for zx81: unknown"));
    }
}
