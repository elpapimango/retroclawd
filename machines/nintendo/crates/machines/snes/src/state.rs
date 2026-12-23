//! Save states: the `RCST` envelope (the shape the other adapters use) around a bincode payload of what changes while the
//! machine runs: both processors, the work RAM, battery RAM, the picture unit, the sound unit with its 64 KB and the DSP, the
//! DMA channels and the bus registers. The cartridge ROM is not saved: a state carries a CRC of it (and of the mapping) and
//! loads only into the same cartridge. The controllers' buttons are the host's and stay as they are. The input is untrusted:
//! the envelope is checked completely and the payload decoded and checked before anything is applied, so a bad state leaves
//! the machine as it was.

use crate::{Snes, System, chip};
use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 4] = b"RCST";
const MACHINE_ID: &[u8] = b"snes";
/// The payload layout: bump when a field is added, removed or reordered.
const SCHEMA: u16 = 2;
/// The most a state may hold (VRAM, work RAM, sound RAM and the picture are about 0.6 MB).
pub const MAX_STATE_BYTES: usize = 16 * 1024 * 1024;

/// Serde for fixed-size arrays longer than the 32 elements serde does by itself: a sequence with its length.
pub mod array {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, T: Serialize, const N: usize>(
        a: &[T; N],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        a.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>, const N: usize>(
        d: D,
    ) -> Result<[T; N], D::Error> {
        let v = Vec::<T>::deserialize(d)?;
        let n = v.len();
        v.try_into()
            .map_err(|_| serde::de::Error::invalid_length(n, &"an array of the right length"))
    }
}

/// The same for a boxed array.
pub mod boxed {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, T: Serialize, const N: usize>(
        a: &[T; N],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        a.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>, const N: usize>(
        d: D,
    ) -> Result<Box<[T; N]>, D::Error> {
        let v = Vec::<T>::deserialize(d)?;
        let n = v.len();
        let b: Box<[T]> = v.into_boxed_slice();
        b.try_into()
            .map_err(|_| serde::de::Error::invalid_length(n, &"an array of the right length"))
    }
}

#[derive(Serialize)]
struct PayloadRef<'a> {
    cpu: &'a w65c816::Cpu,
    spc: &'a spc700::Cpu,
    sys: &'a System,
    spc_budget: i64,
    last_clocks: u64,
    stage: u8,
    line_base: u64,
}

#[derive(Deserialize)]
struct Payload {
    cpu: w65c816::Cpu,
    spc: spc700::Cpu,
    sys: System,
    spc_budget: i64,
    last_clocks: u64,
    stage: u8,
    line_base: u64,
}

/// The machine a state belongs to: the cartridge and how it is mapped.
fn identity(s: &System) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(&[s.mapping_id()]);
    h.update(&s.rom);
    h.finalize()
}

