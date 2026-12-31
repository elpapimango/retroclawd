mod gui;
mod overrides;
#[cfg(test)]
use host::util::machine_option_value_hint;
use host::util::write_png;
use host::{
    adapter_bridge, adapters, adapters::MachineKind, arcade_games, builtin_keymaps, debuggers,
    dialogs, emu_thread, firmware, firmware_list, host_files, inputs, listing, media_set, playlist,
    program, romm, scripted, speed, version, video_out,
};
#[cfg(feature = "debug")]
use host::{debug_source, debug_symbols, dump};
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use adapter_api::{
    BinaryBlob, CpuFamily, DebugValue, MachineCreateRequest, MachineOptionInfo, MachineOptionKind,
    MachineProfile, MediaKind, NamedValue,
};
use app_config::AppConfig;
use clap::{Command, CommandFactory, FromArgMatches, Parser, ValueEnum};
use game_config::GameConfig;
use machine::Region;

/// `--firmware`: where ROM options nothing else names come from.
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum FirmwareMode {
    /// Take them from the RomM server's firmware, matched by SHA-1.
    #[value(name = "auto")]
    Auto,
    /// Only the files named on the command line / in the config.
    #[value(name = "off")]
    Off,
}

/// `--record-format`: the file a recording made in the window is.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, ValueEnum)]
enum RecordFormat {
    /// Motion JPEG with sound, written as it goes.
    #[default]
    Avi,
    /// H.264 with AAC sound, made by `ffmpeg` when the recording stops.
    Mp4,
}

#[derive(Copy, Clone, ValueEnum)]
enum RegionArg {
    #[value(name = "pal")]
    Pal,
    #[value(name = "ntsc")]
    Ntsc,
    #[value(name = "japan")]
    Japan,
}

impl From<RegionArg> for Region {
    fn from(region: RegionArg) -> Region {
        match region {
            RegionArg::Pal => Region::Pal,
            RegionArg::Ntsc => Region::Ntsc,
            RegionArg::Japan => Region::Japan,
        }
    }
}

fn parse_hex_u16(s: &str) -> Result<u16, String> {
    u16::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| e.to_string())
}

/// `--source-base`: hex with `0x` or `$`, else decimal.
#[cfg(feature = "debug")]
fn parse_source_base(s: &str) -> Result<u32, String> {
    let hex = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .or_else(|| s.strip_prefix('$'));
    match hex {
        Some(h) => u32::from_str_radix(h, 16).map_err(|e| format!("{s}: {e}")),
        None => s.parse().map_err(|e| format!("{s}: {e}")),
    }
}

#[cfg(feature = "debug")]
fn parse_dump_range(text: &str) -> Result<dump::Request, String> {
    match dump::Request::parse(text)? {
        range @ dump::Request::Memory { .. } => Ok(range),
        _ => Err(format!("--dump-memory {text}: expected [SPACE@]START:LEN")),
    }
}

/// Resolves `--program`'s effective load address and bytes: a real `.prg`
/// file (case-insensitive extension) begins with its own real 2-byte
/// little-endian load address (the same real header a genuine Commodore
/// KERNAL LOAD reads), so that address is used instead of `org` and only
/// the bytes after it are loaded; every other extension is returned
/// unchanged, still loaded verbatim at `org`, exactly as `--program`
/// already worked before `.prg` support existed. Fully machine-agnostic --
/// this is the *only* change `.prg` support needed: the caller still
/// drives the exact same generic `Machine::load`/`set_pc` calls every
/// other `--program` file already goes through, no new adapter command or
/// per-machine handling required (same "own format, own authoritative
/// bytes, no override" precedent every other extension-sniffed media path
/// here already follows, e.g. `.d64`'s own track/sector geometry).
const P00_HEADER_LEN: usize = 26;

/// `p00`..`p99` -- PC64's program container (`s00`/`u00`/`r00` are SEQ/USR/REL
/// files, not programs).
fn is_p00_extension(extension: &str) -> bool {
    extension.len() == 3
        && extension.starts_with('p')
        && extension[1..].bytes().all(|b| b.is_ascii_digit())
}

fn resolve_program_load(path: &str, bytes: Vec<u8>, org: u16) -> Result<(u16, Vec<u8>), String> {
    let extension = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // PC64 container (`.p00`..`.p99`): a 26-byte header -- "C64File\0", a
    // 16-byte PETSCII name, a zero byte and a REL record size -- in front of
    // the plain `.prg` bytes (load address first).
    let bytes = if is_p00_extension(&extension) {
        if bytes.len() < P00_HEADER_LEN + 2 || &bytes[..8] != b"C64File\0" {
            return Err(format!(
                "{path} is not a PC64 .p00 file (needs the \"C64File\" header and a load address)"
            ));
        }
        bytes[P00_HEADER_LEN..].to_vec()
    } else {
        bytes
    };
    let is_prg = extension == "prg" || is_p00_extension(&extension);
    if !is_prg {
        return Ok((org, bytes));
    }
    if bytes.len() < 2 {
        return Err(format!(
            "{path} is too short to be a real .prg file (needs at least a 2-byte load address)"
        ));
    }
    let real_org = u16::from_le_bytes([bytes[0], bytes[1]]);
    Ok((real_org, bytes[2..].to_vec()))
}

/// Whether `--program name` goes to the machine adapter as `MediaKind::Program`: the machine declares it, runs a 68000 (a
/// GEMDOS executable is one; a 6502 machine's `.prg` is a load address and bytes) and the file is a GEMDOS program by its
/// extension.
fn program_goes_to_adapter(name: &str, media_kinds: &[MediaKind], cpu: &CpuFamily) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    *cpu == CpuFamily::M68k
        && media_kinds.contains(&MediaKind::Program)
        && matches!(extension.as_str(), "prg" | "tos" | "ttp")
}

fn normalize_cli_args() -> Vec<OsString> {
    env::args_os()
        .map(|arg| {
            let as_text = arg.to_string_lossy();
            match as_text.as_ref() {
                "-dm" => OsString::from("--dump-memory"),
                "-mc" => OsString::from("--max-cycles"),
                "-nb" => OsString::from("--no-border"),
                "-so" => OsString::from("--show-overlay"),
                "-lm" => OsString::from("--list-machines"),
                "-la" | "-lf" => OsString::from("--list-adapters"),
                _ => arg,
            }
        })
        .collect()
}

fn render_help_with_single_dash_aliases(cmd: &mut Command) -> String {
    let mut help = Vec::new();
    let _ = cmd.write_long_help(&mut help);
    let mut text = String::from_utf8_lossy(&help).to_string();
    const ALIASES: [(&str, &str); 6] = [
        (
            "      --dump-memory <DUMP_MEMORY>",
            "  -dm, --dump-memory <DUMP_MEMORY>",
        ),
        (
            "      --max-cycles <MAX_CYCLES>",
            "  -mc, --max-cycles <MAX_CYCLES>",
        ),
        ("      --no-border", "  -nb, --no-border"),
        ("      --show-overlay", "  -so, --show-overlay"),
        ("      --list-machines", "  -lm, --list-machines"),
        ("      --list-adapters", "  -la, --list-adapters"),
    ];
    for (needle, replacement) in ALIASES {
        text = text.replace(needle, replacement);
    }
    text
}

/// `-h` alone asks for the short help (one line an option); `--help` for the compact one, `--help-long` for clap's full text.
fn short_help_requested(args: &[OsString]) -> bool {
    let has = |flag: &str| args.iter().skip(1).any(|a| a.to_string_lossy() == flag);
    has("-h") && !has("--help") && !has("--help-long")
}

fn help_requested(args: &[OsString]) -> bool {
    args.iter().skip(1).any(|arg| {
        let text = arg.to_string_lossy();
        text == "-h" || text == "--help" || text == "--help-long"
    })
}

/// The one-line forms of the options that have them (`normalize_cli_args` turns them into the long names).
const SHORT_FORMS: &[(&str, &str)] = &[
    ("dump-memory", "-dm"),
    ("max-cycles", "-mc"),
    ("no-border", "-nb"),
    ("show-overlay", "-so"),
    ("list-machines", "-lm"),
    ("list-adapters", "-la"),
    ("version", "-V"),
    ("help", "-h"),
];

/// The flag as printed: `-nb, --no-border`, `--region <pal|ntsc|japan>`, `[MACHINE]`.
fn flag_label(arg: &clap::Arg) -> String {
    let Some(long) = arg.get_long() else {
        return format!("[{}]", arg.get_id().as_str().to_uppercase());
    };
    let mut label = String::new();
    if let Some((_, short)) = SHORT_FORMS.iter().find(|(l, _)| *l == long) {
        label.push_str(short);
        label.push_str(", ");
    }
    label.push_str("--");
    label.push_str(long);
    if arg.get_action().takes_values() {
        let values: Vec<String> = arg
            .get_possible_values()
            .iter()
            .filter(|v| !v.is_hide_set())
            .map(|v| v.get_name().to_string())
            .collect();
        if !values.is_empty() && values.len() <= 6 {
            label.push_str(&format!(" <{}>", values.join("|")));
        } else {
            let name = arg
                .get_value_names()
                .and_then(|n| n.first())
                .map_or_else(|| arg.get_id().as_str().to_uppercase(), |n| n.to_string());
            label.push_str(&format!(" <{name}>"));
        }
    }
    label
}

/// The compact `--help`: sections with an underlined title, each option as its flag and the first sentence of what it does, then the
/// selected machine's own options. `short` prints one line an option (`-h`). `--help-long` gives clap's full text.
fn render_compact_help(
    cmd: &Command,
    machine_id: Option<&str>,
    machine_options: &[(String, String)],
    debug_options: &[(String, String)],
    short: bool,
) -> String {
    let width = listing::text_width();
    let mut out = format!("Usage: {} [MACHINE] [OPTIONS]\n\n", program::name());
    let mut sections: Vec<String> = Vec::new();
    for arg in cmd.get_arguments().filter(|a| !a.is_hide_set()) {
        if let Some(h) = arg.get_help_heading()
            && !sections.iter().any(|s| s == h)
        {
            sections.push(h.to_string());
        }
    }
    // the sections in the order of `HELP_SECTIONS`, then any other (the machine's, `Information`)
    let order = |name: &str| {
        HELP_SECTIONS
            .iter()
            .position(|(h, _)| *h == name)
            .unwrap_or(usize::MAX)
    };
    sections.sort_by_key(|s| order(s));
    let entries_of = |section: &str| -> Vec<(String, String)> {
        cmd.get_arguments()
            .filter(|a| !a.is_hide_set() && a.get_help_heading() == Some(section))
            .map(|arg| {
                let text = arg
                    .get_help()
                    .or_else(|| arg.get_long_help())
                    .map(|h| program::named(&h.to_string()))
                    .unwrap_or_default();
                (flag_label(arg), text)
            })
            .collect()
    };
    let section_text = |out: &mut String, title: &str, entries: &[(String, String)]| {
        listing::heading_into(out, title);
        // `-h`: one line an option, the flags in one column; `--help`: the flag, its first sentence wrapped below
        let column = entries
            .iter()
            .map(|(flag, _)| flag.chars().count())
            .max()
            .unwrap_or(0)
            .min(34);
        for (flag_line, desc) in entries {
            if short {
                listing::option_line(out, flag_line, desc, width, column, "  ");
            } else {
                listing::option_entry(out, flag_line, &listing::first_sentence(desc), width, "  ");
            }
        }
        out.push('\n');
    };
    for section in sections.iter().filter(|s| !s.ends_with(" options")) {
        // the media belong to a machine: they follow its options below, and `--help` alone does not list them
        if section == MEDIA_SECTION {
            continue;
        }
        section_text(&mut out, section, &entries_of(section));
    }
    if let Some(id) = machine_id {
        // one list for the machine: what it loads (the media) and then its own settings, not two lists a reader must tell apart
        let mut machine = entries_of(MEDIA_SECTION);
        machine.extend(machine_options.iter().cloned());
        if !machine.is_empty() {
            section_text(&mut out, &format!("{id} options"), &machine);
        }
        // the machine's debugging options: the debug build lists them apart, the player does not list them
        if cfg!(feature = "debug") && !debug_options.is_empty() {
            section_text(&mut out, &format!("{id} debugging options"), debug_options);
        }
    }
    out
}

/// Extracts the candidate machine id from raw argv: the first token after
/// the binary name that doesn't look like a flag. Per this CLI's own
/// `retroclawd <machine> [options]` convention, a directly-given machine
/// (as opposed to one supplied only via `--game-config`) must be that
/// exact first token -- the same convention `git`/`cargo`/`docker` all use
/// for their own leading subcommand-like positional. Needed before the
/// real parse: which machine was selected decides which adapter-declared
/// options get merged into the `Command` that then does the real parse.
fn prescan_machine_arg(args: &[OsString]) -> Option<String> {
    let first = args.get(1)?;
    let text = first.to_string_lossy();
    if text.starts_with('-') {
        // No positional machine: a `--game-config` may name it, and its
        // adapter-declared options (and flags) then belong in the command too.
        prescan_game_config_machine(args)
    } else {
        Some(crate::adapters::machine_named(&text))
    }
}

/// The `machine` named by a local `--game-config <file>` / `--game-config=<file>`
/// on the raw command line, if any. Unreadable or invalid files are left for
/// the real load below to report.
fn prescan_game_config_machine(args: &[OsString]) -> Option<String> {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        let path = if let Some(value) = text.strip_prefix("--game-config=") {
            value.to_string()
        } else if text == "--game-config" {
            iter.next()?.to_string_lossy().into_owned()
        } else {
            continue;
        };
        let body = fs::read_to_string(&path).ok()?;
        return game_config::parse(&body)
            .ok()?
            .machine
            .map(|id| app_config::canonical_machine_id(&id));
    }
    None
}

#[cfg(feature = "debug")]
/// Extracts every `--debugger VALUE` / `--debugger=VALUE` occurrence from raw
/// argv without a full clap parse -- needed for the same reason as
/// `prescan_machine_arg`: `--debugger machine=<path>` may itself select a
/// dynamically-loaded machine adapter whose declared option schema the
/// real `Command` needs to already have merged in before parsing.
fn prescan_adapter_values(args: &[OsString]) -> Vec<String> {
    let mut values = Vec::new();
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if let Some(value) = text
            .strip_prefix("--debugger=")
            .or_else(|| text.strip_prefix("--family="))
        {
            values.push(value.to_string());
        } else if (text == "--debugger" || text == "--family")
            && let Some(next) = iter.next()
        {
            values.push(next.to_string_lossy().into_owned());
        }
    }
    values
}

#[derive(Parser)]
#[command(next_help_heading = "Global options", disable_help_flag = true)]
struct CommonArgs {
    /// Machine id to run (discovered from loaded adapters at startup). Must
    /// be the first argument when given directly, e.g. `{prog}
    /// cpc6128 --rom cpc6128.rom`. Required for emulation, either here or
    /// as `machine` in --game-config.
    #[arg(index = 1, value_name = "MACHINE", display_order = 0)]
    machine: Option<String>,

    /// Print all discovered machine ids and exit.
    #[arg(long = "list-machines", aliases = ["list-machine", "list-cores"])]
    list_machines: bool,

    /// Print the home computers and exit.
    #[arg(long = "list-computers")]
    list_computers: bool,

    /// Print the consoles and exit.
    #[arg(long = "list-consoles")]
    list_consoles: bool,

    /// Print the arcade games and exit.
    #[arg(long = "list-arcades")]
    list_arcades: bool,

    /// Print the version and build of retroclawd and of every machine adapter, and exit.
    #[arg(short = 'V', long = "version")]
    show_version: bool,

    /// Print the machine adapters and the debuggers built into this
    /// executable, and exit. For debuggers, includes selector names and options;
    /// for machine adapters, includes each machine's own declared options.
    #[arg(long = "list-adapters", alias = "list-families")]
    list_adapters: bool,

    /// Print the emulator hotkeys (action, key, what it does) and exit. With
    /// a machine id, shows that machine's table after `retroclawd.toml`'s
    /// `[hotkeys]` and `[machines.<id>.hotkeys]` overrides; without one, the
    /// global table.
    #[arg(long = "list-hotkeys")]
    list_hotkeys: bool,

    /// Print the machine's key names (what `[keys]` values may be, with their
    /// aliases), the host key names bindings may use, and the effective
    /// bindings from `retroclawd.toml`, then exit. Needs a machine id.
    #[arg(long = "list-keys")]
    list_keys: bool,

    /// How host keys become machine keys: `positional` or `symbolic`.
    ///
    /// `positional` (the key at the same
    /// physical position, the default) or `symbolic` (the character the key
    /// types, so a German or French keyboard types the right letters and
    /// punctuation). Beats `[input] layout` in `retroclawd.toml`.
    #[arg(long = "layout", value_name = "positional|symbolic")]
    layout: Option<String>,

    /// A keymap file layered above the config's own `[keys]`. Repeatable.
    ///
    /// The file holds `[keys]` / `[machines.<id>.keys]` and an optional
    /// `layout`, in the same syntax as `retroclawd.toml`. Later files win.
    #[arg(long = "keymap", value_name = "FILE")]
    keymap: Vec<PathBuf>,

    /// Bind a hotkey for this run: `ACTION=CHORD` (`pause=ctrl+p`, `reset=none`, `modifier=alt_right`; `--list-hotkeys` shows the
    /// actions). The first flag for an action replaces what `retroclawd.toml` bound, further ones add chords. Repeatable.
    #[arg(long = "hotkey", value_name = "ACTION=CHORD")]
    hotkey: Vec<String>,

    #[cfg(feature = "debug")]
    /// A symbol file naming addresses in the debugger's disassembly (`; NAME` beside an operand).
    /// Repeatable, later files win. Accepts assembler listings (`NAME = $1234`, `NAME EQU 0x1234`),
    /// map files (`NAME 1234`) and VICE labels (`al C:1234 .NAME`); a path, URL or `archive.zip#entry`.
    /// Added to the machine's built-in names (C64/C128 KERNAL and chips, Spectrum ROM).
    #[arg(long = "symbols", value_name = "FILE")]
    symbols: Vec<String>,

    #[cfg(feature = "debug")]
    /// Debug information from the assembler (`rcasm --debug-info`, `rcb build`: a `.rcdbg` file): which source line made
    /// which bytes. The debuggers then show the source line at the PC, set breakpoints by `file:line` and step by
    /// source line (`/api/step-line`, `/api/next-line` in debug-ui).
    #[arg(long = "source-info", value_name = "FILE")]
    source_info: Option<String>,

    #[cfg(feature = "debug")]
    /// The address of the program's text, for `--source-info`.
    ///
    /// The address of the program's text, for `--source-info` of a program the system loads where it likes (an Atari ST
    /// `.PRG`): without it the debugger finds the program in memory by the debug information's anchor.
    #[arg(long = "source-base", value_name = "ADDR", value_parser = parse_source_base)]
    source_base: Option<u32>,

    #[cfg(feature = "debug")]
    /// Add a debugger: `debug-ui`, `debug-log`, `debug-gdb` or `debug-pipe`. Repeatable.
    ///
    /// Extra adapter selectors. Repeatable. Accepted forms:
    /// `debug-ui[:OPT[:OPT...]]`, `debug-log[:OPT[:OPT...]]`,
    /// `debug-gdb[:port=N]`, `debug-pipe[:name=NAME]` (driven with `rcdd ctl`; works headless),
    /// `debugger[:OPT[:OPT...]]` (legacy alias for `debug-ui`),
    ///
    /// Options use `:` as delimiter and are `KEY=VALUE` pairs.
    /// Examples:
    /// `--debugger debug-log:./output.log:level=trace`
    /// `--debugger debug-ui:port=9090`
    #[arg(long = "debugger", alias = "family")]
    adapter: Vec<String>,

    /// Load a program instead of booting.
    ///
    /// Optional standalone program to load instead of booting the ROM. A
    /// `.prg` path (case-insensitive) is auto-detected: its own real
    /// leading 2-byte little-endian load address is used instead of
    /// --org, and only the bytes after that header are loaded. Atari `.xex`
    /// uses the Adapter's segmented INITAD/RUNAD loader, ignoring --org.
    /// Other extensions are loaded verbatim at --org.
    #[arg(value_name = "FILE", long, conflicts_with_all = ["snapshot", "tape", "load_state"])]
    program: Option<String>,

    /// Region variant (affects clock speed and frame rate). Defaults to
    /// `pal` if given neither here nor as `region` in --game-config.
    #[arg(long, value_enum)]
    region: Option<RegionArg>,

    /// Fill ROM options from the RomM server's firmware (`auto`), or use only the files you name (`off`).
    ///
    /// `auto`: ROM options not named by a flag or config are filled from the
    /// RomM server's firmware, matched by SHA-1 (see `{prog} romm match
    /// <machine>`); `off` (the default) uses only the files you name. A single
    /// ROM by id is `--rom romm:fw/<id>`. Also `[romm] firmware` in
    /// retroclawd.toml.
    #[arg(long, value_enum)]
    firmware: Option<FirmwareMode>,

    /// A per-game .toml file: machine, region, media and adapter options.
    ///
    /// Per-game .toml config file supplying machine/region/media/
    /// tape-speed, plus a `[options]` table for adapter-declared options
    /// (ROM paths, tape mode, etc.). Any of those also given directly on
    /// the command line overrides the same setting from this file, rather
    /// than conflicting with it.
    #[arg(value_name = "FILE", long)]
    game_config: Option<PathBuf>,

    /// A persistent settings .toml file (default: `retroclawd.toml` in the current directory, else in your config folder).
    ///
    /// Persistent settings .toml file (shader/window/fullscreen/vsync/max-fps
    /// choices, plus adapter-declared options flat in `[machines.<id>]`),
    /// unlike --game-config's per-game scope. Auto-loaded as
    /// `retroclawd.toml` from the current directory, else from
    /// `%APPDATA%\retroclawd` (Windows), `~/Library/Application Support/retroclawd`
    /// (macOS) or `~/.config/retroclawd` (Linux) -- this flag
    /// only overrides *which* file to load, so it's optional even when a
    /// settings file exists. See `app_config::AppConfig`'s own doc comment
    /// for its `[default]`/`[machines.<name>]` section shape.
    #[arg(value_name = "FILE", long)]
    config: Option<PathBuf>,

    /// The proxy for downloads: `system` (default), `none` or an address such as `http://host:8080`.
    ///
    /// `system` is what the machine uses: `HTTP_PROXY` / `HTTPS_PROXY` when set, else the Windows or macOS proxy
    /// settings, including a Windows setup script (PAC) or auto-detection. Covers RomM, firmware and URL downloads.
    /// Same as `[network] proxy` in --config.
    #[arg(value_name = "PROXY", long)]
    proxy: Option<String>,

    /// Program load address, hex (e.g. 0x4000). Ignored for `.prg` and `.xex`
    /// --program files, which supply their own addresses.
    #[arg(value_name = "ADDR", long, default_value = "0x4000", value_parser = parse_hex_u16)]
    org: u16,

    #[cfg(feature = "debug")]
    /// Hex-dump memory after halt: [SPACE@]START:LEN, repeatable (e.g. 0x4000:16, vram@0:64; `--dump-list` names the spaces)
    #[arg(value_name = "START:LEN", long, value_parser = parse_dump_range, requires = "headless", action = clap::ArgAction::Append)]
    dump_memory: Vec<dump::Request>,
    #[cfg(feature = "debug")]
    /// After halt, print every CPU's registers and every chip's state
    #[arg(long = "dump-registers", requires = "headless")]
    dump_registers: bool,
    #[cfg(feature = "debug")]
    /// After halt, list the CPUs, memory spaces and chips there are to dump
    #[arg(long = "dump-list", requires = "headless")]
    dump_list: bool,
    #[cfg(feature = "debug")]
    /// Log every register write of these chips, a line each: frame, raster line, cycle, chip, address, value
    /// (`all` for every chip; `--dump-list` names them).
    #[arg(long = "log-writes", value_name = "CHIP", value_delimiter = ',')]
    log_writes: Vec<String>,
    #[cfg(feature = "debug")]
    /// Where `--log-writes` goes; standard output without it.
    #[arg(long = "log-writes-file", value_name = "FILE", requires = "log_writes")]
    log_writes_file: Option<String>,

