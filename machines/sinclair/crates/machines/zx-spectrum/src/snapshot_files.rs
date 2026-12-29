//! Snapshot files other emulators and interfaces made: `.sp`, and the +D's and DISCiPLE's snapshots on a disk image.
//! Both become a `.z80`-shaped snapshot. Facts: `machines/sinclair/docs/snapshots.md`.

use z80::Cpu;
use z80_snapshot::{MemoryBlock, PagingState, Snapshot};

const RAM: usize = 0x4000;
const SP_HEADER: usize = 38;

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

/// Reads a `.sp` file (S1-S2).
pub fn parse_sp(bytes: &[u8]) -> Result<Snapshot, String> {
    let header = bytes
        .get(..SP_HEADER)
        .filter(|h| h.starts_with(b"SP"))
        .ok_or("not a .sp snapshot (no SP signature)")?;
    let length = match word(header, 2) {
        0 => 0x1_0000,
        length => usize::from(length),
    };
    let start = usize::from(word(header, 4));
    let data = bytes
        .get(SP_HEADER..SP_HEADER + length)
        .ok_or("the .sp snapshot is cut short")?;
    if start + length > 0x1_0000 || start + length <= RAM {
        return Err(format!(
            "the .sp snapshot holds no RAM (0x{length:X} bytes at 0x{start:X})"
        ));
    }
    let status = word(header, 36);
    let mut cpu = Cpu::new();
    [cpu.bc, cpu.de, cpu.hl, cpu.af, cpu.ix, cpu.iy] =
        [6, 8, 10, 12, 14, 16].map(|at| word(header, at));
    [cpu.bc_, cpu.de_, cpu.hl_, cpu.af_] = [18, 20, 22, 24].map(|at| word(header, at));
    (cpu.r, cpu.i) = (header[26], header[27]);
    (cpu.sp, cpu.pc) = (word(header, 28), word(header, 30));
    cpu.iff1 = status & 1 != 0;
    cpu.iff2 = status & 4 != 0;
    cpu.im = match (status & 8 != 0, status & 2 != 0) {
        (true, _) => 0,
        (false, true) => 2,
        (false, false) => 1,
    };
    let skip = RAM.saturating_sub(start);
    Ok(Snapshot {
        cpu,
        border_color: header[34] & 7,
        memory: vec![MemoryBlock::Absolute {
            address: (start + skip) as u16,
            data: data[skip..].to_vec(),
        }],
        paging: None,
        paging_2a3: None,
    })
}

const SECTOR: usize = 512;
const SECTORS: usize = 10;
const TRACKS: usize = 80;
/// Tracks 0-3 of side 0 are the directory: 80 entries of 256 bytes.
const DIRECTORY_TRACKS: usize = 4;
const SNAPSHOT_48K: u8 = 5;
const SNAPSHOT_128K: u8 = 9;

struct MgtDisk<'a> {
    bytes: &'a [u8],
    /// `.mgt` alternates the sides by track, `.img` has the whole of side 0 first.
    sides_alternate: bool,
}

impl MgtDisk<'_> {
    /// `track` has the side in bit 7, `sector` counts from 1, both as the disk itself writes them.
    fn sector(&self, track: u8, sector: u8) -> Option<&[u8]> {
        let (side, track) = (usize::from(track >> 7), usize::from(track & 0x7F));
        let sector = usize::from(sector).checked_sub(1)?;
        if track >= TRACKS || sector >= SECTORS {
            return None;
        }
        let track = if self.sides_alternate {
            track * 2 + side
        } else {
            side * TRACKS + track
        };
        let at = (track * SECTORS + sector) * SECTOR;
        self.bytes.get(at..at + SECTOR)
    }

    /// The directory entries in use.
    fn entries(&self) -> impl Iterator<Item = &[u8; 256]> {
        (0..DIRECTORY_TRACKS * SECTORS)
            .filter_map(|n| self.sector((n / SECTORS) as u8, (n % SECTORS) as u8 + 1))
            .flat_map(|s| s.as_chunks::<256>().0)
            .filter(|entry| entry[0] != 0)
    }

    fn file(&self, entry: &[u8; 256], length: usize) -> Result<Vec<u8>, String> {
        let mut data = Vec::with_capacity(length + SECTOR);
        let (mut track, mut sector) = (entry[13], entry[14]);
        // The loop ends: every turn adds 510 bytes.
        while data.len() < length {
            let bytes = self
                .sector(track, sector)
                .ok_or("the snapshot's sector chain is broken")?;
            data.extend_from_slice(&bytes[..SECTOR - 2]);
            (track, sector) = (bytes[SECTOR - 2], bytes[SECTOR - 1]);
        }
        data.truncate(length);
        Ok(data)
    }
}

fn entry_name(entry: &[u8; 256]) -> String {
    String::from_utf8_lossy(&entry[1..11])
        .trim_end()
        .to_string()
}

