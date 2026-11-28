//! Builds a PC Engine CD test disc that the System Card boots into our own program (fact D7).
//!
//! `cargo run -p pcengine --example mkdisc -- SOURCE_DISC PROGRAM.bin OUT_DIR [LOAD_ADDR_HEX]`
//!
//! The first two records of SOURCE_DISC's first data track (a game the owner has; never committed) are copied, since the
//! BIOS checks their text, and the IPL information in the second record is changed to load PROGRAM.bin (a flat image
//! assembled for LOAD_ADDR, default `$4000`; MPR2-MPR6 get banks `$80-$84`, given as 0-4) from record 2 and jump to its start. The disc
//! is written as `OUT_DIR/test.cue` with an audio track 1 (two seconds of a 1 kHz tone, then two of silence) and the data
//! track 2 (`data.iso`, MODE1/2048). The image is never committed.

use disc::{Disc, USER_SECTOR};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [src, prog, out, rest @ ..] = &args[..] else {
        eprintln!("usage: mkdisc SOURCE_DISC PROGRAM.bin OUT_DIR [LOAD_ADDR_HEX]");
        std::process::exit(2);
    };
    let load = rest.first().map_or(0x4000, |s| {
        u16::from_str_radix(s.trim_start_matches('$'), 16).expect("load address")
    });
    let mut source = Disc::open(&PathBuf::from(src)).expect("source disc");
    let data = source
        .tracks()
        .iter()
        .find(|t| t.kind != disc::cue::TrackKind::Audio)
        .expect("the source disc has a data track")
        .start_lba;
    let mut head = [[0u8; USER_SECTOR]; 2];
    for (i, rec) in head.iter_mut().enumerate() {
        source
            .read_user(data + i as u32, rec)
            .expect("read the IPL records");
    }
    eprintln!(
        "source data track at LBA {data}; its IPL information: {:02X?}",
        &head[1][..32]
    );
    let program = std::fs::read(prog).expect("program");
    let records = program.len().div_ceil(USER_SECTOR).max(1);
    assert!(records <= 255, "the program is more than 255 records");
    let ipl = &mut head[1];
    // first record 2, the record count, load and execute addresses, MPR2-MPR6, opening mode (no picture, no ADPCM)
    ipl[0..3].copy_from_slice(&[0, 0, 2]);
    ipl[3] = records as u8;
    ipl[4..6].copy_from_slice(&load.to_le_bytes());
    ipl[6..8].copy_from_slice(&load.to_le_bytes());
    ipl[8..13].copy_from_slice(&[0, 1, 2, 3, 4]);
    ipl[13] = 0;
    ipl[14..25].fill(0);
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("out dir");
    let mut iso = Vec::with_capacity((2 + records + 150) * USER_SECTOR);
    iso.extend_from_slice(&head[0]);
    iso.extend_from_slice(&head[1]);
    iso.extend_from_slice(&program);
    // pad to whole records, then 150 more so the track is longer than its pregap
    iso.resize((2 + records + 150) * USER_SECTOR, 0);
    std::fs::write(out.join("data.iso"), iso).expect("data.iso");
    // 4 s of audio: 1 kHz square, both channels, little-endian 16-bit, 44.1 kHz; then silence
    let mut audio = Vec::with_capacity(44_100 * 4 * 4);
    for n in 0..44_100 * 4u32 {
        let v: i16 = if n >= 44_100 * 2 {
            0
        } else if (n * 2000 / 44_100) % 2 == 0 {
            8000
        } else {
            -8000
        };
        for _ in 0..2 {
            audio.extend_from_slice(&v.to_le_bytes());
        }
    }
    std::fs::write(out.join("audio.bin"), audio).expect("audio.bin");
    std::fs::write(
        out.join("test.cue"),
        "FILE \"audio.bin\" BINARY\r\n  TRACK 01 AUDIO\r\n    INDEX 01 00:00:00\r\n\
         FILE \"data.iso\" BINARY\r\n  TRACK 02 MODE1/2048\r\n    PREGAP 00:02:00\r\n    INDEX 01 00:00:00\r\n",
    )
    .expect("test.cue");
    println!("{}", out.join("test.cue").display());
}
