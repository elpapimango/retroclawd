//! Text dumps of a machine's memory, CPU registers and chips, the same for every machine: everything comes from the adapter's
//! debug commands. The command line, `--at FRAME:dump=...` and the debuggers all take the same requests (`Request::parse`).

use crate::adapter_bridge::HostedMachine;
use adapter_api::{AddressSpaceInfo, DebugCommand, DebugResponse, DebugValue, NamedValue};
use std::fmt::Write;

/// The most one memory request prints.
pub const MAX_DUMP_BYTES: u32 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Request {
    /// `[SPACE@]START:LEN`; without a space, the CPU's view.
    Memory {
        space: Option<String>,
        start: u64,
        len: u32,
    },
    /// Every CPU's registers and every chip's state.
    Registers,
    /// What there is to dump.
    List,
}

/// `0x`/`$` numbers are hex; others are read in `radix` (`START` has always been hex, `LEN` decimal).
fn number(text: &str, radix: u32) -> Option<u64> {
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_prefix('$'));
    match hex {
        Some(digits) => u64::from_str_radix(digits, 16).ok(),
        None => u64::from_str_radix(text, radix).ok(),
    }
}

impl Request {
    pub fn parse(text: &str) -> Result<Request, String> {
        let text = text.trim();
        match text {
            "registers" => return Ok(Request::Registers),
            "list" => return Ok(Request::List),
            _ => {}
        }
        let bad = || {
            format!("`{text}`: expected registers, list or [SPACE@]START:LEN (e.g. vram@0x3800:64)")
        };
        let (space, range) = match text.split_once('@') {
            Some((space, range)) if !space.is_empty() => (Some(space.to_string()), range),
            Some(_) => return Err(bad()),
            None => (None, text),
        };
        let (start, len) = range.split_once(':').ok_or_else(bad)?;
        let start = number(start, 16).ok_or_else(bad)?;
        let len = number(len, 10).ok_or_else(bad)?;
        let len = u32::try_from(len)
            .ok()
            .filter(|n| *n <= MAX_DUMP_BYTES)
            .ok_or_else(|| format!("`{text}`: at most {MAX_DUMP_BYTES} bytes"))?;
        Ok(Request::Memory { space, start, len })
    }
}

fn spaces(machine: &HostedMachine) -> Result<Vec<AddressSpaceInfo>, String> {
    match machine.debug(DebugCommand::GetAddressSpaces)? {
        DebugResponse::AddressSpaces(spaces) => Ok(spaces),
        other => Err(format!("expected address spaces, got {other:?}")),
    }
}

