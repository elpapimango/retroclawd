//! The RetroArch database shipped with the libretro core (`machines/arcade/tools/make_rdb.py`) knows every game.

use std::collections::HashSet;

const PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../../../apps/retroclawd-libretro/retroclawd - Arcade Games.rdb"
);

/// The MessagePack the script writes: maps of strings, binaries and unsigned numbers.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        head
    }

    fn number(&mut self, n: usize) -> usize {
        self.take(n).iter().fold(0, |v, b| v << 8 | usize::from(*b))
    }

    /// The text of a string, `None` for anything else.
    fn value(&mut self) -> Option<&'a str> {
        let tag = self.number(1);
        let len = match tag {
            0xA0..=0xBF => tag & 31,
            0xD9 => self.number(1),
            0xC4 => {
                let n = self.number(1);
                self.take(n);
                return None;
            }
            0xCC..=0xCF => {
                self.take(1 << (tag - 0xCC));
                return None;
            }
            _ => panic!("tag {tag:#x}"),
        };
        Some(std::str::from_utf8(self.take(len)).unwrap())
    }
}

#[test]
fn the_retroarch_database_names_every_game() {
    let file = std::fs::read(PATH).expect("run machines/arcade/tools/make_rdb.py");
    assert_eq!(&file[..8], b"RARCHDB\0");
    let metadata = u64::from_be_bytes(file[8..16].try_into().unwrap()) as usize;

    let mut reader = Reader(&file[16..]);
    let mut known = HashSet::new();
    let mut records = 0;
    while reader.0[0] != 0xC0 {
        let (mut name, mut rom_name) = (None, None);
        let (mut fingerprint, mut crc) = (false, false);
        for _ in 0..reader.number(1) & 15 {
            let key = reader.value().unwrap();
            let value = reader.value();
            match key {
                "name" => name = value,
                "rom_name" => rom_name = value,
                "set_fp1" => fingerprint = true,
                "crc" => crc = true,
                _ => {}
            }
        }
        // RetroArch's scanner drops a fingerprint hit on a record without a `crc`
        assert!(crc || !fingerprint, "{rom_name:?}");
        known.insert((rom_name.unwrap(), name.unwrap()));
        records += 1;
    }

    let mut tail = Reader(&file[metadata..]);
    assert_eq!(tail.number(1), 0x81);
    assert_eq!(tail.value(), Some("count"));
    let width = tail.number(1) - 0xCC;
    assert_eq!(tail.number(1 << width), records);

    let missing: Vec<_> = arcade_set::games()
        .iter()
        .filter(|g| !known.contains(&(format!("{}.zip", g.name).as_str(), g.title.as_str())))
        .map(|g| &g.name)
        .collect();
    assert!(
        missing.is_empty(),
        "run machines/arcade/tools/make_rdb.py for {missing:?}"
    );
}
