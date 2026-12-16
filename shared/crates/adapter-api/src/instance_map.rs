//! The map an adapter keeps its machines in, from handle to instance. An adapter looks its machine up for every emulated
//! instruction, and the handles are small numbers the adapter hands out itself, so the default (DoS resistant) hasher is
//! only a cost here.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::adapter::MachineInstanceHandle;

/// Multiplies by the 64-bit golden ratio, which spreads neighbouring numbers over the low and the high bits.
#[derive(Default)]
pub struct HandleHasher(u64);

const SPREAD: u64 = 0x9E37_79B9_7F4A_7C15;

impl Hasher for HandleHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(self.0 ^ u64::from(byte));
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value.wrapping_mul(SPREAD);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub type HandleHash = BuildHasherDefault<HandleHasher>;

/// Make one with `InstanceMap::default()`.
pub type InstanceMap<V> = HashMap<MachineInstanceHandle, V, HandleHash>;
