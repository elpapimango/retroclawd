//! The SID against VICE 3.10's reSID: runs the programs `scenarios/c64/sid_probe.py run DIR --x64sc x64sc` made and
//! compares what they read from OSC3 and ENV3 with VICE's dumps.
//!
//! `RC_SID_PROBE=DIR cargo test --release -p c64 --test sid_probe -- --ignored --nocapture`

use c64::C64;
use machine::Machine;

const BUFFER: u16 = 0x4000;

fn run(prg: &[u8], model: sid::SidModel) -> Vec<u8> {
    let rom = |name: &str| {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../roms/c64/");
        std::fs::read(format!("{folder}{name}")).unwrap()
    };
    let mut c64 = C64::new(
        rom("kernal-901227-03.bin"),
        rom("basic-901226-01.bin"),
        rom("chargen-901225-01.bin"),
    )
    .unwrap();
    c64.set_vic_accuracy(c64::VicAccuracy::Cycle);
    c64.set_sid_model(model);
    for _ in 0..3_000_000 {
        c64.step();
    }
    c64.load(0x0801, &prg[2..]);
    c64.set_pc(2061);
    // Every program ends in a jump to itself.
    let mut last = 0;
    while c64.pc() != last {
        last = c64.pc();
        c64.step();
    }
    // $02 holds the page after the last sample.
    let used = (usize::from(c64.read_memory(2)) << 8) - usize::from(BUFFER);
    (0..used)
        .map(|i| c64.read_memory(machine::Addr::from(BUFFER) + i as machine::Addr))
        .collect()
}

#[test]
#[ignore = "needs a folder made by scenarios/c64/sid_probe.py"]
fn osc3_and_env3_read_as_in_vice() {
    let folder = std::path::PathBuf::from(std::env::var("RC_SID_PROBE").expect("RC_SID_PROBE"));
    let mut programs: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "prg"))
        .collect();
    programs.sort();
    assert!(!programs.is_empty());
    let mut failed = Vec::new();
    for path in programs {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let Ok(vice) = std::fs::read(folder.join(format!("{name}.vice.bin"))) else {
            continue;
        };
        let model = match name.ends_with("8580") {
            true => sid::SidModel::Mos8580,
            false => sid::SidModel::Mos6581,
        };
        let ours = run(&std::fs::read(&path).unwrap(), model);
        let used = ours.len();
        let differ = (0..used).filter(|&i| ours[i] != vice[i]).count();
        let first = (0..used).find(|&i| ours[i] != vice[i]);
        let bits: u32 = (0..used).map(|i| (ours[i] ^ vice[i]).count_ones()).sum();
        if let Some(at) = first {
            let to = (at + 12).min(used);
            println!("  ours {:?}\n  vice {:?}", &ours[at..to], &vice[at..to]);
        }
        println!("{name:24} {differ:6} samples differ, {bits:6} bits, first at {first:?}");
        // VICE's free-running rate counter is at an unknown point when a program starts, so an envelope may be one step
        // ahead or four samples (64 cycles) early or late. An 8580 can show OSC3 one sample later, and the noise
        // register's clock is two cycles late in VICE. The combined
        // waveforms are a fitted model (`sid::Mix`): at most 3 % of the bits.
        if name.starts_with("env") {
            let wrong = (0..used).find(|&i| {
                let near = &vice[i.saturating_sub(4)..(i + 5).min(used)];
                let (low, high) = (near.iter().min().unwrap(), near.iter().max().unwrap());
                !(low.saturating_sub(1)..=high.saturating_add(1)).contains(&ours[i])
            });
            if let Some(at) = wrong {
                println!(
                    "{name}: wrong level at {at}: {} instead of {}",
                    ours[at], vice[at]
                );
                failed.push(name);
            }
            continue;
        }
        let allowed = match name.split('.').next().unwrap() {
            "saw" | "tri" => 64 * u32::from(model == sid::SidModel::Mos8580),
            "pulse_half" => 0,
            noise if noise.starts_with("noise") => 400,
            _ => 1000,
        };
        if bits > allowed {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
