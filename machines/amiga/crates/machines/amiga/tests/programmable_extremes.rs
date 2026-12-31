//! No line or frame length a program can set stops the emulator (`Beam::programmed`): the shortest line, the longest with its extra clock,
//! and blanking registers that leave nothing to show. Needs no Kickstart.
use amiga::{Amiga, Config};

/// `move.w #value,$dff000+reg` for each pair, then a loop.
fn program(writes: &[(u16, u16)]) -> Vec<u8> {
    let mut code: Vec<u16> = writes
        .iter()
        .flat_map(|&(reg, value)| [0x33FC, value, 0x00DF, 0xF000 | reg])
        .collect();
    code.push(0x60FE);
    code.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// A machine whose ROM does those writes at reset.
fn machine(config: fn(Vec<u8>) -> Config, writes: &[(u16, u16)]) -> Amiga {
    let mut rom = vec![0u8; 512 * 1024];
    rom[0..8].copy_from_slice(&[0x00, 0x08, 0, 0, 0x00, 0xF8, 0x00, 0x08]);
    let code = program(writes);
    rom[8..8 + code.len()].copy_from_slice(&code);
    Amiga::new_unhashed(config(rom)).unwrap()
}

#[test]
fn no_programmed_raster_stops_the_machine() {
    let rasters = [
        (0, 0),
        (0, 0x7FF),
        (1, 1),
        (0x71, 0x20C),
        (0xFF, 0),
        (0xFF, 300),
    ];
    for config in [Config::a500_plus, Config::a1200] {
        for beamcon in [0x0080, 0x0880, 0x1080, 0x1880] {
            for (htotal, vtotal) in rasters {
                for blank in [0, 1, 0xFFFF] {
                    let mut m = machine(
                        config,
                        &[
                            (0x1C4, blank),
                            (0x1C6, blank ^ 1),
                            (0x1CC, blank),
                            (0x1CE, blank ^ 1),
                            (0x096, 0x87C0), // bitplanes, copper, blitter, with priority over the processor
                            (0x100, 0x9001), // hires planes
                            (0x040, 0x0FF0), // every channel of the blitter
                            (0x1C0, htotal),
                            (0x1C8, vtotal),
                            (0x1DC, beamcon),
                            (0x058, 0), // the largest blit
                        ],
                    );
                    let case = format!("{beamcon:04X} {htotal:X} {vtotal:X} {blank:X}");
                    for _ in 0..3 {
                        m.run_frame();
                        let (w, h) = m.frame_size();
                        assert!(m.programmable_mode(), "{case}");
                        assert!(w > 0 && h > 0, "{case}: {w} x {h}");
                        assert_eq!(m.frame().len(), w * h, "{case}");
                    }
                }
            }
        }
    }
}