fn value(v: &DebugValue) -> String {
    match v {
        DebugValue::Bool(b) => b.to_string(),
        DebugValue::U64(n) => format!("0x{n:X}"),
        DebugValue::I64(n) => n.to_string(),
        DebugValue::Text(t) => t.clone(),
        DebugValue::Bytes(b) => hex_bytes(b),
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn hex_lines(out: &mut String, start: u64, bytes: &[u8]) {
    for (i, line) in bytes.chunks(16).enumerate() {
        let _ = writeln!(
            out,
            "  0x{:04X}: {}",
            start + i as u64 * 16,
            hex_bytes(line)
        );
    }
}

fn memory(
    machine: &HostedMachine,
    space: Option<&str>,
    start: u64,
    len: u32,
) -> Result<String, String> {
    let spaces = spaces(machine)?;
    let info = match space {
        None => spaces.first(),
        Some(name) => Some(spaces.iter().find(|s| s.name == name).ok_or_else(|| {
            let names: Vec<&str> = spaces.iter().map(|s| s.name.as_str()).collect();
            format!(
                "no memory space \"{name}\" (this machine has {})",
                names.join(", ")
            )
        })?),
    };
    if let Some(info) = info {
        let size = 1u64
            .checked_shl(u32::from(info.addr_width_bits))
            .unwrap_or(u64::MAX);
        if start
            .checked_add(u64::from(len))
            .is_none_or(|end| end > size)
        {
            return Err(format!(
                "0x{start:X}+{len} is past the end of \"{}\" (0x{size:X} bytes)",
                info.name
            ));
        }
    }
    let command = DebugCommand::ReadMemory {
        address: start,
        len,
        space: space.map(str::to_string),
    };
    let bytes = match machine.debug(command)? {
        DebugResponse::Memory(bytes) => bytes,
        other => return Err(format!("expected memory, got {other:?}")),
    };
    let mut out = format!(
        "memory{} 0x{start:04X}..0x{:04X}:\n",
        space.map(|s| format!(" {s}")).unwrap_or_default(),
        start + u64::from(len)
    );
    hex_lines(&mut out, start, &bytes);
    Ok(out)
}

fn fields(out: &mut String, fields: &[NamedValue]) {
    for field in fields {
        let _ = writeln!(out, "  {:<12} {}", field.key, value(&field.value));
    }
}

fn registers(machine: &HostedMachine) -> Result<String, String> {
    let mut out = String::new();
    let mut cpus: Vec<Option<String>> = machine.cpus().into_iter().map(|c| Some(c.id)).collect();
    if cpus.is_empty() {
        cpus.push(None);
    }
    for cpu in cpus {
        let command = match &cpu {
            None => DebugCommand::GetRegisters,
            Some(id) => DebugCommand::OnCpu {
                cpu: id.clone(),
                command: Box::new(DebugCommand::GetRegisters),
            },
        };
        let name = cpu.as_deref().unwrap_or("main");
        let snapshot = match machine.debug(command) {
            Ok(DebugResponse::Registers(snapshot)) => snapshot,
            Ok(other) => return Err(format!("expected registers, got {other:?}")),
            // a machine lists the CPUs of all its boards, and the one running may lack a second
            Err(e) if name != "main" => {
                let _ = writeln!(out, "cpu {name}: none ({e})");
                continue;
            }
            Err(e) => return Err(e),
        };
        let _ = writeln!(out, "cpu {name}:");
        for reg in snapshot.registers {
            let _ = writeln!(out, "  {:<12} 0x{:04X}", reg.name, reg.value);
        }
        fields(&mut out, &snapshot.flags);
    }
    match machine.debug(DebugCommand::GetChipSnapshots) {
        Ok(DebugResponse::ChipSnapshots(chips)) => {
            // "overlay" is the on-screen panel's summary, not a chip
            for chip in chips.into_iter().filter(|c| c.chip_id != "overlay") {
                let _ = writeln!(out, "chip {}:", chip.chip_id);
                fields(&mut out, &chip.fields);
                for blob in &chip.blobs {
                    let _ = writeln!(out, "  {} ({} bytes):", blob.key, blob.bytes.len());
                    hex_lines(&mut out, 0, &blob.bytes);
                }
            }
        }
        Ok(other) => return Err(format!("expected chips, got {other:?}")),
        Err(e) => {
            let _ = writeln!(out, "chips: none ({e})");
        }
    }
    Ok(out)
}

fn list(machine: &HostedMachine) -> Result<String, String> {
    let mut out = String::new();
    let cpus = machine.cpus();
    let ids: Vec<&str> = if cpus.is_empty() {
        vec!["main"]
    } else {
        cpus.iter().map(|c| c.id.as_str()).collect()
    };
    let _ = writeln!(out, "cpus: {}", ids.join(", "));
    let _ = writeln!(out, "memory spaces:");
    for space in spaces(machine)? {
        let _ = writeln!(out, "  {} ({} bits)", space.name, space.addr_width_bits);
    }
    let chips = match machine.debug(DebugCommand::GetChipSnapshots) {
        Ok(DebugResponse::ChipSnapshots(chips)) => chips
            .into_iter()
            .map(|c| c.chip_id)
            .filter(|id| id != "overlay")
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    };
    let chips = if chips.is_empty() {
        "none".to_string()
    } else {
        chips
    };
    let _ = writeln!(out, "chips: {chips}");
    Ok(out)
}

/// The text of one request.
pub fn run(machine: &HostedMachine, request: &Request) -> Result<String, String> {
    match request {
        Request::Memory { space, start, len } => memory(machine, space.as_deref(), *start, *len),
        Request::Registers => registers(machine),
        Request::List => list(machine),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adapter_api::MachineCreateRequest;

    fn memory_request(space: Option<&str>, start: u64, len: u32) -> Request {
        Request::Memory {
            space: space.map(str::to_string),
            start,
            len,
        }
    }

    #[test]
    fn parses_space_hex_and_decimal() {
        for (text, want) in [
            ("vram@$10:16", memory_request(Some("vram"), 0x10, 16)),
            ("0x4000:0x20", memory_request(None, 0x4000, 32)),
            ("100:8", memory_request(None, 0x100, 8)),
            ("registers", Request::Registers),
        ] {
            assert_eq!(Request::parse(text), Ok(want), "{text}");
        }
    }

    #[test]
    fn rejects_bad_text() {
        for text in ["", "@0:1", "10", "x:1", "0:99999999999"] {
            assert!(Request::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn lists_and_dumps_the_test_machine() {
        let machine = crate::adapter_bridge::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine");
        let listing = run(&machine, &Request::List).unwrap();
        assert!(listing.starts_with("cpus: "), "{listing}");
        let space = &spaces(&machine).unwrap()[0].name;
        let text = run(&machine, &memory_request(Some(space), 0, 17)).unwrap();
        assert_eq!(text.lines().count(), 3, "{text}");
        let error = run(&machine, &memory_request(Some("nope"), 0, 1)).unwrap_err();
        assert!(error.contains(space.as_str()), "{error}");
        assert!(run(&machine, &memory_request(Some(space), u64::MAX, 1)).is_err());
        assert!(
            run(&machine, &Request::Registers)
                .unwrap()
                .starts_with("cpu ")
        );
    }
}