/// Reads a snapshot file from a +D or DISCiPLE disk image (S3-S6): the one called `name`, or the first there is.
pub fn parse_mgt(bytes: &[u8], extension: &str, name: Option<&str>) -> Result<Snapshot, String> {
    if bytes.len() != TRACKS * 2 * SECTORS * SECTOR {
        return Err("not an 800K +D or DISCiPLE disk image".to_string());
    }
    let disk = MgtDisk {
        bytes,
        sides_alternate: extension == "mgt",
    };
    let snapshots: Vec<&[u8; 256]> = disk
        .entries()
        .filter(|e| matches!(e[0] & 0x3F, SNAPSHOT_48K | SNAPSHOT_128K))
        .collect();
    let entry = match name {
        None => snapshots.first(),
        Some(name) => snapshots
            .iter()
            .find(|e| entry_name(e).eq_ignore_ascii_case(name.trim_end())),
    }
    .ok_or_else(|| {
        let names: Vec<String> = snapshots.iter().map(|e| entry_name(e)).collect();
        match (name, names.is_empty()) {
            (_, true) => "the disk holds no snapshot file".to_string(),
            (name, false) => format!(
                "the disk holds no snapshot called \"{}\" (it has: {})",
                name.unwrap_or_default(),
                names.join(", ")
            ),
        }
    })?;
    let is_128k = entry[0] & 0x3F == SNAPSHOT_128K;
    let (page, memory) = if is_128k {
        let mut data = disk.file(entry, 1 + 8 * RAM)?;
        (data.remove(0), data)
    } else {
        (0, disk.file(entry, 3 * RAM)?)
    };
    // Where an address of the paged memory is in `memory`.
    let offset = |address: u16| {
        let (slot, at) = (usize::from(address) / RAM, usize::from(address) % RAM);
        if is_128k {
            [5, 5, 2, usize::from(page & 7)][slot] * RAM + at
        } else {
            slot.saturating_sub(1) * RAM + at
        }
    };
    let registers = &entry[220..242];
    let stacked_at = word(registers, 20);
    if usize::from(stacked_at) < RAM {
        return Err("the snapshot's stack is not in RAM".to_string());
    }
    let pop = |n: u16| {
        let at = stacked_at.wrapping_add(n);
        let byte = |address: u16| memory[offset(address)];
        u16::from_le_bytes([byte(at), byte(at.wrapping_add(1))])
    };
    let mut cpu = Cpu::new();
    [
        cpu.iy, cpu.ix, cpu.de_, cpu.bc_, cpu.hl_, cpu.af_, cpu.de, cpu.bc, cpu.hl,
    ] = [0, 2, 4, 6, 8, 10, 12, 14, 16].map(|at| word(registers, at));
    cpu.i = registers[19];
    cpu.im = if matches!(cpu.i, 0x00 | 0x3F) { 1 } else { 2 };
    let refresh = pop(0);
    cpu.r = (refresh >> 8) as u8;
    cpu.iff1 = refresh & 0x04 != 0;
    cpu.iff2 = cpu.iff1;
    cpu.af = pop(2);
    cpu.pc = pop(4);
    cpu.sp = stacked_at.wrapping_add(6);
    let memory = if is_128k {
        memory
            .as_chunks::<RAM>()
            .0
            .iter()
            .enumerate()
            .map(|(bank, data)| MemoryBlock::RamBank {
                bank: bank as u8,
                data: data.to_vec(),
            })
            .collect()
    } else {
        vec![MemoryBlock::Absolute {
            address: RAM as u16,
            data: memory,
        }]
    };
    Ok(Snapshot {
        cpu,
        // Not in the file.
        border_color: 7,
        memory,
        paging: is_128k.then_some(PagingState {
            rom_bank: page >> 4 & 1,
            ram_bank: page & 7,
            shadow_screen: page & 0x08 != 0,
            locked: page & 0x20 != 0,
        }),
        paging_2a3: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The header ZEsarUX 13.0 wrote for a 48K in its ROM's interrupt routine, whose registers it printed as
    /// `PC=0038 SP=ff4a AF=005c BC=ffff HL=ffff DE=5cb9 IX=ffff IY=5c3a AF'=0044 BC'=174b HL'=107f DE'=0006 I=3f R=34 IM1 IFF--`.
    #[test]
    fn an_sp_header_of_zesarux_gives_the_registers_it_printed() {
        let mut file = vec![
            0x53, 0x50, 0x00, 0xC0, 0x00, 0x40, 0xFF, 0xFF, 0xB9, 0x5C, 0xFF, 0xFF, 0x5C, 0x00,
            0xFF, 0xFF, 0x3A, 0x5C, 0x4B, 0x17, 0x06, 0x00, 0x7F, 0x10, 0x44, 0x00, 0x34, 0x3F,
            0x4A, 0xFF, 0x38, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x16,
        ];
        file.resize(SP_HEADER + 0xC000, 0xA5);
        let s = parse_sp(&file).unwrap();
        let c = s.cpu;
        assert_eq!((c.pc, c.sp, c.af, c.bc), (0x0038, 0xFF4A, 0x005C, 0xFFFF));
        assert_eq!((c.hl, c.de, c.ix, c.iy), (0xFFFF, 0x5CB9, 0xFFFF, 0x5C3A));
        assert_eq!(
            (c.af_, c.bc_, c.hl_, c.de_),
            (0x0044, 0x174B, 0x107F, 0x0006)
        );
        assert_eq!(
            (c.i, c.r, c.im, c.iff1, s.border_color),
            (0x3F, 0x34, 1, false, 7)
        );
        assert!(
            matches!(&s.memory[..], [MemoryBlock::Absolute { address: 0x4000, data }] if data.len() == 0xC000)
        );
        for cut in 0..file.len().min(60) {
            assert!(parse_sp(&file[..cut]).is_err());
        }
    }

    fn disk_with(kind: u8, alternate: bool, data: &[u8], sp: u16) -> Vec<u8> {
        let mut disk = vec![0u8; TRACKS * 2 * SECTORS * SECTOR];
        let place = |track: usize, side: usize, sector: usize| {
            let track = if alternate {
                track * 2 + side
            } else {
                side * TRACKS + track
            };
            (track * SECTORS + sector) * SECTOR
        };
        // The second entry; the file runs from the last track of side 0 over to side 1.
        let entry = &mut disk[256..512];
        entry[0] = kind;
        entry[1..11].copy_from_slice(b"game      ");
        (entry[13], entry[14]) = (79, 10);
        for (i, value) in [1u16, 2, 3, 4, 5, 6, 7, 8, 9, 0xFE00, sp]
            .iter()
            .enumerate()
        {
            entry[220 + i * 2..222 + i * 2].copy_from_slice(&value.to_le_bytes());
        }
        let count = data.len().div_ceil(510);
        for (n, chunk) in data.chunks(510).enumerate() {
            let (track, side, sector) = if n == 0 {
                (79, 0, 9)
            } else {
                ((n - 1) / 10, 1, (n - 1) % 10)
            };
            let at = place(track, side, sector);
            disk[at..at + chunk.len()].copy_from_slice(chunk);
            if n + 1 < count {
                disk[at + 510] = 0x80 | (n / 10) as u8;
                disk[at + 511] = (n % 10) as u8 + 1;
            }
        }
        disk
    }

    #[test]
    fn a_plus_d_snapshot_is_found_on_its_disk_with_its_stacked_registers() {
        let mut ram = vec![0u8; 3 * RAM];
        ram[0] = 0x11;
        ram[0x8000 - RAM..0x8000 - RAM + 6].copy_from_slice(&[0x04, 0x55, 0x44, 0x12, 0x34, 0x92]);
        for (extension, alternate) in [("mgt", true), ("img", false)] {
            let disk = disk_with(SNAPSHOT_48K, alternate, &ram, 0x8000);
            let s = parse_mgt(&disk, extension, Some("GAME")).unwrap();
            let c = s.cpu;
            assert_eq!((c.iy, c.ix, c.de_, c.bc_, c.hl_, c.af_), (1, 2, 3, 4, 5, 6));
            assert_eq!((c.de, c.bc, c.hl, c.i, c.im), (7, 8, 9, 0xFE, 2));
            assert_eq!(
                (c.r, c.iff1, c.af, c.pc, c.sp),
                (0x55, true, 0x1244, 0x9234, 0x8006)
            );
            assert!(
                matches!(&s.memory[..], [MemoryBlock::Absolute { address: 0x4000, data }] if *data == ram)
            );
            assert!(
                parse_mgt(&disk, extension, Some("other"))
                    .unwrap_err()
                    .contains("game")
            );
        }
    }

    #[test]
    fn a_128k_plus_d_snapshot_has_its_page_register_first_and_the_stack_in_the_paged_bank() {
        let mut data = vec![0u8; 1 + 8 * RAM];
        data[0] = 0x13;
        data[1 + 3 * RAM + 0x100..][..6].copy_from_slice(&[0, 0, 0, 0, 0x78, 0x56]);
        let disk = disk_with(SNAPSHOT_128K, true, &data, 0xC100);
        let s = parse_mgt(&disk, "mgt", None).unwrap();
        assert_eq!((s.cpu.pc, s.cpu.sp, s.memory.len()), (0x5678, 0xC106, 8));
        let paging = s.paging.unwrap();
        assert_eq!(
            (paging.rom_bank, paging.ram_bank, paging.locked),
            (1, 3, false)
        );
    }

    #[test]
    fn a_broken_chain_or_an_empty_disk_is_an_error() {
        let empty = vec![0u8; TRACKS * 2 * SECTORS * SECTOR];
        assert!(
            parse_mgt(&empty, "mgt", None)
                .unwrap_err()
                .contains("no snapshot")
        );
        assert!(parse_mgt(&empty[1..], "mgt", None).is_err());
        let mut broken = disk_with(SNAPSHOT_48K, true, &[0; 3 * RAM], 0x8000);
        broken[256 + 13] = 0x7F;
        assert!(
            parse_mgt(&broken, "mgt", None)
                .unwrap_err()
                .contains("chain")
        );
    }
}
