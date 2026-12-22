//! Save states: the `RCST` envelope (the shape the other adapters use) around a bincode payload of what changes while the
//! machine runs: the CPU, the picture processor, the sound unit, the work RAM, the cartridge's mapper and RAM, and the bus
//! latches. The PRG and CHR ROM are not saved: a state carries a CRC of them and loads only into the same cartridge. The
//! controllers' buttons are the host's and stay as they are. The input is untrusted: the envelope is checked completely and
//! the payload decoded and checked before anything is applied, so a bad state leaves the machine as it was.

use crate::{Nes, Tv, apu::Apu, cart::CartState, ppu::Ppu};
use mos6502::Cpu;
use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 4] = b"RCST";
const MACHINE_ID: &[u8] = b"nes";
/// The payload layout: bump when a field is added, removed or reordered.
const SCHEMA: u16 = 1;
/// The most a state may hold (the picture in progress and the sound buffer are the bulk, well under a megabyte).
pub const MAX_STATE_BYTES: usize = 16 * 1024 * 1024;

/// Serde for byte arrays longer than the 32 elements serde does by itself.
pub mod bytes {
    use serde::de::{Error, SeqAccess, Visitor};
    use serde::{Deserializer, Serializer};
    use std::fmt;

    pub fn serialize<S: Serializer, const N: usize>(a: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(a)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(
        d: D,
    ) -> Result<[u8; N], D::Error> {
        struct V<const N: usize>;
        impl<'de, const N: usize> Visitor<'de> for V<N> {
            type Value = [u8; N];
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "{N} bytes")
            }
            fn visit_bytes<E: Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                v.try_into().map_err(|_| E::invalid_length(v.len(), &self))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = [0u8; N];
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| A::Error::invalid_length(i, &self))?;
                }
                Ok(out)
            }
        }
        d.deserialize_bytes(V::<N>)
    }
}

#[derive(Serialize)]
struct PayloadRef<'a> {
    cpu: &'a Cpu,
    ppu: &'a Ppu,
    apu: &'a Apu,
    cart: CartState,
    #[serde(with = "bytes")]
    ram: [u8; 2048],
    open_bus: u8,
    cycles: u64,
    pad_shift: [u8; 2],
    strobe: bool,
    nmi_cycle: Option<u64>,
    in_dma: bool,
    last_cycles: u32,
}

#[derive(Deserialize)]
struct Payload {
    cpu: Cpu,
    ppu: Ppu,
    apu: Apu,
    cart: CartState,
    #[serde(with = "bytes")]
    ram: [u8; 2048],
    open_bus: u8,
    cycles: u64,
    pad_shift: [u8; 2],
    strobe: bool,
    nmi_cycle: Option<u64>,
    in_dma: bool,
    last_cycles: u32,
}

/// What a state belongs to: the cartridge, and for a PAL machine also the TV system (NTSC states are as they always were).
fn identity(m: &Nes) -> u32 {
    let tv = match m.sys.tv {
        Tv::Ntsc => 0,
        Tv::Pal => 0x5041_4C00,
    };
    m.sys.cart.identity() ^ tv
}

/// Encodes the machine's state.
pub fn save(m: &Nes) -> Vec<u8> {
    let s = &m.sys;
    let payload = PayloadRef {
        cpu: &m.cpu,
        ppu: &s.ppu,
        apu: &s.apu,
        cart: s.cart.save_state(),
        ram: s.ram,
        open_bus: s.open_bus,
        cycles: s.cycles,
        pad_shift: s.pad_shift,
        strobe: s.strobe,
        nmi_cycle: s.nmi_cycle,
        in_dma: s.in_dma,
        last_cycles: m.last_cycles,
    };
    let body = bincode::serde::encode_to_vec(&payload, bincode::config::standard())
        .expect("a state always encodes");
    let mut out = Vec::with_capacity(body.len() + 32);
    out.extend_from_slice(MAGIC);
    out.push(MACHINE_ID.len() as u8);
    out.extend_from_slice(MACHINE_ID);
    out.extend_from_slice(&SCHEMA.to_le_bytes());
    out.extend_from_slice(&identity(m).to_le_bytes());
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Replaces the machine's state with `bytes`; on an error nothing changed.
pub fn load(m: &mut Nes, bytes: &[u8]) -> Result<(), String> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let s = bytes
            .get(at..at.checked_add(n).ok_or("the state file is cut short")?)
            .ok_or_else(|| "the state file is cut short".to_string())?;
        at += n;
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
    if u32::from_le_bytes(take(4)?.try_into().unwrap()) != identity(m) {
        return Err("the state was saved with another cartridge or TV system".to_string());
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
    p.ppu.pal = m.sys.tv == Tv::Pal;
    p.apu.pal = p.ppu.pal;
    m.sys.cart.check_state(&p.cart)?;
    p.ppu
        .check_state()
        .map_err(|e| format!("the state file is damaged: {e}"))?;
    p.apu
        .check_state()
        .map_err(|e| format!("the state file is damaged: {e}"))?;
    // what the state does not hold stays with this machine: the host's buttons
    let s = &mut m.sys;
    s.cart.load_state(p.cart);
    s.ppu = p.ppu;
    s.apu = p.apu;
    s.ram = p.ram;
    s.open_bus = p.open_bus;
    s.cycles = p.cycles;
    s.pad_shift = p.pad_shift;
    s.strobe = p.strobe;
    s.nmi_cycle = p.nmi_cycle;
    s.in_dma = p.in_dma;
    m.cpu = p.cpu;
    // the 2A03 has no decimal mode; a state loads as an NMOS 6502 (mos6502 0.1.3), so say it again
    m.cpu.decimal = false;
    m.last_cycles = p.last_cycles;
    Ok(())
}
