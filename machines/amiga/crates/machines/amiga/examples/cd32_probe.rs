//! Our side of `machines/amiga/scenarios/cd32_trace.py`: runs the CD32 and prints the same packet log, so the two can be compared.
//!
//!     cd32-probe KICKSTART EXTENDED DISC|- FRAMES [KEY=VALUE ...]
//!
//! `input=FILE` (lines `FRAME buttons`, the RetroPad names of the reference's script), `frame=N[,N...]` (writes `fN.ppm`), `ram=N[,N...]`,
//! `hashes=FILE`, `audio=FILE` (raw stereo 16-bit), `probe=FRAME:FILE`, `dump=FROM:LEN` (hexadecimal), `out=DIR`, `double=1`, `quiet=1`,
//! `nvram=FILE` (read first, written after), `regs=1` (the chips' registers at the end),
//! `states=1` (saves and loads the machine every 50 frames).
use amiga::cd32::pad;
use amiga::{Amiga, Config, Disc, JoyBits};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const TX: [usize; 11] = [1, 2, 1, 1, 12, 2, 1, 1, 4, 1, 4];
const RX: [usize; 16] = [1, 3, 3, 3, 3, 3, 16, 21, 3, 1, 3, 1, 1, 1, 1, 1];

fn long(ram: &[u8], at: usize) -> usize {
    u32::from_be_bytes(ram[at..at + 4].try_into().unwrap()) as usize
}

/// The driver's base, data buffer and ring page, as the reference's script finds them.
fn find_driver(ram: &[u8]) -> Option<(usize, usize, usize)> {
    (0..0x2_0000).step_by(2).find_map(|i| {
        let (data, misc) = (long(ram, i), long(ram, i + 4));
        (misc != 0
            && misc % 1024 == 0
            && long(ram, i + 8) == misc + 0x200
            && long(ram, i + 12) == misc + 0x100
            && data % 65536 == 0
            && data < ram.len())
        .then(|| (i.wrapping_sub(0x24), data, misc))
    })
}

fn ring(
    ram: &[u8],
    base: usize,
    at: &mut u8,
    end: u8,
    lens: &[usize],
    extra: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    while *at != end {
        let n = lens
            .get(usize::from(ram[base + usize::from(*at)] & 15))
            .copied()
            .unwrap_or(1)
            + extra;
        if usize::from(end.wrapping_sub(*at)) < n {
            break;
        }
        out.push(
            (0..n)
                .map(|k| format!("{:02x}", ram[base + usize::from(at.wrapping_add(k as u8))]))
                .collect(),
        );
        *at = at.wrapping_add(n as u8);
    }
    out
}

