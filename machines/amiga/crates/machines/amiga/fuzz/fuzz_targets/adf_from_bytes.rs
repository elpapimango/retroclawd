//! Arbitrary bytes as an ADF: refused by name or accepted; an accepted image reads every track and writes one back without a panic.
#![no_main]

use amiga::adf::{Adf, SYNC, TRACK_WORDS};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(mut adf) = Adf::from_bytes(data.to_vec()) else { return };
    let track = adf.mfm_track(data.first().copied().unwrap_or(0) % 80, data.get(1).copied().unwrap_or(0) % 2);
    assert_eq!(track.len(), TRACK_WORDS);
    // a track made of the fuzz bytes (with a sync word where the data says) goes back in: never a panic
    let mut raw: Vec<u16> = data.chunks(2).map(|c| u16::from(c[0]) << 8 | u16::from(*c.get(1).unwrap_or(&0))).collect();
    raw.resize(TRACK_WORDS, SYNC);
    let _ = adf.write_track(0, 0, &raw);
});
