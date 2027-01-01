//! What starting a machine with a file means, shared by every player: which load address a program has, whether the host or the
//! machine unpacks it, what `--run` types for it, and the settings a file's name implies.

use std::collections::HashMap;
use std::path::Path;

use adapter_api::{
    BinaryBlob, CpuFamily, DebugValue, MachineCreateRequest, MachineOptionInfo, MachineOptionKind,
    MediaKind,
};
use machine::Region;

use crate::controls::autorun::{AutoRunProfile, cpc_run_file};
use crate::{adapter_bridge, inputs};

/// The header of a PC64 `.p00` file.
pub const P00_HEADER_LEN: usize = 26;

/// `p00`..`p99` -- PC64's program container (`s00`/`u00`/`r00` are SEQ/USR/REL
/// files, not programs).
pub fn is_p00_extension(extension: &str) -> bool {
    extension.len() == 3
        && extension.starts_with('p')
        && extension[1..].bytes().all(|b| b.is_ascii_digit())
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
pub fn resolve_program_load(
    path: &str,
    bytes: Vec<u8>,
    org: u16,
) -> Result<(u16, Vec<u8>), String> {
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
pub fn program_goes_to_adapter(name: &str, media_kinds: &[MediaKind], cpu: &CpuFamily) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    *cpu == CpuFamily::M68k
        && media_kinds.contains(&MediaKind::Program)
        && matches!(extension.as_str(), "prg" | "tos" | "ttp")
}

pub fn region_name(region: Region) -> &'static str {
    match region {
        Region::Pal => "pal",
        Region::Ntsc => "ntsc",
        Region::Japan => "japan",
    }
}

pub fn build_machine_from_rom_blobs(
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

/// The file `--run` should type for a CPC disk: read from the disk's own catalogue (`cpc_run_file` picks). `None` when
/// the disk cannot be read or has no files, which leaves the fixed `RUN"DISC"`.
pub fn cpc_disk_run_file(source: &str) -> Option<String> {
    let loaded = inputs::load(source).ok()?;
    let disk = dsk::parse(&loaded.bytes).ok()?;
    let catalogue = dsk::cpm::Cpm::open(disk).ok()?.files().ok()?;
    let names: Vec<String> = catalogue
        .into_iter()
        .filter(|f| f.user == 0)
        .map(|f| f.name)
        .collect();
    cpc_run_file(&names)
}

/// Whether the machine has a mouse (or a paddle or light pen, moved by one) plugged in: built in on the Atari ST, the Amiga and the X68000, an option
/// elsewhere.
pub fn uses_mouse(machine_id: &str, options: &HashMap<String, DebugValue>) -> bool {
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

/// A cartridge dump without a header does not say which television it is for. A machine that offers `auto-pal` for its
/// `tv` option gets it, unless the user chose a `tv`, when the region was given as PAL or, no region being given, the file
/// is named as one for Europe or Australia only.
pub fn prefer_pal(
    declared: &[MachineOptionInfo],
    region_given: bool,
    region: Region,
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
        matches!(region, Region::Pal)
    } else {
        ["(Europe)", "(Australia)", "(PAL)"]
            .iter()
            .any(|tag| name.contains(tag))
    };
    if offered && !chosen && pal {
        values.insert("tv".to_string(), DebugValue::Text("auto-pal".to_string()));
    }
}

/// What starts the file `media_path` on `machine_id`: the command typed at its prompt. An error says why this kind of file has
/// none there.
pub fn auto_run_profile(
    machine_id: &str,
    options: &HashMap<String, DebugValue>,
    media_path: &str,
) -> Result<Option<AutoRunProfile>, String> {
    let extension = inputs::extension(media_path);
    if matches!(
        machine_id,
        "commodore-vic20" | "commodore-pet" | "commodore-cbm-8032"
    ) {
        return match extension.as_str() {
            "prg" => Ok(Some(AutoRunProfile::Vic20Run)),
            ext if is_p00_extension(ext) => Ok(Some(AutoRunProfile::Vic20Run)),
            _ => Err(format!(
                "--run on this machine starts a .prg/.p00 program; {media_path} (.{extension}) needs a typed LOAD (a VIC-20 disk also needs --true-drive)"
            )),
        };
    }
    if machine_id == "commodore-c128" {
        // The C128 boots into C128 mode (BASIC 7) or, with `mode = c64`, the
        // C64's; the startup command differs and a disk needs a true drive.
        let c64_mode = matches!(options.get("mode"),
            Some(DebugValue::Text(mode)) if mode == "c64");
        return match extension.as_str() {
            "d64" | "d71" | "d81" | "g64" | "nib" | "x64" if c64_mode => {
                Ok(Some(AutoRunProfile::C128C64Disk))
            }
            "d64" | "d71" | "d81" | "g64" | "nib" | "x64" => Ok(Some(AutoRunProfile::C128Disk)),
            "prg" if c64_mode => Ok(Some(AutoRunProfile::C64Run)),
            "prg" => Ok(Some(AutoRunProfile::C128Run)),
            ext if is_p00_extension(ext) && c64_mode => Ok(Some(AutoRunProfile::C64Run)),
            ext if is_p00_extension(ext) => Ok(Some(AutoRunProfile::C128Run)),
            _ => Err(format!(
                "--run does not know the startup command for {media_path} (.{extension}) on the \
                 c128; expected a .prg/.p00 program or a .d64/.d71/.d81 disk (with --true-drive)"
            )),
        };
    }
    match extension.as_str() {
        "cdt" | "tzx" => Ok(Some(AutoRunProfile::CpcTape)),
        "dsk" | "edsk" => Ok(Some(AutoRunProfile::CpcDisk)),
        // Same auto-type sequence (`LOAD"*",8,1` then `RUN`) regardless of
        // which real CBM DOS disk geometry is attached -- the fast-loader
        // trap's own `AttachedDisk` abstraction already made the format
        // irrelevant past "a disk is attached", see `c64::bus`'s own
        // doc comment.
        "d64" | "d71" | "d81" | "g64" | "nib" | "x64" => Ok(Some(AutoRunProfile::C64Load)),
        "prg" | "t64" => Ok(Some(AutoRunProfile::C64Run)),
        ext if is_p00_extension(ext) => Ok(Some(AutoRunProfile::C64Run)),
        // Instant when the fast tape trap is on (the default): a bare LOAD takes
        // the first program, RUN follows.
        "tap" => Ok(Some(AutoRunProfile::C64Tape)),
        _ => Err(format!(
            "--run does not know the startup command for {media_path} (.{}); expected \
             .cdt/.tzx/.dsk/.edsk (CPC) or .prg/.p00/.t64/.d64/.d71/.d81 (C64)",
            extension
        )),
    }
}
