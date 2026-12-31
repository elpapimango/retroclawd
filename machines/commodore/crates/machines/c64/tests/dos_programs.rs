//! BASIC programs that use the disk the way games and utilities do (SEQ and REL files, the command and error channel,
//! VERIFY, format, scratch, validate, a high score saved over the old one), typed in and run twice with the real
//! KERNAL: against the virtual drive and against a true 1541 running its real DOS. The screens, the directory and the
//! files must come out the same.
//!
//! `cargo test --release -p c64 --test dos_programs -- --ignored --nocapture`

use machine::Machine;

fn rom(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../../roms/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|_| panic!("{name} is needed"))
}

fn blank_disk() -> d64::D64 {
    let per_track = |t: u8| -> usize { usize::from(d64::sectors_per_track(t)) };
    let mut bytes = vec![0u8; 683 * 256];
    let bam: usize = (1..18u8).map(per_track).sum::<usize>() * 256;
    bytes[bam] = 18;
    bytes[bam + 1] = 1;
    bytes[bam + 0xA2] = b'6';
    bytes[bam + 0xA3] = b'4';
    bytes[bam + 0xA5] = b'2';
    bytes[bam + 0xA6] = b'A';
    for t in 1..=35u8 {
        let base = bam + 4 + (t as usize - 1) * 4;
        let mut free = per_track(t);
        for s in 0..per_track(t) {
            bytes[base + 1 + s / 8] |= 1 << (s % 8);
        }
        if t == 18 {
            bytes[base + 1] &= !0b11;
            free -= 2;
        }
        bytes[base] = free as u8;
    }
    bytes[bam + 256 + 1] = 0xFF;
    d64::D64::parse(&bytes).unwrap()
}

/// A C64 with either kind of drive.
struct Bench {
    c64: c64::C64,
    drive: Option<(c1541::C1541, c1541::IecBus, f64)>,
}

impl Bench {
    fn new(true_drive: bool) -> Self {
        let mut c64 = c64::C64::new(
            rom("c64/kernal-901227-03.bin"),
            rom("c64/basic-901226-01.bin"),
            rom("c64/chargen-901225-01.bin"),
        )
        .unwrap();
        let drive = true_drive.then(|| {
            let dos = rom("1541/dos1541-325302-01+901229-05.bin");
            let mut drive = c1541::C1541::new(dos, 8).unwrap();
            drive.attach_disk(blank_disk());
            (drive, c1541::IecBus::new(), 0.0)
        });
        if !true_drive {
            c64.load_disk(blank_disk());
        }
        let mut bench = Self { c64, drive };
        bench.run(3_000_000);
        bench
    }

    fn run(&mut self, cycles: u64) {
        let mut total = 0;
        while total < cycles {
            let used = self.c64.step();
            total += u64::from(used);
            if let Some((drive, bus, owed)) = &mut self.drive {
                propagate(bus, &mut self.c64, drive);
                *owed += f64::from(used) * drive.clock_hz() as f64 / 985_248.0;
                while *owed >= 1.0 {
                    *owed -= f64::from(drive.step());
                    propagate(bus, &mut self.c64, drive);
                }
            }
        }
    }

    /// Types at the prompt and waits for it to come back.
    fn enter(&mut self, text: &str) {
        for line in text.lines() {
            for ch in line.trim().bytes().chain(*b"\r") {
                let mut waited = 0;
                while self.c64.read_memory(0xC6) != 0 {
                    self.run(1_000);
                    waited += 1;
                    assert!(waited < 200_000, "no longer reads keys:\n{}", self.screen());
                }
                self.c64.load(0x0277, &[ch]);
                self.c64.load(0xC6, &[1]);
            }
        }
        for _ in 0..40_000 {
            self.run(20_000);
            if (0xE5CD..=0xE5D4).contains(&self.c64.pc()) && self.c64.read_memory(0xC6) == 0 {
                self.run(40_000);
                return;
            }
        }
        panic!("the program never came back:\n{}", self.screen());
    }

    fn screen(&self) -> String {
        let rows: Vec<String> = (0..25)
            .map(|r| {
                let row: String = (0..40)
                    .map(|c| match self.c64.read_memory(0x0400 + r * 40 + c) & 0x7F {
                        b @ 1..=26 => (b + 64) as char,
                        b @ 32..=63 => b as char,
                        _ => ' ',
                    })
                    .collect();
                row.trim_end().to_string()
            })
            .collect();
        rows.join("\n").trim_end().to_string()
    }

