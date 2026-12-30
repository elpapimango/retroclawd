//! Save states: the `RCST` envelope around a bincode payload of what changes while the machine runs. The ROM and BIOS are
//! not saved: a state carries the cartridge's CRC and loads only into the same cartridge. The host's buttons stay as they
//! are. The input is untrusted: the envelope is checked completely and the payload decoded and checked before anything is
//! applied, so a bad state leaves the machine as it was. A cartridge with an EEPROM has the chip after the payload;
//! the Game Gear's link registers are the last three bytes.

use crate::{Sms, cart::CartState, eeprom::Eeprom, fm::FmUnit, sound::Sound};
use serde::{Deserialize, Serialize};
use sms_vdp::Vdp;
use sn76489::Psg;
use z80::Cpu;

const MAGIC: &[u8; 4] = b"RCST";
const MACHINE_ID: &[u8] = b"sega-master-system";
/// The payload layout: bump when a field is added, removed or reordered.
/// 3, only written with the FM unit, adds it and its size behind the link registers.
/// 2 adds three bytes at the end of the payload, the Game Gear's link registers; 1 is still read.
const SCHEMA: u16 = 2;
const SCHEMA_FM: u16 = 3;
pub const MAX_STATE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Serialize)]
struct PayloadRef<'a> {
    cpu: &'a Cpu,
    vdp: &'a Vdp,
    psg: &'a Psg,
    sound: &'a Sound,
    cart: CartState,
    ram: &'a [u8],
    bus: BusState,
}

#[derive(Deserialize)]
struct Payload {
    cpu: Cpu,
    vdp: Vdp,
    psg: Psg,
    sound: Sound,
    cart: CartState,
    ram: Vec<u8>,
    bus: BusState,
}

/// The bus's own latches and the position in the frame.
#[derive(Serialize, Deserialize)]
pub(crate) struct BusState {
    pub mem_ctrl: u8,
    pub io_ctrl: u8,
    pub gg_stereo: u8,
    pub h_latch: u8,
    pub line: u16,
    pub line_cycle: u32,
    pub line_event_done: bool,
    pub frame_event_done: bool,
    pub psg_acc: u32,
    pub cycles: u64,
}

