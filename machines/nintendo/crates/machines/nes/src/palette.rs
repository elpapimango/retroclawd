//! The 64 colours of the 2C02 with the three emphasis bits (512 entries, 0xAARRGGBB). The values are observed, see
//! `palette_data.rs`.

use crate::palette_data::OBSERVED;
use std::sync::OnceLock;

pub fn argb() -> &'static [u32; 512] {
    static P: OnceLock<[u32; 512]> = OnceLock::new();
    P.get_or_init(|| {
        let mut out = [0u32; 512];
        for (o, v) in out.iter_mut().zip(OBSERVED) {
            *o = 0xFF00_0000 | v;
        }
        out
    })
}