    /// Stop after this many instructions even if never halted.
    ///
    /// Stop after this many instructions even if never halted (safety valve
    /// for booting a real ROM with no video/keyboard, which spins forever)
    #[arg(value_name = "N", long, requires = "headless")]
    max_cycles: Option<u64>,
    /// Run this many emulated frames, a frame interrupt every frame.
    ///
    /// Run this many emulated frames the way the window does -- a frame
    /// interrupt every frame, the full cycle budget each, no stop at HALT --
    /// then dump. A ROM that HALTs while it waits for the next frame (the
    /// ZX81's display routine, an EI/HALT game loop) only gets past that
    /// this way; `--max-cycles` ends the run at the first HALT.
    #[arg(
        value_name = "N",
        long,
        requires = "headless",
        conflicts_with = "max_cycles"
    )]
    frames: Option<u32>,
    /// With `--frames`: type this text on the emulated keyboard.
    ///
    /// With `--frames`: type this text on the emulated keyboard, the way the
    /// paste hotkey does (the same key names, shifts and pacing), starting
    /// `--type-after` frames in. `\n` is Enter. Lets a batch run drive BASIC
    /// (`LOAD"*",8`, `RUN`) or check the keyboard.
    #[arg(long = "type", value_name = "TEXT", requires = "frames")]
    type_text: Option<String>,
    /// Frames to run before `--type` starts typing, long enough for the
    /// machine to reach its prompt.
    #[arg(
        long,
        value_name = "FRAMES",
        default_value_t = 150,
        requires = "type_text"
    )]
    type_after: u32,
    /// Milliseconds between two `--type` key events.
    ///
    /// Milliseconds between two `--type` key events (a press, then a release,
    /// each one event); default: the paste delay of the configuration (60). A
    /// machine whose ROM scans the keyboard once a frame and debounces it,
    /// like the ZX81, loses keys typed that fast and wants about 160.
    #[arg(long, value_name = "MS", requires = "type_text")]
    type_delay: Option<u64>,
    /// With `--frames`: run a hotkey or file-dialog action at a frame, `FRAME:ACTION[=FILE]`.
    ///
    /// With `--frames`: run a hotkey / file-dialog action at the start of a frame, `FRAME:ACTION[=FILE]` (repeatable): `reset`,
    /// `freeze`, `screenshot[=FILE]`, `quick_save`, `quick_load`, `state_slot_next|prev`, `load_tape|load_disk|load_snapshot|
    /// load_state=FILE`, `eject_tape|eject_disk`, `next_disc|prev_disc`, `layers=all|next|only:NAME|NAME` (rcdd), `save_snapshot|save_state|save_tape|save_disk=FILE`. The same code as the
    /// window's hotkeys and dialogs, with the file named here instead of asked for; an action that fails makes the run exit 1.
    #[arg(long = "at", value_name = "FRAME:ACTION", requires = "frames", value_parser = scripted::parse)]
    at: Vec<scripted::Scripted>,
    /// With `--frames`: write everything the machine played as a mono 16-bit `.wav` (44.1 kHz) to this path, so a run can
    /// be checked for a tone's frequency or for silence.
    #[arg(long, value_name = "FILE", requires = "frames")]
    dump_audio: Option<String>,
    /// With `--frames`: record the run as a video at the machine's own frame rate. The extension picks the format: `.apng`
    /// (animated PNG, lossless, no sound), `.avi` (Motion JPEG with the machine's sound, no outside tool) or `.mp4` (H.264 and
    /// AAC, needs `ffmpeg` on PATH).
    #[arg(long, value_name = "FILE", requires = "frames")]
    video_out: Option<String>,
    /// With `--video-out`: the first frame to record (the run before it still happens).
    #[arg(
        long,
        value_name = "FRAME",
        default_value_t = 0,
        requires = "video_out"
    )]
    video_from: u32,
    /// With `--video-out`: how many frames to record (default: to the end of the run).
    #[arg(long, value_name = "N", requires = "video_out")]
    video_frames: Option<u32>,
    /// With `--video-out`: enlarge the picture by this whole factor (nearest neighbour), for players that show a 256 pixel
    /// wide picture as a postage stamp.
    #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=8), requires = "video_out")]
    video_scale: u32,
    #[cfg(feature = "debug")]
    /// With `--frames`: each time the program counter reaches `ADDR` (e.g. a text-output routine such as the CPC's
    /// `0xBB5A`), append the low byte of register `REG` (`A`, ...) to `FILE`: a transcript of what a test program printed,
    /// readable even when the text scrolls off the screen. `--capture-at 0xBB5A:A=out.txt`.
    #[arg(long, value_name = "ADDR:REG=FILE", requires = "frames", value_parser = parse_capture_at)]
    capture_at: Option<CaptureAt>,
    /// Write the current video frame as a PNG after the run stops.
    ///
    /// Write the current video frame as a PNG to this path after the run
    /// stops (halt or --max-cycles cutoff)
    #[arg(value_name = "FILE", long, requires = "headless")]
    dump_screen: Option<String>,

    /// Save the machine's state to this path after the run stops (halt or
    /// --max-cycles cutoff), in the snapshot format its extension names
    /// (.z80, .sna, or .szx) -- the save-side counterpart to --snapshot.
    #[arg(value_name = "FILE", long, requires = "headless")]
    dump_snapshot: Option<String>,

    /// Save the machine's full live state after the run stops.
    ///
    /// Save the machine's full live state (registers, memory, peripheral
    /// timing state) to this path after the run stops (halt or
    /// --max-cycles cutoff), in this project's own internal `.state`
    /// format -- the save-side counterpart to --load-state. Unlike
    /// --dump-snapshot, this never interoperates with other emulators; it
    /// exists purely to resume later via --load-state.
    #[arg(value_name = "FILE", long, requires = "headless")]
    dump_state: Option<String>,

    /// Run to completion in the terminal (today's batch behavior) instead
    /// of opening a live window. Required by --max-cycles/--dump-memory/
    /// --dump-screen, which only make sense for a finite batch run.
    #[arg(long)]
    headless: bool,

    /// Load a snapshot instead of booting.
    ///
    /// Load a snapshot file, replacing this machine's registers and memory
    /// outright instead of booting the ROM. Format is picked by file
    /// extension and must match the selected machine: `.z80`/`.sna`/`.szx`
    /// for zx-spectrum, `.p`/`.p81`/`.81` for zx81, `.o`/`.80` for zx80. Mutually exclusive with
    /// a standalone program (a snapshot fully replaces machine state; a
    /// program is poked into a running boot).
    #[arg(value_name = "FILE", long, conflicts_with = "load_state")]
    snapshot: Option<String>,

    /// Resume from a state file saved with --dump-state.
    ///
    /// Load a previously-saved --dump-state file, restoring this machine's
    /// full live state outright instead of booting the ROM. Requires the
    /// same ROM (and --tape/--disk, if the saved state had one attached)
    /// to already be given -- a save state, like --snapshot, never embeds
    /// ROM/tape/disk contents themselves. Mutually exclusive with
    /// --snapshot and a standalone program, same reasoning as --snapshot's
    /// own conflicts.
    #[arg(value_name = "FILE", long)]
    load_state: Option<String>,

    /// Load a tape file, playing it back in real time. Format is picked by
    /// file extension: `.tap`, `.tzx`, `.cdt`, `.pzx`, `.csw`, `.voc`, `.wav`, or
    /// `.t64`. ZX Spectrum models support all six non-C64 extensions; CPC
    /// models support `.cdt`/`.tzx`/`.voc` cassette images; C64 supports its
    /// own, differently-shaped `.tap` (a real bit-level pulse capture, an
    /// unrelated format despite the shared extension) plus `.t64` -- a
    /// directory container invented by an emulator, never a real bitstream,
    /// so it's poked directly into memory like a `.prg` instead of played
    /// back over real time. Mutually exclusive with --snapshot (a snapshot
    /// replaces machine state instantly; a tape plays back over real time
    /// -- different enough semantics to not overload one flag).
    #[arg(value_name = "FILE", long, conflicts_with = "snapshot")]
    tape: Option<String>,

    /// Tape speed multiplier (default 1, real time).
    ///
    /// Tape turbo speed multiplier (defaults to 1, real time, if given
    /// neither here nor as `tape_speed` in --game-config). Plays back the
    /// exact same real pulse protocol, just faster -- not a different
    /// loading mechanism. Only meaningful when a tape is loaded, via
    /// --tape or --game-config's `media`.
    #[arg(value_name = "N", long)]
    tape_speed: Option<u32>,

    /// Load a floppy disk image into the first drive.
    ///
    /// Load a `.dsk`/`.edsk` floppy image into a Spectrum +2A/+3, CPC664,
    /// CPC6128, or CPC6128Plus drive (standard and Extended DSK are
    /// detected by content, not extension), or a `.d64`/`.d71`/`.d81` disk
    /// image for `--machine c64` (1541/1571/1581 respectively) --
    /// serviced entirely by `c64::C64`'s own IEC-level fast loader (a real
    /// KERNAL LOAD request answered directly from the image's own logical
    /// contents, no simulated 1541/1571/1581/IEC-bus bit-banging at all --
    /// see `TODO.md`'s "drives and baseline media" section). Independent
    /// of snapshot/tape state. Atari 800 accepts a read-only `.atr` on D1:
    /// through the Machine's PIA/POKEY SIO lines, without a ROM loader trap.
    #[arg(value_name = "FILE", long)]
    disk: Option<String>,

    /// Load a floppy disk image into drive B.
    ///
    /// A disk for the second drive, drive B (the external drive of a CPC664/6128 or Spectrum +3; the machine refuses it when it has no second
    /// drive). Same formats as `--disk`. Guest writes to it are handled like `--disk`'s: discarded with a warning unless
    /// `--disk-b-save` or `--disk-writeback` (which applies to both drives, each to its own file) is given.
    #[arg(long, value_name = "FILE")]
    disk_b: Option<String>,

    /// Where to write drive B's disk image, with the guest's writes, when the session ends.
    #[arg(
        long,
        value_name = "FILE",
        requires = "disk_b",
        conflicts_with = "disk_writeback"
    )]
    disk_b_save: Option<String>,

    /// Plug in a cartridge image.
    ///
    /// Plug a cartridge into the expansion port: a `.crt` image for
    /// `--machine c64` (normal 8K/16K and Ultimax, Simons' BASIC, Ocean,
    /// Fun Play, Super Games, Epyx Fastload, System 3, Dinamic, Zaxxon,
    /// Magic Desk and EasyFlash -- anything else is a clear error), or a
    /// `.cpr` for the CPC Plus adapter, or a VIC-20 generic ROM
    /// (.20/.40/.60/.a0/.b0, or load-address-prefixed .prg/.bin/.rom).
    /// The selected Machine validates the format. The machine resets so the cartridge
    /// starts, as when switching a real one on.
    #[arg(value_name = "FILE", long)]
    cartridge: Option<String>,

    /// Write the EasyFlash cartridge, with its flash changes, to this `.crt` file at exit.
    ///
    /// Write the cartridge, with everything the emulated machine programmed
    /// into its flash, to this `.crt` path when the session ends (EasyFlash
    /// only). The original `--cartridge` file is left untouched; without this
    /// flag programmed flash is discarded, with a warning.
    #[arg(long, value_name = "FILE", requires = "cartridge")]
    cartridge_save: Option<String>,

    /// Write the printer's output to this file at exit.
    ///
    /// Write what a Commodore prints to its serial-bus printer (device 4/5, needs
    /// `--printer`) to this text file when the session ends, PETSCII converted
    /// to ASCII.
    #[arg(long, value_name = "FILE")]
    printer_out: Option<String>,

    /// Write the disk, with the guest's changes, to this file at exit.
    ///
    /// Write the disk image, with everything the emulated machine wrote to
    /// it, to this path when the session ends. The original `--disk` file
    /// is left untouched. Only written if the guest actually modified the
    /// disk.
    #[arg(
        long,
        value_name = "FILE",
        requires = "disk",
        conflicts_with = "disk_writeback"
    )]
    disk_save: Option<String>,

    /// Write the hard disk behind ACSI target N (the `--acsiN` image), with everything the guest wrote to it, to FILE when the
    /// session ends: `--acsi-save 0=hd-copy.img`, repeatable. Only written if the guest modified the disk.
    #[arg(long, value_name = "N=FILE")]
    acsi_save: Vec<String>,

    /// Write disk changes back over the `--disk` file at exit.
    ///
    /// Write the modified disk image back over the `--disk` file itself
    /// when the session ends (atomically: temp file + rename). Without
    /// this or `--disk-save`, guest disk writes are discarded, with a
    /// warning if any happened.
    #[arg(long)]
    disk_writeback: bool,

    /// Write what the program saves to cassette to this file at exit.
    ///
    /// Record everything the program writes to the cassette output (a real
    /// `SAVE`) and write it to this file when the session ends. The format
    /// follows the extension: `.cdt`/`.tzx` (pulse blocks) or `.voc` (8-bit
    /// PCM at 44.1 kHz) for the CPC, `.tap` for the C64, `.p`/`.81`/`.p81`
    /// (the file a ZX81 `SAVE` made, read back from the pulses) for the ZX81.
    /// A run that never wrote to the cassette reports so and writes nothing.
    #[arg(long, value_name = "FILE")]
    tape_save: Option<String>,

    /// Print progress on stderr while a URL is downloaded or a zip is unpacked.
    ///
    /// Print progress on stderr while a URL is downloaded or a zip is
    /// unpacked (any input: ROMs, disks, tapes, snapshots, configs). These
    /// happen before the window opens, so a toast could not show them; later
    /// downloads (an `.m3u` disk swap) also show a toast.
    #[arg(long)]
    progress: bool,

    #[cfg(feature = "debug")]
    /// Show a semi-transparent GUI debug overlay. Optional colon-delimited
    /// panel list: `cpu` (registers/HALT -- 6502 view includes A, P flags,
    /// PC, S, X, Y), `mem`/`memory` (hex dump + paging/bank summary),
    /// `disk` (FDC phase + motor), `tape` (motor + EAR-bit waveform bar),
    /// or `all` for every panel. A bare `--show-overlay` (no value) shows
    /// `cpu` only. Unrecognized/unsupported panels on a given machine
    /// (e.g. `disk`/`tape` on ZX81/C64) render as `n/a`, not an error. A
    /// CLI flag rather than a runtime toggle because every window key
    /// drives the emulated keyboard.
    #[arg(
        long = "show-overlay",
        alias = "debug-info",
        conflicts_with = "headless",
        num_args = 0..=1,
        default_missing_value = "cpu",
        value_name = "PANELS"
    )]
    show_overlay: Option<String>,

    /// Render just the active picture (256x192), without the border real
    /// hardware shows around it. Border is on by default, in the machine's
    /// current border color (fixed white on ZX81; ULA-controlled via
    /// `OUT (0xFE)` on ZX Spectrum) -- applies to both GUI and
    /// `--headless --dump-screen`, since both go through `render_frame`.
    #[arg(long)]
    no_border: bool,

    /// Open the window already fullscreen (borderless, at the current
    /// monitor's own resolution). F11 toggles fullscreen live either way.
    #[arg(long, conflicts_with = "headless")]
    fullscreen: bool,

    /// Disable display VSync for the GUI window. If `--max-fps` is not
    /// given, this automatically applies a 60 FPS limiter preset.
    #[arg(long, conflicts_with = "headless")]
    no_vsync: bool,

    /// How frames reach the screen (wgpu front end): `auto`, `fifo`, `mailbox` or `immediate`.
    ///
    /// `auto` (mailbox / triple buffering, else fifo; immediate with
    /// `--no-vsync`), `fifo` (classic vsync), `mailbox`, `immediate` (no vsync; with a variable-refresh screen every
    /// emulated frame is shown the moment it is ready). A mode the driver lacks falls back; the one used is printed.
    #[arg(long, value_enum, value_name = "MODE", conflicts_with = "headless")]
    present_mode: Option<gui::present::PresentChoice>,

    /// Cap GUI render/update rate to this FPS value (e.g. 60 or 120).
    /// When omitted, `--no-vsync` defaults this to 60 FPS.
    #[arg(value_name = "N", long, conflicts_with = "headless", value_parser = clap::value_parser!(u32).range(1..))]
    max_fps: Option<u32>,

    /// CRT-style post-processing shader applied to the emulated picture.
    ///
    /// `crt` (curvature+scanlines+phosphor mask), `crt-geom` (geometry-
    /// accurate curvature, beam scanlines, and aperture mask), `zfast-crt`
    /// (fast luminance-aware scanlines and mask), `crt-potato` (lightweight
    /// phosphor mask), `scanlines` (scanlines only, no curvature),
    /// `sharp-bilinear` (smooth upscale, no CRT artifacts), `crt-easymode`,
    /// `crt-lottes`, `crt-caligari`, `crt-aperture` (more CRT looks), `lcd3x`
    /// (handheld LCD grid), `bicubic`, `pixellate`, `smootheststep` and more (scalers), `lcd1x`, `zfast-lcd`, `dot` (handheld), `aa-shader-4`, `advanced-aa`, `smaa` (anti-aliasing), `crt-hyllian`, `scale2x`, `epx`, `scale3x`, `sabr`, `xbr-lv2` (pixel-art scalers), `crt-bloom` (a
    /// four-pass CRT with glow), a path to a `.toml` multi-pass preset
    /// (`[[pass]]` tables, see assets/shaders/crt-bloom.toml), or a path to a
    /// custom `.wgsl` file. Defaults to plain passthrough (today's exact
    /// nearest-neighbor look) if given neither here nor as `shader` in
    /// --config. `crt-royale` and `mame_hlsl` are not bundled (the passes
    /// would have to be ported).
    #[arg(value_name = "NAME", long, conflicts_with = "headless")]
    shader: Option<String>,

    /// Window size at start-up, WIDTHxHEIGHT (for example 1440x1080). Without it the window opens at the first of 1440x1080,
    /// 1280x960, 1024x768, 800x600 and 640x480 that fits the monitor (all 4:3; 16:9 with a bezel). The picture inside is always
    /// 4:3 unless the machine says otherwise, however large the window or the screen. Same as `window_size` in --config or a
    /// game config.
    #[arg(long, conflicts_with = "headless", value_name = "WIDTHxHEIGHT")]
    window_size: Option<String>,

    /// A frame drawn over the window's edges, like a RetroArch overlay.
    ///
    /// `off` (default), `default` (a television frame) or the
    /// path of a PNG whose screen area is transparent. Makes the window 16:9; the picture stays 4:3 inside it, also in
    /// fullscreen. Same as `bezel` in --config or a game config.
    #[arg(value_name = "NAME", long, conflicts_with = "headless")]
    bezel: Option<String>,

    /// Overall strength of active --shader's effect (curvature/mask/bloom
    /// where supported). 0.0-1.0, defaults to 0.6 if given neither here nor
    /// as `shader_intensity` in --config.
    #[arg(long, value_name = "0.0-1.0", conflicts_with = "headless")]
    shader_intensity: Option<f32>,

    /// Scanline darkness, shared by CRT shaders that support scanlines.
    /// 0.0-1.0, defaults to 0.3 if given neither here nor as
    /// `scanline_intensity` in --config.
    #[arg(long, value_name = "0.0-1.0", conflicts_with = "headless")]
    scanline_intensity: Option<f32>,

    /// Run the machine this many frames ahead on a copy and show that copy's frame (input latency).
    ///
    /// Speculatively steps a cloned copy of the machine this many extra
    /// frames ahead each tick, using whatever input is currently held, and
    /// displays *that* clone's frame instead of the real machine's own --
    /// the standard "run-ahead" input-latency trick (see RetroArch/
    /// Spectral). The real machine is never mutated by this -- only the
    /// disposable clone is stepped ahead; its audio is always discarded
    /// (never reaches the sound card), matching RetroArch's own run-ahead
    /// audio handling. `0` (default) disables this entirely, at zero extra
    /// cost -- no clone is ever made. GUI-only: there's no "displayed
    /// frame" to speed up in `--headless`, so the two flags conflict
    /// rather than one silently no-op'ing the other.
    #[arg(
        long,
        value_name = "FRAMES",
        default_value_t = 0,
        conflicts_with = "headless"
    )]
    run_ahead: u32,

    /// Keep this many seconds of the machine's recent past, for the `rewind` hotkey.
    ///
    /// The hotkey (Shift+Scroll Lock, held) runs the machine
    /// backwards. `0` (default) keeps nothing and costs nothing. It saves a machine state ten times a second, so it uses
    /// memory (a few MB a second on the larger machines; capped at 512 MB). GUI-only.
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = 0,
        conflicts_with = "headless"
    )]
    rewind: u32,

    /// The file format of a recording made in the window: `avi` (default) or `mp4`.
    ///
    /// The record hotkey makes it. `mp4` needs `ffmpeg` on PATH and is smaller.
    #[arg(long, value_enum, default_value_t, conflicts_with = "headless")]
    record_format: RecordFormat,
}

#[derive(Debug, Clone)]
struct AdapterRuntime {
    debugger_list: Vec<debuggers::LaunchSelection>,
}

#[cfg(feature = "debug")]
fn parse_adapter_value(raw: &str) -> adapter_api::DebugValue {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("true") {
        return adapter_api::DebugValue::Bool(true);
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return adapter_api::DebugValue::Bool(false);
    }
    if let Ok(value) = trimmed.parse::<i64>() {
        return if value < 0 {
            adapter_api::DebugValue::I64(value)
        } else {
            adapter_api::DebugValue::U64(value as u64)
        };
    }
    adapter_api::DebugValue::Text(trimmed.to_string())
}

#[cfg(feature = "debug")]
fn debugger_selection_index(
    selections: &mut Vec<debuggers::LaunchSelection>,
    selector: &str,
) -> usize {
    if let Some(index) = selections.iter().position(|item| item.selector == selector) {
        index
    } else {
        selections.push(debuggers::LaunchSelection {
            selector: selector.to_string(),
            options: Vec::new(),
        });
        selections.len() - 1
    }
}

#[cfg(feature = "debug")]
fn push_debugger_option(
    selection: &mut debuggers::LaunchSelection,
    selector: &str,
    bare_position: &mut usize,
    token: &str,
) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Ok(());
    }

    let (key, value) = if let Some((key, value)) = token.split_once('=') {
        let key = key.trim();
        if key.is_empty() {
            return Err(format!("empty option key in --debugger token {token:?}"));
        }
        (key.to_string(), parse_adapter_value(value.trim()))
    } else {
        // Bare (KEY=VALUE-less) shorthand tokens are positional, counted
        // only among themselves (an explicit KEY=VALUE token elsewhere in
        // the same selector doesn't consume a slot): `debug-log` has two
        // (output, then level -- e.g. `debug-log:./out.log:debug`),
        // everything else has exactly one. Deriving the implied key from
        // `selector` alone (ignoring position) was a real bug: every bare
        // token mapped to the SAME key ("output" for every debug-log
        // token), so `debug-log:./out.log:debug`'s second token silently
        // overwrote the first, and logs ended up in a file literally named
        // `debug` instead of `./out.log`.
        let implied_key = match (selector, *bare_position) {
            ("debug-log", 0) => "output",
            ("debug-log", 1) => "level",
            ("debug-ui", 0) => "port",
            ("debug-pipe", 0) => "name",
            _ => {
                return Err(format!(
                    "option {token:?} for --debugger {selector} must be KEY=VALUE (only the first {} positional token{} support shorthand)",
                    if selector == "debug-log" { 2 } else { 1 },
                    if selector == "debug-log" { "s" } else { "" }
                ));
            }
        };
        *bare_position += 1;
        (implied_key.to_string(), parse_adapter_value(token))
    };

    selection
        .options
        .push(adapter_api::NamedValue { key, value });
    Ok(())
}

#[cfg(feature = "debug")]
/// Splits a `--debugger` selector's option tail on `:`, except that a Windows
/// drive prefix stays attached to its path: `C:\logs\out.log:debug` is two
/// tokens (`C:\logs\out.log`, `debug`), not three (a single ASCII letter
/// followed by a token starting with `\` or `/` is a drive letter).
fn split_adapter_tokens(tail: &str) -> Vec<String> {
    let mut parts = tail.split(':').peekable();
    let mut tokens = Vec::new();
    while let Some(part) = parts.next() {
        let is_drive_letter = part.len() == 1
            && part.as_bytes()[0].is_ascii_alphabetic()
            && parts
                .peek()
                .is_some_and(|next| next.starts_with('\\') || next.starts_with('/'));
        if is_drive_letter {
            let rest = parts.next().unwrap_or_default();
            tokens.push(format!("{part}:{rest}"));
        } else {
            tokens.push(part.to_string());
        }
    }
    tokens
}

#[cfg(feature = "debug")]
fn apply_adapter_runtime(adapter_values: &[String]) -> Result<AdapterRuntime, String> {
    let mut runtime = AdapterRuntime {
        debugger_list: Vec::new(),
    };

    for raw_selector in adapter_values {
        let selector = raw_selector.trim();
        if selector.is_empty() {
            continue;
        }

        if let Some((head, tail)) = selector.split_once(':')
            && let Some(debug_selector) = debuggers::canonical_selector(head.trim())
        {
            let index = debugger_selection_index(&mut runtime.debugger_list, debug_selector);
            let mut bare_position = 0usize;
            for token in split_adapter_tokens(tail) {
                push_debugger_option(
                    &mut runtime.debugger_list[index],
                    debug_selector,
                    &mut bare_position,
                    &token,
                )?;
            }
            continue;
        }

        if let Some((kind, value)) = selector.split_once('=') {
            let kind = kind.trim();
            let value = value.trim();
            if value.is_empty() {
                return Err(format!("--debugger has empty value in {selector:?}"));
            }
            if kind.eq_ignore_ascii_case("machine") {
                return Err(format!(
                    "--debugger {selector:?}: the machines are built into this program and are not loaded from files"
                ));
            }
            if debuggers::canonical_selector(kind).is_some() {
                return Err(format!(
                    "--debugger {selector:?}: the debuggers are built into retroclawd and are not loaded from files; use {kind}:KEY=VALUE for options"
                ));
            }
            return Err(format!(
                "unsupported --debugger selector {:?}; expected machine=..., debug-ui[:...], debug-log[:...], debug-gdb[:...], debug-pipe[:...], or debugger[:...]",
                kind
            ));
        }

        if let Some(debug_selector) = debuggers::canonical_selector(selector) {
            debugger_selection_index(&mut runtime.debugger_list, debug_selector);
            continue;
        }

        return Err(format!(
            "unsupported --debugger selector {selector:?}; the machines are built into this program, the selectors are debug-ui[:...], debug-log[:...], debug-gdb[:...], debug-pipe[:...] or debugger[:...]"
        ));
    }

    Ok(runtime)
}

/// Without the `debug` feature there are no `--debugger` selectors (the option does not exist).
#[cfg(not(feature = "debug"))]
fn apply_adapter_runtime(_adapter_values: &[String]) -> Result<AdapterRuntime, String> {
    Ok(AdapterRuntime {
        debugger_list: Vec::new(),
    })
}

fn region_name(region: Region) -> &'static str {
    match region {
        Region::Pal => "pal",
        Region::Ntsc => "ntsc",
        Region::Japan => "japan",
    }
}

fn build_machine_from_rom_blobs(
    machine_id: &str,
    region: Region,
    roms: Vec<BinaryBlob>,
    options: Vec<adapter_api::NamedValue>,
) -> Result<adapter_bridge::HostedMachine, String> {
    adapter_bridge::create_hosted_machine(MachineCreateRequest {
        machine_id: machine_id.to_string(),
        region: Some(region_name(region).to_string()),
        roms,
        options,
    })
}

/// Everything needed to build and load a machine, after merging
/// `CommonArgs` with an optional `--game-config` file: any flag given
/// directly on the command line overrides the same setting from the
/// toml, rather than conflicting with it. Kept pure (no file IO, no clap)
/// so the merge logic is unit-testable on its own. ROM paths are no
/// longer resolved here -- they're adapter-declared `File`/`FileSet`
/// options now, resolved by `resolve_machine_options` alongside every
/// other machine-specific option.
struct Resolved {
    machine_id: String,
    region: RegionArg,
    /// Path to a snapshot/tape/disk file named by --game-config's `media`.
    /// `None` if an explicit --snapshot/--tape/--disk flag was given
    /// instead -- those three flags fully replace `media` rather than
    /// merging with it, since they collapse to the same one setting.
    media: Option<String>,
    tape_speed: u32,
}

fn resolve(args: &CommonArgs, config: &GameConfig) -> Result<Resolved, String> {
    let machine_id = match args.machine.clone() {
        Some(machine_id) => app_config::canonical_machine_id(&machine_id),
        None => match &config.machine {
            Some(name) => app_config::canonical_machine_id(name),
            None => {
                return Err(program::named(
                    "no machine given; pass it as the first argument (e.g. `{prog} cpc6128 \
                     --rom cpc6128.rom`) or set `machine` in --game-config",
                ));
            }
        },
    };

    let region = match args.region {
        Some(region) => region,
        None => match &config.region {
            Some(name) => RegionArg::from_str(name, true).map_err(|_| {
                format!("--game-config's `region` value {name:?} is not a valid --region")
            })?,
            None => RegionArg::Pal,
        },
    };

    let media = if args.snapshot.is_some() || args.tape.is_some() || args.disk.is_some() {
        None
    } else {
        config.media.clone()
    };

    let tape_speed = args.tape_speed.or(config.tape_speed).unwrap_or(1);

    Ok(Resolved {
        machine_id,
        region,
        media,
        tape_speed,
    })
}

/// GX4000 real hardware fact: its cartridge doubles as both "the ROM" and
/// "the media". A `.cpr` file supplied only via `media` (not a declared
/// `rom` option value) is still the intended cartridge image -- promotes
/// it into `rom_paths` under the `rom` key the same way an explicit
/// `--rom something.cpr` would have, so `retroclawd gx4000 --game-config
/// game.toml` boots correctly when `game.toml` only sets `media =
/// "game.cpr"`.
fn promote_gx4000_cpr_media(
    machine_id: &str,
    resolved: &mut Resolved,
    rom_paths: &mut Vec<(String, PathBuf)>,
) {
    if !machine_id.eq_ignore_ascii_case("amstrad-gx4000") {
        return;
    }
    if rom_paths.iter().any(|(key, _)| key == "rom") {
        return;
    }
    let is_cpr = resolved.media.as_deref().is_some_and(|path| {
        Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("cpr"))
    });
    if is_cpr {
        let path = resolved.media.take().expect("checked Some above");
        rom_paths.push(("rom".to_string(), PathBuf::from(path)));
    }
}

/// What the media really is -- the file inside a `.zip`, the file a URL names.
fn media_extension(path: &str) -> String {
    inputs::extension(path)
}

/// The file `--run` should type for a CPC disk: read from the disk's own catalogue (`gui::autorun::cpc_run_file` picks). `None` when
/// the disk cannot be read or has no files, which leaves the fixed `RUN"DISC"`.
fn cpc_disk_run_file(source: &str) -> Option<String> {
    let loaded = inputs::load(source).ok()?;
    let disk = dsk::parse(&loaded.bytes).ok()?;
    let catalogue = dsk::cpm::Cpm::open(disk).ok()?.files().ok()?;
    let names: Vec<String> = catalogue
        .into_iter()
        .filter(|f| f.user == 0)
        .map(|f| f.name)
        .collect();
    gui::autorun::cpc_run_file(&names)
}