    fn disk(&mut self) -> d64::D64 {
        // Let the DOS finish and its motor stop.
        self.run(4_000_000);
        let bytes = match &mut self.drive {
            Some((drive, ..)) => drive.disk_image(),
            None => self.c64.disk_image(),
        };
        d64::D64::parse(&bytes.unwrap()).unwrap()
    }
}

fn propagate(bus: &mut c1541::IecBus, c64: &mut c64::C64, drive: &mut c1541::C1541) {
    let (atn, clock, data) = c64.iec_output();
    bus.set_computer_outputs(atn, clock, data);
    let (dc, dd) = drive.iec_output();
    bus.set_drive_outputs(dc, dd);
    c64.set_iec_input(bus.clock(), bus.data());
    drive.set_iec_input(bus.atn(), bus.clock(), bus.data());
}

/// Name, type and contents of every file, with where each sector chain starts.
fn files(disk: &d64::D64) -> Vec<String> {
    disk.directory_entries()
        .iter()
        .map(|e| {
            let sum = disk.read_file(e).map(|f| {
                (
                    f.len(),
                    f.iter()
                        .fold(7u32, |h, &b| h.wrapping_mul(31) + u32::from(b)),
                )
            });
            format!("{e:?} {sum:?}")
        })
        .collect()
}

fn both(name: &str, script: &[&str]) {
    let run = |true_drive: bool| {
        let mut bench = Bench::new(true_drive);
        let mut screens = Vec::new();
        for part in script {
            bench.enter(part);
            screens.push(bench.screen());
        }
        let disk = bench.disk();
        (screens, files(&disk), disk)
    };
    let (real, ours) = std::thread::scope(|s| {
        let real = s.spawn(|| run(true));
        let ours = s.spawn(|| run(false));
        (real.join().unwrap(), ours.join().unwrap())
    });
    for (i, (real, ours)) in real.0.iter().zip(&ours.0).enumerate() {
        println!("--- {name} {i}, the 1541\n{real}");
        if real != ours {
            println!("--- {name} {i}, the virtual drive\n{ours}");
        }
        assert_eq!(real, ours, "{name}: screen {i}");
    }
    assert_eq!(real.1, ours.1, "{name}: files");
    let (real, ours) = (real.2.to_bytes(), ours.2.to_bytes());
    let differ: Vec<_> = (0..real.len() / 256)
        .filter(|s| real[s * 256..][..256] != ours[s * 256..][..256])
        .collect();
    println!("{name}: {} sectors differ", differ.len());
    for &s in differ.iter().take(3) {
        let (a, b) = (&real[s * 256..][..256], &ours[s * 256..][..256]);
        let at: Vec<_> = (0..256).filter(|&i| a[i] != b[i]).take(8).collect();
        println!(
            "  sector {s}: {:?}",
            at.iter().map(|&i| (i, a[i], b[i])).collect::<Vec<_>>()
        );
    }
}

/// Prints the error channel.
const STATUS: &str =
    "9000 OPEN15,8,15:INPUT#15,A$,B$,C$,D$:PRINTA$\",\"B$\",\"C$\",\"D$:CLOSE15:RETURN";

#[test]
#[ignore = "runs a real KERNAL and DOS; use --release"]
fn sequential_files() {
    both(
        "seq",
        &[
            "NEW
             10 OPEN2,8,2,\"SCORES,S,W\"
             20 FORI=1TO90:PRINT#2,\"PLAYER\"I\",\"I*I:NEXT:CLOSE2:GOSUB9000
             30 OPEN2,8,2,\"SCORES,S,A\":PRINT#2,\"LAST\":CLOSE2:GOSUB9000
             40 OPEN2,8,2,\"SCORES,S,R\"
             50 INPUT#2,A$:N=N+1:S=ST:IFS=0THEN50
             60 CLOSE2:PRINTN;S;A$:GOSUB9000
             70 OPEN2,8,2,\"NOTHERE,S,R\":GOSUB9000:CLOSE2
             80 OPEN2,8,2,\"SCORES,S,W\":GOSUB9000:CLOSE2
             90 OPEN2,8,2,\"SCORES,P,R\":GOSUB9000:CLOSE2
             100 END",
            STATUS,
            "RUN",
            "LOAD\"$\",8\nLIST",
        ],
    );
}

