//! The 32X for the debugger: the two SH-2s (`sh2m`, `sh2s`), the adapter's registers and its memories.

use super::{InstanceRecord, S32X_ID};
use adapter_api::{
    AddressSpaceInfo, ChipSnapshot, CpuFamily, DebugCommand, DebugResponse, DisassemblyLine,
    RegisterField, RegisterSnapshot,
};
use genesis::Genesis;
use sega32x::Sega32x;

/// Which SH-2 the name means, on a machine that has them.
pub(super) fn cpu_index(machine_id: &str, cpu: &str) -> Option<usize> {
    (machine_id == S32X_ID)
        .then(|| ["sh2m", "sh2s"].iter().position(|c| *c == cpu))
        .flatten()
}

fn side(machine: &Genesis) -> Option<&Sega32x> {
    machine.bus().expansion()?.as_any().downcast_ref()
}

/// The memories of the adapter: name, address bits.
const SPACES: [(&str, u8); 4] = [
    ("sdram", 18),
    ("frame0", 17),
    ("frame1", 17),
    ("palette", 9),
];

pub(super) fn spaces(machine: &Genesis) -> Vec<AddressSpaceInfo> {
    side(machine).map_or_else(Vec::new, |_| {
        SPACES
            .iter()
            .map(|&(name, bits)| space_info(name, bits))
            .collect()
    })
}

fn space_info(name: &str, bits: u8) -> AddressSpaceInfo {
    AddressSpaceInfo {
        name: name.to_string(),
        addr_width_bits: bits,
        bank_context: Vec::new(),
    }
}

pub(super) fn read_space(machine: &Genesis, space: &str, at: u64) -> Option<u8> {
    let x = side(machine)?;
    let byte = |bytes: &[u8]| bytes[at as usize % bytes.len()];
    match space {
        "sdram" => Some(byte(x.sdram())),
        "frame0" => Some(byte(&x.video().frames()[0])),
        "frame1" => Some(byte(&x.video().frames()[1])),
        "palette" => {
            let words = &x.video().palette;
            Some(words[at as usize / 2 % words.len()].to_be_bytes()[at as usize & 1])
        }
        _ => None,
    }
}

pub(super) fn chips(machine: &Genesis) -> Vec<ChipSnapshot> {
    side(machine).map_or_else(Vec::new, |x| {
        vec![
            ChipSnapshot::new("32x", x.fields()),
            ChipSnapshot::new("32x-vdp", x.video().fields()),
            ChipSnapshot::new("pwm", x.pwm().fields()),
        ]
    })
}

fn registers(x: &Sega32x, index: usize) -> RegisterSnapshot {
    let c = x.cpu(index);
    let field = |name: &str, value: u32| RegisterField {
        bank: ["sh2m", "sh2s"][index].to_string(),
        name: name.to_string(),
        value: u64::from(value),
        width_bits: 32,
    };
    let general =
        c.r.iter()
            .enumerate()
            .map(|(i, v)| field(&format!("R{i}"), *v));
    let rest = [
        ("PC", c.pc),
        ("PR", c.pr),
        ("SR", c.sr()),
        ("GBR", c.gbr),
        ("VBR", c.vbr),
        ("MACH", c.mach),
        ("MACL", c.macl),
    ];
    RegisterSnapshot {
        cpu_family: CpuFamily::Other("SH-2".to_string()),
        registers: general.chain(rest.map(|(n, v)| field(n, v))).collect(),
        flags: Vec::new(),
    }
}

/// A debug command addressed to an SH-2 (`OnCpu { cpu: "sh2m" | "sh2s", .. }`). Addresses are the processor's own 32 bits;
/// memory is shown as the processor sees it, with its cache.
pub(super) fn handle(
    record: &mut InstanceRecord,
    index: usize,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    if let DebugCommand::WriteMemory { address, bytes, .. } = &command {
        let done = record
            .machine
            .bus_mut()
            .expansion_mut()
            .and_then(|e| e.as_any_mut().downcast_mut::<Sega32x>())
            .is_some_and(|x| {
                (0u32..)
                    .zip(bytes)
                    .all(|(i, b)| x.poke_sh2(index, (*address as u32).wrapping_add(i), *b))
            });
        return done.then_some(DebugResponse::Ack).ok_or_else(|| {
            "only the SDRAM, the frame buffer and the caches can be written".to_string()
        });
    }
    let x = side(&record.machine).ok_or("this machine has no SH-2")?;
    let cart = &record.machine.bus().cart;
    let peek = |at: u32| x.peek_sh2(index, at, cart);
    match command {
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(registers(x, index))),
        DebugCommand::ReadMemory { address, len, .. } => Ok(DebugResponse::Memory(
            (0..len)
                .map(|i| peek((address as u32).wrapping_add(i)))
                .collect(),
        )),
        DebugCommand::GetDisassembly { start, lines } => {
            let start = start.map_or(x.cpu(index).pc, |a| a as u32) & !1;
            Ok(DebugResponse::Disassembly(
                (0..lines)
                    .map(|i| {
                        let at = start.wrapping_add(2 * i);
                        let bytes = [peek(at), peek(at.wrapping_add(1))];
                        DisassemblyLine {
                            address: u64::from(at),
                            bytes: bytes.to_vec(),
                            text: sega32x::sh2::disassemble::disassemble(&bytes, at).0,
                        }
                    })
                    .collect(),
            ))
        }
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(vec![space_info(
            ["sh2m", "sh2s"][index],
            32,
        )])),
        DebugCommand::Pause | DebugCommand::Resume => Ok(DebugResponse::Ack),
        _ => {
            Err("unsupported: this debug command is not implemented for the SH-2s yet".to_string())
        }
    }
}