/// `resolved_options` gating on whether the "run" key is present at all
/// (rather than a hardcoded machine-id list) is what makes this
/// automatically CPC/C64-only: only profiles that actually declare a
/// `run` option (`cpc_adapter::cpc_options`,
/// `c64_adapter::machine_profile`) make `--run` exist as a
/// parseable flag at all -- clap itself rejects it with its own
/// "unexpected argument" error for any other machine before this
/// function ever runs.
fn resolve_auto_run_profile(
    args: &CommonArgs,
    resolved: &Resolved,
    resolved_options: &HashMap<String, DebugValue>,
) -> Result<Option<gui::AutoRunProfile>, String> {
    if !matches!(resolved_options.get("run"), Some(DebugValue::Bool(true))) {
        return Ok(None);
    }

    if [
        args.program.is_some(),
        args.tape.is_some(),
        args.disk.is_some(),
    ]
    .iter()
    .filter(|given| **given)
    .count()
        > 1
    {
        return Err(
            "--run with more than one of --program/--tape/--disk is ambiguous; pass only one"
                .to_string(),
        );
    }

    let media_path = args
        .program
        .as_deref()
        .or(args.tape.as_deref())
        .or(args.disk.as_deref())
        .or(resolved.media.as_deref())
        .ok_or_else(|| {
            "--run needs attached media: a .prg/.t64 program, a CPC .cdt/.tzx tape, a CPC \
             .dsk/.edsk disk, or a C64 .d64/.d71/.d81 disk or .tap tape"
                .to_string()
        })?;

    let extension = media_extension(media_path);
    if matches!(
        resolved.machine_id.as_str(),
        "commodore-vic20" | "commodore-pet" | "commodore-cbm-8032"
    ) {
        return match extension.as_str() {
            "prg" => Ok(Some(gui::AutoRunProfile::Vic20Run)),
            ext if is_p00_extension(ext) => Ok(Some(gui::AutoRunProfile::Vic20Run)),
            _ => Err(format!(
                "--run on this machine starts a .prg/.p00 program; {media_path} (.{extension}) needs a typed LOAD (a VIC-20 disk also needs --true-drive)"
            )),
        };
    }
    if resolved.machine_id == "commodore-c128" {
        // The C128 boots into C128 mode (BASIC 7) or, with `mode = c64`, the
        // C64's; the startup command differs and a disk needs a true drive.
        let c64_mode = matches!(resolved_options.get("mode"),
            Some(DebugValue::Text(mode)) if mode == "c64");
        return match extension.as_str() {
            "d64" | "d71" | "d81" | "g64" | "nib" | "x64" if c64_mode => {
                Ok(Some(gui::AutoRunProfile::C128C64Disk))
            }
            "d64" | "d71" | "d81" | "g64" | "nib" | "x64" => {
                Ok(Some(gui::AutoRunProfile::C128Disk))
            }
            "prg" if c64_mode => Ok(Some(gui::AutoRunProfile::C64Run)),
            "prg" => Ok(Some(gui::AutoRunProfile::C128Run)),
            ext if is_p00_extension(ext) && c64_mode => Ok(Some(gui::AutoRunProfile::C64Run)),
            ext if is_p00_extension(ext) => Ok(Some(gui::AutoRunProfile::C128Run)),
            _ => Err(format!(
                "--run does not know the startup command for {media_path} (.{extension}) on the \
                 c128; expected a .prg/.p00 program or a .d64/.d71/.d81 disk (with --true-drive)"
            )),
        };
    }
    match extension.as_str() {
        "cdt" | "tzx" => Ok(Some(gui::AutoRunProfile::CpcTape)),
        "dsk" | "edsk" => Ok(Some(gui::AutoRunProfile::CpcDisk)),
        // Same auto-type sequence (`LOAD"*",8,1` then `RUN`) regardless of
        // which real CBM DOS disk geometry is attached -- the fast-loader
        // trap's own `AttachedDisk` abstraction already made the format
        // irrelevant past "a disk is attached", see `c64::bus`'s own
        // doc comment.
        "d64" | "d71" | "d81" | "g64" | "nib" | "x64" => Ok(Some(gui::AutoRunProfile::C64Load)),
        "prg" | "t64" => Ok(Some(gui::AutoRunProfile::C64Run)),
        ext if is_p00_extension(ext) => Ok(Some(gui::AutoRunProfile::C64Run)),
        // Instant when the fast tape trap is on (the default): a bare LOAD takes
        // the first program, RUN follows.
        "tap" => Ok(Some(gui::AutoRunProfile::C64Tape)),
        _ => Err(format!(
            "--run does not know the startup command for {media_path} (.{}); expected \
             .cdt/.tzx/.dsk/.edsk (CPC) or .prg/.p00/.t64/.d64/.d71/.d81 (C64)",
            extension
        )),
    }
}

/// Builds a `clap::Arg` for one adapter-declared machine option. No
/// `.required()`/`.default_value()` at the clap level for any kind --
/// "was this explicitly given on the CLI" must stay distinguishable from
/// "fall through to --game-config/retroclawd.toml/the adapter's own
/// default", which a clap-applied default would erase. `required`-ness
/// and defaulting are both enforced afterward, in `resolve_one_machine_option`.
fn machine_option_arg(info: &MachineOptionInfo) -> clap::Arg {
    let mut arg = clap::Arg::new(info.flag.clone())
        .long(info.flag.clone())
        .help(info.description.clone());
    if let Some(short) = info.short {
        arg = arg.short(short);
    }
    match &info.kind {
        MachineOptionKind::Bool => {
            arg = arg.action(clap::ArgAction::SetTrue);
        }
        MachineOptionKind::Int { min, max } => {
            let lo = min.unwrap_or(i64::MIN);
            let hi = max.unwrap_or(i64::MAX);
            arg = arg
                .value_parser(clap::value_parser!(i64).range(lo..=hi))
                .num_args(1);
        }
        MachineOptionKind::Text | MachineOptionKind::File => {
            arg = arg.value_parser(clap::value_parser!(String)).num_args(1);
        }
        MachineOptionKind::Enum { choices } => {
            arg = arg
                .value_parser(clap::builder::PossibleValuesParser::new(choices.clone()))
                .num_args(1);
        }
        MachineOptionKind::FileSet { .. } => {
            arg = arg
                .value_parser(clap::value_parser!(String))
                .action(clap::ArgAction::Append)
                .value_name("N=FILE")
                .num_args(1);
        }
    }
    arg
}

/// Merges every declared option of the selected machine into `cmd` as
/// real clap `Arg`s, on top of `CommonArgs`'s own fixed schema, under
/// their own `"<machine_id> options"` heading (`Command::next_help_heading`
/// -- clap's own mechanism for grouped help sections) -- what makes
/// `retroclawd cpc6128 --help` show CPC's own options in their own
/// section alongside the common ones, and what makes `retroclawd cpc6128
/// --ram-banks 3` parse at all despite `--ram-banks` never being declared
/// in this binary's own source.
/// The `--help` section that holds the options loading and saving media; it is shown with a machine's own options, not on its own.
const MEDIA_SECTION: &str = "Media";

/// The sections of `--help`, in order, with the options (by field name) each holds. A machine's own options follow them.
const HELP_SECTIONS: &[(&str, &[&str])] = &[
    (
        "Machine and settings",
        &[
            "machine",
            "region",
            "firmware",
            "game_config",
            "config",
            "load_state",
            "proxy",
        ],
    ),
    (
        MEDIA_SECTION,
        &[
            "program",
            "org",
            "snapshot",
            "tape",
            "tape_speed",
            "disk",
            "disk_b",
            "cartridge",
            "printer_out",
            "disk_save",
            "disk_b_save",
            "disk_writeback",
            "acsi_save",
            "cartridge_save",
            "tape_save",
        ],
    ),
    (
        "Window and picture",
        &[
            "fullscreen",
            "no_vsync",
            "max_fps",
            "present_mode",
            "window_size",
            "shader",
            "shader_intensity",
            "scanline_intensity",
            "bezel",
            "no_border",
            "run_ahead",
            "rewind",
            "record_format",
        ],
    ),
    (
        "Keyboard and controls",
        &["layout", "keymap", "hotkey", "list_hotkeys", "list_keys"],
    ),
    (
        "Headless and scripted runs",
        &[
            "headless",
            "frames",
            "type_text",
            "type_after",
            "type_delay",
            "at",
            "dump_screen",
            "dump_audio",
            "dump_snapshot",
            "dump_state",
            "dump_memory",
            "dump_registers",
            "dump_list",
            "max_cycles",
            "video_out",
            "video_from",
            "video_frames",
            "video_scale",
            "capture_at",
            "progress",
        ],
    ),
    (
        "Debugging",
        &[
            "debugger_list",
            "adapter",
            "symbols",
            "source_info",
            "source_base",
            "show_overlay",
        ],
    ),
    (
        "Information",
        &[
            "list_machines",
            "list_computers",
            "list_consoles",
            "list_arcades",
            "show_version",
            "list_adapters",
        ],
    ),
];

/// The options that load or save one kind of media: a machine that takes no such media does not list them (they still parse).
fn media_options(kind: &MediaKind) -> &'static [&'static str] {
    match kind {
        MediaKind::Tape => &["tape", "tape_speed", "tape_save"],
        MediaKind::Disk => &[
            "disk",
            "disk_b",
            "disk_b_save",
            "disk_save",
            "disk_writeback",
            "acsi_save",
        ],
        MediaKind::Cartridge => &["cartridge", "cartridge_save"],
        MediaKind::Snapshot => &["snapshot"],
        MediaKind::Program => &["program", "org"],
        _ => &[],
    }
}

fn has_arg(cmd: &Command, id: &str) -> bool {
    cmd.get_arguments().any(|arg| arg.get_id() == id)
}

/// Hides the options that exist for one adapter's machines only (the serial-bus printer, the EasyFlash cartridge file, the ACSI hard
/// disks), for every other machine.
fn hide_options_of_other_machines(mut cmd: Command, machine_id: &str) -> Command {
    let commodore = machine_id.starts_with("commodore-c64")
        || machine_id.starts_with("commodore-c128")
        || machine_id.starts_with("commodore-vic20");
    let atari_st = matches!(machine_id, "atari-st" | "atari-ste" | "atari-mega-st");
    for (id, applies) in [
        (
            "printer_out",
            commodore || machine_id.starts_with("amstrad-cpc") && has_arg(&cmd, "printer"),
        ),
        (
            "cartridge_save",
            machine_id.starts_with("commodore-c64") || machine_id.starts_with("commodore-vic20"),
        ),
        ("acsi_save", atari_st),
    ] {
        if !applies && has_arg(&cmd, id) {
            cmd = cmd.mut_arg(id, |arg| arg.hide(true));
        }
    }
    cmd
}

/// The media a machine's help lists. A console whose only medium is its cartridge takes the game as its own `--rom` option, and a second
/// `--cartridge` for the same file would only confuse: the cartridge option is then left out (it still parses).
fn media_kinds_for_help(profile: &MachineProfile) -> Vec<MediaKind> {
    let game_is_rom = profile.media_kinds == [MediaKind::Cartridge]
        && profile.options.iter().any(|o| o.key == "rom");
    profile
        .media_kinds
        .iter()
        .filter(|k| !(game_is_rom && **k == MediaKind::Cartridge))
        .cloned()
        .collect()
}

/// `cmd` for printing `--help` of a machine: the media options the machine takes no such media for are left out.
fn hide_media_the_machine_lacks(mut cmd: Command, media_kinds: &[MediaKind]) -> Command {
    for kind in [
        MediaKind::Tape,
        MediaKind::Disk,
        MediaKind::Cartridge,
        MediaKind::Snapshot,
        MediaKind::Program,
    ] {
        if !media_kinds.contains(&kind) {
            for id in media_options(&kind) {
                if has_arg(&cmd, id) {
                    cmd = cmd.mut_arg(*id, |arg| arg.hide(true));
                }
            }
        }
    }
    cmd
}

/// The `Command` of [`CommonArgs`] under the running program's name, `{prog}` in its help texts filled in.
fn common_command() -> Command {
    let name = program::name();
    let mut cmd = CommonArgs::command()
        .name(name)
        .bin_name(name)
        .override_usage(format!("{name} [MACHINE] [OPTIONS]"));
    for (heading, ids) in HELP_SECTIONS {
        for id in *ids {
            // the debugger's options exist only in the debug build
            if has_arg(&cmd, id) {
                cmd = cmd.mut_arg(*id, |arg| arg.help_heading(*heading));
            }
        }
    }
    cmd.mut_args(|arg| {
        let help = arg.get_help().map(|h| program::named(&h.to_string()));
        let long = arg.get_long_help().map(|h| program::named(&h.to_string()));
        let arg = match help {
            Some(h) => arg.help(h),
            None => arg,
        };
        match long {
            Some(h) => arg.long_help(h),
            None => arg,
        }
    })
}

fn build_command(machine_id: Option<&str>, machine_options: &[MachineOptionInfo]) -> Command {
    let mut cmd = common_command()
        .next_help_heading("Information")
        .arg(
            clap::Arg::new("help")
                .short('h')
                .long("help")
                .action(clap::ArgAction::Help)
                .help("Print the help: `-h` one line an option, `--help` its first sentence too"),
        )
        .arg(
            clap::Arg::new("help-long")
                .long("help-long")
                .action(clap::ArgAction::SetTrue)
                .help("Print the full help: every option with its whole description"),
        );
    if let Some(machine_id) = machine_id
        && !machine_options.is_empty()
    {
        cmd = cmd.next_help_heading(format!("{machine_id} options"));
    }
    for info in machine_options {
        cmd = cmd.arg(machine_option_arg(info));
    }
    cmd
}

fn toml_value_to_text(value: &toml::Value, key: &str) -> Result<String, String> {
    match value {
        toml::Value::String(s) => Ok(s.clone()),
        other => Err(format!(
            "option \"{key}\" must be a string in toml, got {other:?}"
        )),
    }
}

fn toml_value_to_bool(value: &toml::Value, key: &str) -> Result<bool, String> {
    match value {
        toml::Value::Boolean(b) => Ok(*b),
        other => Err(format!(
            "option \"{key}\" must be a bool in toml, got {other:?}"
        )),
    }
}

fn toml_value_to_int(value: &toml::Value, key: &str) -> Result<i64, String> {
    match value {
        toml::Value::Integer(i) => Ok(*i),
        other => Err(format!(
            "option \"{key}\" must be an integer in toml, got {other:?}"
        )),
    }
}

/// A `FileSet` option's toml shape is a nested table, slot number (as a
/// string key, toml has no integer-keyed tables) to path:
/// `[machines.amstrad-cpc6128.rom_slot]` / `4 = "extra.rom"` -- mirrors
/// the CLI's own repeatable `--rom-slot 4=extra.rom` shorthand.
fn toml_value_to_file_set(value: &toml::Value, key: &str) -> Result<Vec<(u32, PathBuf)>, String> {
    let toml::Value::Table(table) = value else {
        return Err(format!(
            "option \"{key}\" must be a table of slot=path in toml, got {value:?}"
        ));
    };
    table
        .iter()
        .map(|(slot, path)| {
            let slot: u32 = slot
                .parse()
                .map_err(|_| format!("option \"{key}\" has invalid slot number {slot:?}"))?;
            let path = toml_value_to_text(path, key)?;
            Ok((slot, PathBuf::from(path)))
        })
        .collect()
}

fn debug_value_from_i64(value: i64) -> DebugValue {
    if value < 0 {
        DebugValue::I64(value)
    } else {
        DebugValue::U64(value as u64)
    }
}

/// One fully-resolved machine-adapter-declared option value: either a
/// scalar bound for `MachineCreateRequest::options`, or a path (or
/// numbered set of paths) bound for `MachineCreateRequest::roms` once
/// read from disk.
#[derive(Debug)]
enum ResolvedOption {
    Scalar(DebugValue),
    RomPath(PathBuf),
    RomPathSet(Vec<(u32, PathBuf)>),
}

/// Resolves one declared option's value through the documented precedence
/// chain: CLI flag > --game-config's `[options]` > retroclawd.toml's
/// `[machines.<id>]` > the adapter's own declared default.
fn resolve_one_machine_option(
    info: &MachineOptionInfo,
    matches: &clap::ArgMatches,
    game_config_options: &HashMap<String, toml::Value>,
    app_config_options: &HashMap<String, toml::Value>,
) -> Result<Option<ResolvedOption>, String> {
    match &info.kind {
        MachineOptionKind::Bool => {
            if matches
                .try_get_one::<bool>(&info.flag)
                .ok()
                .flatten()
                .copied()
                .unwrap_or(false)
            {
                return Ok(Some(ResolvedOption::Scalar(DebugValue::Bool(true))));
            }
            if let Some(value) = game_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::Scalar(DebugValue::Bool(
                    toml_value_to_bool(value, &info.key)?,
                ))));
            }
            if let Some(value) = app_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::Scalar(DebugValue::Bool(
                    toml_value_to_bool(value, &info.key)?,
                ))));
            }
            Ok(info.default.clone().map(ResolvedOption::Scalar))
        }
        MachineOptionKind::Int { .. } => {
            if let Some(value) = matches.try_get_one::<i64>(&info.flag).ok().flatten() {
                return Ok(Some(ResolvedOption::Scalar(debug_value_from_i64(*value))));
            }
            if let Some(value) = game_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::Scalar(debug_value_from_i64(
                    toml_value_to_int(value, &info.key)?,
                ))));
            }
            if let Some(value) = app_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::Scalar(debug_value_from_i64(
                    toml_value_to_int(value, &info.key)?,
                ))));
            }
            Ok(info.default.clone().map(ResolvedOption::Scalar))
        }
        MachineOptionKind::Text | MachineOptionKind::Enum { .. } => {
            // A `romm:<id>` or `.zip` value (a CD image in a zip) becomes the path of the unpacked set.
            let text = |value: String| {
                media_set::resolve(&value)
                    .map(|v| Some(ResolvedOption::Scalar(DebugValue::Text(v))))
            };
            if let Some(value) = matches.try_get_one::<String>(&info.flag).ok().flatten() {
                return text(value.clone());
            }
            if let Some(value) = game_config_options.get(&info.key) {
                return text(toml_value_to_text(value, &info.key)?);
            }
            if let Some(value) = app_config_options.get(&info.key) {
                return text(toml_value_to_text(value, &info.key)?);
            }
            Ok(info.default.clone().map(ResolvedOption::Scalar))
        }
        MachineOptionKind::File => {
            if let Some(value) = matches.try_get_one::<String>(&info.flag).ok().flatten() {
                return Ok(Some(ResolvedOption::RomPath(PathBuf::from(value))));
            }
            if let Some(value) = game_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::RomPath(PathBuf::from(
                    toml_value_to_text(value, &info.key)?,
                ))));
            }
            if let Some(value) = app_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::RomPath(PathBuf::from(
                    toml_value_to_text(value, &info.key)?,
                ))));
            }
            Ok(None)
        }
        MachineOptionKind::FileSet { .. } => {
            if let Some(values) = matches.try_get_many::<String>(&info.flag).ok().flatten() {
                let mut entries = Vec::new();
                for entry in values {
                    let (slot, path) = entry
                        .split_once('=')
                        .ok_or_else(|| format!("--{} expects N=path, got {entry:?}", info.flag))?;
                    let slot: u32 = slot
                        .parse()
                        .map_err(|_| format!("--{} slot number invalid: {slot:?}", info.flag))?;
                    entries.push((slot, PathBuf::from(path)));
                }
                return Ok(Some(ResolvedOption::RomPathSet(entries)));
            }
            if let Some(value) = game_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::RomPathSet(toml_value_to_file_set(
                    value, &info.key,
                )?)));
            }
            if let Some(value) = app_config_options.get(&info.key) {
                return Ok(Some(ResolvedOption::RomPathSet(toml_value_to_file_set(
                    value, &info.key,
                )?)));
            }
            Ok(None)
        }
    }
}

/// Host settings that may sit beside a machine's own options in a
/// `[machines.<id>]` section (typed fields of `app_config::MachineSettings`).
const HOST_SETTING_KEYS: [&str; 9] = [
    "window_size",
    "bezel",
    "shader",
    "shader_intensity",
    "scanline_intensity",
    "fullscreen",
    "vsync",
    "max_fps",
    "present_mode",
];

/// A `present_mode` value from the config file: the same words as `--present-mode`.
fn parse_present_mode(text: &str) -> Result<gui::present::PresentChoice, String> {
    <gui::present::PresentChoice as clap::ValueEnum>::from_str(text.trim(), true)
        .map_err(|_| format!("must be auto, fifo, mailbox or immediate, not {text:?}"))
}

fn validate_declared_option_keys(
    declared: &[MachineOptionInfo],
    config_options: &HashMap<String, toml::Value>,
    source: &str,
) -> Result<(), String> {
    let declared_keys: HashSet<&str> = declared.iter().map(|info| info.key.as_str()).collect();
    let mut unknown: Vec<&String> = config_options
        .keys()
        .filter(|key| !declared_keys.contains(key.as_str()))
        .collect();
    unknown.sort();
    if let Some(key) = unknown.first() {
        if key.as_str() == "options" {
            return Err(format!(
                "{source}: the nested `options` table is gone -- put the machine's options \
                 directly in the section (e.g. `rom = \"...\"`)"
            ));
        }
        let mut available: Vec<&str> = declared_keys.iter().copied().collect();
        available.extend(HOST_SETTING_KEYS);
        available.sort_unstable();
        return Err(format!(
            "unknown option \"{key}\" in {source} (available: {})",
            available.join(", ")
        ));
    }
    Ok(())
}

/// Every resolved adapter-declared option for the selected machine, split
/// by destination: `values` bind `MachineCreateRequest::options`,
/// `rom_paths` are `(blob_key, fs_path)` pairs still needing to be read
/// from disk into `MachineCreateRequest::roms`.
#[derive(Debug)]
struct ResolvedMachineOptions {
    values: HashMap<String, DebugValue>,
    rom_paths: Vec<(String, PathBuf)>,
    /// Required file options nothing named; only filled when the caller asked
    /// to defer that error (`--firmware auto` may still supply them).
    missing_files: Vec<MachineOptionInfo>,
}

fn resolve_machine_options(
    machine_id: &str,
    declared: &[MachineOptionInfo],
    matches: &clap::ArgMatches,
    game_config_options: &HashMap<String, toml::Value>,
    app_config_options: &HashMap<String, toml::Value>,
    defer_missing_files: bool,
) -> Result<ResolvedMachineOptions, String> {
    validate_declared_option_keys(
        declared,
        game_config_options,
        &format!("--game-config's [options] for machine \"{machine_id}\""),
    )?;
    validate_declared_option_keys(
        declared,
        app_config_options,
        &format!("retroclawd.toml's [machines.{machine_id}]"),
    )?;

    let mut values = HashMap::new();
    let mut rom_paths = Vec::new();
    let mut missing_files = Vec::new();
    for info in declared {
        let resolved =
            resolve_one_machine_option(info, matches, game_config_options, app_config_options)?;
        match resolved {
            Some(ResolvedOption::Scalar(value)) => {
                values.insert(info.key.clone(), value);
            }
            Some(ResolvedOption::RomPath(path)) => {
                rom_paths.push((info.key.clone(), path));
            }
            Some(ResolvedOption::RomPathSet(entries)) => {
                for (slot, path) in entries {
                    rom_paths.push((format!("{}{}", info.key, slot), path));
                }
            }
            None => {
                if info.required {
                    if defer_missing_files && info.kind == MachineOptionKind::File {
                        missing_files.push(info.clone());
                    } else {
                        return Err(missing_option_error(machine_id, info));
                    }
                }
            }
        }
    }

    Ok(ResolvedMachineOptions {
        values,
        rom_paths,
        missing_files,
    })
}

/// `--firmware`, else `[romm] firmware`, else off.
fn resolve_firmware_mode(
    flag: Option<FirmwareMode>,
    romm: &app_config::RommConfig,
) -> Result<FirmwareMode, String> {
    if let Some(mode) = flag {
        return Ok(mode);
    }
    match romm.firmware.as_deref().map(str::trim) {
        None | Some("off") => Ok(FirmwareMode::Off),
        Some("auto") => Ok(FirmwareMode::Auto),
        Some(other) => Err(format!(
            "retroclawd.toml [romm] firmware must be \"auto\" or \"off\", not \"{other}\""
        )),
    }
}

fn missing_option_error(machine_id: &str, info: &MachineOptionInfo) -> String {
    let auto = if info.kind == MachineOptionKind::File {
        ", or --firmware auto (RomM)"
    } else {
        ""
    };
    format!(
        "missing required option \"{}\" for machine \"{machine_id}\": set via \
         --{}, [machines.{machine_id}] in retroclawd.toml, or \
         --game-config's [options]{auto}",
        info.key, info.flag
    )
}

const DEFAULT_SHADER_INTENSITY: f32 = 0.6;
const DEFAULT_SCANLINE_INTENSITY: f32 = 0.3;

/// Everything the GUI needs to render the picture, after merging `Args`
/// with an optional --config file -- same "CLI beats file" shape as
/// `Resolved`/`resolve` above, just for shader/window-size settings
/// instead of which game to boot. `shader` stays `None` for the
/// passthrough default rather than defaulting to a name here, since
/// `gui::shader` already treats "no shader selected" as its own case.
pub(crate) struct AppSettings {
    /// The shader preset (see `gui::shader::resolve`) -- resolved once here in `main`, not inside the GUI, so a bad `--shader
    /// <path>` fails the same clean "print an error, exit non-zero" way a bad `--rom` path already does, before any window ever
    /// opens.
    pub(crate) preset: gui::shader::ResolvedPreset,
    /// The selected shader's name or path, `None` for the default.
    pub(crate) shader_name: Option<String>,
    pub(crate) shader_intensity: f32,
    pub(crate) scanline_intensity: f32,
    /// The window size asked for (`--window-size`, `window_size`); `None` is the first of the 4:3 ladder that fits the monitor.
    pub(crate) window_size: Option<(u32, u32)>,
    /// The bezel shown over the picture (`--bezel`, `bezel`).
    pub(crate) bezel: gui::bezel::BezelSource,
    /// `[keys]` / `[machines.<id>.keys]` resolved against the machine's key names.
    pub(crate) key_bindings: gui::keys::KeyBindings,
    /// Positional or symbolic host keyboard layout, and the machine's
    /// character map the symbolic one uses.
    pub(crate) layout: gui::keys::Layout,
    pub(crate) symbols: gui::keys::SymbolMap,
    /// How the paste hotkey types letters and how fast.
    pub(crate) paste_case: gui::paste::PasteCase,
    pub(crate) paste_delay_ms: u64,
    /// `[pads]` / `[machines.<id>.pads]` resolved against the machine's key names.
    pub(crate) pad_bindings: gui::pads::PadBindings,
    /// How media loaded from a file dialog is treated (tape speed, disk exit policy).
    pub(crate) media: emu_thread::MediaSettings,
    /// Where file dialogs start and what the machine supports.
    pub(crate) dialogs: dialogs::DialogSettings,
    /// Open the window borderless-fullscreen (`--fullscreen` or `fullscreen
    /// = true`).
    pub(crate) fullscreen: bool,
    /// Resolved hotkey table for the selected machine.
    pub(crate) hotkeys: gui::hotkeys::Hotkeys,
    /// Display VSync off (`--no-vsync` or `vsync = false`).
    pub(crate) no_vsync: bool,
    /// The machine has a mouse plugged in, so a click in the window captures the host's ([`uses_mouse`]).
    #[cfg_attr(not(feature = "frontend-wgpu"), allow(dead_code))]
    pub(crate) mouse_capture: bool,
    /// `--run` on a CPC disk: the file its catalogue says to run (`RUN"NAME`), when it has one.
    pub(crate) auto_run_file: Option<String>,
    /// `--present-mode`.
    #[cfg_attr(not(feature = "frontend-wgpu"), allow(dead_code))]
    pub(crate) present_mode: gui::present::PresentChoice,
    /// Render/update rate cap (`--max-fps`, else `max_fps`, else a 60 FPS
    /// preset when VSync is off).
    pub(crate) max_fps: Option<u32>,
}

