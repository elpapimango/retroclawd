//! The file a cartridge's battery stands for: read at the start, written at the end when the contents changed.

use std::path::PathBuf;

pub struct SaveFile {
    path: PathBuf,
    loaded: Vec<u8>,
}

impl SaveFile {
    /// `option` is a path, `none` for no file, or nothing for `saves/<machine>-<hash of the ROM>.sav`. The bytes are what the file
    /// holds, empty when it is not there.
    pub fn open(option: Option<&str>, machine: &str, rom: &[u8]) -> Option<(Self, Vec<u8>)> {
        let path = match option {
            Some("none") => return None,
            Some(path) => path.into(),
            None => {
                // FNV-1a
                let hash = rom.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                    (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
                });
                PathBuf::from(format!("saves/{machine}-{hash:016x}.sav"))
            }
        };
        let bytes = std::fs::read(&path).unwrap_or_default();
        Some((
            Self {
                path,
                loaded: Vec::new(),
            },
            bytes,
        ))
    }

    /// What the machine made of the file: it is written again only when this changes.
    pub fn loaded(&mut self, contents: Vec<u8>) {
        self.loaded = contents;
    }

    /// Writes `now` if it differs, through a file of its own so a crash leaves the old one whole.
    pub fn save(&self, now: &[u8]) {
        if now == self.loaded {
            return;
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let new = self.path.with_extension("tmp");
        if let Err(e) = std::fs::write(&new, now).and_then(|()| std::fs::rename(&new, &self.path)) {
            eprintln!(
                "the battery RAM could not be written to {}: {e}",
                self.path.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_written_only_when_its_contents_changed() {
        let dir = std::env::temp_dir().join(format!("rc-savefile-{}", std::process::id()));
        let path = dir.join("a.sav");
        let name = path.to_str().unwrap();
        let (mut f, bytes) = SaveFile::open(Some(name), "x", &[]).unwrap();
        assert!(bytes.is_empty());
        f.loaded(vec![0; 4]);
        f.save(&[0; 4]);
        assert!(!path.exists());
        f.save(&[1; 4]);
        assert_eq!(SaveFile::open(Some(name), "x", &[]).unwrap().1, [1; 4]);
        assert!(SaveFile::open(Some("none"), "x", &[]).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
