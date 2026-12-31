//! The `RCST` envelope of a save state: which machine, which layout, which firmware and media (by CRC), a checksum, and a
//! bincode payload. The bytes are untrusted: everything here is checked before the payload is decoded, and the machine checks
//! the decoded values before it applies any.

use serde::{Serialize, de::DeserializeOwned};

const MAGIC: &[u8; 4] = b"RCST";
/// No state of these machines comes near this; a larger claim is refused before anything is allocated.
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;

/// What a state is tied to: the machine's id, the layout of the payload, and a CRC over the ROMs and the media in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label<'a> {
    pub machine: &'a str,
    pub schema: u16,
    pub contents: u32,
}

pub fn seal<T: Serialize>(label: Label, payload: &T) -> Vec<u8> {
    let body = bincode::serde::encode_to_vec(payload, bincode::config::standard())
        .expect("a state always encodes");
    let mut out = Vec::with_capacity(body.len() + label.machine.len() + 32);
    out.extend_from_slice(MAGIC);
    out.push(label.machine.len() as u8);
    out.extend_from_slice(label.machine.as_bytes());
    out.extend_from_slice(&label.schema.to_le_bytes());
    out.extend_from_slice(&label.contents.to_le_bytes());
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn open<T: DeserializeOwned>(label: Label, bytes: &[u8]) -> Result<T, String> {
    let mut rest = bytes;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let (head, tail) = rest
            .split_at_checked(n)
            .ok_or("the state file is cut short")?;
        rest = tail;
        Ok(head)
    };
    if take(4)? != MAGIC {
        return Err("not a retroclawd state file".to_string());
    }
    let id = usize::from(take(1)?[0]);
    if take(id)? != label.machine.as_bytes() {
        return Err("the state is from another machine".to_string());
    }
    let schema = u16::from_le_bytes(take(2)?.try_into().unwrap());
    if schema != label.schema {
        return Err(format!(
            "the state has layout {schema}, this build reads layout {}",
            label.schema
        ));
    }
    if take(4)? != label.contents.to_le_bytes() {
        return Err("the state was saved with other ROMs or another cartridge".to_string());
    }
    let len = u64::from_le_bytes(take(8)?.try_into().unwrap());
    if len > MAX_PAYLOAD as u64 {
        return Err(format!(
            "the state claims {len} bytes (the limit is {MAX_PAYLOAD})"
        ));
    }
    let crc = take(4)?.to_vec();
    let body = take(len as usize)?;
    if crc32fast::hash(body).to_le_bytes() != crc[..] {
        return Err("the state file is damaged (checksum)".to_string());
    }
    let limit = bincode::config::standard().with_limit::<{ MAX_PAYLOAD }>();
    let (payload, used) = bincode::serde::decode_from_slice(body, limit)
        .map_err(|e| format!("the state file is damaged: {e}"))?;
    if used != body.len() {
        return Err("the state file is damaged: there is something behind the state".to_string());
    }
    Ok(payload)
}

/// A CRC over several pieces, for [`Label::contents`].
pub fn contents(pieces: &[&[u8]]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    for p in pieces {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LABEL: Label = Label {
        machine: "test",
        schema: 1,
        contents: 7,
    };

    #[test]
    fn a_state_opens_only_under_its_own_label() {
        let sealed = seal(LABEL, &(3u8, vec![1u16, 2]));
        assert_eq!(open::<(u8, Vec<u16>)>(LABEL, &sealed), Ok((3, vec![1, 2])));
        for other in [
            Label {
                machine: "tent",
                ..LABEL
            },
            Label { schema: 2, ..LABEL },
            Label {
                contents: 8,
                ..LABEL
            },
        ] {
            assert!(open::<(u8, Vec<u16>)>(other, &sealed).is_err(), "{other:?}");
        }
    }

    #[test]
    fn damage_anywhere_is_an_error_and_never_a_panic() {
        let sealed = seal(LABEL, &(3u8, vec![1u16, 2]));
        for n in 0..sealed.len() {
            assert!(
                open::<(u8, Vec<u16>)>(LABEL, &sealed[..n]).is_err(),
                "cut at {n}"
            );
            let mut bad = sealed.clone();
            bad[n] ^= 0x41;
            assert!(open::<(u8, Vec<u16>)>(LABEL, &bad).is_err(), "byte {n}");
        }
    }
}
