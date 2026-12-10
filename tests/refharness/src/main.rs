//! refharness: drive a libretro core (a black box) through libretro.h's public ABI and record what it produces.
//!
//!     refharness CORE ROM --frames N [--system-dir D] [--input script.txt] [--option key=value ...]
//!         [--ram-at N:file ...] [--out-ram file] [--out-vram file] [--out-save file] [--ppm-at N:file ...] [--probe X,Y] [--info]
//!
//! Prints one line per frame: `frame N video <sha256> WxH audio <sha256> <samples>`, after `# ...` header lines naming the
//! core, its version and the library's own SHA-256. The same `InputScript` (see the library) replays against our emulator.
//! Core, ROM and system files are untrusted: nothing from them but the core's declared name and version is printed.

use refharness::InputScript;
use refharness::core::{Options, run};

fn die(msg: &str) -> ! {
    eprintln!("refharness: {msg}");
    std::process::exit(2)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut positional = Vec::new();
    let mut o = Options {
        core: String::new(),
        rom: String::new(),
        frames: 0,
        system_dir: ".".into(),
        script: InputScript::default(),
        options: Vec::new(),
        keep: Vec::new(),
        keep_all: false,
        probe: None,
    };
    let (mut ram_at, mut ppm_at) = (Vec::new(), Vec::new());
    let (mut out_ram, mut out_vram, mut out_save) = (None, None, None);
    let mut info_only = false;
    let split = |v: String| -> (u64, String) {
        let (n, f) = v
            .split_once(':')
            .unwrap_or_else(|| die("expected FRAME:FILE"));
        (
            n.parse().unwrap_or_else(|_| die("bad frame number")),
            f.to_string(),
        )
    };
    while let Some(a) = args.next() {
        let mut val = || {
            args.next()
                .unwrap_or_else(|| die(&format!("{a} needs a value")))
        };
        match a.as_str() {
            "--frames" => o.frames = val().parse().unwrap_or_else(|_| die("bad --frames")),
            "--system-dir" => o.system_dir = val(),
            "--input" => {
                let p = val();
                o.script = InputScript::parse(
                    &std::fs::read_to_string(&p).unwrap_or_else(|e| die(&format!("{p}: {e}"))),
                )
                .unwrap_or_else(|e| die(&e));
            }
            "--option" => {
                let v = val();
                let (k, v) = v
                    .split_once('=')
                    .unwrap_or_else(|| die("--option key=value"));
                o.options.push((k.to_string(), v.to_string()));
            }
            "--ram-at" => ram_at.push(split(val())),
            "--ppm-at" => ppm_at.push(split(val())),
            "--out-ram" => out_ram = Some(val()),
            "--out-vram" => out_vram = Some(val()),
            "--out-save" => out_save = Some(val()),
            "--probe" => {
                let v = val();
                let (x, y) = v.split_once(',').unwrap_or_else(|| die("--probe X,Y"));
                o.probe = Some((
                    x.parse().unwrap_or_else(|_| die("bad X")),
                    y.parse().unwrap_or_else(|_| die("bad Y")),
                ));
            }
            "--info" => info_only = true,
            _ => positional.push(a),
        }
    }
    o.core = positional
        .first()
        .cloned()
        .unwrap_or_else(|| die("usage: refharness CORE ROM --frames N"));
    o.rom = positional.get(1).cloned().unwrap_or_default();
    if info_only {
        o.frames = 0;
        if o.rom.is_empty() {
            o.rom = o.core.clone();
        }
    } else if o.rom.is_empty() {
        die("ROM missing");
    }
    o.keep = ram_at
        .iter()
        .chain(ppm_at.iter())
        .map(|(n, _)| *n)
        .collect();
    o.keep.push(o.frames);
    let r = run(&o).unwrap_or_else(|e| die(&e));
    println!("# library-sha256 {}", r.library_sha256);
    println!("# core {} {}", r.core_name, r.core_version);
    if info_only {
        return;
    }
    println!("# rom-sha256 {}", r.rom_sha256);
    println!("# av {}", r.av);
    let write = |path: &str, bytes: &[u8]| {
        std::fs::write(path, bytes).unwrap_or_else(|e| die(&format!("{path}: {e}")))
    };
    for f in &r.frames {
        let px = f
            .probe
            .as_ref()
            .map(|p| format!(" px={p}"))
            .unwrap_or_default();
        println!(
            "frame {} video {} {}x{} audio {} {}{px}",
            f.n, f.video, f.width, f.height, f.audio, f.samples
        );
        for (_, p) in ram_at.iter().filter(|(n, _)| *n == f.n) {
            match &f.ram {
                Some(r) => write(p, r),
                None => eprintln!("refharness: core has no system RAM"),
            }
        }
        for (_, p) in ppm_at.iter().filter(|(n, _)| *n == f.n) {
            let mut out = format!("P6\n{} {}\n255\n", f.width, f.height).into_bytes();
            out.extend(f.rgb.clone().unwrap_or_default());
            write(p, &out);
        }
    }
    for (path, data, name) in [
        (
            out_ram,
            r.frames.last().and_then(|f| f.ram.clone()),
            "system RAM",
        ),
        (out_vram, r.vram, "video RAM"),
        (out_save, r.save_ram, "save RAM"),
    ] {
        if let Some(path) = path {
            match data {
                Some(d) => write(&path, &d),
                None => eprintln!("refharness: core has no {name}"),
            }
        }
    }
}
