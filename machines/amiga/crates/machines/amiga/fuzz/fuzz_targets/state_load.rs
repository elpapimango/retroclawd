//! Arbitrary bytes to `load_state` of a machine on a tiny ROM: refused or loaded, never a panic; a loaded state runs a frame.
#![no_main]

use amiga::state::{self, Identity};
use amiga::{Amiga, Config};
use libfuzzer_sys::fuzz_target;

fn rom() -> Vec<u8> {
    let mut r = vec![0u8; 262_144];
    r[..10].copy_from_slice(&[0, 7, 0xF0, 0, 0, 0xF8, 0, 8, 0x60, 0xFE]);
    r
}

fuzz_target!(|data: &[u8]| {
    let mut m = Amiga::new_unhashed(Config::a500(rom())).unwrap();
    // input that is not an envelope is wrapped in a valid one so the payload decoder and the checks behind it are reached
    let bytes = if data.starts_with(b"RCST") {
        data.to_vec()
    } else {
        let id = Identity { model: 0, region: 0, fast_mode: 0, chip_kib: 512, kickstart_sha1: state::sha1_of(&rom()) };
        state::encode(&id, data)
    };
    if m.load_state(&bytes).is_ok() {
        m.run_frame();
    }
});
