//! The blitter against the reference core: `scenarios/gen_blit_probe.py` writes the table (target/amiga/p15_blit.json) and the probe
//! `p15_blit.s` run in PUAE leaves the destination windows (target/amiga/p15_blit.puae.ram). Skipped when either file is absent.
use amiga::blitter::Blitter;
use std::path::Path;

fn lcg_fill(mem: &mut [u8], base: usize, words: usize, w: &mut u16) {
    for i in 0..words {
        *w = w.wrapping_mul(0x4E35).wrapping_add(0x1B1);
        mem[base + 2 * i] = (*w >> 8) as u8;
        mem[base + 2 * i + 1] = *w as u8;
    }
}

#[test]
fn blits_equal_the_reference() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga");
    let (Ok(json), Ok(ram)) = (
        std::fs::read_to_string(root.join("p15_blit.json")),
        std::fs::read(root.join("p15_blit.puae.ram")),
    ) else {
        eprintln!("skipped: no p15 table or reference dump");
        return;
    };
    let cases: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    let only: Option<usize> = std::env::var("CASE").ok().and_then(|v| v.parse().ok());
    let mut bad = Vec::new();
    for (n, c) in cases.iter().enumerate() {
        if only.is_some_and(|o| o != n) {
            continue;
        }
        let g = |k: &str| c[k].as_u64().unwrap() as u32;
        let mut mem = vec![0u8; 512 * 1024];
        let mut w = 1u16;
        lcg_fill(&mut mem, 0x50000, 0x800, &mut w);
        lcg_fill(&mut mem, 0x51000, 0x800, &mut w);
        lcg_fill(&mut mem, 0x58000, 0x80, &mut w);
        if g("bg") == 1 {
            mem[0x58000..0x58100].fill(0);
        }
        let orig = mem[0x58000..0x58100].to_vec();
        let mut b = Blitter::new();
        b.con0 = g("con0") as u16;
        b.con1 = g("con1") as u16;
        b.afwm = g("afwm") as u16;
        b.alwm = g("alwm") as u16;
        for (ch, k) in [(2usize, "cpt"), (1, "bpt"), (0, "apt"), (3, "dpt")] {
            b.write_ptr(ch, true, (g(k) >> 16) as u16);
            b.write_ptr(ch, false, g(k) as u16);
        }
        b.modulo = [
            g("amod") as u16 as i16,
            g("bmod") as u16 as i16,
            g("cmod") as u16 as i16,
            g("dmod") as u16 as i16,
        ];
        b.cdat = g("cdat") as u16;
        b.bdat = g("bdat") as u16;
        b.adat = g("adat") as u16;
        let size = g("size");
        let h = match (size >> 6) as usize {
            0 => 1024,
            x => x,
        };
        let wd = match (size & 0x3F) as usize {
            0 => 64,
            x => x,
        };
        if b.line_mode() {
            b.run_line(&mut mem, h);
        } else {
            b.run_area(&mut mem, wd, h);
        }
        let want = &ram[0x60000 + 256 * n..0x60000 + 256 * n + 256];
        let got = &mem[0x58000..0x58100];
        if want != got {
            let first = (0..256).find(|&i| want[i] != got[i]).unwrap();
            if only.is_some() {
                let ch = |v: &[u8]| {
                    (0..256)
                        .filter(|&i| v[i] != orig[i])
                        .map(|i| format!("{i:#x}:{:02X}->{:02X}", orig[i], v[i]))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                eprintln!("REF  changed: {}", ch(want));
                eprintln!("OURS changed: {}", ch(got));
                for r in 0..8 {
                    let o = 0x80 + r * 0x28 - 0x28;
                    if o + 8 <= 256 {
                        eprintln!(
                            "+{o:#04x} want {:02X?} got {:02X?}",
                            &want[o..o + 8],
                            &got[o..o + 8]
                        );
                    }
                }
            }
            bad.push(format!("case {n}: con0 {:04X} con1 {:04X} size {:04X}: first difference at +{first:#x} (want {:02X} got {:02X}), {} bytes differ", g("con0"), g("con1"), size, want[first], got[first], (0..256).filter(|&i| want[i] != got[i]).count()));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} cases differ:\n{}",
        bad.len(),
        cases.len(),
        bad.join("\n")
    );
}
