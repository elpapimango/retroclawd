//! Save states: the envelope around a bincode v2 payload of the machine's hardware (the pattern of the Atari ST's `state.rs`).
//!
//! Envelope, all integers big-endian: magic `RCST`, schema (`u16`), machine id (`u8` length, bytes), the CPU state version (`u16`), the
//! model (`u8`), the region (`u8`), the execution mode (`u8`), the chip RAM size in KiB (`u32`), the Kickstart image's SHA-1 (20 bytes), the
//! payload length (`u32`); then the CRC-32 (IEEE) of everything above and the payload, then the payload.
//!
//! A state is refused when it names another machine, a newer or older schema, another CPU state version, model, region, mode or chip size,
//! another Kickstart image (both hashes are in the message), a payload over 64 MiB, a length that is not what follows, or a bad CRC.
//! The disks are part of the payload: a state taken in the middle of a disk transfer resumes it. Every byte is untrusted: lengths are
//! checked against what is there before anything is allocated and the payload is decoded under a size limit.

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

pub const MAGIC: &[u8; 4] = b"RCST";
/// The envelope and payload layout.
pub const SCHEMA: u16 = 7;
/// The layout of the CPU cores' serialised state (`rc-m68k` 0.4: `m68000::Cpu` and `Cpu`); bump it with those types.
pub const CPU_STATE_VERSION: u16 = 1;
pub const MACHINE_ID: &str = "amiga";
/// A payload larger than this is refused before anything is read.
pub const MAX_PAYLOAD: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateError {
    Truncated,
    BadMagic,
    WrongMachine(String),
    NewerSchema(u16),
    OlderSchema(u16),
    CpuVersion {
        saved: u16,
        this: u16,
    },
    /// Model, region, execution mode or chip size differ: what, saved, this.
    Config {
        what: &'static str,
        saved: String,
        this: String,
    },
    TooLarge(u64),
    Length {
        declared: u64,
        present: usize,
    },
    BadCrc,
    FirmwareMismatch {
        saved: String,
        loaded: String,
    },
    Payload(String),
    /// The machine has stopped at an unemulated access: there is nothing to resume.
    Stopped,
}

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StateError::Truncated => write!(f, "the save state is cut short"),
            StateError::BadMagic => {
                write!(f, "not an Amiga save state (it does not start with RCST)")
            }
            StateError::WrongMachine(id) => write!(
                f,
                "this save state is for the machine \"{id}\", not \"{MACHINE_ID}\""
            ),
            StateError::NewerSchema(v) => write!(
                f,
                "this save state has schema version {v}; this build reads up to {SCHEMA}"
            ),
            StateError::OlderSchema(v) => write!(
                f,
                "this save state has schema version {v}, which this build no longer reads (it needs {SCHEMA}); save a new one"
            ),
            StateError::CpuVersion { saved, this } => write!(
                f,
                "this save state holds CPU state version {saved}; this build uses {this}"
            ),
            StateError::Config { what, saved, this } => write!(
                f,
                "this save state was made with {what} {saved}; the machine has {what} {this}"
            ),
            StateError::TooLarge(n) => write!(
                f,
                "the save state's payload is {n} bytes; the limit is {MAX_PAYLOAD}"
            ),
            StateError::Length { declared, present } => write!(
                f,
                "the save state says its payload is {declared} bytes, but {present} follow"
            ),
            StateError::BadCrc => write!(f, "the save state is damaged (its CRC does not match)"),
            StateError::FirmwareMismatch { saved, loaded } => write!(
                f,
                "this save state was made with the Kickstart image SHA-1 {saved}; the loaded image is {loaded}"
            ),
            StateError::Payload(why) => {
                write!(f, "the save state does not fit this machine: {why}")
            }
            StateError::Stopped => write!(
                f,
                "the machine has stopped at an access that is not emulated: there is no state to save"
            ),
        }
    }
}

impl std::error::Error for StateError {}

/// What the envelope checks the machine against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub model: u8,
    pub region: u8,
    pub fast_mode: u8,
    pub chip_kib: u32,
    pub kickstart_sha1: [u8; 20],
}

#[must_use]
pub fn sha1_of(bytes: &[u8]) -> [u8; 20] {
    Sha1::digest(bytes).into()
}

fn hex(sha: &[u8; 20]) -> String {
    sha.iter().map(|b| format!("{b:02x}")).collect()
}

