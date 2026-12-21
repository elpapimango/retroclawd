//! Word-wrapped text for the listings the application prints itself (`--list-adapters`, the machine options appended to
//! `--help`). clap's `wrap_help` only wraps what clap renders; these are plain strings, so they are wrapped here to the terminal's
//! width, with a hanging indent so a long description stays under its flag.

use std::fmt::Write;

use adapter_api::MachineProfile;

use crate::adapter_bridge::StartupReport;

/// Width used when output is not a terminal (and `COLUMNS` is not set).
const DEFAULT_WIDTH: usize = 100;
/// Narrowest and widest text column used: a very wide window reads badly, a tiny one cannot hold the indents.
const MIN_WIDTH: usize = 50;
const MAX_WIDTH: usize = 120;

/// The text width for listings: the terminal's, else `COLUMNS`, else 100; clamped to 50-120.
pub fn text_width() -> usize {
    let width = terminal_size::terminal_size()
        .map(|(w, _)| usize::from(w.0))
        .or_else(|| std::env::var("COLUMNS").ok()?.trim().parse().ok())
        .unwrap_or(DEFAULT_WIDTH);
    width.clamp(MIN_WIDTH, MAX_WIDTH)
}

/// Appends `text` wrapped at `width` columns: the first line starts with `first`, the others with `rest`. Breaks only at
/// whitespace; a word longer than the line (a path) stands on a line of its own. Ends with a newline.
pub fn wrap_into(out: &mut String, text: &str, width: usize, first: &str, rest: &str) {
    let mut line = String::from(first);
    let mut line_has_word = false;
    for word in text.split_whitespace() {
        let needed = line.chars().count() + usize::from(line_has_word) + word.chars().count();
        if line_has_word && needed > width {
            out.push_str(&line);
            out.push('\n');
            line = String::from(rest);
            line_has_word = false;
        }
        if line_has_word {
            line.push(' ');
        }
        line.push_str(word);
        line_has_word = true;
    }
    out.push_str(line.trim_end());
    out.push('\n');
}

/// One option: `--flag <hint>` on a line, its description wrapped below.
pub fn option_entry(
    out: &mut String,
    flag_line: &str,
    description: &str,
    width: usize,
    indent: &str,
) {
    out.push_str(indent);
    out.push_str(flag_line);
    out.push('\n');
    let body = format!("{indent}    ");
    wrap_into(out, description, width, &body, &body);
}

/// One declared option as printed: the flag without `--`, its value hint and its description.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OptLine {
    flag: String,
    hint: String,
    desc: String,
}

/// `acsi3` -> (`acsi`, 3).
fn split_index(flag: &str) -> Option<(&str, u32)> {
    let stem = flag.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &flag[stem.len()..];
    if stem.is_empty() || digits.is_empty() || digits.len() > 3 {
        return None;
    }
    Some((stem, digits.parse().ok()?))
}