/// Encodes the machine's state.
pub fn save(m: &Snes) -> Vec<u8> {
    let payload = PayloadRef {
        cpu: &m.cpu,
        spc: &m.spc,
        sys: &m.sys,
        spc_budget: m.spc_budget,
        last_clocks: m.last_clocks,
        stage: m.stage,
        line_base: m.line_base,
    };
    let body = bincode::serde::encode_to_vec(&payload, bincode::config::standard())
        .expect("a state always encodes");
    let mut out = Vec::with_capacity(body.len() + 32);
    out.extend_from_slice(MAGIC);
    out.push(MACHINE_ID.len() as u8);
    out.extend_from_slice(MACHINE_ID);
    out.extend_from_slice(&SCHEMA.to_le_bytes());
    out.extend_from_slice(&identity(&m.sys).to_le_bytes());
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Replaces the machine's state with `bytes`; on an error nothing changed.
pub fn load(m: &mut Snes, bytes: &[u8]) -> Result<(), String> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let end = at.checked_add(n).ok_or("the state file is cut short")?;
        let s = bytes.get(at..end).ok_or("the state file is cut short")?;
        at = end;
        Ok(s)
    };
    if take(4)? != MAGIC {
        return Err("not a retroclawd state file".to_string());
    }
    let id_len = take(1)?[0] as usize;
    if take(id_len)? != MACHINE_ID {
        return Err("the state is from another machine".to_string());
    }
    let schema = u16::from_le_bytes(take(2)?.try_into().unwrap());
    if schema != SCHEMA {
        return Err(format!(
            "the state has layout {schema}, this build reads layout {SCHEMA}"
        ));
    }
    if u32::from_le_bytes(take(4)?.try_into().unwrap()) != identity(&m.sys) {
        return Err("the state was saved with another cartridge".to_string());
    }
    let len = u64::from_le_bytes(take(8)?.try_into().unwrap());
    if len > MAX_STATE_BYTES as u64 {
        return Err(format!(
            "the state claims {len} bytes of payload (the limit is {MAX_STATE_BYTES})"
        ));
    }
    let crc = u32::from_le_bytes(take(4)?.try_into().unwrap());
    let body = take(len as usize)?;
    if crc32fast::hash(body) != crc {
        return Err("the state file is damaged (checksum)".to_string());
    }
    let limit = bincode::config::standard().with_limit::<{ MAX_STATE_BYTES }>();
    let (mut p, used): (Payload, usize) = bincode::serde::decode_from_slice(body, limit)
        .map_err(|e| format!("the state file is damaged: {e}"))?;
    if used != body.len() {
        return Err("the state file is damaged: bytes after the payload".to_string());
    }
    m.sys
        .check_state(&p.sys)
        .and_then(|()| {
            p.sys
                .check_schedule(p.last_clocks, p.spc_budget, p.stage, p.line_base)
        })
        .map_err(|e| format!("the state file is damaged: {e}"))?;
    // what the state does not hold stays with this machine: the cartridge, the host's buttons and the dev aids
    std::mem::swap(&mut p.sys.rom, &mut m.sys.rom);
    p.sys.mapping = m.sys.mapping;
    p.sys.battery = m.sys.battery;
    if let (chip::Chip::Dsp(Some(d)), chip::Chip::Dsp(Some(old))) = (&mut p.sys.chip, &m.sys.chip) {
        d.take_firmware(old);
    }
    p.sys.joy = m.sys.joy;
    p.sys.apu.trace_ports = m.sys.apu.trace_ports;
    #[cfg(feature = "debug")]
    {
        p.sys.write_log = std::mem::take(&mut m.sys.write_log);
    }
    m.sys = p.sys;
    m.cpu = p.cpu;
    m.spc = p.spc;
    m.spc_budget = p.spc_budget;
    m.last_clocks = p.last_clocks;
    m.stage = p.stage;
    m.line_base = p.line_base;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> Snes {
        let mut sfc = sfc::Sfc::build(vec![0; 0x8000], &sfc::BuildOptions::default()).unwrap();
        sfc.fix_checksum();
        Snes::from_sfc(&sfc)
    }

    #[test]
    fn scheduling_fields_out_of_range_are_refused() {
        let m = machine();
        assert!(
            m.sys
                .check_schedule(m.last_clocks, m.spc_budget, m.stage, m.line_base)
                .is_ok()
        );
        let clocks = m.sys.clocks;
        for (name, last, budget, stage, base) in [
            ("last clock ahead", clocks + 1, 0, 0, 0),
            ("clock far behind", 0, 0, 0, 0),
            ("budget", clocks, 1 << 40, 0, 0),
            ("negative budget", clocks, -(1 << 40), 0, 0),
            ("stage", clocks, 0, 3, 0),
            ("line base", clocks, 0, 0, u64::MAX),
        ] {
            let mut m = machine();
            if name == "clock far behind" {
                m.sys.clocks = 1 << 30;
            }
            assert!(
                m.sys.check_schedule(last, budget, stage, base).is_err(),
                "{name} was accepted"
            );
        }
        let mut m = machine();
        m.sys.clocks = 1 << 24;
        assert!(
            m.sys.check_schedule(m.sys.clocks, 0, 0, 0).is_err(),
            "a clock past a line and a long DMA was accepted"
        );
    }
}
