//! A save state with a right checksum and wrong contents is refused or runs: it never stops the program.

use std::panic::{AssertUnwindSafe, catch_unwind};
use x68000::{Config, Execution, Model, X68000, config, state};

fn machine() -> X68000 {
    // a program that reads and writes over the chips' registers, so that whatever a state holds is used
    let mut ipl = vec![0u8; config::IPL_BYTES];
    ipl[0x1_0000..0x1_0008].copy_from_slice(&[0, 0, 0x20, 0, 0, 0xFF, 0, 0x10]);
    let program: &[u16] = &[
        0x41F9, 0x00E8, 0x0000, // lea $E80000,a0
        0x3018, // move.w (a0)+,d0
        0xB1FC, 0x00E8, 0xC000, // cmpa.l #$E8C000,a0
        0x65F6, // bcs.s back to the move
        0x60EE, // bra.s to the start
    ];
    for (i, w) in program.iter().enumerate() {
        ipl[0x1_0010 + 2 * i..][..2].copy_from_slice(&w.to_be_bytes());
    }
    let mut m = X68000::new(Config {
        model: Model::X68000,
        cpu_hz: 10_000_000,
        ram_mib: 1,
        execution: Execution::Accurate,
        ipl,
        cg: vec![0; config::CG_BYTES],
        sram: None,
        fit_ram: true,
        rtc_time: 0,
    })
    .unwrap();
    m.insert_disk(0, Some("x.xdf"), &vec![0x5A; 1_261_568], false)
        .unwrap();
    (0..3).for_each(|_| m.run_frame());
    m
}

#[test]
fn a_damaged_state_never_panics_or_hangs() {
    let good = machine();
    let saved = good.save_state();
    let payload = state::decode(&saved, &good.identity()).unwrap();
    // the bytes that are not one of the big memories: those where the neighbourhood is not all alike
    let places: Vec<usize> = (0..payload.len())
        .filter(|&i| {
            let near = &payload[i.saturating_sub(24)..(i + 24).min(payload.len())];
            near.iter().any(|b| *b != near[0])
        })
        .collect();
    assert!(places.len() > 1000, "{} places", places.len());
    std::panic::set_hook(Box::new(|info| eprintln!("{info}")));
    let seeded = std::env::var("X68K_FUZZ_SEED")
        .ok()
        .and_then(|n| n.parse().ok());
    let mut seed: u32 = seeded.unwrap_or(0x1234_5678);
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    let runs = std::env::var("X68K_FUZZ")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(400);
    let mut taken = 0;
    for _ in 0..runs {
        let mut bad = payload.to_vec();
        let mut changes = Vec::new();
        for _ in 0..=random() % 3 {
            let (at, v) = (
                places[random() % places.len()],
                [0, 1, 0x7F, 0x80, 0xFF, random() as u8][random() % 6],
            );
            bad[at] = v;
            changes.push((at, v));
        }
        let bytes = state::encode(&good.identity(), &bad);
        let mut m = good.clone();
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let ok = m.load_state(&bytes).is_ok();
            if ok {
                (0..30_000).for_each(|_| _ = m.step());
                _ = (
                    m.save_state(),
                    m.frame_rgb(),
                    m.drain_audio(),
                    m.disk_image(0),
                );
            }
            ok
        }));
        match ran {
            Ok(ok) => taken += u32::from(ok),
            Err(e) => {
                let why = e
                    .downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_else(|| format!("{:?}", e.downcast_ref::<&str>()));
                panic!("changes {changes:?} of {}: {why}", payload.len());
            }
        }
    }
    assert!(
        taken > runs / 10,
        "only {taken} of {runs} were taken: the test tests nothing"
    );
}