/// Whether the machine has a mouse (or a paddle or light pen, moved by one) plugged in: built in on the Atari ST, the Amiga and the X68000, an option
/// elsewhere.
fn uses_mouse(machine_id: &str, options: &HashMap<String, DebugValue>) -> bool {
    let built_in = ["atari-st", "atari-mega-st", "amiga-", "sharp-"]
        .iter()
        .any(|prefix| machine_id.starts_with(prefix));
    built_in
        || matches!(options.get("amx_mouse"), Some(DebugValue::Bool(true)))
        || matches!(options.get("mouse"), Some(DebugValue::Text(v)) if matches!(v.as_str(), "magnum" | "trojan" | "symbiface"))
        || ["mouse", "port1", "port2"].iter().any(|key| {
            matches!(options.get(*key), Some(DebugValue::Text(v))
                if v == "mouse" || v == "lightpen" || v.starts_with("1351") || v.starts_with("paddle"))
        })
}

/// The config file to read: `--config`'s, else `./retroclawd.toml`, else the one in the user's config folder
/// (`app_config::user_config_dir`); `None` when there is none.
fn config_file(explicit: Option<&PathBuf>) -> Option<PathBuf> {
    explicit.cloned().or_else(|| {
        let user = app_config::user_config_dir(|name| std::env::var_os(name), std::env::consts::OS);
        std::iter::once(PathBuf::from("retroclawd.toml"))
            .chain(user.map(|dir| dir.join("retroclawd.toml")))
            .find(|path| path.exists())
    })
}

/// Loads the file `config_file` picks, or an empty config.
fn load_app_config(explicit: Option<&PathBuf>) -> Result<AppConfig, String> {
    let Some(path) = config_file(explicit) else {
        return Ok(AppConfig::default());
    };
    let text =
        fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    app_config::parse(&text).map_err(|e| format!("failed to parse {}: {e}", path.display()))
}

/// Rejects an --config file that can never apply correctly.
fn validate_app_config(config: &AppConfig) -> Result<(), String> {
    if config.keymap.is_some() {
        return Err(
            "--config: [keymap] was replaced by [keys] and [machines.<id>.keys] -- move \
             `host_key = \"machine_key\"` pairs there (see README \"Key bindings\")"
                .to_string(),
        );
    }
    if !config.default.keys.is_empty() {
        return Err(
            "--config: [default.keys] is not a section -- key bindings for every machine go in \
             [keys], per-machine ones in [machines.<id>.keys]"
                .to_string(),
        );
    }
    if let Some(key) = config.default.options.keys().min() {
        return Err(format!(
            "--config: unknown key \"{key}\" in [default] -- machine options such as ROM \
             paths belong in the machine's own [machines.<id>] section"
        ));
    }
    if config.default.input != app_config::InputConfig::default() {
        return Err(
            "--config: [default.input] is not a section -- `layout` and `keymap` for every machine \
             go in [input], per-machine ones in [machines.<id>.input]"
                .to_string(),
        );
    }
    if !config.default.pads.slots.is_empty() || config.default.pads.deadzone.is_some() {
        return Err(
            "--config: [default.pads] is not a section -- gamepad bindings for every machine go \
             in [pads], per-machine ones in [machines.<id>.pads]"
                .to_string(),
        );
    }
    if !config.default.hotkeys.bindings.is_empty() || config.default.hotkeys.modifier.is_some() {
        return Err(
            "--config: [default.hotkeys] is not a section -- global hotkeys go in [hotkeys], \
             per-machine ones in [machines.<id>.hotkeys]"
                .to_string(),
        );
    }
    let sections = std::iter::once(("default".to_string(), &config.default)).chain(
        config
            .machines
            .iter()
            .map(|(name, settings)| (format!("machines.{name}"), settings)),
    );
    for (name, settings) in sections {
        if settings.max_fps == Some(0) {
            return Err(format!("--config: [{name}].max_fps must be at least 1"));
        }
        if let Some(text) = &settings.present_mode {
            parse_present_mode(text).map_err(|e| format!("--config: [{name}].present_mode {e}"))?;
        }
    }
    let sections = std::iter::once(("default".to_string(), &config.default)).chain(
        config
            .machines
            .iter()
            .map(|(name, settings)| (format!("machines.{name}"), settings)),
    );
    for (name, settings) in sections {
        if let Some(size) = &settings.window_size {
            gui::layout::parse_window_size(size)
                .map_err(|e| format!("--config: [{name}].window_size: {e}"))?;
        }
    }
    Ok(())
}

/// The directory `retroclawd.toml` was read from (relative keymap paths in it
/// are relative to this); the working directory when there is no config file.
fn config_dir(config: Option<&PathBuf>) -> PathBuf {
    config_file(config)
        .as_deref()
        .and_then(Path::parent)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Reads the keymap files: those listed in `[input] keymap` (global, then the
/// machine's; paths relative to the config file) become the lowest layers,
/// those given with `--keymap` the highest.
fn load_keymaps(
    args: &CommonArgs,
    config: &AppConfig,
    machine: &str,
) -> Result<Vec<gui::keys::LoadedKeymap>, String> {
    let base = config_dir(args.config.as_ref());
    let listed = config
        .input
        .keymap
        .iter()
        .chain(
            config
                .machines
                .get(machine)
                .and_then(|m| m.input.keymap.as_ref()),
        )
        .flat_map(|files| files.as_slice().iter())
        .map(|name| (base.join(name), false));
    let given = args.keymap.iter().map(|path| (path.clone(), true));
    let mut loaded = Vec::new();
    for (path, upper) in listed.chain(given) {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            // a bare name that is no file is a keymap that ships with the program
            Err(e) => path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|_| e.kind() == std::io::ErrorKind::NotFound)
                .and_then(builtin_keymaps::find)
                .map(str::to_string)
                .ok_or_else(|| {
                    let known: Vec<_> = builtin_keymaps::names().collect();
                    format!(
                        "failed to read keymap file {}: {e} (shipped keymaps: {})",
                        path.display(),
                        known.join(", ")
                    )
                })?,
        };
        let file = app_config::parse_keymap(&text)
            .map_err(|e| format!("failed to parse keymap file {}: {e}", path.display()))?;
        loaded.push(gui::keys::LoadedKeymap {
            label: path.display().to_string(),
            upper,
            file,
        });
    }
    Ok(loaded)
}

/// Gives a machine that declares a `country` option the country of the last keymap that names one, unless the option
/// was given; whether it did. Not under NTSC: the national system ROMs are PAL builds.
fn apply_keymap_country(
    declared: &[MachineOptionInfo],
    keymaps: &[gui::keys::LoadedKeymap],
    region: RegionArg,
    values: &mut HashMap<String, DebugValue>,
) -> bool {
    let Some(option) = declared.iter().find(|o| o.key == "country") else {
        return false;
    };
    if values.contains_key("country") {
        return false;
    }
    let Some(country) = keymaps.iter().rev().find_map(|k| k.file.country.clone()) else {
        return false;
    };
    // a country this machine was not made for keeps the usual one
    if matches!(&option.kind, MachineOptionKind::Enum { choices } if !choices.contains(&country)) {
        return false;
    }
    if matches!(region, RegionArg::Ntsc) {
        eprintln!(
            "keymap country \"{country}\" is not used with --region ntsc (give --country to use it)"
        );
        return false;
    }
    values.insert("country".to_string(), DebugValue::Text(country));
    true
}

/// `--layout`, else the machine's `[machines.<id>.input] layout`, else
/// `[input] layout`, else the last keymap file that names one, else
/// positional.
fn effective_layout(
    args: &CommonArgs,
    config: &AppConfig,
    machine: &str,
    files: &[gui::keys::LoadedKeymap],
) -> Result<gui::keys::Layout, String> {
    let chosen = args
        .layout
        .as_deref()
        .map(|text| (text, "--layout".to_string()))
        .or_else(|| {
            config
                .machines
                .get(machine)
                .and_then(|m| m.input.layout.as_deref())
                .map(|text| (text, format!("[machines.{machine}.input] layout")))
        })
        .or_else(|| {
            config
                .input
                .layout
                .as_deref()
                .map(|text| (text, "[input] layout".to_string()))
        })
        .or_else(|| {
            files.iter().rev().find_map(|f| {
                f.file
                    .layout
                    .as_deref()
                    .map(|t| (t, format!("layout in {}", f.label)))
            })
        });
    match chosen {
        None => Ok(gui::keys::Layout::Positional),
        Some((text, source)) => {
            gui::keys::Layout::parse(text).map_err(|e| format!("{source}: {e}"))
        }
    }
}

/// `paste_case` / `paste_delay_ms` from `[machines.<id>.input]`, else `[input]`,
/// else what the machine asks for (`typing_ms`), else the defaults.
fn resolve_paste_settings(
    config: &AppConfig,
    machine: &str,
    typing_ms: Option<u32>,
) -> Result<(gui::paste::PasteCase, u64), String> {
    let machine_input = config.machines.get(machine).map(|m| &m.input);
    let case = machine_input
        .and_then(|i| i.paste_case.as_deref())
        .map(|t| (t, format!("[machines.{machine}.input] paste_case")))
        .or_else(|| {
            config
                .input
                .paste_case
                .as_deref()
                .map(|t| (t, "[input] paste_case".to_string()))
        });
    let case = match case {
        None => gui::paste::PasteCase::default(),
        Some((text, source)) => {
            gui::paste::PasteCase::parse(text).map_err(|e| format!("{source}: {e}"))?
        }
    };
    let delay = machine_input
        .and_then(|i| i.paste_delay_ms)
        .or(config.input.paste_delay_ms)
        .or(typing_ms.map(u64::from))
        .unwrap_or(gui::paste::DEFAULT_PASTE_DELAY_MS);
    if delay == 0 {
        return Err("paste_delay_ms must be at least 1".to_string());
    }
    Ok((case, delay))
}

fn resolve_app_settings(
    args: &CommonArgs,
    config: &AppConfig,
    machine: &str,
    key_names: &gui::keys::KeyNames,
    keymaps: &[gui::keys::LoadedKeymap],
) -> Result<AppSettings, String> {
    let machine_settings = config.machines.get(machine);

    let shader = args
        .shader
        .clone()
        .or_else(|| machine_settings.and_then(|m| m.shader.clone()))
        .or_else(|| config.default.shader.clone());
    let preset = gui::shader::resolve(shader.as_deref())?;

    let shader_intensity = args
        .shader_intensity
        .or_else(|| machine_settings.and_then(|m| m.shader_intensity))
        .or(config.default.shader_intensity)
        .unwrap_or(DEFAULT_SHADER_INTENSITY);

    let scanline_intensity = args
        .scanline_intensity
        .or_else(|| machine_settings.and_then(|m| m.scanline_intensity))
        .or(config.default.scanline_intensity)
        .unwrap_or(DEFAULT_SCANLINE_INTENSITY);

    // The window's size and the bezel: CLI > game config > machine section > [default] (the game config was folded into the
    // machine section by `overrides::apply_game_config`).
    let window_size = args
        .window_size
        .clone()
        .or_else(|| machine_settings.and_then(|m| m.window_size.clone()))
        .or_else(|| config.default.window_size.clone())
        .map(|text| {
            gui::layout::parse_window_size(&text).map_err(|e| format!("--window-size: {e}"))
        })
        .transpose()?;
    let bezel = args
        .bezel
        .clone()
        .or_else(|| machine_settings.and_then(|m| m.bezel.clone()))
        .or_else(|| config.default.bezel.clone())
        .map_or(gui::bezel::BezelSource::Off, |text| {
            gui::bezel::BezelSource::parse(&text)
        });

    // Same "CLI beats file" order as the shader settings. A bool CLI switch
    // can only force the non-default value (`--fullscreen`, `--no-vsync`);
    // turning it back off has to come from the file or the default.
    let from_file = |pick: fn(&app_config::MachineSettings) -> Option<bool>| {
        machine_settings
            .and_then(pick)
            .or_else(|| pick(&config.default))
    };
    let fullscreen = args.fullscreen || from_file(|s| s.fullscreen).unwrap_or(false);
    let no_vsync = args.no_vsync || !from_file(|s| s.vsync).unwrap_or(true);
    let max_fps = args
        .max_fps
        .or_else(|| machine_settings.and_then(|m| m.max_fps))
        .or(config.default.max_fps)
        .or_else(|| no_vsync.then_some(60));

    // Same order again: the command line, the machine's section, `[default]`, then `auto`.
    let present_mode = match args.present_mode {
        Some(choice) => choice,
        None => machine_settings
            .and_then(|m| m.present_mode.as_deref())
            .or(config.default.present_mode.as_deref())
            .map(parse_present_mode)
            .transpose()
            .map_err(|e| format!("--config: present_mode {e}"))?
            .unwrap_or_default(),
    };

    let hotkeys = gui::hotkeys::Hotkeys::resolve(config, machine)?;
    let key_bindings =
        gui::keys::KeyBindings::resolve(config, machine, key_names, &hotkeys, keymaps)?;
    let layout = effective_layout(args, config, machine, keymaps)?;
    let symbols = gui::keys::SymbolMap::from_names(&key_names.machine);
    let (paste_case, paste_delay_ms) =
        resolve_paste_settings(config, machine, key_names.typing_ms)?;
    let pad_bindings = gui::pads::PadBindings::resolve(config, machine, key_names)?;

    Ok(AppSettings {
        hotkeys,
        preset,
        shader_name: shader,
        shader_intensity,
        scanline_intensity,
        window_size,
        bezel,
        key_bindings,
        layout,
        symbols,
        paste_case,
        paste_delay_ms,
        pad_bindings,
        media: emu_thread::MediaSettings::default(),
        dialogs: dialogs::DialogSettings::default(),
        fullscreen,
        no_vsync,
        mouse_capture: false,
        auto_run_file: None,
        present_mode,
        max_fps,
    })
}

/// One line of the machine list: the id and, when it has any, the other names it answers to.
fn listing_line(id: &str) -> String {
    match app_config::names_of(id).as_slice() {
        [] => format!("- {id}\n"),
        names => format!("- {id} ({})\n", names.join(", ")),
    }
}

/// The arcade machine's lines in the machine list: a game a line, its clones after it.
fn arcade_lines() -> String {
    let mut out = String::new();
    for (parent, clones) in arcade_games::families() {
        match clones.as_slice() {
            [] => out.push_str(&format!("- {parent}\n")),
            _ => out.push_str(&format!("- {parent} ({})\n", clones.join(", "))),
        }
    }
    out
}

/// The machines by kind, one `- id` a line (the arcade machine as its games): what `--list-machines` prints and `--help` shows after the options.
/// Only the machines of `kinds`, for `--list-computers`, `--list-consoles` and `--list-arcades`.
fn render_machine_listing(profiles: &[MachineProfile], kinds: &[MachineKind]) -> String {
    let ids: Vec<&str> = profiles
        .iter()
        .map(|profile| profile.machine_id.as_str())
        .filter(|id| kinds.contains(&adapters::machine_kind(id)))
        .collect();
    if ids.is_empty() {
        return "no such machines in this program\n".to_string();
    }
    let mut out = String::from("available machines:\n");
    for (heading, machines) in adapters::group_by_kind(ids) {
        out.push_str(&format!("{heading}:\n"));
        let section: String = machines
            .into_iter()
            .map(|id| match id {
                "arcade" => arcade_lines(),
                _ => listing_line(id),
            })
            .collect();
        // `rcda` has the Neo Geo among the arcade games
        let mut lines: Vec<&str> = section.split_inclusive('\n').collect();
        lines.sort_unstable();
        out.extend(lines);
    }
    out
}

/// Sets the proxy from `--proxy`, else `[network] proxy` of the settings file.
fn choose_proxy(flag: Option<&str>, config: Option<&AppConfig>) -> Result<(), String> {
    let (text, source) = match (flag, config.and_then(|c| c.network.proxy.as_deref())) {
        (Some(text), _) => (text, "--proxy"),
        (None, Some(text)) => (text, "[network] proxy"),
        (None, None) => return Ok(()),
    };
    let proxy = file_loader::proxy::Proxy::parse(text).map_err(|e| format!("{source}: {e}"))?;
    file_loader::proxy::set(proxy);
    Ok(())
}