/// A payload as bincode v2 bytes.
///
/// # Panics
/// Never for a machine state (the size limit is far above one).
pub fn encode_payload<T: Serialize>(payload: &T) -> Vec<u8> {
    bincode::serde::encode_to_vec(
        payload,
        bincode::config::standard().with_limit::<MAX_PAYLOAD>(),
    )
    .expect("a machine state encodes")
}

/// Bytes back to a payload under the size limit; trailing bytes are an error.
///
/// # Errors
/// The payload does not decode.
pub fn decode_payload<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, StateError> {
    let (value, used): (T, usize) = bincode::serde::decode_from_slice(
        bytes,
        bincode::config::standard().with_limit::<MAX_PAYLOAD>(),
    )
    .map_err(|e| StateError::Payload(e.to_string()))?;
    if used != bytes.len() {
        return Err(StateError::Payload("bytes follow the payload".into()));
    }
    Ok(value)
}

/// The envelope around `payload`.
#[must_use]
pub fn encode(id: &Identity, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 64);
    out.extend(MAGIC);
    out.extend(SCHEMA.to_be_bytes());
    out.push(MACHINE_ID.len() as u8);
    out.extend(MACHINE_ID.as_bytes());
    out.extend(CPU_STATE_VERSION.to_be_bytes());
    out.extend([id.model, id.region, id.fast_mode]);
    out.extend(id.chip_kib.to_be_bytes());
    out.extend(id.kickstart_sha1);
    out.extend((payload.len() as u32).to_be_bytes());
    let mut crc = crc32fast::Hasher::new();
    crc.update(&out);
    crc.update(payload);
    out.extend(crc.finalize().to_be_bytes());
    out.extend(payload);
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], StateError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(StateError::Truncated)?;
        self.0 = rest;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8, StateError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, StateError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, StateError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn check<T: PartialEq + ToString>(what: &'static str, saved: T, this: T) -> Result<(), StateError> {
    if saved == this {
        Ok(())
    } else {
        Err(StateError::Config {
            what,
            saved: saved.to_string(),
            this: this.to_string(),
        })
    }
}

/// Checks the envelope against what this machine is and returns the payload bytes (not decoded here).
///
/// # Errors
/// The first thing that does not fit, by name.
pub fn decode<'a>(bytes: &'a [u8], this: &Identity) -> Result<&'a [u8], StateError> {
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return Err(StateError::BadMagic);
    }
    let schema = r.u16()?;
    if schema > SCHEMA {
        return Err(StateError::NewerSchema(schema));
    }
    if schema < SCHEMA {
        return Err(StateError::OlderSchema(schema));
    }
    let n = r.u8()? as usize;
    let id = String::from_utf8_lossy(r.take(n)?).into_owned();
    if id != MACHINE_ID {
        return Err(StateError::WrongMachine(id));
    }
    let cpu = r.u16()?;
    let (model, region, fast_mode) = (r.u8()?, r.u8()?, r.u8()?);
    let chip_kib = r.u32()?;
    let mut sha = [0u8; 20];
    sha.copy_from_slice(r.take(20)?);
    let declared = u64::from(r.u32()?);
    if declared > MAX_PAYLOAD as u64 {
        return Err(StateError::TooLarge(declared));
    }
    let header_len = bytes.len() - r.0.len();
    let crc = r.u32()?;
    let payload = r.0;
    if payload.len() as u64 != declared {
        return Err(StateError::Length {
            declared,
            present: payload.len(),
        });
    }
    let mut h = crc32fast::Hasher::new();
    h.update(&bytes[..header_len]);
    h.update(payload);
    if h.finalize() != crc {
        return Err(StateError::BadCrc);
    }
    if cpu != CPU_STATE_VERSION {
        return Err(StateError::CpuVersion {
            saved: cpu,
            this: CPU_STATE_VERSION,
        });
    }
    check("the model code", model, this.model)?;
    check("the region code", region, this.region)?;
    check("the execution mode code", fast_mode, this.fast_mode)?;
    check("chip RAM (KiB)", chip_kib, this.chip_kib)?;
    if sha != this.kickstart_sha1 {
        return Err(StateError::FirmwareMismatch {
            saved: hex(&sha),
            loaded: hex(&this.kickstart_sha1),
        });
    }
    Ok(payload)
}
