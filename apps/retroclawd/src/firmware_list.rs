//! `rcd firmware list [machine]` and `rcd firmware check <file or folder>...`: the built-in list of the firmware the machines
//! accept (`docs/firmware-registry.toml`, written by `rctools/scripts/firmware_registry.py`, hashes only) and a check of a folder
//! of the user's own files against it. The same list is what `--firmware auto` resolves by SHA-1 (`firmware.rs`).

use serde::Deserialize;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const REGISTRY: &str = include_str!("../../../docs/firmware-registry.toml");

pub(crate) const USAGE: &str = "\
{prog} firmware list [<machine>]          the firmware the machines accept: file, size, SHA-1, region, whether it has been tested
{prog} firmware check <file|folder>...    which of your files are on the list, and which machines they make ready to run

The list is built into the program (docs/firmware.md has it as a table). A file is recognised by its SHA-1 and its SHA-256 is
checked too; names do not matter. Nothing is copied or changed: point --rom flags at the files, or set them in retroclawd.toml.";

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct File {
    pub(crate) machines: Vec<String>,
    pub(crate) option: String,
    pub(crate) label: String,
    /// The condition under which this entry applies (`region=pal`, `console_region=usa`, `true_drive=true`), or `any`.
    pub(crate) region: String,
    /// `preferred`, `alternate` (another accepted dump) or `part` (one of the files joined into an image).
    pub(crate) role: String,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) sha1: String,
    pub(crate) sha256: String,
    /// `tested` or `accepted`.
    pub(crate) status: String,
    pub(crate) retrobios: String,
}

#[derive(Deserialize)]
struct Registry {
    file: Vec<File>,
}

pub(crate) fn registry() -> Result<Vec<File>, String> {
    parse(REGISTRY)
}

fn parse(text: &str) -> Result<Vec<File>, String> {
    toml::from_str::<Registry>(text)
        .map(|r| r.file)
        .map_err(|e| format!("the built-in firmware list is damaged: {e}"))
}

/// Runs `rcd firmware ...` (`args` after the verb).
pub(crate) fn run(args: &[String], out: &mut impl Write) -> Result<(), String> {
    let files = registry()?;
    match args.first().map(String::as_str) {
        Some("list") => list(&files, args.get(1).map(String::as_str), out),
        Some("check") if args.len() > 1 => check(&files, &args[1..], out),
        _ => writeln!(out, "{}", crate::program::named(USAGE)).map_err(|e| e.to_string()),
    }
}