fn run_text_verb(args: &[OsString]) -> ExitCode {
    let mut words: Vec<String> = args
        .iter()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // the one option the text verbs take besides their own
    let mut proxy = None;
    if let Some(at) = words.iter().position(|w| w == "--proxy") {
        if at + 1 == words.len() {
            eprintln!("--proxy needs a value: system, none or an address");
            return ExitCode::FAILURE;
        }
        proxy = words.drain(at..at + 2).nth(1);
    }
    if words.first().map(String::as_str) == Some("firmware") {
        return match firmware_list::run(&words[1..], &mut std::io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    if words.iter().any(|w| w == "-h" || w == "--help") {
        println!("{}", program::named(romm::USAGE));
        return ExitCode::SUCCESS;
    }
    match load_app_config(None).and_then(|config| {
        choose_proxy(proxy.as_deref(), Some(&config))?;
        Ok(config)
    }) {
        Ok(config) => romm::configure(&config.romm),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    let _guard = inputs::CleanupGuard;
    match romm::run_verb(&words, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The program: `rcd`, `rcdd` and the variants are one-line wrappers around this.
pub fn run() -> ExitCode {
    // No arguments at all (e.g. double-clicked on Windows with no console
    // attached) is not a usage error -- just show how to use it and exit
    // cleanly instead of failing with no visible error message.
    let normalized_args = normalize_cli_args();
    if normalized_args.len() <= 1 {
        print!(
            "{}",
            render_help_with_single_dash_aliases(&mut common_command())
        );
        return ExitCode::SUCCESS;
    }

    // `rcdd ctl ...`: one command to a running `rcdd` over its control pipe. Read as typed, not normalized.
    #[cfg(feature = "debug-pipe")]
    if env::args().nth(1).as_deref() == Some("ctl") {
        return debuggers::ctl(&env::args().skip(2).collect::<Vec<_>>());
    }

    // `retroclawd romm ...` / `retroclawd cache ...`: plain text verbs, no machine.
    if matches!(
        normalized_args.get(1).and_then(|a| a.to_str()),
        Some("romm" | "cache" | "firmware")
    ) {
        return run_text_verb(&normalized_args);
    }

    // Both prescans work off raw argv, without a full clap parse: which
    // machine (if any) was selected decides which adapter-declared options
    // the real `Command` below needs merged in, and `--debugger
    // machine=<path>` may itself be what makes that machine discoverable
    // at all -- both must run before `adapter_bridge::startup_report`.
    let machine_hint = prescan_machine_arg(&normalized_args);
    #[cfg(feature = "debug")]
    let adapter_values = prescan_adapter_values(&normalized_args);
    #[cfg(not(feature = "debug"))]
    let adapter_values: Vec<String> = Vec::new();
    let adapter_runtime = match apply_adapter_runtime(&adapter_values) {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    let machine_report = adapter_bridge::startup_report();
    let hinted_options: &[MachineOptionInfo] = match (machine_hint.as_deref(), &machine_report) {
        (Some(id), Ok(report)) => report
            .profiles
            .iter()
            .find(|p| p.machine_id == id)
            .map(|profile| profile.options.as_slice())
            .unwrap_or(&[]),
        _ => &[],
    };
    // A named machine whose adapter cannot be found would otherwise surface as
    // clap rejecting that machine's options ("unexpected argument --rom").
    if let Some(id) = machine_hint.as_deref()
        && !help_requested(&normalized_args)
    {
        match &machine_report {
            Err(e) => {
                eprintln!("machine adapter discovery failed: {e}");
                return ExitCode::FAILURE;
            }
            Ok(report) if !report.profiles.iter().any(|p| p.machine_id == id) => {
                let mut ids: Vec<&str> = report
                    .profiles
                    .iter()
                    .map(|p| p.machine_id.as_str())
                    .collect();
                ids.sort();
                eprintln!(
                    "unknown machine \"{id}\"; discovered machines: {}",
                    ids.join(", ")
                );
                return ExitCode::FAILURE;
            }
            Ok(_) => {}
        }
    }
    let mut cmd = build_command(machine_hint.as_deref(), hinted_options);

    if help_requested(&normalized_args) {
        // A machine's help leaves out the media options it takes no media for (no `--tape` for the NES).
        if let (Some(id), Ok(report)) = (machine_hint.as_deref(), &machine_report)
            && let Some(profile) = report.profiles.iter().find(|p| p.machine_id == id)
        {
            cmd = hide_media_the_machine_lacks(cmd, &media_kinds_for_help(profile));
            cmd = hide_options_of_other_machines(cmd, id);
        }
        // Only the program's own line of the version summary: the machines are listed below, and `--version` gives every build.
        let summary = version::summary(machine_report.as_ref().ok());
        let mut text = summary.lines().next().unwrap_or_default().to_string();
        text.push_str("\n\n");
        let long = normalized_args.iter().any(|a| a == "--help-long");
        let profile = machine_hint.as_deref().and_then(|id| {
            machine_report
                .as_ref()
                .ok()
                .and_then(|r| r.profiles.iter().find(|p| p.machine_id == id))
        });
        if long {
            text.push_str(&render_help_with_single_dash_aliases(&mut cmd));
        } else {
            let (entries, debug_entries) = listing::split_debug_options(
                profile
                    .map(listing::machine_option_entries)
                    .unwrap_or_default(),
            );
            text.push_str(&render_compact_help(
                &cmd,
                machine_hint.as_deref(),
                &entries,
                &debug_entries,
                short_help_requested(&normalized_args),
            ));
        }
        // No specific machine was selected: list the machines (their own options differ and would collide on flag names such as `rom`
        // in one Command; `<machine> --help` shows exactly one machine's).
        if machine_hint.is_none()
            && let Ok(report) = &machine_report
        {
            text.push_str(&render_machine_listing(&report.profiles, &MachineKind::ALL));
            text.push_str(&program::named(
                "\nRun `{prog} <machine> --help` for the options and media that machine takes.\n",
            ));
        }
        print!("{text}");
        return ExitCode::SUCCESS;
    }

    // Consumes `cmd`; clap prints its own error and exits(2) on a parse
    // failure, matching `Parser::parse_from`'s prior behavior exactly.
    let matches = cmd.get_matches_from(normalized_args);
    let mut args = match CommonArgs::from_arg_matches(&matches) {
        Ok(args) => args,
        Err(e) => {
            e.exit();
        }
    };

    // Before anything is downloaded. A settings file that does not load is reported where it is read below.
    let early = load_app_config(args.config.as_ref()).ok();
    if let Err(e) = choose_proxy(args.proxy.as_deref(), early.as_ref()) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }

    // Zips unpacked while loading live in one temporary folder; this removes
    // it when `main` returns (also on a panic).
    let _unzipped_files = inputs::CleanupGuard;
    if args.progress {
        inputs::enable_stderr_progress();
    }

    // `--disk list.m3u`: attach the first disk now, keep the rest for the
    // next_disk / prev_disk hotkeys. The list and its entries may be URLs.
    let mut disk_playlist: Vec<std::path::PathBuf> = Vec::new();
    if let Some(list) = args.disk.clone().filter(|d| playlist::is_playlist(d)) {
        let parsed = inputs::load(&list)
            .and_then(|loaded| {
                String::from_utf8(loaded.bytes.clone())
                    .map_err(|e| format!("{list} is not valid UTF-8 text: {e}"))
            })
            .and_then(|text| playlist::parse_m3u(&text, &list));
        match parsed {
            Ok(entries) => {
                args.disk = Some(entries[0].to_string_lossy().into_owned());
                disk_playlist = entries;
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }

    if args.show_version {
        print!("{}", version::summary(machine_report.as_ref().ok()));
        return ExitCode::SUCCESS;
    }

    if args.list_adapters {
        let debuggers = debuggers::built_in();
        let report = machine_report.as_ref().map_err(String::as_str);
        print!(
            "{}",
            listing::adapters(report, &debuggers, listing::text_width())
        );
        return ExitCode::SUCCESS;
    }

    if args.list_hotkeys {
        let mut config = match load_app_config(args.config.as_ref()) {
            Ok(config) => config,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let machine = args.machine.as_deref().unwrap_or("");
        if let Err(e) = overrides::apply_hotkey_flags(&mut config, machine, &args.hotkey) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        return match gui::hotkeys::Hotkeys::resolve(&config, machine) {
            Ok(hotkeys) => {
                if machine.is_empty() {
                    println!("hotkeys (global):");
                } else {
                    println!("hotkeys for {machine}:");
                }
                print!("{}", hotkeys.describe());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }

    let kinds: Vec<MachineKind> = [
        (args.list_computers, MachineKind::Home),
        (args.list_consoles, MachineKind::Console),
        (args.list_arcades, MachineKind::Arcade),
    ]
    .into_iter()
    .filter(|(asked, _)| *asked || args.list_machines)
    .map(|(_, kind)| kind)
    .collect();
    if !kinds.is_empty() {
        let report = match &machine_report {
            Ok(report) => report,
            Err(e) => {
                eprintln!("failed to list the machines: {e}");
                return ExitCode::FAILURE;
            }
        };

        print!("{}", render_machine_listing(&report.profiles, &kinds));
        for warning in &report.warnings {
            eprintln!("machine adapter scan warning: {warning}");
        }
        return ExitCode::SUCCESS;
    }

    if args.game_config.is_some() && args.program.is_some() {
        // Clap's own `conflicts_with_all` on `program` can't see into a
        // merged toml value, so this one combination needs a manual check
        // -- a toml `media` and a standalone program are exactly as
        // mutually exclusive as --snapshot/--tape and a program already
        // are above.
        eprintln!("a standalone program and --game-config cannot be combined");
        return ExitCode::FAILURE;
    }

    let config = match &args.game_config {
        Some(path) => match inputs::load(&path.to_string_lossy())
            .and_then(|l| String::from_utf8(l.bytes.clone()).map_err(|e| e.to_string()))
        {
            Ok(text) => match game_config::parse(&text) {
                Ok(config) => config,
                Err(e) => {
                    eprintln!("failed to parse {}: {e}", path.display());
                    return ExitCode::FAILURE;
                }
            },
            Err(e) => {
                eprintln!("failed to read {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
        },
        None => GameConfig::default(),
    };

    let mut resolved = match resolve(&args, &config) {
        Ok(resolved) => resolved,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    let startup = match &machine_report {
        Ok(report) => report,
        Err(e) => {
            eprintln!("failed to list the machines: {e}");
            return ExitCode::FAILURE;
        }
    };
    for warning in &startup.warnings {
        tracing::warn!(target: "retroclawd.startup", "adapter scan warning: {warning}");
    }
    for adapter in &startup.adapters {
        tracing::info!(
            target: "retroclawd.startup",
            "machine adapter {}@{} [{}] -> {}",
            adapter.adapter_id,
            adapter.adapter_version,
            adapter.source,
            adapter.machine_ids.join(", ")
        );
    }

    let selected_profile = startup
        .profiles
        .iter()
        .find(|p| p.machine_id == resolved.machine_id);
    let Some(selected_profile) = selected_profile else {
        let mut ids: Vec<String> = startup
            .profiles
            .iter()
            .map(|profile| profile.machine_id.clone())
            .collect();
        ids.sort();
        eprintln!(
            "unknown machine \"{}\"; discovered machines: {}",
            resolved.machine_id,
            ids.join(", ")
        );
        return ExitCode::FAILURE;
    };
    let declared_options = selected_profile.options.clone();
    let selected_media_kinds = selected_profile.media_kinds.clone();
    let selected_key_names = gui::keys::KeyNames {
        machine: selected_profile.key_names.clone(),
        all: machine_report
            .as_ref()
            .map(|report| {
                report
                    .profiles
                    .iter()
                    .flat_map(|profile| profile.key_names.iter().cloned())
                    .collect()
            })
            .unwrap_or_default(),
        axes: selected_profile.axis_names.clone(),
        all_axes: machine_report
            .as_ref()
            .map(|report| {
                report
                    .profiles
                    .iter()
                    .flat_map(|profile| profile.axis_names.iter().cloned())
                    .collect()
            })
            .unwrap_or_default(),
        typing_ms: selected_profile.typing_ms,
    };

    // `--config` names which file to load; with no flag, a `retroclawd.toml`
    // in the current directory is loaded automatically if present (unlike
    // --game-config, which is per-session and always explicit) -- see
    // `CommonArgs::config`'s own doc comment.
    let mut app_config = match load_app_config(args.config.as_ref()) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    romm::configure(&app_config.romm);

    // `[machines.arcade.<game>]`: the game is the one found in the `--rom` zip, or the one `--rom willow` names.
    if resolved.machine_id == "arcade" {
        for section in unknown_game_sections(&app_config, &arcade_games::names()) {
            eprintln!(
                "--config: [machines.arcade.{section}] names no arcade game (see machines/arcade/games); it is ignored"
            );
        }
    }
    let game_name = (resolved.machine_id == "arcade")
        .then(|| arcade_game_name(&matches, &app_config))
        .flatten();
    let game_section = match app_config::apply_game_section(
        &mut app_config,
        &resolved.machine_id,
        game_name.as_ref().map(|(_, name)| name.as_str()),
    ) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("--config: {e}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(e) = validate_app_config(&app_config) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }

    // This run's own settings sit on top of the machine's sections: the game config's `[keys]`/`layout`, then `--hotkey`.
    overrides::apply_game_config(&mut app_config, &resolved.machine_id, &config);
    if let Err(e) =
        overrides::apply_hotkey_flags(&mut app_config, &resolved.machine_id, &args.hotkey)
    {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }

    if args.list_keys {
        let machine_id = &resolved.machine_id;
        let keymaps = match load_keymaps(&args, &app_config, machine_id) {
            Ok(files) => files,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let layout = match effective_layout(&args, &app_config, machine_id, &keymaps) {
            Ok(layout) => layout,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let listing = gui::hotkeys::Hotkeys::resolve(&app_config, machine_id)
            .and_then(|hotkeys| {
                gui::keys::KeyBindings::resolve(
                    &app_config,
                    machine_id,
                    &selected_key_names,
                    &hotkeys,
                    &keymaps,
                )
            })
            .and_then(|bindings| {
                gui::pads::PadBindings::resolve(&app_config, machine_id, &selected_key_names)
                    .map(|pads| (bindings, pads))
            });
        return match listing {
            Ok((bindings, pads)) => {
                println!(
                    "keyboard layout: {} ({})",
                    layout.name(),
                    match layout {
                        gui::keys::Layout::Positional =>
                            "a host key is the machine key at the same position",
                        gui::keys::Layout::Symbolic =>
                            "what a host key types picks the machine key",
                    }
                );
                for file in &keymaps {
                    println!(
                        "keymap file: {} ({})",
                        file.label,
                        if file.upper {
                            "--keymap"
                        } else {
                            "[input] keymap"
                        }
                    );
                }
                println!();
                println!("machine keys for {machine_id} (right side of [keys]):");
                print!(
                    "{}",
                    gui::keys::describe_names(machine_id, &selected_key_names.machine)
                );
                println!(
                    "\nhost keys (left side of [keys], optionally with ctrl+/shift+/alt+/super+):"
                );
                print!("{}", gui::keys::describe_host_keys());
                println!("\nbindings in effect:");
                print!("{}", bindings.describe());
                println!("\ngamepad buttons (left side of [pads.1], [pads.2], ...):");
                print!("{}", gui::pads::describe_buttons());
                println!("\npad bindings in effect (deadzone {}):", pads.deadzone);
                print!("{}", pads.describe());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }

    let firmware_mode = match resolve_firmware_mode(args.firmware, &app_config.romm) {
        Ok(mode) => mode,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let empty_options: HashMap<String, toml::Value> = HashMap::new();
    let app_config_options = app_config
        .machines
        .get(&resolved.machine_id)
        .map(|m| &m.options)
        .unwrap_or(&empty_options);
    let mut resolved_options = match resolve_machine_options(
        &resolved.machine_id,
        &declared_options,
        &matches,
        &config.options,
        app_config_options,
        firmware_mode == FirmwareMode::Auto,
    ) {
        Ok(resolved) => resolved,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    // `--rom willow`: the file is the one the game's own section names.
    if let Some((given, name)) = &game_name
        && given == name
        && let Some(rom) = game_section.get("rom").and_then(toml::Value::as_str)
    {
        resolved_options
            .values
            .insert("rom".to_string(), DebugValue::Text(rom.to_string()));
    }
    let machine_id_for_gx4000_check = resolved.machine_id.clone();
    promote_gx4000_cpr_media(
        &machine_id_for_gx4000_check,
        &mut resolved,
        &mut resolved_options.rom_paths,
    );

    let game_option = game_option(&resolved.machine_id, &resolved_options);

    let keymaps = match load_keymaps(&args, &app_config, &resolved.machine_id) {
        Ok(files) => files,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let country_from_keymap = apply_keymap_country(
        &declared_options,
        &keymaps,
        resolved.region,
        &mut resolved_options.values,
    );

    let mut firmware_blobs = Vec::new();
    if firmware_mode == FirmwareMode::Auto {
        let have: std::collections::HashSet<String> = resolved_options
            .rom_paths
            .iter()
            .map(|(key, _)| key.clone())
            .collect();
        let fill = |values: &HashMap<String, DebugValue>| {
            firmware::auto_fill(
                &resolved.machine_id,
                region_name(resolved.region.into()),
                &declared_options,
                values,
                &have,
            )
        };
        let mut filled = fill(&resolved_options.values);
        if filled.is_err() && country_from_keymap {
            // nobody asked for the national machine by name: the usual one will do
            let country = resolved_options.values.remove("country");
            filled = fill(&resolved_options.values);
            if let (Ok(_), Some(DebugValue::Text(country))) = (&filled, country) {
                eprintln!(
                    "firmware: no ROMs for the keymap's country ({country}), using the usual ones"
                );
            }
        }
        match filled {
            Ok(blobs) => firmware_blobs = blobs,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    // Whatever is still missing after the firmware lookup is the usual error.
    for info in &resolved_options.missing_files {
        if !firmware_blobs.iter().any(|blob| blob.key == info.key) {
            eprintln!("{}", missing_option_error(&resolved.machine_id, info));
            return ExitCode::FAILURE;
        }
    }

    let auto_run_profile =
        match resolve_auto_run_profile(&args, &resolved, &resolved_options.values) {
            Ok(profile) => profile,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };

    #[cfg(not(feature = "debug"))]
    if config.symbols.is_some() {
        eprintln!(
            "warning: `symbols` in the game config is ignored: this is rcd; use rcdd for debugging"
        );
    }
    #[cfg(feature = "debug")]
    if let Err(e) = debug_symbols::load_user_files(&overrides::symbol_files(&config, &args.symbols))
    {
        eprintln!("--symbols: {e}");
        return ExitCode::FAILURE;
    }
    #[cfg(feature = "debug")]
    if let Some(source) = &args.source_info
        && let Err(e) = debug_source::load(source)
    {
        eprintln!("--source-info: {e}");
        return ExitCode::FAILURE;
    }
    #[cfg(feature = "debug")]
    if let Some(base) = args.source_base {
        debug_source::set_base(base);
    }

    let mut app_settings = match resolve_app_settings(
        &args,
        &app_config,
        &resolved.machine_id,
        &selected_key_names,
        &keymaps,
    ) {
        Ok(settings) => settings,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    // A machine that declares `MediaKind::Program` takes a `.prg` (`.tos`, `.ttp`) as media and decides how to run it
    // (the Atari ST builds a boot floppy around it); the C64 header path stays for every machine that does not.
    let mut program_media: Option<(String, Vec<u8>)> = None;
    let program = match &args.program {
        Some(path) => match inputs::load(path) {
            Ok(loaded)
                if program_goes_to_adapter(
                    &loaded.name,
                    &selected_media_kinds,
                    &selected_profile.cpu_family,
                ) =>
            {
                program_media = Some((loaded.name.clone(), loaded.bytes.clone()));
                None
            }
            Ok(loaded) => {
                match resolve_program_load(&loaded.name, loaded.bytes.clone(), args.org) {
                    Ok((org, bytes)) => Some((
                        org,
                        bytes,
                        std::path::Path::new(&loaded.name)
                            .extension()
                            .map(|e| e.to_string_lossy().to_ascii_lowercase())
                            .unwrap_or_default(),
                    )),
                    Err(e) => {
                        eprintln!("{e}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            Err(e) => {
                eprintln!("failed to read {path}: {e}");
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };

    let mut rom_blobs = Vec::new();
    for (key, path) in &resolved_options.rom_paths {
        let bytes = match inputs::load(&path.to_string_lossy()) {
            Ok(loaded) => {
                if key == "rom" {
                    prefer_pal(
                        &declared_options,
                        args.region.is_some() || config.region.is_some(),
                        resolved.region,
                        &loaded.name,
                        &mut resolved_options.values,
                    );
                }
                loaded.bytes.clone()
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        rom_blobs.push(BinaryBlob {
            key: key.clone(),
            bytes,
        });
    }

    rom_blobs.extend(firmware_blobs);

    let mouse_capture = uses_mouse(&resolved.machine_id, &resolved_options.values);
    let machine_options: Vec<NamedValue> = resolved_options
        .values
        .into_iter()
        .map(|(key, value)| NamedValue { key, value })
        .collect();
    let mut machine = match build_machine_from_rom_blobs(
        &resolved.machine_id,
        resolved.region.into(),
        rom_blobs,
        machine_options,
    ) {
        Ok(machine) => machine,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    machine.set_border(!args.no_border);
    if let Some(names) = machine.key_names() {
        app_settings.symbols = gui::keys::SymbolMap::from_names(&names);
    }

    #[cfg(feature = "debug")]
    if !args.log_writes.is_empty() {
        let out: Result<Box<dyn std::io::Write + Send>, String> = match &args.log_writes_file {
            None => Ok(Box::new(std::io::stdout())),
            Some(path) => fs::File::create(path)
                .map(|f| Box::new(std::io::BufWriter::new(f)) as Box<dyn std::io::Write + Send>)
                .map_err(|e| format!("failed to create {path}: {e}")),
        };
        if let Err(e) = out.and_then(|out| machine.start_write_log(&args.log_writes, out)) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }

    if let Some(path) = &args.snapshot {
        let bytes = match inputs::load(path) {
            Ok(loaded) => loaded.bytes.clone(),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let extension = inputs::extension(path);
        if let Err(e) = machine.apply_snapshot(&extension, &bytes) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }

    if let Some(path) = &args.tape {
        let bytes = match inputs::load(path) {
            Ok(loaded) => loaded.bytes.clone(),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let extension = inputs::extension(path);
        if let Err(e) = machine.apply_tape(&extension, &bytes, resolved.tape_speed) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }

    match tape_save_policy(&args) {
        Ok(Some(policy)) => machine.set_tape_exit_policy(policy),
        Ok(None) => {}
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }

    if let Some(path) = &args.disk {
        let bytes = match inputs::load(path) {
            Ok(loaded) => loaded.bytes.clone(),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let extension = inputs::extension(path);
        if let Err(e) = machine.apply_disk(&extension, &bytes) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        if args.disk_writeback && !inputs::is_writable_file(path) {
            eprintln!(
                "--disk-writeback cannot rewrite {path}: it is a URL or a zip, not a plain file; \
                 use --disk-save <file> to write the modified image elsewhere"
            );
            return ExitCode::FAILURE;
        }
        machine.set_disk_exit_policy(adapter_bridge::DiskExitPolicy {
            save_to: disk_save_target(&args, path),
        });
    }

    if let Err(e) = disk_writeback_needs_a_disk(&args) {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    if let Some(path) = &args.disk_b {
        let bytes = match inputs::load(path) {
            Ok(loaded) => loaded.bytes.clone(),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let extension = inputs::extension(path);
        if let Err(e) = machine.apply_disk_in(1, &extension, &bytes) {
            eprintln!("--disk-b: {e}");
            return ExitCode::FAILURE;
        }
        if args.disk_writeback && !inputs::is_writable_file(path) {
            eprintln!(
                "--disk-writeback cannot rewrite {path}: it is a URL or a zip, not a plain file; \
                 use --disk-b-save <file> to write the modified image elsewhere"
            );
            return ExitCode::FAILURE;
        }
        machine.set_disk_exit_policy_for(
            1,
            adapter_bridge::DiskExitPolicy {
                save_to: match (&args.disk_b_save, args.disk_writeback) {
                    (Some(save), _) => Some(std::path::PathBuf::from(save)),
                    (None, true) => Some(std::path::PathBuf::from(path)),
                    (None, false) => None,
                },
            },
        );
    }

    match parse_acsi_save(&args.acsi_save) {
        Ok(saves) => {
            for (target, path) in saves {
                machine.set_acsi_save(target, path);
            }
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }

    if let Some(path) = &args.cartridge {
        let bytes = match inputs::load(path) {
            Ok(loaded) => loaded.bytes.clone(),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let extension = inputs::extension(path);
        // `.img` is the Atari ST's other cartridge extension; it is only taken here, where the flag says what it is.
        let media_extension = if extension == "img" {
            "stc"
        } else {
            extension.as_str()
        };
        if let Err(e) = machine.apply_cartridge(media_extension, &bytes) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        machine.set_cartridge_exit_policy(adapter_bridge::CartridgeExitPolicy {
            save_to: args.cartridge_save.as_ref().map(std::path::PathBuf::from),
        });
    }

    if let Some(path) = &args.printer_out {
        machine.set_printer_out(std::path::PathBuf::from(path));
    }

    if let Some(path) = &resolved.media {
        let bytes = match inputs::load(path) {
            Ok(loaded) => loaded.bytes.clone(),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let extension = inputs::extension(path);
        if let Err(e) = machine.apply_media(&extension, &bytes, resolved.tape_speed) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }

    // After --tape/--disk so save-state tape/FDC phase restores onto media
    // already attached to the machine; save states never embed media bytes.
    if let Some(path) = &args.load_state {
        let bytes = match inputs::load(path) {
            Ok(loaded) => loaded.bytes.clone(),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        if let Err(e) = machine.load_state(&bytes) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }

    if let Some((name, bytes)) = &program_media
        && let Err(e) = machine.attach_program_file(name, bytes)
    {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }

    if let Some((org, program, extension)) = program {
        if program.is_empty() {
            eprintln!(
                "{} is empty -- refusing to run",
                args.program.as_ref().unwrap()
            );
            return ExitCode::FAILURE;
        }
        if extension == "xex" {
            if let Err(e) = machine.apply_media(&extension, &program, resolved.tape_speed) {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        } else if args.program.is_some() && auto_run_profile.is_some() {
            // `--run` with a program: the machine injects it once it has booted
            // (a BASIC program) and the startup profile types `RUN`; it must not
            // be jumped to as machine code.
            if let Err(e) = machine.attach_program(u64::from(org), &program) {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        } else {
            let written = machine.load(u64::from(org), &program);
            if written != program.len() {
                // A partially loaded program is worse than none: the missing tail is
                // usually the HALT, so the CPU would run off into unmapped 0xFF bytes
                // (RST 38h) and never stop.
                eprintln!(
                    "only {written} of {} program bytes were loaded at 0x{:04X} (some fell outside RAM) -- refusing to run",
                    program.len(),
                    org
                );
                return ExitCode::FAILURE;
            }
            machine.set_pc(u64::from(org));
        }
    }
    // No program given: boot straight from the ROM's own reset vector
    // (PC = 0x0000, the Z80 power-on default) -- e.g. into ZX81/Spectrum BASIC.

    if args.headless {
        // The control pipe drives a headless machine; the other debuggers attach to the window's emulation thread.
        #[cfg(feature = "debug-pipe")]
        let pipes: Vec<_> = adapter_runtime
            .debugger_list
            .iter()
            .filter(|s| s.selector == "debug-pipe")
            .cloned()
            .collect();
        #[cfg(feature = "debug-pipe")]
        let piped = !pipes.is_empty();
        #[cfg(not(feature = "debug-pipe"))]
        let piped = false;
        #[cfg(feature = "debug")]
        if adapter_runtime
            .debugger_list
            .iter()
            .any(|s| s.selector != "debug-pipe")
        {
            // Say so rather than silently producing no log.
            eprintln!(
                "warning: --debugger debug-log/debug-ui/debug-gdb selections are ignored with --headless (they attach to the GUI emulation thread)"
            );
        }
        if piped && (args.frames.is_some() || args.max_cycles.is_some() || !args.at.is_empty()) {
            eprintln!(
                "--debugger debug-pipe runs the machine as it is told: not with --frames, --max-cycles or --at (send RUN and DO)"
            );
            return ExitCode::from(2);
        }
        let typing = match &args.type_text {
            Some(text) => {
                let router = gui::keys::KeyRouter::new(app_settings.key_bindings.clone())
                    .with_layout(app_settings.layout, app_settings.symbols.clone());
                let plan = gui::paste::plan(
                    &unescape_typed(text),
                    router.symbols(),
                    &router.plain_names(host::input::KeyCode::Enter),
                    &router.plain_names(host::input::KeyCode::ShiftLeft),
                    app_settings.paste_case,
                );
                if plan.typed == 0 {
                    eprintln!(
                        "--type: {} has no key for any of the {} characters",
                        resolved.machine_id, plan.skipped
                    );
                    return ExitCode::FAILURE;
                }
                if plan.skipped > 0 {
                    eprintln!(
                        "warning: --type: {} character(s) have no key on {} and are skipped",
                        plan.skipped, resolved.machine_id
                    );
                }
                // One key event per `paste_delay_ms`, like the paste hotkey, but in whole frames.
                let frame_ms = 1000 / machine.frame_hz().max(1);
                let delay_ms = args.type_delay.unwrap_or(app_settings.paste_delay_ms);
                let pace = (delay_ms / frame_ms.max(1)).max(1) as u32;
                Some(Typing {
                    events: plan.events,
                    after: args.type_after,
                    pace,
                })
            }
            None => None,
        };
        if let Some(frames) = args.frames
            && let Some(late) = args.at.iter().find(|a| a.frame > frames)
        {
            eprintln!(
                "--at: frame {} is after the last frame ({frames})",
                late.frame
            );
            return ExitCode::from(2);
        }
        let actions = scripted::Runner::new(
            &resolved.machine_id,
            emu_thread::MediaSettings {
                tape_speed: resolved.tape_speed,
                disk_writeback: args.disk_writeback,
                disk_save: args.disk_save.as_ref().map(std::path::PathBuf::from),
                disk_path: args.disk.as_ref().map(std::path::PathBuf::from),
                disk_b_save: args.disk_b_save.as_ref().map(std::path::PathBuf::from),
                disk_b_path: args.disk_b.as_ref().map(std::path::PathBuf::from),
                game: resolved
                    .media
                    .as_deref()
                    .or(args.program.as_deref())
                    .or(args.cartridge.as_deref())
                    .and_then(host_files::game_stem),
                title: None,
                record_mp4: false,
                rewind_seconds: 0,
            },
            args.at.clone(),
        );
        #[cfg(feature = "debug-pipe")]
        if piped {
            let options = debuggers::LaunchOptions { selections: pipes };
            let mut machine = machine;
            return match host::debug_session::run(
                &mut machine,
                actions,
                options,
                &resolved.machine_id,
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            };
        }
        run_headless(machine, &args, &resolved.machine_id, typing, actions)
    } else {
        if machine.render_frame().is_none() {
            eprintln!(
                "no video output implemented for {} yet",
                resolved.machine_id
            );
            return ExitCode::FAILURE;
        }
        #[cfg(not(feature = "debug"))]
        let overlay_panels: Option<gui::OverlayPanels> = None;
        #[cfg(feature = "debug")]
        let overlay_panels = match args.show_overlay.as_deref() {
            None => None,
            Some(spec) => match gui::OverlayPanels::parse(spec) {
                Ok(panels) => Some(panels),
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(2);
                }
            },
        };
        if auto_run_profile == Some(gui::AutoRunProfile::CpcDisk) {
            app_settings.auto_run_file = args
                .disk
                .as_deref()
                .or(resolved.media.as_deref())
                .and_then(cpc_disk_run_file);
        }
        app_settings.media = emu_thread::MediaSettings {
            tape_speed: resolved.tape_speed,
            disk_writeback: args.disk_writeback,
            disk_save: args.disk_save.as_ref().map(std::path::PathBuf::from),
            disk_path: args.disk.as_ref().map(std::path::PathBuf::from),
            disk_b_save: args.disk_b_save.as_ref().map(std::path::PathBuf::from),
            disk_b_path: args.disk_b.as_ref().map(std::path::PathBuf::from),
            game: resolved
                .media
                .as_deref()
                .or(args.program.as_deref())
                .or(args.cartridge.as_deref())
                .and_then(host_files::game_stem),
            title: running_title(&args, resolved.media.as_deref(), game_option.as_ref()),
            record_mp4: args.record_format == RecordFormat::Mp4,
            rewind_seconds: args.rewind,
        };
        app_settings.dialogs = dialogs::DialogSettings {
            machine_id: resolved.machine_id.clone(),
            media_kinds: selected_media_kinds,
            state_path: dialog_state_path(args.config.as_ref()),
            seeds: dialog_seeds(&args, &resolved),
            playlist: disk_playlist.clone(),
            work_dir: std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
        };
        app_settings.mouse_capture = mouse_capture;
        let (fullscreen, no_vsync, max_fps) = (
            app_settings.fullscreen,
            app_settings.no_vsync,
            app_settings.max_fps,
        );
        gui::run_gui(
            machine,
            &resolved.machine_id,
            overlay_panels,
            fullscreen,
            no_vsync,
            max_fps,
            args.run_ahead,
            auto_run_profile,
            adapter_runtime.debugger_list.clone(),
            app_settings,
        );
        ExitCode::SUCCESS
    }
}

/// The file dialogs' "last folder" memory lives next to the config file
/// (never inside it: the config is the user's to edit).
fn dialog_state_path(config: Option<&PathBuf>) -> PathBuf {
    config_dir(config).join("retroclawd.state.toml")
}

/// A cartridge dump without a header does not say which television it is for. A machine that offers `auto-pal` for its
/// `tv` option gets it, unless the user chose a `tv`, when the region was given as PAL or, no region being given, the file
/// is named as one for Europe or Australia only.
fn prefer_pal(
    declared: &[MachineOptionInfo],
    region_given: bool,
    region: RegionArg,
    name: &str,
    values: &mut HashMap<String, DebugValue>,
) {
    let offered = declared.iter().any(|option| {
        option.key == "tv"
            && matches!(&option.kind, MachineOptionKind::Enum { choices }
                if choices.iter().any(|choice| choice == "auto-pal"))
    });
    let chosen = values
        .get("tv")
        .is_some_and(|tv| !matches!(tv, DebugValue::Text(tv) if tv == "auto"));
    let pal = if region_given {
        matches!(region, RegionArg::Pal)
    } else {
        ["(Europe)", "(Australia)", "(PAL)"]
            .iter()
            .any(|tag| name.contains(tag))
    };
    if offered && !chosen && pal {
        values.insert("tv".to_string(), DebugValue::Text("auto-pal".to_string()));
    }
}

/// The game given with a machine option (`--rom`, `--disc`). `--rom` names a game only on a machine whose ROM it is not.
fn game_option(machine_id: &str, options: &ResolvedMachineOptions) -> Option<GameOption> {
    let text = |key: &str| match options.values.get(key) {
        Some(DebugValue::Text(value)) if !value.is_empty() => Some(GameOption::Path(value.clone())),
        _ => None,
    };
    let file = || {
        let (_, path) = options.rom_paths.iter().find(|(key, _)| key == "rom")?;
        let path = path.to_string_lossy().into_owned();
        // A `.cpr` cartridge on a CPC Plus goes in the place of the ROM.
        let cartridge = path.to_ascii_lowercase().ends_with(".cpr");
        (cartridge || !firmware::is_system_rom(machine_id, "rom")).then_some(GameOption::File(path))
    };
    text("disc").or_else(|| text("rom")).or_else(file)
}

/// The game sections of `[machines.arcade]` that are named after none of `games`, sorted.
fn unknown_game_sections<'a>(config: &'a AppConfig, games: &[&str]) -> Vec<&'a str> {
    let mut unknown: Vec<&str> = config
        .machines
        .get("arcade")
        .into_iter()
        .flat_map(|section| &section.options)
        .filter(|(name, value)| {
            value.is_table() && !games.iter().any(|game| game.eq_ignore_ascii_case(name))
        })
        .map(|(name, _)| name.as_str())
        .collect();
    unknown.sort_unstable();
    unknown
}

/// The game an arcade run is for, before its settings are chosen: what `--rom` (else `rom` in `[machines.arcade]`) says, and
/// the game found in that zip, else (`--rom willow`, a file that cannot be read) its file name without folder and extension.
fn arcade_game_name(matches: &clap::ArgMatches, config: &AppConfig) -> Option<(String, String)> {
    let given = matches
        .try_get_one::<String>("rom")
        .ok()
        .flatten()
        .cloned()
        .or_else(|| {
            let section = config.machines.get("arcade")?;
            section.options.get("rom")?.as_str().map(str::to_string)
        })?;
    let name = match arcade_games::identify(&given) {
        Some(game) => game.to_string(),
        None => {
            let file = given.rsplit(['/', '\\']).next()?;
            file.rsplit_once('.')
                .map_or(file, |(stem, _)| stem)
                .to_string()
        }
    };
    Some((given, name))
}

/// A game an option named.
#[derive(Debug, PartialEq)]
enum GameOption {
    /// Read by the input loader, which knows the name of the file in a zip or on RomM.
    File(String),
    /// Opened by the machine itself.
    Path(String),
}

/// The name of what the session was started with, for the overlay; `None` when nothing was loaded.
fn running_title(
    args: &CommonArgs,
    media: Option<&str>,
    game: Option<&GameOption>,
) -> Option<emu_thread::Title> {
    use emu_thread::{Title, TitleSource};
    // Loaded already, so this reads nothing again.
    let loaded = |source: &str, from| {
        let name = inputs::load(source).map_or_else(|_| source.to_string(), |l| l.name.clone());
        Title::new(&name, from)
    };
    let media_source = |path: &str| {
        let extension = inputs::extension(path);
        match dialogs::kind_of_extension(&format!("x.{extension}")) {
            Some(dialogs::FileKind::Tape) => TitleSource::Tape,
            Some(dialogs::FileKind::Disk) => TitleSource::Disk,
            _ => TitleSource::Other,
        }
    };
    let given = [
        (&args.program, TitleSource::Other),
        (&args.snapshot, TitleSource::Other),
        (&args.disk, TitleSource::Disk),
        (&args.tape, TitleSource::Tape),
    ];
    given
        .into_iter()
        .find_map(|(path, from)| loaded(path.as_deref()?, from))
        .or_else(|| media.and_then(|path| loaded(path, media_source(path))))
        .or_else(|| loaded(args.cartridge.as_deref()?, TitleSource::Other))
        .or_else(|| match game? {
            GameOption::File(path) => loaded(path, TitleSource::Other),
            GameOption::Path(path) => Title::new(path, TitleSource::Other),
        })
}

/// The folders of the media the session was started with: where a file
/// dialog opens the first time, before it has a remembered folder.
fn dialog_seeds(args: &CommonArgs, resolved: &Resolved) -> Vec<(dialogs::FileKind, PathBuf)> {
    let mut seeds = Vec::new();
    let mut add = |kind, path: &str| seeds.push((kind, PathBuf::from(path)));
    if let Some(path) = &resolved.media
        && let Some(kind) = dialogs::kind_of_extension(path)
    {
        add(kind, path);
    }
    if let Some(path) = &args.tape {
        add(dialogs::FileKind::Tape, path);
    }
    if let Some(path) = &args.disk {
        add(dialogs::FileKind::Disk, path);
    }
    if let Some(path) = &args.disk_b {
        add(dialogs::FileKind::Disk, path);
    }
    if let Some(path) = &args.snapshot {
        add(dialogs::FileKind::Snapshot, path);
    }
    if let Some(path) = &args.load_state {
        add(dialogs::FileKind::State, path);
    }
    seeds
}

/// `--disk-writeback` rewrites the file of every disk given, so it needs at least one.
fn disk_writeback_needs_a_disk(args: &CommonArgs) -> Result<(), String> {
    if args.disk_writeback && args.disk.is_none() && args.disk_b.is_none() {
        Err("--disk-writeback needs a --disk or --disk-b to write back".to_string())
    } else {
        Ok(())
    }
}

/// Where a modified `--disk` image should be written when the session ends:
/// `--acsi-save N=FILE` (repeatable): the ACSI target (0 to 7) and where its modified hard disk goes.
fn parse_acsi_save(specs: &[String]) -> Result<Vec<(u8, std::path::PathBuf)>, String> {
    specs
        .iter()
        .map(|spec| {
            let (n, file) = spec
                .split_once('=')
                .ok_or_else(|| format!("--acsi-save {spec:?}: expected N=FILE, N being 0 to 7"))?;
            let target: u8 = n
                .trim()
                .parse()
                .ok()
                .filter(|t| *t < 8)
                .ok_or_else(|| format!("--acsi-save {spec:?}: the target must be 0 to 7"))?;
            if file.is_empty() {
                return Err(format!("--acsi-save {spec:?}: no file after ="));
            }
            Ok((target, std::path::PathBuf::from(file)))
        })
        .collect()
}

/// `--disk-save`'s path, or the `--disk` file itself under
/// `--disk-writeback`; `None` (discard, with a warning) otherwise.
fn disk_save_target(args: &CommonArgs, disk_path: &str) -> Option<std::path::PathBuf> {
    match (&args.disk_save, args.disk_writeback) {
        (Some(path), _) => Some(std::path::PathBuf::from(path)),
        (None, true) => Some(std::path::PathBuf::from(disk_path)),
        (None, false) => None,
    }
}

/// `--tape-save`'s target and format (from the extension), or an error for an
/// extension that isn't a tape format the recorder can write.
fn tape_save_policy(args: &CommonArgs) -> Result<Option<adapter_bridge::TapeExitPolicy>, String> {
    let Some(path) = &args.tape_save else {
        return Ok(None);
    };
    let format = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !matches!(
        format.as_str(),
        "cdt" | "tzx" | "voc" | "tap" | "p" | "81" | "p81" | "o" | "80"
    ) {
        return Err(format!(
            "--tape-save {path}: the extension must be .cdt, .tzx or .voc (CPC), .tap (C64), .p, .81 or .p81 (ZX81) or .o or .80 (ZX80)"
        ));
    }
    Ok(Some(adapter_bridge::TapeExitPolicy {
        save_to: std::path::PathBuf::from(path),
        format,
    }))
}

/// Key events for `--type`, sent one every `pace` frames from frame `after`.
struct Typing {
    events: std::collections::VecDeque<(String, bool)>,
    after: u32,
    pace: u32,
}

/// `\n` in a `--type` argument is Enter (a shell cannot easily pass a newline) and `\\` a backslash.
fn unescape_typed(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// A 16-bit PCM `.wav` of interleaved `samples` (clamped to -1..1).
fn wav_bytes(samples: &[f32], format: machine::AudioFormat) -> Vec<u8> {
    let channels = u16::from(format.channels.max(1));
    let rate = format.sample_rate;
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2 * u32::from(channels)).to_le_bytes());
    out.extend_from_slice(&(2 * channels).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(feature = "debug")]
/// `--capture-at ADDR:REG=FILE`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CaptureAt {
    addr: u16,
    reg: String,
    path: String,
}

#[cfg(feature = "debug")]
fn parse_capture_at(text: &str) -> Result<CaptureAt, String> {
    let bad = || format!("`{text}`: expected ADDR:REG=FILE, e.g. 0xBB5A:A=out.txt");
    let (head, path) = text.split_once('=').ok_or_else(bad)?;
    let (addr, reg) = head.split_once(':').ok_or_else(bad)?;
    let digits = addr.trim_start_matches("0x").trim_start_matches('$');
    let radix = if digits.len() != addr.len() { 16 } else { 10 };
    let addr = u16::from_str_radix(digits, radix).map_err(|_| bad())?;
    if reg.is_empty() || path.is_empty() {
        return Err(bad());
    }
    Ok(CaptureAt {
        addr,
        reg: reg.to_string(),
        path: path.to_string(),
    })
}

#[cfg(feature = "debug")]
/// The low byte of the register named `reg`: an exact name first (a 6502's `A`), else a Z80 half-register
/// (`A`/`F`/`B`/`C`/`D`/`E`/`H`/`L` out of `AF`/`BC`/`DE`/`HL`).
fn register_byte(regs: &[(&'static str, u64)], reg: &str) -> Option<u8> {
    let find = |name: &str| {
        regs.iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|&(_, v)| v)
    };
    if let Some(v) = find(reg) {
        return Some(v as u8);
    }
    let upper = reg.to_ascii_uppercase();
    let (pair, high) = match upper.as_str() {
        "A" => ("AF", true),
        "F" => ("AF", false),
        "B" => ("BC", true),
        "C" => ("BC", false),
        "D" => ("DE", true),
        "E" => ("DE", false),
        "H" => ("HL", true),
        "L" => ("HL", false),
        _ => return None,
    };
    let v = find(pair)?;
    Some(if high { (v >> 8) as u8 } else { v as u8 })
}

fn run_headless(
    mut machine: adapter_bridge::HostedMachine,
    args: &CommonArgs,
    machine_id: &str,
    mut typing: Option<Typing>,
    mut actions: scripted::Runner,
) -> ExitCode {
    if let Some(frames) = args.frames {
        let started = std::time::Instant::now();
        let mut cycles = 0u64;
        let mut audio: Vec<f32> = Vec::new();
        #[cfg(feature = "debug")]
        let mut captured: Vec<u8> = Vec::new();
        // `--video-out`: the frames from `--video-from` on, as many as `--video-frames` (default: to the end)
        let video_end = args
            .video_frames
            .map_or(frames, |n| args.video_from.saturating_add(n).min(frames));
        let mut video = match &args.video_out {
            None => None,
            Some(path) if args.video_from >= video_end => {
                eprintln!(
                    "--video-out {path}: --video-from {} leaves no frame to record in a run of {frames}",
                    args.video_from
                );
                return ExitCode::FAILURE;
            }
            Some(path) => {
                let rate = machine.frame_rate();
                let format = machine::Machine::audio_format(&machine);
                match video_out::VideoWriter::create(
                    path,
                    Some(u64::from(video_end - args.video_from)),
                    (rate.num, rate.den),
                    video_out::AudioSpec {
                        channels: u16::from(format.channels),
                        sample_rate: format.sample_rate,
                    },
                    args.video_scale,
                ) {
                    Ok(w) => Some(w),
                    Err(e) => {
                        eprintln!("{e}");
                        return ExitCode::FAILURE;
                    }
                }
            }
        };
        for frame in 0..frames {
            actions.run_due(frame, &mut machine);
            if let Some(t) = typing.as_mut()
                && frame >= t.after
                && (frame - t.after) % t.pace == 0
                && let Some((key, pressed)) = t.events.pop_front()
            {
                machine.key_event_name(&key, pressed);
            }
            #[cfg(not(feature = "debug"))]
            {
                cycles += emu_thread::advance_one_frame(&mut machine, |_| false);
            }
            #[cfg(feature = "debug")]
            {
                cycles += match &args.capture_at {
                    None => emu_thread::advance_one_frame(&mut machine, |_| false),
                    Some(cap) => emu_thread::advance_one_frame(&mut machine, |m| {
                        if m.pc() == u64::from(cap.addr)
                            && let Some(value) = register_byte(&m.registers(), &cap.reg)
                        {
                            captured.push(value);
                        }
                        false
                    }),
                };
            }
            let recording = video.is_some() && (args.video_from..video_end).contains(&frame);
            if args.dump_audio.is_some() || recording || video.is_some() {
                let played = machine.drain_audio();
                if recording && let Some(writer) = video.as_mut() {
                    let Some((width, height, rgb)) = machine.render_frame() else {
                        eprintln!("no video output implemented for {machine_id} yet");
                        return ExitCode::FAILURE;
                    };
                    if let Err(e) = writer.push(width, height, &rgb, &played) {
                        eprintln!("{e}");
                        return ExitCode::FAILURE;
                    }
                }
                if args.dump_audio.is_some() {
                    audio.extend(played);
                }
            }
        }
        if let (Some(writer), Some(path)) = (video.take(), &args.video_out) {
            match writer.finish() {
                Ok(()) => println!(
                    "wrote {} frames of video to {path}",
                    video_end - args.video_from
                ),
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        if let Some(path) = &args.dump_audio {
            match fs::write(
                path,
                wav_bytes(&audio, machine::Machine::audio_format(&machine)),
            ) {
                Ok(()) => println!("wrote {} audio samples to {path}", audio.len()),
                Err(e) => {
                    eprintln!("failed to write {path}: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        #[cfg(feature = "debug")]
        if let Some(cap) = &args.capture_at {
            match fs::write(&cap.path, &captured) {
                Ok(()) => println!("wrote {} captured bytes to {}", captured.len(), cap.path),
                Err(e) => {
                    eprintln!("failed to write {}: {e}", cap.path);
                    return ExitCode::FAILURE;
                }
            }
        }
        actions.run_due(frames, &mut machine); // `--at FRAMES:...`: after the last frame, before the dumps
        println!(
            "ran {frames} frames, {cycles} cycles, {:.3}s elapsed",
            started.elapsed().as_secs_f64()
        );
    } else {
        let mut executed = 0u64;
        let stats = machine.run(&mut |m| {
            if m.halted() {
                return false;
            }
            if args.max_cycles.is_some_and(|max| executed >= max) {
                return false;
            }
            executed += 1;
            true
        });

        let avg_hz = if stats.elapsed.as_secs_f64() > 0.0 {
            stats.cycles as f64 / stats.elapsed.as_secs_f64()
        } else {
            0.0
        };

        if machine.halted() {
            println!("halted");
        } else {
            println!(
                "stopped: reached --max-cycles limit ({}) without halting",
                args.max_cycles.unwrap()
            );
        }
        println!(
            "{} instructions, {} cycles, {:.3}s elapsed (~{:.0} Hz effective)",
            stats.instructions,
            stats.cycles,
            stats.elapsed.as_secs_f64(),
            avg_hz
        );
    }

    #[cfg(feature = "debug")]
    {
        println!("registers:");
        for (name, value) in machine.registers() {
            println!("  {name:<4} = 0x{value:04X}");
        }
        let extra = args
            .dump_list
            .then_some(dump::Request::List)
            .into_iter()
            .chain(args.dump_registers.then_some(dump::Request::Registers));
        for request in extra.chain(args.dump_memory.iter().cloned()) {
            match dump::run(&machine, &request) {
                Ok(text) => print!("{text}"),
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    if let Some(path) = &args.dump_screen {
        match machine.render_frame() {
            Some((width, height, rgb)) => {
                if let Err(e) = write_png(path, width, height, &rgb) {
                    eprintln!("failed to write {path}: {e}");
                    return ExitCode::FAILURE;
                }
                println!("wrote {width}x{height} screen to {path}");
            }
            None => {
                eprintln!("no video output implemented for {} yet", machine_id);
                return ExitCode::FAILURE;
            }
        }
    }

    if let Some(path) = &args.dump_snapshot {
        let extension = inputs::extension(path);
        match machine.save_snapshot(&extension) {
            Ok(bytes) => {
                if let Err(e) = fs::write(path, &bytes) {
                    eprintln!("failed to write {path}: {e}");
                    return ExitCode::FAILURE;
                }
                println!("wrote {} bytes to {path}", bytes.len());
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Some(path) = &args.dump_state {
        let bytes = machine.save_state();
        if let Err(e) = fs::write(path, &bytes) {
            eprintln!("failed to write {path}: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {} bytes to {path}", bytes.len());
    }

    if actions.failed {
        eprintln!("an --at action failed");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    /// What each machine declares it takes. `--help` lists the media options by this, so an adapter that starts taking another kind of
    /// media (or stops) must change its declaration and this table together, or its option vanishes from (or lingers in) the help.
    #[test]
    fn a_european_file_name_or_the_pal_region_asks_for_pal_where_the_machine_offers_it() {
        let tv = |choices: &[&str]| MachineOptionInfo {
            key: "tv".to_string(),
            flag: "tv".to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: choices.iter().map(ToString::to_string).collect(),
            },
            default: None,
            required: false,
            description: String::new(),
        };
        let run = |choices: &[&str], given: Option<&str>, region: Option<RegionArg>, name: &str| {
            let mut values = HashMap::new();
            if let Some(given) = given {
                values.insert("tv".to_string(), DebugValue::Text(given.to_string()));
            }
            let (known, region) = (region.is_some(), region.unwrap_or(RegionArg::Pal));
            prefer_pal(&[tv(choices)], known, region, name, &mut values);
            match values.remove("tv") {
                Some(DebugValue::Text(tv)) => tv,
                _ => String::new(),
            }
        };
        let offers = ["auto", "auto-pal", "ntsc", "pal"];
        let (europe, both) = ("Game (Europe).bin", "Game (USA, Europe).bin");
        assert_eq!(run(&offers, None, None, europe), "auto-pal");
        assert_eq!(run(&offers, Some("auto"), None, europe), "auto-pal");
        assert_eq!(run(&offers, None, None, both), "");
        assert_eq!(run(&offers, Some("ntsc"), None, europe), "ntsc");
        assert_eq!(run(&offers, None, Some(RegionArg::Ntsc), europe), "");
        assert_eq!(run(&offers, None, Some(RegionArg::Pal), both), "auto-pal");
        assert_eq!(run(&["auto", "ntsc", "pal"], None, None, europe), "");
    }

    #[test]
    fn a_game_section_naming_no_game_is_reported() {
        let config: AppConfig = toml::from_str(
            "[machines.arcade]\ndips = \"0\"\n[machines.arcade.Willow]\n[machines.arcade.wilow]\n",
        )
        .unwrap();
        assert_eq!(unknown_game_sections(&config, &["willow"]), ["wilow"]);
    }

    #[test]
    fn every_machine_declares_the_media_it_takes() {
        use MediaKind::{Cartridge, Disk, Program, RomSet, Snapshot, Tape};
        let other = || MediaKind::Other("disc-path".to_string());
        let table: Vec<(&str, Vec<MediaKind>)> = vec![
            ("amiga-500", vec![Disk]),
            ("amiga-500plus", vec![Disk]),
            ("amiga-1200", vec![Disk]),
            ("amiga-cd32", vec![other()]),
            ("sharp-x68000", vec![Disk]),
            ("sharp-x68030", vec![Disk]),
            ("atari-800", vec![Program, Disk, Tape, Cartridge]),
            ("atari-800xl", vec![Program, Disk, Tape, Cartridge]),
            ("atari-st", vec![Disk, Cartridge, Program]),
            ("atari-ste", vec![Disk, Cartridge, Program]),
            ("atari-mega-st", vec![Disk, Cartridge, Program]),
            ("commodore-c128", vec![Program, Disk]),
            (
                "commodore-c64",
                vec![Program, RomSet, Tape, Disk, Cartridge],
            ),
            ("commodore-vic20", vec![Program, Tape, Disk, Cartridge]),
            ("commodore-pet", vec![Program, Tape, Disk]),
            ("commodore-cbm-8032", vec![Program, Tape, Disk]),
            ("colecovision", vec![Cartridge]),
            ("msx", vec![Tape]),
            ("nintendo-game-boy", vec![Cartridge]),
            ("nintendo-game-boy-color", vec![Cartridge]),
            ("amstrad-cpc464", vec![Tape, Snapshot, Program]),
            ("amstrad-cpc6128", vec![Tape, Disk, Snapshot, Program]),
            ("amstrad-gx4000", vec![Snapshot, Cartridge, Program]),
            ("nintendo-nes", vec![Cartridge]),
            ("nintendo-snes", vec![Cartridge]),
            ("snk-neo-geo", vec![Cartridge]),
            ("snk-neo-geo-mvs", vec![Cartridge]),
            ("nec-pc-engine", vec![Cartridge]),
            ("nec-pc-engine-cd", vec![other()]),
            ("sega-genesis", vec![Cartridge]),
            ("sega-cd", vec![other()]),
            ("sega-32x", vec![Cartridge]),
            ("sega-master-system", vec![Cartridge]),
            ("sega-game-gear", vec![Cartridge]),
            ("sega-sg-1000", vec![Cartridge]),
            ("sega-sc-3000", vec![Cartridge]),
            ("sinclair-zx-spectrum", vec![Snapshot, Tape, Program, Disk]),
            ("sinclair-zx81", vec![Snapshot, Tape]),
            ("sinclair-zx80", vec![Snapshot, Tape]),
        ];
        let Ok(report) = adapter_bridge::startup_report() else {
            return;
        };
        for (id, expected) in table {
            // a build of one kind of machine (`rcdh`, `rcdc`, `rcda`) has only some of them
            let Some(profile) = report.profiles.iter().find(|p| p.machine_id == id) else {
                continue;
            };
            let mut declared = profile.media_kinds.clone();
            let mut expected = expected;
            declared.sort_by_key(|k| format!("{k:?}"));
            expected.sort_by_key(|k| format!("{k:?}"));
            assert_eq!(declared, expected, "{id}");
        }
    }

    #[test]
    fn the_machine_list_shows_the_short_names() {
        assert_eq!(
            listing_line("sega-genesis"),
            "- sega-genesis (genesis, megadrive, md)\n"
        );
        assert_eq!(listing_line("snk-neo-geo"), "- snk-neo-geo (neogeo)\n");
        assert_eq!(listing_line("no-such-machine"), "- no-such-machine\n");
    }

    #[cfg(all(
        feature = "arcade-boards",
        not(any(feature = "variant-home", feature = "variant-console"))
    ))]
    #[test]
    fn the_machine_list_names_the_arcade_games_with_their_clones() {
        let lines = arcade_lines();
        assert!(lines.contains("- willow (willowj, willowu, willowuo)\n"));
        assert!(
            !lines.contains("- willowu"),
            "a clone has no line of its own"
        );
    }

    #[test]
    fn a_list_of_one_kind_has_that_kind_only() {
        let Ok(report) = adapter_bridge::startup_report() else {
            return;
        };
        let all = render_machine_listing(&report.profiles, &MachineKind::ALL);
        let headings = |text: &str| -> Vec<String> {
            text.lines()
                .skip(1)
                .filter(|line| !line.starts_with("- "))
                .map(str::to_string)
                .collect()
        };
        let mut together = String::from("available machines:\n");
        for (kind, heading) in [
            (MachineKind::Home, "home computers:"),
            (MachineKind::Console, "consoles:"),
            (MachineKind::Arcade, "arcade:"),
        ] {
            let list = render_machine_listing(&report.profiles, &[kind]);
            if let Some(lines) = list.strip_prefix("available machines:\n") {
                assert_eq!(headings(&list), [heading]);
                together.push_str(lines);
            }
        }
        assert_eq!(together, all, "the three lists make up the whole one");
    }

    /// Every old id and short name must lead to a machine that exists: a typo in the table would send a person nowhere.
    #[test]
    fn every_name_leads_to_a_machine() {
        if cfg!(any(
            feature = "variant-home",
            feature = "variant-console",
            feature = "variant-arcade"
        )) {
            return; // a build of one kind has only some of the machines
        }
        let Ok(report) = adapter_bridge::startup_report() else {
            return;
        };
        for (name, id) in app_config::RENAMED_MACHINES
            .iter()
            .chain(app_config::MACHINE_ALIASES)
        {
            assert!(
                report.profiles.iter().any(|p| p.machine_id == *id),
                "{name} leads to {id}, which is not a machine"
            );
        }
    }

    #[test]
    fn options_of_one_adapter_are_hidden_for_the_others() {
        let text = |id: &str| {
            let cmd = hide_options_of_other_machines(build_command(None, &[]), id);
            render_compact_help(&cmd, Some(id), &[], &[], false)
        };
        assert!(text("commodore-c64").contains("--printer-out"));
        assert!(text("commodore-c64").contains("--cartridge-save"));
        assert!(!text("nintendo-nes").contains("--printer-out"));
        assert!(!text("commodore-c128").contains("--cartridge-save"));
        assert!(text("atari-st").contains("--acsi-save"));
        assert!(!text("amiga-500").contains("--acsi-save"));
    }

    #[test]
    fn the_short_help_is_one_line_an_option_and_debugging_options_have_their_own_section() {
        let cmd = build_command(None, &[]);
        let own = vec![(
            "--ram <1m|2m>".to_string(),
            "RAM fitted. More text.".to_string(),
        )];
        let debug = vec![(
            "--trace-file <TEXT>".to_string(),
            "Write the PC of every instruction to this file".to_string(),
        )];
        let short = render_compact_help(&cmd, Some("atari-st"), &own, &debug, true);
        let long = render_compact_help(&cmd, Some("atari-st"), &own, &debug, false);
        assert!(
            short
                .lines()
                .any(|l| l.contains("--ram <1m|2m>") && l.contains("RAM fitted."))
        );
        assert!(
            long.contains("--ram <1m|2m>\n"),
            "--help keeps the description below the flag:\n{long}"
        );
        assert!(short.lines().count() < long.lines().count());
        // only the debug build lists the machine's debugging options, and in a section of their own
        assert_eq!(
            long.contains("atari-st debugging options"),
            cfg!(feature = "debug")
        );
        assert!(!long.contains("atari-st options\n-----------------\n  --trace-file"));
        let (plain, debugging) =
            listing::split_debug_options(own.into_iter().chain(debug).collect());
        assert_eq!(plain.len(), 1);
        assert_eq!(debugging.len(), 1);
    }

    #[test]
    fn the_compact_help_groups_the_options_and_leaves_out_media_a_machine_lacks() {
        let cmd = hide_media_the_machine_lacks(build_command(None, &[]), &[MediaKind::Cartridge]);
        let text = render_compact_help(&cmd, Some("nintendo-nes"), &[], &[], false);
        let alone = render_compact_help(&cmd, None, &[], &[], false);
        assert!(
            !alone.contains("Media\n") && !alone.contains("--cartridge "),
            "the media belong to a machine's help, not the global options:\n{alone}"
        );
        for section in [
            "Machine and settings",
            "nintendo-nes options",
            "Window and picture",
            "Keyboard and controls",
            "Headless and scripted runs",
            "Information",
        ] {
            assert!(
                text.contains(&format!("{section}\n{}\n", "-".repeat(section.len()))),
                "{section}"
            );
        }
        assert!(text.contains("--cartridge "), "{text}");
        assert!(
            !text.contains("--tape "),
            "a cartridge machine has no tape option"
        );
        assert!(
            !text.contains("--disk "),
            "a cartridge machine has no disk option"
        );
        assert!(text.contains("-nb, --no-border"));
        assert!(text.contains("--region <pal|ntsc|japan>"));
        // every option sits under exactly one heading: none is listed twice
        assert_eq!(text.matches("--fullscreen").count(), 1);
    }

    use super::*;

    fn args_with(flags: &[&str]) -> CommonArgs {
        let mut argv = vec!["retroclawd"];
        argv.extend_from_slice(flags);
        CommonArgs::parse_from(argv)
    }

    fn app_settings_for(toml_text: &str, flags: &[&str], machine: &str) -> AppSettings {
        let config = app_config::parse(toml_text).unwrap();
        validate_app_config(&config).unwrap();
        resolve_app_settings(
            &args_with(flags),
            &config,
            machine,
            &gui::keys::KeyNames::default(),
            &[],
        )
        .unwrap()
    }

    #[test]
    fn paste_settings_default_then_machine_overrides_global() {
        let s = app_settings_for("", &[], "commodore-c64");
        assert_eq!(s.paste_case, gui::paste::PasteCase::Fold);
        assert_eq!(s.paste_delay_ms, gui::paste::DEFAULT_PASTE_DELAY_MS);

        let toml_text = r#"
            [input]
            paste_case = "exact"
            paste_delay_ms = 90

            [machines.commodore-c64.input]
            paste_case = "fold"
        "#;
        let c64 = app_settings_for(toml_text, &[], "commodore-c64");
        assert_eq!(c64.paste_case, gui::paste::PasteCase::Fold);
        assert_eq!(c64.paste_delay_ms, 90);
        let spectrum = app_settings_for(toml_text, &[], "sinclair-zx-spectrum");
        assert_eq!(spectrum.paste_case, gui::paste::PasteCase::Exact);

        let bad = app_config::parse("[input]\npaste_case = \"upper\"").unwrap();
        assert!(
            resolve_paste_settings(&bad, "commodore-c64", None)
                .unwrap_err()
                .contains("paste_case")
        );
        let zero = app_config::parse("[input]\npaste_delay_ms = 0").unwrap();
        assert!(resolve_paste_settings(&zero, "commodore-c64", None).is_err());

        // a machine whose keyboard scan is slow says so; the user's own setting still wins
        let delay = |text: &str| {
            let config = app_config::parse(text).unwrap();
            resolve_paste_settings(&config, "sinclair-zx81", Some(120))
                .unwrap()
                .1
        };
        assert_eq!(delay(""), 120);
        assert_eq!(delay("[input]\npaste_delay_ms = 90"), 90);
    }

    fn window_and_pacing_settings_default_to_vsync_windowed() {
        let s = app_settings_for("", &[], "sinclair-zx-spectrum");
        assert!(!s.fullscreen && !s.no_vsync);
        assert_eq!(s.max_fps, None);
    }

    fn toml_sets_fullscreen_vsync_and_max_fps_with_machine_over_default() {
        let toml_text = r#"
            [default]
            fullscreen = true
            max_fps = 50

            [machines.commodore-c64]
            fullscreen = false
            vsync = false
            max_fps = 120
        "#;
        let s = app_settings_for(toml_text, &[], "sinclair-zx-spectrum");
        assert!(s.fullscreen && !s.no_vsync);
        assert_eq!(s.max_fps, Some(50));
        let s = app_settings_for(toml_text, &[], "commodore-c64");
        assert!(!s.fullscreen && s.no_vsync);
        assert_eq!(s.max_fps, Some(120));
    }

    fn vsync_off_in_toml_gets_the_same_60_fps_preset_as_the_flag() {
        let s = app_settings_for("[default]\nvsync = false", &[], "commodore-c64");
        assert!(s.no_vsync);
        assert_eq!(s.max_fps, Some(60));
    }

    fn cli_flags_beat_the_toml_for_window_and_pacing() {
        let toml_text = "[default]\nmax_fps = 50";
        let s = app_settings_for(
            toml_text,
            &["--fullscreen", "--no-vsync", "--max-fps", "75"],
            "commodore-c64",
        );
        assert!(s.fullscreen && s.no_vsync);
        assert_eq!(s.max_fps, Some(75));
    }
    /// Merged (every check kept): `window_and_pacing_settings_default_to_vsync_windowed`, `toml_sets_fullscreen_vsync_and_max_fps_with_machine_over_default`, `vsync_off_in_toml_gets_the_same_60_fps_preset_as_the_flag`, `cli_flags_beat_the_toml_for_window_and_pacing`.
    #[test]
    fn window_and_pacing_settings() {
        window_and_pacing_settings_default_to_vsync_windowed();
        toml_sets_fullscreen_vsync_and_max_fps_with_machine_over_default();
        vsync_off_in_toml_gets_the_same_60_fps_preset_as_the_flag();
        cli_flags_beat_the_toml_for_window_and_pacing();
    }

    #[test]
    fn present_mode_comes_from_the_command_line_then_the_machine_then_default() {
        use gui::present::PresentChoice as P;
        let toml_text = r#"
            [default]
            present_mode = "fifo"

            [machines.commodore-c64]
            present_mode = "Immediate"
        "#;
        assert_eq!(
            app_settings_for("", &[], "commodore-c64").present_mode,
            P::Auto
        );
        let spectrum = app_settings_for(toml_text, &[], "sinclair-zx-spectrum");
        assert_eq!(spectrum.present_mode, P::Fifo);
        let c64 = app_settings_for(toml_text, &[], "commodore-c64");
        assert_eq!(c64.present_mode, P::Immediate);
        let flag = app_settings_for(toml_text, &["--present-mode", "mailbox"], "commodore-c64");
        assert_eq!(flag.present_mode, P::Mailbox);
    }

    #[test]
    fn app_config_rejects_an_unknown_present_mode() {
        let bad = app_config::parse("[default]\npresent_mode = \"triple\"").unwrap();
        let err = validate_app_config(&bad).unwrap_err();
        assert!(
            err.contains("present_mode") && err.contains("mailbox"),
            "{err}"
        );
    }

    #[test]
    fn app_config_rejects_zero_max_fps_and_machine_options_under_default() {
        let zero = app_config::parse("[machines.commodore-c64]\nmax_fps = 0").unwrap();
        assert!(validate_app_config(&zero).unwrap_err().contains("max_fps"));
        let rom_in_default = app_config::parse("[default]\nrom = \"x.rom\"").unwrap();
        assert!(
            validate_app_config(&rom_in_default)
                .unwrap_err()
                .contains("[machines.<id>]")
        );
    }

    #[test]
    fn hotkeys_resolve_per_machine_and_reject_a_default_hotkeys_section() {
        let toml_text =
            "[hotkeys]\nmute = \"f8\"\n[machines.commodore-c64.hotkeys]\nreset = \"ctrl+f8\"";
        let spectrum = app_settings_for(toml_text, &[], "sinclair-zx-spectrum");
        let c64 = app_settings_for(toml_text, &[], "commodore-c64");
        let reset_text = |s: &AppSettings| {
            s.hotkeys
                .chords_for(gui::hotkeys::Action::Reset)
                .iter()
                .map(|c| c.to_text())
                .collect::<Vec<_>>()
        };
        assert_eq!(reset_text(&spectrum), ["KC_F12"]);
        assert_eq!(reset_text(&c64), ["ctrl+KC_F8"]);
        assert_eq!(
            c64.hotkeys.chords_for(gui::hotkeys::Action::Mute)[0].to_text(),
            "KC_F8"
        );

        let bad = app_config::parse("[default.hotkeys]\nreset = \"f1\"").unwrap();
        assert!(validate_app_config(&bad).unwrap_err().contains("[hotkeys]"));
        // A bad hotkey in the file is a startup error, not a silent no-op.
        let config = app_config::parse("[hotkeys]\nreset = \"f99\"").unwrap();
        assert!(
            resolve_app_settings(
                &args_with(&[]),
                &config,
                "commodore-c64",
                &gui::keys::KeyNames::default(),
                &[]
            )
            .err()
            .is_some_and(|e| e.contains("unknown key"))
        );
    }

    #[test]
    fn key_bindings_resolve_against_the_machines_key_names() {
        let names =
            gui::keys::KeyNames::only(&adapter_api::key_infos(["KeyA", "SymShift", "Colon"]));
        let toml_text = "[keys]\nsemicolon = \"colon\"\n[machines.commodore-c64.keys]\ncaps_lock = \"symbol_shift\"";
        let config = app_config::parse(toml_text).unwrap();
        validate_app_config(&config).unwrap();
        // `symbol_shift` is not one of these names' spellings, so c64 is an error...
        let err = resolve_app_settings(&args_with(&[]), &config, "commodore-c64", &names, &[])
            .err()
            .expect("unknown machine key");
        assert!(
            err.contains("symbol_shift") && err.contains("[machines.commodore-c64.keys]"),
            "{err}"
        );
        // ...but another machine only sees the global layer, which is fine.
        assert!(
            resolve_app_settings(&args_with(&[]), &config, "sinclair-zx81", &names, &[]).is_ok()
        );
    }

    fn the_old_keymap_section_and_a_default_keys_section_are_explained() {
        let old = app_config::parse("[keymap.default]\nleft = \"left\"").unwrap();
        let err = validate_app_config(&old).unwrap_err();
        assert!(err.contains("[keys]") && err.contains("[keymap]"), "{err}");
        let default_keys = app_config::parse("[default.keys]\nq = \"a\"").unwrap();
        assert!(
            validate_app_config(&default_keys)
                .unwrap_err()
                .contains("[keys]")
        );
    }

    #[test]
    fn the_layout_comes_from_the_flag_then_config_then_files_then_positional() {
        use gui::keys::{Layout, LoadedKeymap};
        let file = |layout: Option<&str>| LoadedKeymap {
            label: "f.toml".to_string(),
            upper: false,
            file: app_config::KeymapFile {
                layout: layout.map(str::to_string),
                ..Default::default()
            },
        };
        let none = app_config::parse("").unwrap();
        let global = app_config::parse("[input]\nlayout = \"symbolic\"").unwrap();
        let machine = app_config::parse(
            "[input]\nlayout = \"symbolic\"\n[machines.commodore-c64.input]\nlayout = \"positional\"",
        )
        .unwrap();
        let pick = |flags: &[&str], config: &AppConfig, files: &[LoadedKeymap]| {
            effective_layout(&args_with(flags), config, "commodore-c64", files)
        };
        assert_eq!(pick(&[], &none, &[]), Ok(Layout::Positional));
        assert_eq!(
            pick(&[], &none, &[file(Some("symbolic"))]),
            Ok(Layout::Symbolic)
        );
        assert_eq!(
            pick(&[], &global, &[file(Some("positional"))]),
            Ok(Layout::Symbolic)
        );
        assert_eq!(pick(&[], &machine, &[]), Ok(Layout::Positional));
        assert_eq!(
            pick(&["--layout", "symbolic"], &machine, &[]),
            Ok(Layout::Symbolic)
        );
        let err = pick(&["--layout", "qwertz"], &none, &[]).unwrap_err();
        assert!(err.contains("--layout") && err.contains("qwertz"), "{err}");
        let err = pick(
            &[],
            &app_config::parse("[input]\nlayout = \"x\"").unwrap(),
            &[],
        )
        .unwrap_err();
        assert!(err.contains("[input] layout"), "{err}");
    }

    fn keymaps_named(names: &[&str]) -> Vec<gui::keys::LoadedKeymap> {
        let mut args = args_with(&[]);
        args.keymap = names.iter().map(PathBuf::from).collect();
        load_keymaps(&args, &app_config::parse("").unwrap(), "atari-st").unwrap()
    }

    fn country_option() -> Vec<MachineOptionInfo> {
        vec![enum_option("country", "country", &["uk", "de", "se"], "uk")]
    }

    #[test]
    fn a_keymap_country_fills_the_option_the_machine_declares() {
        let mut values = HashMap::new();
        let keymaps = keymaps_named(&["de", "sv", "us"]);
        apply_keymap_country(&country_option(), &keymaps, RegionArg::Pal, &mut values);
        assert_eq!(values.get("country"), Some(&DebugValue::Text("se".into())));
    }

    #[test]
    fn an_explicit_country_beats_the_keymap_country() {
        let mut values = HashMap::from([("country".to_string(), DebugValue::Text("uk".into()))]);
        apply_keymap_country(
            &country_option(),
            &keymaps_named(&["sv"]),
            RegionArg::Pal,
            &mut values,
        );
        assert_eq!(values["country"], DebugValue::Text("uk".into()));
    }

    #[test]
    fn ntsc_keeps_the_keymap_country_out() {
        let mut values = HashMap::new();
        apply_keymap_country(
            &country_option(),
            &keymaps_named(&["sv"]),
            RegionArg::Ntsc,
            &mut values,
        );
        assert!(values.is_empty());
    }

    #[test]
    fn a_country_the_machine_was_not_made_for_is_not_used() {
        let mut values = HashMap::new();
        let set = apply_keymap_country(
            &country_option(),
            &keymaps_named(&["es"]),
            RegionArg::Pal,
            &mut values,
        );
        assert!(!set && values.is_empty());
    }

    #[test]
    fn a_machine_without_the_option_ignores_the_keymap_country() {
        let mut values = HashMap::new();
        apply_keymap_country(&[], &keymaps_named(&["sv"]), RegionArg::Pal, &mut values);
        assert!(values.is_empty());
    }

    #[test]
    fn the_shipped_keymaps_name_their_countries() {
        for name in builtin_keymaps::names() {
            let wanted = match name {
                "sv" => Some("se"),
                "de" | "es" | "fr" | "no" => Some(name),
                _ => None,
            };
            let file = app_config::parse_keymap(builtin_keymaps::find(name).unwrap()).unwrap();
            assert_eq!(file.country.as_deref(), wanted, "{name}");
        }
    }

    #[test]
    fn keymap_files_are_read_relative_to_the_config_and_errors_name_the_file() {
        let dir = std::env::temp_dir().join(format!("retroclawd-keymaps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.toml"),
            "layout = \"symbolic\"\n[keys]\nsemicolon = \"colon\"",
        )
        .unwrap();
        std::fs::write(dir.join("bad.toml"), "[hotkeys]\nreset = \"f1\"").unwrap();
        let config_path = dir.join("retroclawd.toml");
        let config = app_config::parse(
            "[input]\nkeymap = \"a.toml\"\n[machines.commodore-c64.input]\nkeymap = [\"a.toml\"]",
        )
        .unwrap();
        let mut args = args_with(&["--config", config_path.to_str().unwrap()]);
        let files = load_keymaps(&args, &config, "commodore-c64").unwrap();
        assert_eq!(files.len(), 2, "the global and the machine entry");
        assert!(
            files
                .iter()
                .all(|f| !f.upper && f.file.layout.as_deref() == Some("symbolic"))
        );
        assert!(files[0].label.ends_with("a.toml"));

        // A file given with --keymap is the highest layer, relative to the working directory.
        args.keymap = vec![dir.join("a.toml")];
        let files = load_keymaps(&args, &app_config::parse("").unwrap(), "commodore-c64").unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].upper);

        args.keymap = vec![dir.join("bad.toml")];
        let err =
            load_keymaps(&args, &app_config::parse("").unwrap(), "commodore-c64").unwrap_err();
        assert!(err.contains("bad.toml") && err.contains("hotkeys"), "{err}");
        args.keymap = vec![dir.join("missing.toml")];
        let err =
            load_keymaps(&args, &app_config::parse("").unwrap(), "commodore-c64").unwrap_err();
        assert!(
            err.contains("missing.toml") && err.contains("shipped keymaps"),
            "{err}"
        );
        // a name that is no file is a keymap shipped with the program; a file of that name wins
        args.keymap = vec![PathBuf::from("de")];
        let files = load_keymaps(&args, &app_config::parse("").unwrap(), "commodore-c64").unwrap();
        assert_eq!(files[0].file.layout.as_deref(), Some("symbolic"));
        std::fs::write(dir.join("sv"), "layout = \"positional\"").unwrap();
        args.keymap = vec![dir.join("sv")];
        let files = load_keymaps(&args, &app_config::parse("").unwrap(), "commodore-c64").unwrap();
        assert_eq!(files[0].file.layout.as_deref(), Some("positional"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn a_default_input_section_is_explained() {
        let config = app_config::parse("[default.input]\nlayout = \"symbolic\"").unwrap();
        let err = validate_app_config(&config).unwrap_err();
        assert!(
            err.contains("[input]") && err.contains("[default.input]"),
            "{err}"
        );
        let ok = app_config::parse("[input]\nlayout = \"symbolic\"").unwrap();
        assert!(validate_app_config(&ok).is_ok());
    }

    fn a_default_pads_section_is_explained() {
        let config = app_config::parse("[default.pads.1]\nsouth = \"x\"").unwrap();
        let err = validate_app_config(&config).unwrap_err();
        assert!(
            err.contains("[pads]") && err.contains("[default.pads]"),
            "{err}"
        );
        // Real pad sections are fine, and the machine's `pads` table is not
        // mistaken for a machine option.
        let ok = app_config::parse(
            "[pads.1]\nsouth = \"x\"\n[machines.commodore-c64.pads.2]\nstart = \"x\"",
        )
        .unwrap();
        assert!(validate_app_config(&ok).is_ok());
        assert!(!ok.machines["commodore-c64"].options.contains_key("pads"));
    }
    /// Merged (every check kept): `the_old_keymap_section_and_a_default_keys_section_are_explained`, `a_default_input_section_is_explained`, `a_default_pads_section_is_explained`.
    #[test]
    fn default_sections_are_explained() {
        the_old_keymap_section_and_a_default_keys_section_are_explained();
        a_default_input_section_is_explained();
        a_default_pads_section_is_explained();
    }

    #[test]
    fn flat_machine_section_options_are_validated_against_the_declared_schema() {
        let declared = [enum_option("tape_mode", "tape-mode", &["a", "b"], "a")];
        let config = app_config::parse(
            "[machines.amstrad-cpc464]\nshader = \"crt\"\ntape_mode = \"b\"\ntape_mdoe = \"a\"",
        )
        .unwrap();
        let options = &config.machines["amstrad-cpc464"].options;
        assert!(!options.contains_key("shader"));
        let error = validate_declared_option_keys(&declared, options, "cfg").unwrap_err();
        assert!(
            error.contains("tape_mdoe") && error.contains("max_fps"),
            "{error}"
        );

        let old_table =
            app_config::parse("[machines.amstrad-cpc464.options]\nrom = \"x\"").unwrap();
        let error = validate_declared_option_keys(
            &declared,
            &old_table.machines["amstrad-cpc464"].options,
            "cfg",
        )
        .unwrap_err();
        assert!(error.contains("nested `options` table is gone"), "{error}");
    }

    #[cfg(feature = "debug")]
    fn debug_log_shorthand_maps_output_then_level() {
        // The exact selector shape from a real bug report (relative Windows path).
        let runtime =
            apply_adapter_runtime(&[r"debug-log:.\output.log:debug".to_string()]).unwrap();
        let log = &runtime.debugger_list[0];
        assert_eq!(log.selector, "debug-log");
        let pairs: Vec<(&str, &adapter_api::DebugValue)> = log
            .options
            .iter()
            .map(|o| (o.key.as_str(), &o.value))
            .collect();
        assert_eq!(
            pairs,
            vec![
                (
                    "output",
                    &adapter_api::DebugValue::Text(r".\output.log".into())
                ),
                ("level", &adapter_api::DebugValue::Text("debug".into())),
            ]
        );
    }

    #[cfg(feature = "debug")]
    fn windows_drive_letters_stay_attached_to_their_path() {
        assert_eq!(
            split_adapter_tokens(r"C:\logs\out.log:debug"),
            vec![r"C:\logs\out.log".to_string(), "debug".to_string()]
        );
        assert_eq!(
            split_adapter_tokens("d:/x/out.log"),
            vec!["d:/x/out.log".to_string()]
        );
        // A one-letter token that isn't followed by a path separator is just
        // a token (e.g. a one-letter level/value).
        assert_eq!(
            split_adapter_tokens("a:b"),
            vec!["a".to_string(), "b".to_string()]
        );
        let runtime =
            apply_adapter_runtime(&[r"debug-log:C:\logs\out.log:debug".to_string()]).unwrap();
        let log = &runtime.debugger_list[0];
        assert_eq!(log.options[0].key, "output");
        assert_eq!(
            log.options[0].value,
            adapter_api::DebugValue::Text(r"C:\logs\out.log".into())
        );
        assert_eq!(log.options[1].key, "level");
    }
    /// Merged (every check kept): `debug_log_shorthand_maps_output_then_level`, `windows_drive_letters_stay_attached_to_their_path`.
    #[cfg(feature = "debug")]
    #[test]
    fn debug_log_shorthand() {
        debug_log_shorthand_maps_output_then_level();
        windows_drive_letters_stay_attached_to_their_path();
    }

    #[test]
    fn acsi_save_takes_a_target_and_a_file() {
        let ok = parse_acsi_save(&["0=a.img".to_string(), "7=dir/b.img".to_string()]).unwrap();
        assert_eq!(ok.len(), 2);
        assert_eq!(ok[1].0, 7);
        for bad in ["8=a.img", "x=a.img", "a.img", "0=", "-1=a"] {
            assert!(parse_acsi_save(&[bad.to_string()]).is_err(), "{bad}");
        }
    }

    #[test]
    fn disk_save_target_prefers_disk_save_then_writeback_then_nothing() {
        let a = args_with(&["--disk", "g.dsk", "--disk-save", "out.dsk"]);
        assert_eq!(
            disk_save_target(&a, "g.dsk"),
            Some(std::path::PathBuf::from("out.dsk"))
        );
        let a = args_with(&["--disk", "g.dsk", "--disk-writeback"]);
        assert_eq!(
            disk_save_target(&a, "g.dsk"),
            Some(std::path::PathBuf::from("g.dsk"))
        );
        let a = args_with(&["--disk", "g.dsk"]);
        assert_eq!(disk_save_target(&a, "g.dsk"), None, "default never writes");
    }

    #[test]
    fn tape_save_picks_its_format_from_the_extension() {
        let none = args_with(&[]);
        assert!(tape_save_policy(&none).unwrap().is_none());
        for (path, format) in [
            ("a.cdt", "cdt"),
            ("b.TZX", "tzx"),
            ("c.voc", "voc"),
            ("d.tap", "tap"),
            ("e.p", "p"),
            ("f.81", "81"),
            ("g.P81", "p81"),
        ] {
            let policy = tape_save_policy(&args_with(&["--tape-save", path]))
                .unwrap()
                .unwrap();
            assert_eq!(policy.format, format);
            assert_eq!(policy.save_to, std::path::PathBuf::from(path));
        }
        let error = tape_save_policy(&args_with(&["--tape-save", "out.wav"])).unwrap_err();
        assert!(error.contains(".cdt"), "{error}");
        assert!(tape_save_policy(&args_with(&["--tape-save", "noext"])).is_err());
    }

    #[test]
    fn disk_save_and_writeback_need_a_disk_and_exclude_each_other() {
        let try_parse = |flags: &[&str]| {
            let mut argv = vec!["retroclawd"];
            argv.extend_from_slice(flags);
            CommonArgs::try_parse_from(argv)
        };
        assert!(try_parse(&["--disk-save", "o.dsk"]).is_err(), "no --disk");
        // Writeback rewrites whichever disks were given (the check is `disk_writeback_needs_a_disk`).
        let needs = |flags: &[&str]| disk_writeback_needs_a_disk(&try_parse(flags).unwrap());
        assert!(needs(&["--disk-writeback"]).is_err(), "no disk at all");
        assert!(needs(&["--disk", "a.dsk", "--disk-writeback"]).is_ok());
        assert!(needs(&["--disk-b", "b.dsk", "--disk-writeback"]).is_ok());
        assert!(needs(&["--disk", "a.dsk"]).is_ok());
        assert!(
            try_parse(&["--disk-b-save", "o.dsk"]).is_err(),
            "no --disk-b"
        );
        assert!(
            try_parse(&[
                "--disk-b",
                "b.dsk",
                "--disk-b-save",
                "o.dsk",
                "--disk-writeback"
            ])
            .is_err(),
            "mutually exclusive"
        );
        assert!(try_parse(&["--disk-b", "b.dsk", "--disk-b-save", "o.dsk"]).is_ok());
        assert!(
            try_parse(&[
                "--disk",
                "g.dsk",
                "--disk-save",
                "o.dsk",
                "--disk-writeback"
            ])
            .is_err(),
            "mutually exclusive"
        );
        assert!(try_parse(&["--disk", "g.dsk", "--disk-writeback"]).is_ok());
    }

    #[test]
    fn a_wav_is_a_16_bit_pcm_riff_of_the_clamped_samples() {
        let stereo = wav_bytes(
            &[0.0, 0.5],
            machine::AudioFormat {
                channels: 2,
                sample_rate: 48_000,
            },
        );
        assert_eq!(u16::from_le_bytes([stereo[22], stereo[23]]), 2, "stereo");
        assert_eq!(
            u32::from_le_bytes(stereo[28..32].try_into().unwrap()),
            192_000,
            "byte rate"
        );
        assert_eq!(
            u16::from_le_bytes([stereo[32], stereo[33]]),
            4,
            "block align"
        );

        let wav = wav_bytes(&[0.0, 0.5, -1.0, 2.0], machine::AudioFormat::MONO);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1, "PCM");
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1, "mono");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 44_100);
        assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 16, "bits");
        assert_eq!(
            u32::from_le_bytes(wav[40..44].try_into().unwrap()),
            8,
            "data bytes"
        );
        let samples: Vec<i16> = wav[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(samples, [0, 16383, -32767, 32767], "clamped to -1..1");
        assert_eq!(
            u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize,
            wav.len() - 8
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn capture_at_parses_an_address_register_and_file() {
        let c = parse_capture_at("0xBB5A:A=out.txt").unwrap();
        assert_eq!(
            (c.addr, c.reg.as_str(), c.path.as_str()),
            (0xBB5A, "A", "out.txt")
        );
        assert_eq!(parse_capture_at("$FFD2:a=x").unwrap().addr, 0xFFD2);
        assert_eq!(parse_capture_at("16:A=x").unwrap().addr, 16);
        assert!(parse_capture_at("0xBB5A:A").is_err() && parse_capture_at("zz:A=x").is_err());
        let z80 = [("AF", 0x4182u64), ("BC", 0x1234)];
        assert_eq!(register_byte(&z80, "A"), Some(0x41));
        assert_eq!(register_byte(&z80, "f"), Some(0x82));
        assert_eq!(register_byte(&z80, "C"), Some(0x34));
        assert_eq!(
            register_byte(&[("A", 0x1FF)], "A"),
            Some(0xFF),
            "an exact name wins (6502)"
        );
        assert_eq!(register_byte(&z80, "X"), None);
        assert!(
            CommonArgs::try_parse_from([
                "retroclawd",
                "sinclair-zx81",
                "--headless",
                "--capture-at",
                "0:A=x"
            ])
            .is_err(),
            "needs --frames"
        );
    }

    fn dump_audio_needs_frames() {
        let try_parse = |flags: &[&str]| {
            let mut argv = vec!["retroclawd", "sinclair-zx81"];
            argv.extend_from_slice(flags);
            CommonArgs::try_parse_from(argv)
        };
        assert!(try_parse(&["--headless", "--dump-audio", "a.wav"]).is_err());
        assert!(try_parse(&["--headless", "--frames", "5", "--dump-audio", "a.wav"]).is_ok());
    }

    #[test]
    fn video_out_needs_frames_and_its_options_need_video_out() {
        let try_parse = |flags: &[&str]| {
            let mut argv = vec!["retroclawd", "sinclair-zx81"];
            argv.extend_from_slice(flags);
            CommonArgs::try_parse_from(argv)
        };
        assert!(try_parse(&["--headless", "--video-out", "a.avi"]).is_err());
        let ok = try_parse(&[
            "--headless",
            "--frames",
            "9",
            "--video-out",
            "a.avi",
            "--video-from",
            "2",
            "--video-frames",
            "4",
            "--video-scale",
            "3",
        ])
        .unwrap();
        assert_eq!(
            (ok.video_from, ok.video_frames, ok.video_scale),
            (2, Some(4), 3)
        );
        assert!(try_parse(&["--headless", "--frames", "9", "--video-from", "2"]).is_err());
        assert!(
            try_parse(&[
                "--headless",
                "--frames",
                "9",
                "--video-out",
                "a.avi",
                "--video-scale",
                "0"
            ])
            .is_err()
        );
        assert_eq!(
            try_parse(&["--headless", "--frames", "9", "--video-out", "a.avi"])
                .unwrap()
                .video_scale,
            1
        );
    }

    fn frames_is_headless_only_and_excludes_max_cycles() {
        let try_parse = |flags: &[&str]| {
            let mut argv = vec!["retroclawd"];
            argv.extend_from_slice(flags);
            CommonArgs::try_parse_from(argv)
        };
        assert!(try_parse(&["--frames", "50"]).is_err(), "needs --headless");
        assert!(
            try_parse(&["--headless", "--frames", "50", "--max-cycles", "9"]).is_err(),
            "mutually exclusive"
        );
        let args = try_parse(&["--headless", "--frames", "50"]).unwrap();
        assert_eq!(args.frames, Some(50));
    }

    fn type_needs_frames_and_type_after_needs_type() {
        let try_parse = |flags: &[&str]| {
            let mut argv = vec!["retroclawd"];
            argv.extend_from_slice(flags);
            CommonArgs::try_parse_from(argv)
        };
        assert!(
            try_parse(&["--headless", "--type", "RUN"]).is_err(),
            "--type needs --frames: a run that stops at the first HALT never reaches the prompt"
        );
        assert!(
            try_parse(&["--frames", "50", "--type", "RUN"]).is_err(),
            "needs --headless"
        );
        assert!(
            try_parse(&["--headless", "--frames", "50", "--type-after", "9"]).is_err(),
            "--type-after without --type"
        );
        let args = try_parse(&["--headless", "--frames", "400", "--type", "RUN"]).unwrap();
        assert_eq!(args.type_text.as_deref(), Some("RUN"));
        assert_eq!(args.type_after, 150, "default");
        let args = try_parse(&[
            "--headless",
            "--frames",
            "900",
            "--type",
            "RUN",
            "--type-after",
            "500",
        ])
        .unwrap();
        assert_eq!(args.type_after, 500);
        assert_eq!(
            args.type_delay, None,
            "defaults to the configuration's paste delay"
        );
        let args = try_parse(&[
            "--headless",
            "--frames",
            "900",
            "--type",
            "RUN",
            "--type-delay",
            "160",
        ])
        .unwrap();
        assert_eq!(args.type_delay, Some(160));
        assert!(
            try_parse(&["--headless", "--frames", "9", "--type-delay", "160"]).is_err(),
            "--type-delay without --type"
        );
    }
    /// Merged (every check kept): `dump_audio_needs_frames`, `frames_is_headless_only_and_excludes_max_cycles`, `type_needs_frames_and_type_after_needs_type`.
    #[test]
    fn options_that_need_frames() {
        dump_audio_needs_frames();
        frames_is_headless_only_and_excludes_max_cycles();
        type_needs_frames_and_type_after_needs_type();
    }

    #[test]
    fn typed_text_understands_backslash_n_and_backslash_backslash() {
        assert_eq!(unescape_typed("RUN\\n"), "RUN\n");
        assert_eq!(unescape_typed("A\\\\B"), "A\\B");
        assert_eq!(
            unescape_typed("a\\qb"),
            "a\\qb",
            "an unknown escape is kept"
        );
        assert_eq!(
            unescape_typed("end\\"),
            "end\\",
            "a trailing backslash is kept"
        );
        assert_eq!(unescape_typed("plain"), "plain");
    }

    #[cfg(not(any(
        feature = "variant-arcade",
        feature = "variant-console",
        feature = "variant-home"
    )))]
    #[test]
    fn a_rom_option_names_the_game_on_a_console_and_not_on_a_home_computer() {
        let options = |values: &[(&str, &str)], roms: &[(&str, &str)]| ResolvedMachineOptions {
            values: values
                .iter()
                .map(|(k, v)| (k.to_string(), DebugValue::Text(v.to_string())))
                .collect(),
            rom_paths: roms
                .iter()
                .map(|(k, v)| (k.to_string(), PathBuf::from(v)))
                .collect(),
            missing_files: Vec::new(),
        };
        let name = |machine, options: &ResolvedMachineOptions| {
            let game = game_option(machine, options);
            let args = CommonArgs::parse_from(["rcd"]);
            running_title(&args, None, game.as_ref()).map(|t| t.name)
        };
        let rom = options(
            &[],
            &[("rom_bios", "bios.bin"), ("rom", "no/Alien Storm.md")],
        );
        assert_eq!(name("sega-genesis", &rom).as_deref(), Some("Alien Storm"));
        for machine in ["atari-st", "sinclair-zx-spectrum", "amstrad-cpc6128"] {
            assert_eq!(name(machine, &rom), None, "{machine}");
        }
        let cartridge = options(&[], &[("rom", "no/Burnin Rubber.cpr")]);
        assert_eq!(
            name("amstrad-cpc6128plus", &cartridge).as_deref(),
            Some("Burnin Rubber")
        );
        let disc = options(&[("disc", "cd/Lunar.cue")], &[("rom_bios", "bios.bin")]);
        assert_eq!(name("sega-cd", &disc).as_deref(), Some("Lunar"));
        assert_eq!(
            name("sega-cd", &options(&[], &[("rom_bios", "b.bin")])),
            None
        );
    }

    #[test]
    fn what_was_loaded_on_the_command_line_gives_the_title() {
        let title = |line: &[&str], media: Option<&str>| {
            let args = CommonArgs::parse_from([&["rcd"], line].concat());
            running_title(&args, media, None).map(|t| (t.name, t.source))
        };
        use emu_thread::TitleSource::{Disk, Other, Tape};
        let named = |name: &str, source| Some((name.to_string(), source));
        assert_eq!(title(&[], None), None);
        assert_eq!(
            title(&["--disk", "no/Elite.d64"], None),
            named("Elite", Disk)
        );
        assert_eq!(
            title(&["--tape", "no/Elite.tap"], None),
            named("Elite", Tape)
        );
        assert_eq!(title(&[], Some("no/Elite.dsk")), named("Elite", Disk));
        // A disk in a machine with a cartridge (a fast loader) is what runs.
        assert_eq!(
            title(&["--cartridge", "no/ar6.crt", "--disk", "no/Zak.d64"], None),
            named("Zak", Disk)
        );
        assert_eq!(
            title(&["--cartridge", "no/Hero.crt"], None),
            named("Hero", Other)
        );
    }

    fn resolved_with_media(media: Option<&str>) -> Resolved {
        Resolved {
            machine_id: "commodore-c64".to_string(),
            region: RegionArg::Pal,
            media: media.map(str::to_string),
            tape_speed: 1,
        }
    }

    fn run_requested() -> HashMap<String, DebugValue> {
        let mut options = HashMap::new();
        options.insert("run".to_string(), DebugValue::Bool(true));
        options
    }

    #[test]
    fn resolve_auto_run_profile_returns_none_when_run_was_not_requested() {
        let args = args_with(&[]);
        let resolved = resolved_with_media(None);
        assert_eq!(
            resolve_auto_run_profile(&args, &resolved, &HashMap::new()).unwrap(),
            None
        );
    }

    fn c128_resolved() -> Resolved {
        Resolved {
            machine_id: "commodore-c128".to_string(),
            ..resolved_with_media(None)
        }
    }

    #[test]
    fn resolve_auto_run_profile_picks_the_c128_startup_command_by_mode_and_media() {
        let mut c64_mode = run_requested();
        c64_mode.insert("mode".to_string(), DebugValue::Text("c64".to_string()));
        let disk = args_with(&["--disk", "game.d64"]);
        let prg = args_with(&["--program", "game.prg"]);
        let pick = |args: &CommonArgs, options: &HashMap<String, DebugValue>| {
            resolve_auto_run_profile(args, &c128_resolved(), options).unwrap()
        };
        assert_eq!(
            pick(&disk, &run_requested()),
            Some(gui::AutoRunProfile::C128Disk)
        );
        assert_eq!(
            pick(&disk, &c64_mode),
            Some(gui::AutoRunProfile::C128C64Disk)
        );
        assert_eq!(
            pick(&prg, &run_requested()),
            Some(gui::AutoRunProfile::C128Run)
        );
        assert_eq!(pick(&prg, &c64_mode), Some(gui::AutoRunProfile::C64Run));
        let tape = args_with(&["--tape", "x.tap"]);
        assert!(resolve_auto_run_profile(&tape, &c128_resolved(), &run_requested()).is_err());
    }

    fn resolve_auto_run_profile_picks_c64_load_for_an_attached_d64_disk() {
        let args = args_with(&["--disk", "game.d64"]);
        let resolved = resolved_with_media(None);
        assert_eq!(
            resolve_auto_run_profile(&args, &resolved, &run_requested()).unwrap(),
            Some(gui::AutoRunProfile::C64Load)
        );
    }

    fn resolve_auto_run_profile_picks_c64_load_for_an_attached_d71_disk() {
        let args = args_with(&["--disk", "game.d71"]);
        let resolved = resolved_with_media(None);
        assert_eq!(
            resolve_auto_run_profile(&args, &resolved, &run_requested()).unwrap(),
            Some(gui::AutoRunProfile::C64Load)
        );
    }

    fn resolve_auto_run_profile_picks_c64_load_for_an_attached_d81_disk() {
        let args = args_with(&["--disk", "game.d81"]);
        let resolved = resolved_with_media(None);
        assert_eq!(
            resolve_auto_run_profile(&args, &resolved, &run_requested()).unwrap(),
            Some(gui::AutoRunProfile::C64Load)
        );
    }

    fn resolve_auto_run_profile_picks_c64_run_for_a_prg_program() {
        let args = args_with(&["--program", "game.prg"]);
        let resolved = resolved_with_media(None);
        assert_eq!(
            resolve_auto_run_profile(&args, &resolved, &run_requested()).unwrap(),
            Some(gui::AutoRunProfile::C64Run)
        );
    }

    #[test]
    fn the_renamed_sega_ids_still_select_their_machines() {
        let argv = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            prescan_machine_arg(&argv(&["rcd", "genesis", "--rom", "x"])).as_deref(),
            Some("sega-genesis")
        );
        assert_eq!(
            prescan_machine_arg(&argv(&["rcd", "SegaCD"])).as_deref(),
            Some("sega-cd")
        );
        assert_eq!(
            prescan_machine_arg(&argv(&["rcd", "sega-cd"])).as_deref(),
            Some("sega-cd")
        );
        assert_eq!(
            prescan_machine_arg(&argv(&["rcd", "commodore-c64"])).as_deref(),
            Some("commodore-c64")
        );
    }

    #[test]
    fn resolve_auto_run_profile_picks_vic20_run_for_a_prg_and_refuses_a_disk() {
        let mut resolved = resolved_with_media(None);
        resolved.machine_id = "commodore-vic20".to_string();
        assert_eq!(
            resolve_auto_run_profile(
                &args_with(&["--program", "game.prg"]),
                &resolved,
                &run_requested()
            )
            .unwrap(),
            Some(gui::AutoRunProfile::Vic20Run)
        );
        assert!(
            resolve_auto_run_profile(
                &args_with(&["--disk", "game.d64"]),
                &resolved,
                &run_requested()
            )
            .is_err()
        );
    }

    fn resolve_auto_run_profile_picks_c64_run_for_a_t64_tape() {
        let args = args_with(&["--tape", "game.t64"]);
        let resolved = resolved_with_media(None);
        assert_eq!(
            resolve_auto_run_profile(&args, &resolved, &run_requested()).unwrap(),
            Some(gui::AutoRunProfile::C64Run)
        );
    }
    /// Merged (every check kept): `resolve_auto_run_profile_picks_c64_load_for_an_attached_d64_disk`, `resolve_auto_run_profile_picks_c64_load_for_an_attached_d71_disk`, `resolve_auto_run_profile_picks_c64_load_for_an_attached_d81_disk`, `resolve_auto_run_profile_picks_c64_run_for_a_prg_program`, `resolve_auto_run_profile_picks_c64_run_for_a_t64_tape`.
    #[test]
    fn resolve_auto_run_profile_for_c64_media() {
        resolve_auto_run_profile_picks_c64_load_for_an_attached_d64_disk();
        resolve_auto_run_profile_picks_c64_load_for_an_attached_d71_disk();
        resolve_auto_run_profile_picks_c64_load_for_an_attached_d81_disk();
        resolve_auto_run_profile_picks_c64_run_for_a_prg_program();
        resolve_auto_run_profile_picks_c64_run_for_a_t64_tape();
    }

    #[test]
    fn resolve_auto_run_profile_types_load_then_run_for_a_c64_tap_cassette() {
        let args = args_with(&["--tape", "game.tap"]);
        let resolved = resolved_with_media(None);
        assert_eq!(
            resolve_auto_run_profile(&args, &resolved, &run_requested()).unwrap(),
            Some(gui::AutoRunProfile::C64Tape)
        );
    }

    #[test]
    fn resolve_auto_run_profile_rejects_more_than_one_media_source() {
        let args = args_with(&["--program", "a.prg", "--disk", "b.d64"]);
        let resolved = resolved_with_media(None);
        let err = resolve_auto_run_profile(&args, &resolved, &run_requested()).unwrap_err();
        assert!(err.contains("ambiguous"), "got: {err}");
    }

    fn bool_option(key: &str, flag: &str) -> MachineOptionInfo {
        MachineOptionInfo {
            key: key.to_string(),
            flag: flag.to_string(),
            short: None,
            kind: MachineOptionKind::Bool,
            default: Some(DebugValue::Bool(false)),
            required: false,
            description: String::new(),
        }
    }

    fn enum_option(key: &str, flag: &str, choices: &[&str], default: &str) -> MachineOptionInfo {
        MachineOptionInfo {
            key: key.to_string(),
            flag: flag.to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: choices.iter().map(|s| s.to_string()).collect(),
            },
            default: Some(DebugValue::Text(default.to_string())),
            required: false,
            description: String::new(),
        }
    }

    fn required_file_option(key: &str, flag: &str) -> MachineOptionInfo {
        MachineOptionInfo {
            key: key.to_string(),
            flag: flag.to_string(),
            short: None,
            kind: MachineOptionKind::File,
            default: None,
            required: true,
            description: String::new(),
        }
    }

    fn file_set_option(key: &str, flag: &str) -> MachineOptionInfo {
        MachineOptionInfo {
            key: key.to_string(),
            flag: flag.to_string(),
            short: None,
            kind: MachineOptionKind::FileSet {
                min_index: 1,
                max_index: 15,
            },
            default: None,
            required: false,
            description: String::new(),
        }
    }

    fn matches_for(declared: &[MachineOptionInfo], argv: &[&str]) -> clap::ArgMatches {
        let cmd = build_command(Some("test-machine"), declared);
        cmd.get_matches_from(argv)
    }

    #[test]
    fn resolve_prefers_cli_flag_over_game_config_over_app_config_over_default() {
        let info = enum_option("tape_mode", "tape-mode", &["caprice", "zesarux"], "caprice");
        let declared = [info.clone()];

        // Nothing given anywhere: falls through to the adapter's own default.
        let matches = matches_for(&declared, &["retroclawd"]);
        let empty = HashMap::new();
        let resolved = resolve_one_machine_option(&info, &matches, &empty, &empty).unwrap();
        assert!(matches!(
            resolved,
            Some(ResolvedOption::Scalar(DebugValue::Text(t))) if t == "caprice"
        ));

        // app-config only: wins over the default.
        let mut app_config_options = HashMap::new();
        app_config_options.insert(
            "tape_mode".to_string(),
            toml::Value::String("zesarux".to_string()),
        );
        let resolved =
            resolve_one_machine_option(&info, &matches, &empty, &app_config_options).unwrap();
        assert!(matches!(
            resolved,
            Some(ResolvedOption::Scalar(DebugValue::Text(t))) if t == "zesarux"
        ));

        // game-config wins over app-config.
        let mut game_config_options = HashMap::new();
        game_config_options.insert(
            "tape_mode".to_string(),
            toml::Value::String("caprice".to_string()),
        );
        let resolved =
            resolve_one_machine_option(&info, &matches, &game_config_options, &app_config_options)
                .unwrap();
        assert!(matches!(
            resolved,
            Some(ResolvedOption::Scalar(DebugValue::Text(t))) if t == "caprice"
        ));

        // An explicit CLI flag wins over everything else.
        let matches = matches_for(&declared, &["retroclawd", "--tape-mode", "zesarux"]);
        let resolved =
            resolve_one_machine_option(&info, &matches, &game_config_options, &app_config_options)
                .unwrap();
        assert!(matches!(
            resolved,
            Some(ResolvedOption::Scalar(DebugValue::Text(t))) if t == "zesarux"
        ));
    }

    #[test]
    fn resolve_bool_flag_only_ever_forces_true_never_false() {
        let info = bool_option("turbosound", "turbosound");
        let declared = [info.clone()];
        let empty = HashMap::new();

        let matches = matches_for(&declared, &["retroclawd", "--turbosound"]);
        let resolved = resolve_one_machine_option(&info, &matches, &empty, &empty).unwrap();
        assert!(matches!(
            resolved,
            Some(ResolvedOption::Scalar(DebugValue::Bool(true)))
        ));

        // Absent flag falls through to the declared default (false).
        let matches = matches_for(&declared, &["retroclawd"]);
        let resolved = resolve_one_machine_option(&info, &matches, &empty, &empty).unwrap();
        assert!(matches!(
            resolved,
            Some(ResolvedOption::Scalar(DebugValue::Bool(false)))
        ));
    }

    #[test]
    fn resolve_file_option_reads_cli_path_into_rom_path() {
        let info = required_file_option("rom", "rom");
        let declared = [info.clone()];
        let empty = HashMap::new();
        let matches = matches_for(&declared, &["retroclawd", "--rom", "game.rom"]);
        let resolved = resolve_one_machine_option(&info, &matches, &empty, &empty).unwrap();
        match resolved {
            Some(ResolvedOption::RomPath(path)) => {
                assert_eq!(path, PathBuf::from("game.rom"));
            }
            other => panic!("expected RomPath, got {other:?}"),
        }
    }

    #[test]
    fn resolve_file_set_option_parses_repeatable_n_equals_path() {
        let info = file_set_option("rom_slot", "rom-slot");
        let declared = [info.clone()];
        let empty = HashMap::new();
        let matches = matches_for(
            &declared,
            &[
                "retroclawd",
                "--rom-slot",
                "4=extra.rom",
                "--rom-slot",
                "7=amsdos.rom",
            ],
        );
        let resolved = resolve_one_machine_option(&info, &matches, &empty, &empty).unwrap();
        match resolved {
            Some(ResolvedOption::RomPathSet(mut entries)) => {
                entries.sort_by_key(|(slot, _)| *slot);
                assert_eq!(
                    entries,
                    vec![
                        (4, PathBuf::from("extra.rom")),
                        (7, PathBuf::from("amsdos.rom")),
                    ]
                );
            }
            other => panic!("expected RomPathSet, got {other:?}"),
        }
    }

    #[test]
    fn resolve_machine_options_errors_on_missing_required_option() {
        let declared = vec![required_file_option("rom", "rom")];
        let matches = matches_for(&declared, &["retroclawd"]);
        let empty = HashMap::new();
        let err = resolve_machine_options(
            "amstrad-cpc6128",
            &declared,
            &matches,
            &empty,
            &empty,
            false,
        )
        .expect_err("missing required rom should error");
        assert!(err.contains("missing required option \"rom\""));
        assert!(err.contains("amstrad-cpc6128"));
    }

    #[test]
    fn a_missing_required_file_can_be_deferred_to_the_firmware_lookup() {
        let declared = vec![required_file_option("rom", "rom")];
        let matches = matches_for(&declared, &["retroclawd"]);
        let empty = HashMap::new();
        let resolved =
            resolve_machine_options("amstrad-cpc6128", &declared, &matches, &empty, &empty, true)
                .expect("deferred, not an error");
        assert_eq!(resolved.missing_files.len(), 1);
        assert_eq!(resolved.missing_files[0].key, "rom");
        let err = missing_option_error("amstrad-cpc6128", &resolved.missing_files[0]);
        assert!(err.contains("--firmware auto"), "{err}");
    }

    #[test]
    fn the_firmware_mode_comes_from_the_flag_then_the_config() {
        let mut romm = app_config::RommConfig::default();
        assert!(resolve_firmware_mode(None, &romm).unwrap() == FirmwareMode::Off);
        romm.firmware = Some("auto".into());
        assert!(resolve_firmware_mode(None, &romm).unwrap() == FirmwareMode::Auto);
        assert!(
            resolve_firmware_mode(Some(FirmwareMode::Off), &romm).unwrap() == FirmwareMode::Off
        );
        romm.firmware = Some("sometimes".into());
        assert!(resolve_firmware_mode(None, &romm).is_err());
    }

    #[test]
    fn resolve_machine_options_rejects_unknown_config_key_with_available_list() {
        let declared = vec![bool_option("turbosound", "turbosound")];
        let matches = matches_for(&declared, &["retroclawd"]);
        let mut game_config_options = HashMap::new();
        game_config_options.insert("typo_key".to_string(), toml::Value::Boolean(true));
        let empty = HashMap::new();
        let err = resolve_machine_options(
            "sinclair-zx-spectrum-128",
            &declared,
            &matches,
            &game_config_options,
            &empty,
            false,
        )
        .expect_err("unknown option key should error");
        assert!(err.contains("unknown option \"typo_key\""));
        assert!(err.contains("turbosound"));
    }

    #[test]
    fn resolve_machine_options_splits_scalar_values_from_rom_paths() {
        let declared = vec![
            required_file_option("rom", "rom"),
            bool_option("turbosound", "turbosound"),
        ];
        let matches = matches_for(
            &declared,
            &["retroclawd", "--rom", "game.rom", "--turbosound"],
        );
        let empty = HashMap::new();
        let resolved = resolve_machine_options(
            "sinclair-zx-spectrum-128",
            &declared,
            &matches,
            &empty,
            &empty,
            false,
        )
        .expect("resolution should succeed");
        assert_eq!(
            resolved.rom_paths,
            vec![("rom".to_string(), PathBuf::from("game.rom"))]
        );
        assert_eq!(
            resolved.values.get("turbosound"),
            Some(&DebugValue::Bool(true))
        );
    }

    #[test]
    fn prg_goes_to_the_adapter_when_the_profile_declares_program() {
        let kinds = [MediaKind::Disk, MediaKind::Program];
        let st = &CpuFamily::M68k;
        assert!(program_goes_to_adapter("hello.prg", &kinds, st));
        assert!(program_goes_to_adapter("HELLO.PRG", &kinds, st));
        assert!(program_goes_to_adapter("a/b/tool.ttp", &kinds, st));
        assert!(program_goes_to_adapter("x.tos", &kinds, st));
        assert!(
            !program_goes_to_adapter("blob.bin", &kinds, st),
            "only GEMDOS programs"
        );
        assert!(!program_goes_to_adapter("noextension", &kinds, st));
    }

    #[test]
    fn a_6502_machines_prg_stays_a_load_address_and_bytes_even_when_it_declares_program() {
        // The VIC-20 declares `Program` and wants the host to read the load address from the header.
        let kinds = [MediaKind::Program, MediaKind::Tape];
        assert!(!program_goes_to_adapter(
            "pattern.prg",
            &kinds,
            &CpuFamily::Mos6502
        ));
        assert!(!program_goes_to_adapter(
            "pattern.prg",
            &kinds,
            &CpuFamily::Z80
        ));
    }

    #[test]
    fn prg_keeps_the_c64_path_when_it_does_not() {
        let kinds = [MediaKind::Disk, MediaKind::Tape];
        assert!(!program_goes_to_adapter(
            "hello.prg",
            &kinds,
            &CpuFamily::M68k
        ));
        assert!(!program_goes_to_adapter("hello.prg", &[], &CpuFamily::M68k));
        // And the C64 path still reads the load address from the header.
        let (org, loaded) =
            resolve_program_load("game.prg", vec![0x01, 0x08, 0xAA], 0x4000).unwrap();
        assert_eq!((org, loaded), (0x0801, vec![0xAA]));
    }

    fn resolve_program_load_uses_org_verbatim_for_a_non_prg_extension() {
        let bytes = vec![0xEA, 0xEA, 0xEA];
        let (org, loaded) = resolve_program_load("test.bin", bytes.clone(), 0x4000).unwrap();
        assert_eq!(org, 0x4000);
        assert_eq!(loaded, bytes);
    }

    #[test]
    fn resolve_program_load_reads_the_real_two_byte_header_for_a_prg_file() {
        // Real .prg layout: load address low byte, high byte, then the
        // program bytes -- $0801 (the real, standard BASIC start address)
        // followed by 3 bytes of payload.
        let bytes = vec![0x01, 0x08, 0xAA, 0xBB, 0xCC];
        let (org, loaded) = resolve_program_load("game.prg", bytes, 0x4000).unwrap();
        assert_eq!(
            org, 0x0801,
            "--org must be ignored in favor of the real header"
        );
        assert_eq!(loaded, vec![0xAA, 0xBB, 0xCC]);
    }

    fn resolve_program_load_extension_check_is_case_insensitive() {
        let bytes = vec![0x00, 0xC0, 0x42];
        let (org, loaded) = resolve_program_load("GAME.PRG", bytes, 0x4000).unwrap();
        assert_eq!(org, 0xC000);
        assert_eq!(loaded, vec![0x42]);
    }

    fn resolve_program_load_allows_a_header_only_prg_with_zero_program_bytes() {
        let bytes = vec![0x00, 0x80];
        let (org, loaded) = resolve_program_load("empty.prg", bytes, 0x4000).unwrap();
        assert_eq!(org, 0x8000);
        assert!(loaded.is_empty());
    }
    /// Merged (every check kept): `resolve_program_load_uses_org_verbatim_for_a_non_prg_extension`, `resolve_program_load_extension_check_is_case_insensitive`, `resolve_program_load_allows_a_header_only_prg_with_zero_program_bytes`.
    #[test]
    fn resolve_program_load_accepts_edge_cases() {
        resolve_program_load_uses_org_verbatim_for_a_non_prg_extension();
        resolve_program_load_extension_check_is_case_insensitive();
        resolve_program_load_allows_a_header_only_prg_with_zero_program_bytes();
    }

    fn p00(prg: &[u8]) -> Vec<u8> {
        let mut file = b"C64File\0".to_vec();
        file.extend_from_slice(&[b"HELLO".as_slice(), &[0; 11]].concat()); // 16-byte name
        file.extend_from_slice(&[0, 0]); // zero byte + REL record size
        assert_eq!(file.len(), P00_HEADER_LEN);
        file.extend_from_slice(prg);
        file
    }

    #[test]
    fn resolve_program_load_strips_the_pc64_header_from_a_p00_file() {
        let file = p00(&[0x01, 0x08, 0xAA, 0xBB]);
        let (org, loaded) = resolve_program_load("game.p00", file.clone(), 0x4000).unwrap();
        assert_eq!((org, loaded), (0x0801, vec![0xAA, 0xBB]));
        // p01..p99 are the same container; the check ignores case.
        assert!(resolve_program_load("GAME.P07", file, 0x4000).is_ok());
    }

    fn resolve_program_load_rejects_a_p00_without_the_header_or_a_load_address() {
        let err = resolve_program_load("x.p00", vec![0x01, 0x08, 0xAA], 0x4000).unwrap_err();
        assert!(err.contains("PC64"), "{err}");
        let mut headerless = p00(&[]);
        headerless.truncate(P00_HEADER_LEN + 1);
        assert!(resolve_program_load("x.p00", headerless, 0x4000).is_err());
        // s00/u00/r00 are not programs and pass through untouched.
        let (org, bytes) = resolve_program_load("x.s00", vec![1, 2, 3], 0x4000).unwrap();
        assert_eq!((org, bytes), (0x4000, vec![1, 2, 3]));
    }

    fn resolve_program_load_rejects_a_prg_file_too_short_to_hold_a_load_address() {
        let err = resolve_program_load("bad.prg", vec![0x01], 0x4000).unwrap_err();
        assert!(err.contains("too short"));
    }
    /// Merged (every check kept): `resolve_program_load_rejects_a_p00_without_the_header_or_a_load_address`, `resolve_program_load_rejects_a_prg_file_too_short_to_hold_a_load_address`.
    #[test]
    fn resolve_program_load_rejects_short_files() {
        resolve_program_load_rejects_a_p00_without_the_header_or_a_load_address();
        resolve_program_load_rejects_a_prg_file_too_short_to_hold_a_load_address();
    }

    #[test]
    fn a_game_config_names_the_machine_before_clap_runs() {
        let dir = std::env::temp_dir().join(format!("retroclawd-prescan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("g.toml");
        std::fs::write(&file, "machine = \"c64\"\n").unwrap();
        let path = file.to_string_lossy().to_string();
        let argv = |v: &[&str]| -> Vec<OsString> { v.iter().map(OsString::from).collect() };
        assert_eq!(
            prescan_machine_arg(&argv(&["retroclawd", "--game-config", &path])),
            Some("commodore-c64".to_string())
        );
        assert_eq!(
            prescan_machine_arg(&argv(&["retroclawd", &format!("--game-config={path}")])),
            Some("commodore-c64".to_string())
        );
        // A positional machine still wins; a missing file is left to the real load.
        assert_eq!(
            prescan_machine_arg(&argv(&[
                "retroclawd",
                "amstrad-cpc464",
                "--game-config",
                &path
            ])),
            Some("amstrad-cpc464".to_string())
        );
        assert_eq!(
            prescan_machine_arg(&argv(&["retroclawd", "--game-config", "/nonexistent.toml"])),
            None
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod mouse_tests {
    use super::*;

    #[test]
    fn only_a_machine_with_a_mouse_captures_it() {
        let none = HashMap::new();
        for id in [
            "atari-st",
            "atari-mega-st",
            "atari-ste",
            "amiga-1200",
            "sharp-x68000",
        ] {
            assert!(uses_mouse(id, &none), "{id}");
        }
        for id in ["atari-800", "sega-genesis", "commodore-c64"] {
            assert!(!uses_mouse(id, &none), "{id}");
        }
        let option = |key: &str, value: DebugValue| HashMap::from([(key.to_string(), value)]);
        let text = |v: &str| DebugValue::Text(v.to_string());
        assert!(uses_mouse(
            "commodore-c64",
            &option("mouse", text("1351-port1"))
        ));
        assert!(!uses_mouse("commodore-c64", &option("mouse", text("off"))));
        assert!(uses_mouse(
            "commodore-c128",
            &option("mouse", text("lightpen"))
        ));
        assert!(uses_mouse("sega-genesis", &option("port1", text("mouse"))));
        assert!(uses_mouse(
            "amstrad-cpc6128",
            &option("amx_mouse", DebugValue::Bool(true))
        ));
    }
}

#[cfg(test)]
mod value_name_tests {
    use super::*;

    #[test]
    fn every_option_names_its_value() {
        let cmd = <CommonArgs as clap::CommandFactory>::command();
        for arg in cmd
            .get_arguments()
            .filter(|a| a.get_action().takes_values())
        {
            let named = arg.get_value_names().is_some() || !arg.get_possible_values().is_empty();
            assert!(named, "--{} has no value name", arg.get_id());
        }
    }

    #[test]
    fn machine_option_hints_use_the_same_words_as_the_global_options() {
        assert_eq!(machine_option_value_hint(&MachineOptionKind::File), "FILE");
        assert_eq!(
            machine_option_value_hint(&MachineOptionKind::Bool),
            "true|false"
        );
        let set = MachineOptionKind::FileSet {
            min_index: 1,
            max_index: 15,
        };
        assert_eq!(
            machine_option_value_hint(&set),
            "N=FILE, N=1-15, repeatable"
        );
    }
}