fn buttons(names: &str) -> (JoyBits, u8) {
    let (mut d, mut b) = (0, 0);
    for n in names.split(',').map(str::trim) {
        // the reference core's CD32 pad: B red, A blue, Y green, X yellow, L and R the front buttons, Start play
        match n {
            "up" => d |= JoyBits::UP,
            "down" => d |= JoyBits::DOWN,
            "left" => d |= JoyBits::LEFT,
            "right" => d |= JoyBits::RIGHT,
            "b" => b |= pad::RED,
            "a" => b |= pad::BLUE,
            "y" => b |= pad::GREEN,
            "x" => b |= pad::YELLOW,
            "l" => b |= pad::REVERSE,
            "r" => b |= pad::FORWARD,
            "start" => b |= pad::PLAY,
            "-" | "" => {}
            other => panic!("unknown button {other}"),
        }
    }
    (JoyBits(d), b)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt: HashMap<&str, &str> = args[4..].iter().filter_map(|a| a.split_once('=')).collect();
    let list = |k: &str| -> Vec<u64> {
        opt.get(k).map_or(vec![], |v| {
            v.split(',').map(|n| n.parse().unwrap()).collect()
        })
    };
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| panic!("{p}: {e}"));
    let mut cfg = Config::cd32(read(&args[0]), read(&args[1]));
    cfg.cd_double = opt.contains_key("double");
    let mut m = Amiga::new(cfg).unwrap_or_else(|e| panic!("{e}"));
    if args[2] != "-" {
        m.set_disc(Some(
            Disc::open(Path::new(&args[2])).unwrap_or_else(|e| panic!("{e}")),
        ));
    }
    if let Some(b) = opt.get("nvram").and_then(|p| std::fs::read(p).ok()) {
        m.load_nvram(&b).unwrap();
    }
    let steps: Vec<(u64, String)> = opt.get("input").map_or(vec![], |p| {
        String::from_utf8(read(p))
            .unwrap()
            .lines()
            .filter_map(|l| {
                l.trim()
                    .split_once(' ')
                    .map(|(f, b)| (f.parse().unwrap(), b.to_string()))
            })
            .collect()
    });
    let out = PathBuf::from(opt.get("out").copied().unwrap_or("."));
    std::fs::create_dir_all(&out).unwrap();
    let (frames_at, ram_at) = (list("frame"), list("ram"));
    let probe = opt.get("probe").map(|p| p.split_once(':').unwrap());
    let (mut hashes, mut audio) = (String::new(), Vec::new());
    let (mut drv, mut tx, mut rx) = (None, 0u8, 0u8);
    let mut slots = [(0usize, 0usize); 16];
    for n in 1..=args[3].parse::<u64>().unwrap() {
        for (_, b) in steps.iter().filter(|s| s.0 == n) {
            let (d, b) = buttons(b);
            m.pad(1, d, b);
        }
        m.run_frame();
        if let Some(why) = m.stopped() {
            println!("{n} STOPPED {why}\n{}", m.debug_state());
            break;
        }
        if opt.contains_key("states") && n % 50 == 0 {
            let s = m.save_state().unwrap();
            m.load_state(&s).unwrap();
        }
        audio.extend(m.drain_audio());
        if let Some((at, file)) = probe
            && at.parse() == Ok(n)
        {
            for (i, b) in read(file).iter().enumerate() {
                m.poke8(0x1C_0000 + i as u32, *b);
            }
            for (i, b) in 0x1C_0000u32.to_be_bytes().iter().enumerate() {
                m.poke8(0x6C + i as u32, *b);
            }
        }
        if opt.contains_key("hashes") {
            let crc = m.frame().iter().fold(0xCBF2_9CE4_8422_2325u64, |h, p| {
                (h ^ u64::from(*p)).wrapping_mul(0x100_0000_01B3)
            });
            hashes += &format!("{n} {crc:016x}\n");
        }
        if frames_at.contains(&n) {
            let (w, h) = m.frame_size();
            let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
            ppm.extend(m.frame().iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
            std::fs::write(out.join(format!("f{n}.ppm")), ppm).unwrap();
        }
        if ram_at.contains(&n) {
            std::fs::write(out.join(format!("r{n}.bin")), m.chip_ram()).unwrap();
        }
        if opt.contains_key("quiet") {
            continue;
        }
        let ram = m.chip_ram();
        if drv.is_none() {
            drv = find_driver(ram);
            if let Some((b, d, r)) = drv {
                println!("{n} driver ${b:06X} data ${d:06X} rings ${r:06X}");
            }
        }
        let Some((base, data, rings)) = drv else {
            continue;
        };
        for p in ring(ram, rings + 0x200, &mut tx, ram[base + 0x12E], &TX, 1) {
            println!("{n} tx {p}");
        }
        for p in ring(ram, rings, &mut rx, ram[base + 0x12D], &RX, 0) {
            println!("{n} rx {p}");
        }
        for (s, old) in slots.iter_mut().enumerate() {
            let now = (long(ram, data + s * 4096), long(ram, data + s * 4096 + 12));
            if now != *old {
                *old = now;
                if now.0 & 0x8000 == 0 {
                    println!("{n} sec {s} {:08x} {:08x}", now.0, now.1);
                }
            }
        }
    }
    if opt.contains_key("regs") {
        println!("pc {:06X} {}", m.pc(), m.debug_state());
        let mut hist = std::collections::BTreeMap::new();
        for _ in 0..20_000 {
            m.step();
            *hist.entry(m.pc()).or_insert(0u32) += 1;
        }
        println!("next 20000 instructions, by address: {hist:06X?}");
    }
    if let Some(p) = opt.get("hashes") {
        std::fs::write(p, hashes).unwrap();
    }
    if let Some(p) = opt.get("audio") {
        std::fs::write(
            p,
            audio
                .iter()
                .flat_map(|s: &i16| s.to_le_bytes())
                .collect::<Vec<u8>>(),
        )
        .unwrap();
    }
    if let (Some(p), Some(b)) = (opt.get("nvram"), m.nvram()) {
        std::fs::write(p, b).unwrap();
    }
    if let Some((from, len)) = opt.get("dump").and_then(|d| d.split_once(':')) {
        let (from, len) = (
            usize::from_str_radix(from, 16).unwrap(),
            usize::from_str_radix(len, 16).unwrap(),
        );
        println!(
            "dump {}",
            m.chip_ram()[from..from + len]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
    }
}