fn list(files: &[File], machine: Option<&str>, out: &mut impl Write) -> Result<(), String> {
    let machine = machine.map(app_config::canonical_machine_id);
    let machine = machine.as_deref();
    let shown: Vec<&File> = files
        .iter()
        .filter(|f| machine.is_none_or(|m| f.machines.iter().any(|x| x == m)))
        .collect();
    if shown.is_empty() {
        return Err(format!(
            "no firmware is listed for {:?} (rcd -lm lists the machines)",
            machine.unwrap_or("")
        ));
    }
    let w = |e: std::io::Error| e.to_string();
    writeln!(
        out,
        "{:<28} {:<10} {:<18} {:<9} {:>7}  {:<8} SHA-1",
        "machines", "option", "applies", "role", "size", "status"
    )
    .map_err(w)?;
    for f in shown {
        writeln!(
            out,
            "{:<28} {:<10} {:<18} {:<9} {:>7}  {:<8} {}  {}",
            f.machines.join(","),
            f.option,
            f.region,
            f.role,
            f.size,
            f.status,
            f.sha1,
            f.name
        )
        .map_err(w)?;
        if !f.retrobios.is_empty() {
            writeln!(
                out,
                "{:>28} RetroBIOS: {}",
                "",
                f.retrobios.trim_start_matches("bios/")
            )
            .map_err(w)?;
        }
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Every regular file below `path` (a file itself, or a folder searched four levels down), at most 64 MiB each.
fn collect(path: &Path, depth: u32, found: &mut Vec<PathBuf>) {
    if path.is_file() {
        found.push(path.to_path_buf());
    } else if depth < 4
        && let Ok(rd) = std::fs::read_dir(path)
    {
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for e in entries {
            collect(&e, depth + 1, found);
        }
    }
}

/// What a set of found SHA-1s makes of each machine: `Ok(())` ready, `Err(options)` the options with nothing found.
pub(crate) fn readiness(
    files: &[File],
    have: &dyn Fn(&str) -> bool,
) -> BTreeMap<String, Result<(), Vec<String>>> {
    let mut machines: BTreeMap<String, Result<(), Vec<String>>> = BTreeMap::new();
    for machine in files
        .iter()
        .flat_map(|f| f.machines.iter())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let mine: Vec<&File> = files
            .iter()
            .filter(|f| f.machines.contains(machine))
            .collect();
        let mut missing = Vec::new();
        for option in mine
            .iter()
            .map(|f| f.option.as_str())
            .collect::<std::collections::BTreeSet<_>>()
        {
            let group: Vec<&File> = mine
                .iter()
                .copied()
                .filter(|f| f.option == option)
                .collect();
            // an option that only applies when a real drive or the TMSS boot ROM is asked for is optional; every other
            // condition (a region, which System Card, which drive type) picks between alternatives
            let optional = group.iter().all(|f| {
                f.region
                    .split(", ")
                    .any(|c| c.starts_with("true_drive=") || c.starts_with("tmss="))
            });
            let single = group.iter().any(|f| f.role != "part" && have(&f.sha1));
            let parts: Vec<&File> = group.iter().copied().filter(|f| f.role == "part").collect();
            let joined = !parts.is_empty() && parts.iter().all(|f| have(&f.sha1));
            if !optional && !single && !joined {
                missing.push(option.to_string());
            }
        }
        machines.insert(
            machine.clone(),
            if missing.is_empty() {
                Ok(())
            } else {
                Err(missing)
            },
        );
    }
    machines
}

fn check(files: &[File], paths: &[String], out: &mut impl Write) -> Result<(), String> {
    let w = |e: std::io::Error| e.to_string();
    let mut all = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if !path.exists() {
            return Err(format!("{p}: no such file or folder"));
        }
        collect(path, 0, &mut all);
    }
    let mut have = std::collections::BTreeSet::new();
    let (mut unknown, mut bad) = (0usize, 0usize);
    for path in &all {
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        if meta.len() > 64 * 1024 * 1024 {
            continue;
        }
        let Ok(data) = std::fs::read(path) else {
            continue;
        };
        let sha1 = hex(&Sha1::digest(&data));
        let matches: Vec<&File> = files.iter().filter(|f| f.sha1 == sha1).collect();
        let Some(first) = matches.first() else {
            unknown += 1;
            continue;
        };
        let sha256 = hex(&Sha256::digest(&data));
        if !first.sha256.is_empty() && first.sha256 != sha256 {
            bad += 1;
            writeln!(
                out,
                "MISMATCH {}: the SHA-1 is {} but the SHA-256 is {sha256}, not {}",
                path.display(),
                first.name,
                first.sha256
            )
            .map_err(w)?;
            continue;
        }
        have.insert(sha1);
        let uses: Vec<String> = matches
            .iter()
            .map(|f| {
                format!(
                    "{}: {} ({}, {})",
                    f.machines.join("/"),
                    f.label,
                    f.region,
                    f.status
                )
            })
            .collect();
        writeln!(
            out,
            "ok       {}  =  {}  [{}]",
            path.display(),
            first.name,
            uses.join("; ")
        )
        .map_err(w)?;
    }
    writeln!(
        out,
        "\n{} files looked at: {} on the list, {} not on it, {} damaged or renamed contents",
        all.len(),
        have.len(),
        unknown,
        bad
    )
    .map_err(w)?;
    writeln!(out, "\nmachines:").map_err(w)?;
    for (machine, state) in readiness(files, &|s| have.contains(s)) {
        match state {
            Ok(()) => writeln!(out, "  {machine:<18} ready"),
            Err(missing) => writeln!(out, "  {machine:<18} missing: {}", missing.join(", ")),
        }
        .map_err(w)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_list_parses_and_every_entry_has_full_hashes() {
        let files = registry().unwrap();
        assert!(files.len() > 50);
        for f in &files {
            assert_eq!(f.sha1.len(), 40, "{}", f.label);
            assert_eq!(f.sha256.len(), 64, "{} has no SHA-256", f.label);
            assert!(f.size > 0, "{}", f.label);
            assert!(matches!(f.status.as_str(), "tested" | "accepted"));
            assert!(matches!(
                f.role.as_str(),
                "preferred" | "alternate" | "part"
            ));
        }
    }

    #[test]
    fn every_hash_in_the_firmware_manifests_is_on_the_built_in_list() {
        // the list is generated from the manifests; a manifest edited without regenerating it fails here
        let listed: std::collections::BTreeSet<String> =
            registry().unwrap().into_iter().map(|f| f.sha1).collect();
        for entry in crate::families::firmware_manifests()
            .iter()
            .flat_map(|(origin, text)| crate::firmware::parse(text, origin).unwrap())
        {
            let hashes = match &entry.wants {
                crate::firmware::Wants::Any(h) | crate::firmware::Wants::Parts(h) => h,
            };
            for h in hashes {
                assert!(
                    listed.contains(h),
                    "{}: {h} is not in docs/firmware-registry.toml (run rctools/scripts/firmware_registry.py)",
                    entry.label
                );
            }
        }
    }

    fn file(machine: &str, option: &str, region: &str, role: &str, sha1: &str) -> File {
        File {
            machines: vec![machine.into()],
            option: option.into(),
            label: option.into(),
            region: region.into(),
            role: role.into(),
            name: sha1.into(),
            size: 1,
            sha1: sha1.into(),
            sha256: String::new(),
            status: "tested".into(),
            retrobios: String::new(),
        }
    }

    #[test]
    fn a_machine_is_ready_when_each_required_option_has_a_file() {
        let files = vec![
            file("m", "kernal", "any", "preferred", "a"),
            file("m", "kernal", "any", "alternate", "b"),
            file("m", "basic", "any", "preferred", "c"),
            file("m", "drive", "true_drive=true", "preferred", "d"),
        ];
        let r = readiness(&files, &|s| s == "b" || s == "c");
        assert_eq!(
            r["m"],
            Ok(()),
            "an alternate dump counts and the drive's ROM is optional"
        );
        let r = readiness(&files, &|s| s == "c");
        assert_eq!(r["m"], Err(vec!["kernal".to_string()]));
    }

    #[test]
    fn a_system_card_or_drive_type_is_not_optional() {
        let files = vec![
            file("m", "card", "system_card=3", "preferred", "x"),
            file(
                "m",
                "dos",
                "true_drive=true, drive_type=1541",
                "preferred",
                "y",
            ),
        ];
        let r = readiness(&files, &|_| false);
        assert_eq!(
            r["m"],
            Err(vec!["card".to_string()]),
            "only the real drive's DOS is optional"
        );
    }

    #[test]
    fn a_region_pair_needs_one_of_the_two_and_parts_need_all_of_them() {
        let files = vec![
            file("m", "rom", "region=pal", "preferred", "p"),
            file("m", "rom", "region=ntsc", "preferred", "n"),
            file("m", "basic", "any", "preferred", "joined"),
            file("m", "basic", "any", "part", "lo"),
            file("m", "basic", "any", "part", "hi"),
        ];
        assert_eq!(
            readiness(&files, &|s| s == "p" || s == "lo" || s == "hi")["m"],
            Ok(())
        );
        assert!(readiness(&files, &|s| s == "p" || s == "lo")["m"].is_err());
    }
}