#[test]
#[ignore = "runs a real KERNAL and DOS; use --release"]
fn relative_files() {
    both(
        "rel",
        &[
            "NEW
             10 OPEN15,8,15:OPEN2,8,2,\"DATA,L,\"+CHR$(30)
             20 GOSUB500
             30 R=20:GOSUB400:PRINT#2,\"TWENTY\":GOSUB500
             40 R=3:GOSUB400:PRINT#2,\"THREE\":GOSUB500
             50 R=20:GOSUB400:INPUT#2,A$:PRINTA$:GOSUB500
             60 R=3:GOSUB400:INPUT#2,A$:PRINTA$:GOSUB500
             70 R=900:GOSUB400:GOSUB500
             80 R=5:GOSUB400:PRINT#2,\"MUCH TOO LONG FOR A RECORD OF THIRTY\":GOSUB500
             90 CLOSE2:CLOSE15:END
             400 PRINT#15,\"P\"CHR$(98)CHR$(R-INT(R/256)*256)CHR$(INT(R/256))CHR$(1):RETURN
             500 INPUT#15,A$,B$,C$,D$:PRINTA$\",\"B$\",\"C$\",\"D$:RETURN",
            "RUN",
            "LOAD\"$\",8\nLIST",
        ],
    );
}

#[test]
#[ignore = "runs a real KERNAL and DOS; use --release"]
fn commands_and_the_error_channel() {
    both(
        "commands",
        &[
            "NEW
             10 PRINT\"HELLO\"
             20 REM A SHORT PROGRAM",
            "SAVE\"ONE\",8\nVERIFY\"ONE\",8",
            "20 REM CHANGED\nVERIFY\"ONE\",8",
            "SAVE\"ONE\",8\nOPEN1,8,15,\"C0:TWO=0:ONE\":CLOSE1",
            "NEW
             10 GOSUB9000
             20 C$=\"R0:THREE=TWO\":GOSUB8000
             30 C$=\"S0:ONE\":GOSUB8000
             40 C$=\"S0:ONE\":GOSUB8000
             50 C$=\"R0:THREE=NONE\":GOSUB8000
             60 C$=\"C0:THREE=THREE\":GOSUB8000
             70 C$=\"V0\":GOSUB8000
             80 C$=\"I0\":GOSUB8000
             90 C$=\"XYZ\":GOSUB8000
             95 C$=\"UI\":GOSUB8000
             99 END
             8000 PRINTC$:OPEN15,8,15,C$:CLOSE15:FORI=1TO2500:NEXT",
            STATUS,
            "RUN",
            "LOAD\"$\",8\nLIST",
        ],
    );
}

#[test]
#[ignore = "runs a real KERNAL and DOS; use --release"]
fn format_then_save_over_the_old_high_score() {
    both(
        "format",
        &[
            "NEW
             5 OPEN15,8,15,\"N0:GAMES,77\":INPUT#15,A$,B$,C$,D$:PRINTA$B$C$D$:CLOSE15
             10 FORJ=1TO3:OPEN2,8,2,\"@0:HISCORE,S,W\":PRINT#2,J*1000:CLOSE2:NEXT
             20 OPEN2,8,2,\"0:HISCORE,S,R\":INPUT#2,A:CLOSE2:PRINTA
             30 GOSUB9000:END",
            STATUS,
            "RUN",
            "LOAD\"$\",8\nLIST",
        ],
    );
}

/// Block commands: a block written and read back, one allocated and freed.
#[test]
#[ignore = "runs a real KERNAL and DOS; use --release"]
fn blocks() {
    both(
        "blocks",
        &[
            "NEW
             10 OPEN15,8,15:OPEN2,8,2,\"#\":GOSUB500
             20 PRINT#2,\"DIRECT ACCESS\"
             30 PRINT#15,\"U2:2,0,1,5\":GOSUB500
             40 PRINT#15,\"B-A:0,1,5\":GOSUB500
             50 PRINT#15,\"B-A:0,1,5\":GOSUB500
             60 PRINT#15,\"U1:2,0,1,5\":PRINT#15,\"B-P:2,1\":INPUT#2,A$:PRINTA$:GOSUB500
             70 PRINT#15,\"B-F:0,1,5\":GOSUB500
             80 PRINT#15,\"U1:2,0,40,5\":GOSUB500
             90 PRINT#15,\"M-R\"CHR$(0)CHR$(3)CHR$(2):GET#15,A$,B$:PRINTLEN(A$)LEN(B$)
             95 CLOSE2:CLOSE15:END
             500 INPUT#15,A$,B$,C$,D$:PRINTA$\",\"B$\",\"C$\",\"D$:RETURN",
            "RUN",
        ],
    );
}