/// The description with the word `index` (alone, or followed by punctuation) written as `N`.
fn generic_desc(desc: &str, index: u32) -> String {
    let digits = index.to_string();
    desc.split_whitespace()
        .map(|word| match word.strip_prefix(digits.as_str()) {
            Some(rest) if !rest.starts_with(|c: char| c.is_ascii_alphanumeric()) => {
                format!("N{rest}")
            }
            _ => word.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `(flag line, description)` pairs; a run of three or more numbered options that differ only in their number
/// (`--acsi0` to `--acsi7`) becomes one entry.
fn collapse(opts: &[OptLine]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < opts.len() {
        let o = &opts[i];
        if let Some((stem, first)) = split_index(&o.flag) {
            let generic = generic_desc(&o.desc, first);
            let mut last = first;
            let mut j = i + 1;
            while let Some(next) = opts.get(j) {
                let fits = split_index(&next.flag).is_some_and(|(s, n)| {
                    s == stem
                        && n == last + 1
                        && next.hint == o.hint
                        && generic_desc(&next.desc, n) == generic
                });
                if !fits {
                    break;
                }
                last += 1;
                j += 1;
            }
            if j - i >= 3 {
                out.push((
                    format!("--{stem}{first} .. --{stem}{last} <{}>", o.hint),
                    format!("{generic} (N = {first}-{last})"),
                ));
                i = j;
                continue;
            }
        }
        out.push((format!("--{} <{}>", o.flag, o.hint), o.desc.clone()));
        i += 1;
    }
    out
}

/// Machines grouped by identical option lists, in machine-id order of each group's first member.
fn option_groups(profiles: &[MachineProfile]) -> Vec<(Vec<String>, Vec<OptLine>)> {
    let mut sorted: Vec<&MachineProfile> =
        profiles.iter().filter(|p| !p.options.is_empty()).collect();
    sorted.sort_by(|a, b| a.machine_id.cmp(&b.machine_id));
    let mut groups: Vec<(Vec<String>, Vec<OptLine>)> = Vec::new();
    for profile in sorted {
        let lines: Vec<OptLine> = profile
            .options
            .iter()
            .map(|o| OptLine {
                flag: o.flag.clone(),
                hint: crate::util::machine_option_value_hint(&o.kind),
                desc: o.description.clone(),
            })
            .collect();
        match groups.iter_mut().find(|(_, l)| *l == lines) {
            Some((names, _)) => names.push(profile.machine_id.clone()),
            None => groups.push((vec![profile.machine_id.clone()], lines)),
        }
    }
    groups
}

/// One machine's own options as `(flag line, description)` pairs, a run of numbered ones (`--acsi0` to `--acsi7`) as one entry.
pub fn machine_option_entries(profile: &MachineProfile) -> Vec<(String, String)> {
    let lines: Vec<OptLine> = profile
        .options
        .iter()
        .map(|o| OptLine {
            flag: o.flag.clone(),
            hint: crate::util::machine_option_value_hint(&o.kind),
            desc: o.description.clone(),
        })
        .collect();
    collapse(&lines)
}

/// Machine options that only serve debugging: the debug build lists them in a section of their own, the player does not list them.
const DEBUG_OPTIONS: &[&str] = &[
    "trace-file",
    "trace-limit",
    "io-trace-file",
    "diag-file",
    "watch",
];

/// Whether a flag line (`--trace-file <TEXT>`) names one of [`DEBUG_OPTIONS`].
pub fn is_debug_option(flag_line: &str) -> bool {
    let name = flag_line
        .trim_start_matches('-')
        .split(' ')
        .next()
        .unwrap_or("")
        .replace('_', "-");
    DEBUG_OPTIONS.contains(&name.as_str())
}

/// `(flag line, description)` pairs.
pub type OptionEntries = Vec<(String, String)>;

/// `(flag line, description)` pairs split into the ordinary options and the debugging ones.
pub fn split_debug_options(entries: OptionEntries) -> (OptionEntries, OptionEntries) {
    entries
        .into_iter()
        .partition(|(flag, _)| !is_debug_option(flag))
}

/// `text` cut at a word to at most `room` characters, with ` ...` where it was cut.
fn shorten(text: &str, room: usize) -> String {
    if text.chars().count() <= room {
        return text.to_string();
    }
    let cut: String = text.chars().take(room.saturating_sub(4)).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(h, _)| h);
    format!("{cut} ...")
}

/// One option on one line, as `-h` prints it: the flag padded to `column`, then the description shortened with `...` to fit `width`.
pub fn option_line(
    out: &mut String,
    flag_line: &str,
    description: &str,
    width: usize,
    column: usize,
    indent: &str,
) {
    if flag_line.chars().count() > column {
        // a flag wider than the column stands alone, its description on the line below
        out.push_str(indent);
        out.push_str(flag_line);
        out.push('\n');
        let below = format!("{indent}{:<column$}  ", "");
        let room = width.saturating_sub(below.chars().count()).max(20);
        out.push_str(&below);
        out.push_str(&shorten(&first_sentence(description), room));
        out.push('\n');
        return;
    }
    let head = format!("{indent}{flag_line:<column$}  ");
    let room = width.saturating_sub(head.chars().count()).max(20);
    let text = shorten(&first_sentence(description), room);
    out.push_str(format!("{head}{text}").trim_end());
    out.push('\n');
}

/// The first sentence of a help text on one line (not cut at "e.g." or "i.e."), at most about 200 characters.
/// The longest text a line of the compact help holds before it is shortened.
const SHORT_TEXT: usize = 100;

pub fn first_sentence(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut end = flat.len();
    for (i, _) in flat.match_indices(". ") {
        let before = &flat[..i];
        let word = before
            .rsplit(' ')
            .next()
            .unwrap_or("")
            .trim_start_matches(['(', '`']);
        let in_code = before.matches('`').count() % 2 == 1;
        if in_code || matches!(word, "e.g" | "i.e" | "etc") || i < 12 {
            continue;
        }
        end = i + 1;
        break;
    }
    let mut out: String = flat[..end].to_string();
    if out.chars().count() > SHORT_TEXT {
        // a long one ends at its last clause break before the limit (`: `, `; `, `, `, ` (`), so that the line is a whole phrase;
        // only a text with no break is cut at a word
        let head: String = out.chars().take(SHORT_TEXT).collect();
        // a break inside brackets would leave one open: such a break counts only where the brackets before it are closed
        let closed = |i: usize| head[..i].matches('(').count() == head[..i].matches(')').count();
        let at = [": ", "; ", ", ", " ("]
            .iter()
            .flat_map(|b| head.match_indices(b).map(|(i, _)| i))
            .filter(|i| *i >= 20 && closed(*i))
            .max();
        out = match at {
            Some(i) => head[..i].trim_end_matches(['.', ',', ';', ':']).to_string(),
            None => {
                let cut = head.rsplit_once(' ').map_or(head.as_str(), |(h, _)| h);
                format!("{cut} ...")
            }
        };
    }
    out
}

/// A heading with an underline, as the sections of the compact help are set.
pub fn heading_into(out: &mut String, title: &str) {
    out.push_str(title);
    out.push('\n');
    out.push_str(&"-".repeat(title.chars().count()));
    out.push('\n');
}

/// Every machine's options: one block per distinct option list, headed by the machines that share it.
pub fn machine_options_into(
    out: &mut String,
    profiles: &[MachineProfile],
    width: usize,
    heading: &str,
    indent: &str,
) {
    for (names, lines) in option_groups(profiles) {
        wrap_into(out, &names.join(", "), width, heading, heading);
        for (flag_line, desc) in collapse(&lines) {
            option_entry(out, &flag_line, &desc, width, indent);
        }
    }
}

/// The `--list-adapters` text for a startup report (or the error that stopped the scan) and the built-in debuggers.
pub fn adapters(
    report: Result<&StartupReport, &str>,
    debuggers: &[crate::debuggers::api::DebuggerInfo],
    width: usize,
) -> String {
    let mut out = String::new();
    out.push_str("Host\n");
    wrap_into(
        &mut out,
        &format!(
            "machine protocol {}, machine profile contract {} (the machines are built into this program)",
            adapter_api::PROTOCOL_VERSION,
            adapter_api::MACHINE_PROFILE_CONTRACT_VERSION
        ),
        width,
        "  ",
        "  ",
    );

    out.push_str("\nMachine adapters\n");
    match report {
        Ok(report) => {
            if report.adapters.is_empty() {
                out.push_str("  (none found)\n");
            }
            for adapter in &report.adapters {
                let _ = writeln!(out, "  {}", crate::version::adapter_line(adapter),);
                wrap_into(
                    &mut out,
                    &format!("machines: {}", adapter.machine_ids.join(", ")),
                    width,
                    "    ",
                    "              ",
                );
                wrap_into(
                    &mut out,
                    &format!("from:     {}", adapter.source),
                    width,
                    "    ",
                    "              ",
                );
            }
            if report.profiles.iter().any(|p| !p.options.is_empty()) {
                out.push_str("\nMachine options\n");
                machine_options_into(&mut out, &report.profiles, width, "  ", "    ");
            }
            for warning in &report.warnings {
                wrap_into(
                    &mut out,
                    &format!("warning: machine adapter scan: {warning}"),
                    width,
                    "",
                    "  ",
                );
            }
        }
        Err(e) => wrap_into(
            &mut out,
            &format!("machine adapter discovery failed: {e}"),
            width,
            "  ",
            "  ",
        ),
    }

    #[cfg(feature = "debug")]
    out.push_str("\nDebuggers (built in, selected with --debugger)\n");
    #[cfg(not(feature = "debug"))]
    out.push_str("\nDebuggers\n");
    if debuggers.is_empty() {
        wrap_into(
            &mut out,
            if cfg!(feature = "debug") {
                "(none: this build has no debug-ui, debug-zrcp or debug-log feature)"
            } else {
                "(none: debuggers are only in rcdd, the debug build)"
            },
            width,
            "  ",
            "  ",
        );
    }
    for info in debuggers {
        let _ = writeln!(out, "  {} ({})", info.selector, info.display_name);
        wrap_into(&mut out, &info.summary, width, "    ", "    ");
        if info.options.is_empty() {
            out.push_str("    options: (none)\n");
        } else {
            out.push_str("    options:\n");
            for opt in &info.options {
                option_entry(
                    &mut out,
                    &format!("{} <{}>", opt.key, opt.value_hint),
                    &opt.description,
                    width,
                    "      ",
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_first_sentence_is_not_cut_at_an_abbreviation_or_inside_code() {
        assert_eq!(
            super::first_sentence("Program load address, hex (e.g. 0x4000). Ignored for `.prg`."),
            "Program load address, hex (e.g. 0x4000)."
        );
        assert_eq!(
            super::first_sentence("Type `a. b` now. More\n text."),
            "Type `a. b` now."
        );
        assert_eq!(
            super::first_sentence("No full stop here"),
            "No full stop here"
        );
        let long = format!("{} end", "word ".repeat(80));
        let cut = super::first_sentence(&long);
        assert!(cut.ends_with(" ..."), "{cut}");
        assert!(cut.chars().count() <= super::SHORT_TEXT + 4);
        assert_eq!(
            super::first_sentence(
                "ROM image (.sfc, .smc): LoROM or HiROM, no coprocessor chips; a 512-byte copier header is skipped when it is there"
            ),
            "ROM image (.sfc, .smc): LoROM or HiROM, no coprocessor chips"
        );
    }

    use super::*;

    fn wrapped(text: &str, width: usize, first: &str, rest: &str) -> String {
        let mut out = String::new();
        wrap_into(&mut out, text, width, first, rest);
        out
    }

    #[test]
    fn long_text_wraps_under_a_hanging_indent() {
        let out = wrapped("aaa bbb ccc ddd eee", 12, "- ", "  ");
        assert_eq!(out, "- aaa bbb\n  ccc ddd\n  eee\n");
        assert!(out.lines().all(|l| l.chars().count() <= 12));
    }

    #[test]
    fn a_word_longer_than_the_line_stays_whole_on_its_own_line() {
        let out = wrapped(
            "see C:\\very\\long\\path\\that\\does\\not\\fit ok",
            16,
            "  ",
            "  ",
        );
        assert_eq!(
            out,
            "  see\n  C:\\very\\long\\path\\that\\does\\not\\fit\n  ok\n"
        );
    }

    #[test]
    fn short_and_empty_text_stay_on_one_line() {
        assert_eq!(wrapped("hi", 40, "> ", "  "), "> hi\n");
        assert_eq!(wrapped("", 40, "> ", "  "), ">\n");
    }

    #[test]
    fn the_width_is_clamped() {
        let w = text_width();
        assert!((MIN_WIDTH..=MAX_WIDTH).contains(&w));
    }

    #[test]
    fn the_listing_fits_its_width_and_names_everything() {
        let report = StartupReport {
            adapters: vec![crate::adapter_bridge::StartupAdapterReport {
                adapter_id: "retroclawd.cpc.machine".into(),
                adapter_version: "0.1.0+98.b7c8d9e0f1.2026-10-17".into(),
                source: "adapters/cpc_adapter.dll".into(),
                machine_ids: vec![
                    "amstrad-cpc464".into(),
                    "amstrad-cpc664".into(),
                    "amstrad-cpc6128".into(),
                ],
            }],
            profiles: Vec::new(),
            warnings: vec!["a warning ".repeat(12)],
        };
        let out = adapters(Ok(&report), &[], 60);
        assert!(out.contains("  cpc 0.1.0 build 98 (b7c8d9e0f1, 2026-10-17)\n"));
        for id in ["amstrad-cpc464", "amstrad-cpc664", "amstrad-cpc6128"] {
            assert!(out.contains(id), "{id}: {out}");
        }
        assert!(out.contains("Debuggers"));
        for l in out.lines() {
            assert!(l.chars().count() <= 60, "{l:?}");
        }
    }

    fn opt(flag: &str, desc: &str) -> OptLine {
        OptLine {
            flag: flag.into(),
            hint: "FILE".into(),
            desc: desc.into(),
        }
    }

    #[test]
    fn numbered_options_that_differ_only_in_their_number_collapse() {
        let opts: Vec<OptLine> = (0..8)
            .map(|n| {
                opt(
                    &format!("acsi{n}"),
                    &format!("disk behind target {n}: 512 MiB"),
                )
            })
            .chain([opt("rom", "the ROM")])
            .collect();
        let c = collapse(&opts);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0, "--acsi0 .. --acsi7 <FILE>");
        assert_eq!(c[0].1, "disk behind target N: 512 MiB (N = 0-7)");
        assert_eq!(c[1].0, "--rom <FILE>");
    }

    #[test]
    fn two_numbered_options_or_different_texts_stay_separate() {
        let two = [opt("a1", "x 1"), opt("a2", "x 2")];
        assert_eq!(collapse(&two).len(), 2);
        let differ = [opt("a1", "x 1"), opt("a2", "x 2"), opt("a3", "other 3")];
        assert_eq!(collapse(&differ).len(), 3);
    }
}