pub fn save(m: &Sms) -> Vec<u8> {
    let s = &m.sys;
    let payload = PayloadRef {
        cpu: &m.cpu,
        vdp: &s.vdp,
        psg: &s.psg,
        sound: &s.sound,
        cart: s.cart.save_state(),
        ram: &s.ram,
        bus: BusState {
            mem_ctrl: s.mem_ctrl,
            io_ctrl: s.io_ctrl,
            gg_stereo: s.gg_stereo,
            h_latch: s.h_latch,
            line: s.line,
            line_cycle: s.line_cycle,
            line_event_done: s.line_event_done,
            frame_event_done: s.frame_event_done,
            psg_acc: s.psg_acc,
            cycles: s.cycles,
        },
    };
    let mut body = bincode::serde::encode_to_vec(&payload, bincode::config::standard())
        .expect("a state always encodes");
    if let Some(e) = s.cart.eeprom() {
        body.extend(
            bincode::serde::encode_to_vec(e, bincode::config::standard())
                .expect("a state always encodes"),
        );
    }
    if let Some(ext) = s.cart.ext_state() {
        body.extend_from_slice(&ext);
    }
    body.extend_from_slice(&s.gg_link);
    if let Some(fm) = &s.fm {
        let fm = bincode::serde::encode_to_vec(fm, bincode::config::standard())
            .expect("a state always encodes");
        body.extend_from_slice(&fm);
        body.extend_from_slice(&(fm.len() as u32).to_le_bytes());
    }
    let schema = if s.fm.is_some() { SCHEMA_FM } else { SCHEMA };
    let mut out = Vec::with_capacity(body.len() + 32);
    out.extend_from_slice(MAGIC);
    out.push(MACHINE_ID.len() as u8);
    out.extend_from_slice(MACHINE_ID);
    out.extend_from_slice(&schema.to_le_bytes());
    out.extend_from_slice(&s.cart.identity().to_le_bytes());
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn load(m: &mut Sms, bytes: &[u8]) -> Result<(), String> {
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
    if !(1..=SCHEMA_FM).contains(&schema) {
        return Err(format!(
            "the state has layout {schema}, this build reads up to layout {SCHEMA_FM}"
        ));
    }
    if u32::from_le_bytes(take(4)?.try_into().unwrap()) != m.sys.cart.identity() {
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
    let (body, fm) = if schema == SCHEMA_FM {
        if m.sys.fm.is_none() {
            return Err("the state was saved with the FM sound unit (--fm on)".to_string());
        }
        let cut = || "the state file is cut short".to_string();
        let (rest, size) = body.split_last_chunk::<4>().ok_or_else(cut)?;
        let at = rest
            .len()
            .checked_sub(u32::from_le_bytes(*size) as usize)
            .ok_or_else(cut)?;
        let (rest, unit) = rest.split_at(at);
        let (unit, _): (FmUnit, usize) = bincode::serde::decode_from_slice(unit, limit)
            .map_err(|e| format!("the state file is damaged: {e}"))?;
        unit.check_state()
            .map_err(|e| format!("the state file is damaged: {e}"))?;
        (rest, Some(unit))
    } else {
        (body, m.sys.fm.as_ref().map(|_| FmUnit::default()))
    };
    let (body, gg_link) = if schema != 1 {
        let (rest, link) = body
            .split_last_chunk::<3>()
            .ok_or_else(|| "the state file is cut short".to_string())?;
        (rest, *link)
    } else {
        (body, [0x7F, 0xFF, 0])
    };
    let (p, used): (Payload, usize) = bincode::serde::decode_from_slice(body, limit)
        .map_err(|e| format!("the state file is damaged: {e}"))?;
    let damaged = |e: String| format!("the state file is damaged: {e}");
    let mut used = used;
    let eeprom = if m.sys.cart.eeprom().is_some() {
        let (e, n): (Eeprom, usize) = bincode::serde::decode_from_slice(&body[used..], limit)
            .map_err(|e| format!("the state file is damaged: {e}"))?;
        e.check_state().map_err(damaged)?;
        used += n;
        Some(e)
    } else {
        None
    };
    // the registers of a mapper other than the Sega one follow the chip (an old Codemasters state has none: RAM off)
    let ext = match (m.sys.cart.ext_state().is_some(), body.len() - used) {
        (false, 0) => None,
        (true, 0) if m.sys.cart.ext_optional() => Some([0; 4]),
        (true, 4) => Some(<[u8; 4]>::try_from(&body[used..]).unwrap()),
        _ => {
            return Err(
                "the state file is damaged: the cartridge registers do not fit".to_string(),
            );
        }
    };
    m.sys.cart.check_state(&p.cart)?;
    p.vdp.check_state().map_err(|e| damaged(e.0.to_string()))?;
    p.psg.validate().map_err(damaged)?;
    p.sound.check_state().map_err(damaged)?;
    let b = &p.bus;
    if p.ram.len() != crate::RAM_SIZE
        || b.line >= m.sys.total_lines()
        || b.line_cycle >= crate::LINE_CYCLES + 64
        || b.psg_acc >= 64
    {
        return Err(
            "the state file is damaged: the machine's position is out of range".to_string(),
        );
    }
    let s = &mut m.sys;
    s.cart.load_state(p.cart);
    if let Some(e) = eeprom {
        s.cart.set_eeprom(e);
    }
    if let Some(ext) = ext {
        s.cart.load_ext(ext);
    }
    s.vdp = p.vdp;
    s.psg = p.psg;
    s.sound = p.sound;
    s.fm = fm;
    s.ram = p.ram;
    s.mem_ctrl = b.mem_ctrl;
    s.io_ctrl = b.io_ctrl;
    s.gg_stereo = b.gg_stereo;
    s.gg_link = [gg_link[0], gg_link[1], gg_link[2] & 0xF8];
    s.h_latch = b.h_latch;
    s.line = b.line;
    s.line_cycle = b.line_cycle;
    s.line_event_done = b.line_event_done;
    s.frame_event_done = b.frame_event_done;
    s.psg_acc = b.psg_acc;
    s.cycles = b.cycles;
    m.cpu = p.cpu;
    Ok(())
}
