//! Bring-up probe: `ROM=game.pce FRAMES=120 OUT=frame.ppm cargo run --release -p pcengine --example probe`.
//! Prints the CPU and the video registers and writes the picture as a PPM; `RC_TRACE=n` also prints the first n
//! instructions. With `DISC=game.chd` (or a `.cue`/`.iso`) it is a CD-ROM² console: `SYSCARD` (or `ROM`) is the System
//! Card, `SYSTEM_CARD` 1, 2 or 3 (default 3); `ADPCMLOG=1` prints when ADPCM starts and stops. The console is a TurboGrafx-16 (the plugin's default); `CONSOLE=pce` makes it a
//! PC Engine (the I/O port's bit 6 set, fact M5).
use pcengine::{Console, PcEngine, SystemCard};

fn main() {
    let rom = std::fs::read(
        std::env::var("SYSCARD")
            .or_else(|_| std::env::var("ROM"))
            .expect("ROM or SYSCARD"),
    )
    .unwrap();
    let frames: u64 = std::env::var("FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let mut e = match std::env::var("DISC") {
        Ok(d) => {
            let disc = disc::Disc::open(std::path::Path::new(&d)).expect("DISC");
            let card = SystemCard::from_option(
                &std::env::var("SYSTEM_CARD").unwrap_or_else(|_| "3".to_string()),
            )
            .unwrap();
            PcEngine::from_cd(rom, disc, console(), card).unwrap()
        }
        Err(_) => PcEngine::from_card(rom, console()).unwrap(),
    };
    e.set_supergrafx(std::env::var("SUPERGRAFX").is_ok());
    // RC_CDLOG=n: print the last n accesses to the CD interface at the end
    let cdlog: usize = std::env::var("RC_CDLOG")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if cdlog > 0
        && let Some(cd) = e.cd_mut()
    {
        cd.log = Some(Vec::new());
    }
    let trace: usize = std::env::var("RC_TRACE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    for i in 0..trace {
        let pc = e.cpu.pc;
        let bytes: Vec<u8> = (0..7).map(|k| e.peek_logical(pc.wrapping_add(k))).collect();
        let (text, _) = huc6280::disassemble::disassemble(&bytes, pc);
        println!(
            "{i:6} {pc:04X} {text:28} A={:02X} X={:02X} Y={:02X} S={:02X} P={:02X}",
            e.cpu.a, e.cpu.x, e.cpu.y, e.cpu.s, e.cpu.p
        );
        e.step();
    }
    let mut clocks = 0u64;
    let mut audio: Vec<f32> = Vec::new();
    let (mut psg_part, mut cd_part): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    // PRESS=frame:Key,frame:Key... holds a key from that frame on (prefix `-` to release); `frame.line:Key` from that line of
    // the frame (the video controller's line, 0 at the frame's start)
    let mut presses: Vec<(u64, u32, String, bool)> = std::env::var("PRESS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|p| {
            p.split_once(':').map(|(f, k)| {
                let (frame, line) = f.split_once('.').unwrap_or((f, "0"));
                (
                    frame.parse().unwrap_or(0),
                    line.parse().unwrap_or(0),
                    k.to_string(),
                    false,
                )
            })
        })
        .collect();
    let adpcm_log = std::env::var("ADPCMLOG").is_ok();
    // ADPCMOUT=file.wav: the ADPCM output alone (mono, the sound generator's rate)
    let adpcm_out = std::env::var("ADPCMOUT").ok();
    if adpcm_out.is_some()
        && let Some(cd) = e.cd_mut()
    {
        cd.adpcm_tap = Some(Vec::new());
    }
    // CDCMDS=1: each drive command as it executes, with its frame
    let cd_cmds = std::env::var("CDCMDS").is_ok();
    if cd_cmds && let Some(cd) = e.cd_mut() {
        cd.drive_mut().commands = Some(Vec::new());
    }
    let mut adpcm_was = false;
    let mut fade_was = 0u8;
    // frames are the video controller's own (262 or 263 lines, fact V17), as the reference counts them; a fixed 263-line
    // unit drifts a frame every 262 against a 262-line game
    // frames end where the vertical blank starts, as the host's and the reference's do: each frame spends the clocks to the
    // next blank as counted at its start
    let mut vf = 0u64;
    let mut budget = u64::from(e.clocks_to_frame_end());
    let mut spent = 0u64;
    while vf < frames {
        let now = vf;
        let line = e.line();
        for (f, l, k, done) in &mut presses {
            if !*done && (now > *f || (now == *f && line >= *l)) {
                *done = true;
                match k.strip_prefix('-') {
                    Some(key) => e.set_key(key, false),
                    None => e.set_key(k, true),
                };
            }
        }
        let c = u64::from(e.step());
        clocks += c;
        spent += c;
        if spent >= budget {
            vf += 1;
            spent = 0;
            budget = u64::from(e.clocks_to_frame_end());
        }
        let fr = vf;
        // ADPCMLOG=1 also prints each new value of the fade register $180F
        if adpcm_log && let Some(cd) = e.cd_mut() {
            let f = cd.read(0x180F);
            if f != fade_was {
                fade_was = f;
                println!("fade $180F = {f:02X} at frame {}", fr);
            }
        }
        // ADPCMLOG=1: a line whenever the ADPCM block starts or stops playing (frame, length left)
        if adpcm_log && let Some(cd) = e.cd() {
            let now = cd.adpcm().playing();
            if now != adpcm_was {
                adpcm_was = now;
                // ADPCMRAM=dir: the ADPCM RAM as each sample starts, dir/<frame>-<address>-<rate>.bin
                if now && let Ok(dir) = std::env::var("ADPCMRAM") {
                    let (ram, addr, rate) = cd.adpcm().debug_view();
                    let frame = fr;
                    std::fs::write(format!("{dir}/{frame}-{addr:04X}-{rate:X}.bin"), ram).unwrap();
                }
                println!(
                    "adpcm {} at frame {} (length {:04X})",
                    if now { "starts" } else { "stops" },
                    fr,
                    cd.adpcm().length()
                );
            }
        }
        if cd_cmds
            && let Some(cd) = e.cd_mut()
            && let Some(list) = &mut cd.drive_mut().commands
        {
            for c in list.drain(..) {
                let hex: Vec<String> = c.iter().map(|b| format!("{b:02X}")).collect();
                println!("cmd at frame {}: {}", fr, hex.join(" "));
            }
        }
        if let Some(why) = e.stopped() {
            println!("stopped at frame {}: {why} (PC={:04X})", fr, e.cpu.pc);
            break;
        }
        if clocks % 4096 < 16 {
            let (p, c) = e.drain_audio_parts();
            mix_parts(&mut audio, &mut psg_part, &mut cd_part, p, c);
        }
    }
    let (p, c) = e.drain_audio_parts();
    mix_parts(&mut audio, &mut psg_part, &mut cd_part, p, c);
    // PARTSOUT=prefix: the sound generator and the CD unit apart, as prefix-psg.wav and prefix-cd.wav
    if let Ok(prefix) = std::env::var("PARTSOUT") {
        write_wav(&format!("{prefix}-psg.wav"), &psg_part);
        write_wav(&format!("{prefix}-cd.wav"), &cd_part);
    }
    if let Some(path) = &adpcm_out
        && let Some(tap) = e.cd_mut().and_then(|cd| cd.adpcm_tap.take())
    {
        let mut w = Vec::new();
        let n = tap.len() as u32 * 2;
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + n).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&pcengine::SAMPLE_RATE.to_le_bytes());
        w.extend_from_slice(&(pcengine::SAMPLE_RATE * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&n.to_le_bytes());
        for v in tap {
            w.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        std::fs::write(path, w).unwrap();
    }
    if let Ok(out) = std::env::var("AUDIOOUT") {
        let mut w = Vec::new();
        let data: Vec<u8> = audio
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
            .collect();
        w.extend(b"RIFF");
        w.extend((36 + data.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(2u16.to_le_bytes());
        w.extend(44_100u32.to_le_bytes());
        w.extend((44_100u32 * 4).to_le_bytes());
        w.extend(4u16.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend((data.len() as u32).to_le_bytes());
        w.extend(data);
        std::fs::write(out, w).unwrap();
    }
    let tail: usize = std::env::var("RC_TRACE_END")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    for i in 0..tail {
        let pc = e.cpu.pc;
        let bytes: Vec<u8> = (0..7).map(|k| e.peek_logical(pc.wrapping_add(k))).collect();
        let (text, _) = huc6280::disassemble::disassemble(&bytes, pc);
        println!(
            "end{i:4} {pc:04X} {text:28} A={:02X} X={:02X} Y={:02X} P={:02X} line={}",
            e.cpu.a,
            e.cpu.x,
            e.cpu.y,
            e.cpu.p,
            e.line()
        );
        e.step();
    }
    if let Some(log) = e.cd().and_then(|c| c.log.as_ref()) {
        for l in &log[log.len().saturating_sub(cdlog)..] {
            println!("cd {l}");
        }
    }
    let c = &e.cpu;
    println!(
        "PC={:04X} A={:02X} X={:02X} Y={:02X} S={:02X} P={:02X} fast={} MPR={:02X?}",
        c.pc, c.a, c.x, c.y, c.s, c.p, c.fast, c.mpr
    );
    let v = e.vdc();
    for r in 0..0x14 {
        print!("R{r:02X}={:04X} ", v.register(r));
    }
    println!();
    println!(
        "VCE ctrl dot={} lines={} pal0={:03X} pal1={:03X} pal16={:03X}",
        e.vce().dot_clock(),
        e.vce().lines(),
        e.vce().entry(0),
        e.vce().entry(1),
        e.vce().entry(0x11)
    );
    for i in 0..8 {
        let w = &v.satb()[i * 4..i * 4 + 4];
        println!(
            "SAT{i}: y={:03X} x={:03X} pat={:04X} attr={:04X}",
            w[0], w[1], w[2], w[3]
        );
    }
    println!(
        "timer reload/enabled: {:?}  irq mask/timer-pending: {:?}",
        e.timer(),
        e.irq_state()
    );
    let pal_nz = (0..512u16).filter(|i| e.vce().entry(*i) != 0).count();
    println!(
        "palette nonzero entries: {pal_nz}; first: {:03X?}",
        (0..32u16).map(|i| e.vce().entry(i)).collect::<Vec<_>>()
    );
    // VRAMOUT=file: the 32K words of VRAM, little-endian (as Beetle PCE Fast's RETRO_MEMORY_VIDEO_RAM)
    if let Ok(out) = std::env::var("VRAMOUT") {
        let bytes: Vec<u8> = e
            .vdc()
            .vram()
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        std::fs::write(out, bytes).unwrap();
    }
    if let Ok(a) = std::env::var("VRAMAT") {
        let a = usize::from_str_radix(&a, 16).unwrap();
        for r in 0..8 {
            let w: Vec<String> = (0..8)
                .map(|i| format!("{:04X}", v.vram()[(a + r * 8 + i) & 0x7FFF]))
                .collect();
            println!("VRAM {:04X}: {}", a + r * 8, w.join(" "));
        }
    }
    {
        // runs of non-zero VRAM words, 256-word blocks
        let mut line = String::new();
        for blk in 0..128 {
            let n = v.vram()[blk * 256..blk * 256 + 256]
                .iter()
                .filter(|w| **w != 0)
                .count();
            line.push(if n == 0 {
                '.'
            } else if n < 64 {
                'o'
            } else {
                '#'
            });
        }
        println!("VRAMMAP {line}");
    }
    let nz = v.vram().iter().filter(|w| **w != 0).count();
    println!("VRAM nonzero words: {nz}; frame {}", v.frame);
    if let Ok(out) = std::env::var("RAMOUT") {
        let ram: Vec<u8> = (0..0x2000u32).map(|a| e.peek((0xF8 << 13) | a)).collect();
        std::fs::write(out, ram).unwrap();
    }
    if let (Ok(out), Some(bram)) = (std::env::var("BRAMOUT"), e.backup_ram()) {
        std::fs::write(out, bram).unwrap();
    }
    if let Ok(out) = std::env::var("OUT") {
        let (w, h, rgb) = e.render_rgb();
        let mut f = format!("P6\n{w} {h}\n255\n").into_bytes();
        f.extend(rgb);
        std::fs::write(out, f).unwrap();
    }
}

/// The console: a TurboGrafx-16 unless `CONSOLE=pce`.
fn console() -> Console {
    if std::env::var("CONSOLE").is_ok_and(|c| c == "pce") {
        Console::PcEngine
    } else {
        Console::TurboGrafx16
    }
}

/// Adds one drain's sound generator and CD unit samples to the mix and to each part's own record.
fn mix_parts(
    audio: &mut Vec<f32>,
    psg_part: &mut Vec<f32>,
    cd_part: &mut Vec<f32>,
    psg: Vec<f32>,
    cd: Vec<f32>,
) {
    let mut mixed = psg.clone();
    for (o, c) in mixed.iter_mut().zip(&cd) {
        *o += c;
    }
    let n = psg.len();
    psg_part.extend(&psg);
    cd_part.extend(cd.iter().copied().chain(std::iter::repeat(0.0)).take(n));
    audio.extend(mixed);
}

/// Interleaved stereo samples as a 16-bit WAV at the sound generator's rate.
fn write_wav(path: &str, s: &[f32]) {
    let mut w = Vec::new();
    let n = (s.len() * 2) as u32;
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + n).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&pcengine::SAMPLE_RATE.to_le_bytes());
    w.extend_from_slice(&(pcengine::SAMPLE_RATE * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&n.to_le_bytes());
    for v in s {
        w.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, w).unwrap();
}
