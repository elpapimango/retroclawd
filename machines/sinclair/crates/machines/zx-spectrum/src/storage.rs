//! Backing store for the hard-disk style devices (the +3e IDE interface, the ZXMMC card).
//! Facts: `machines/sinclair/docs/disk-interface-facts.md`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

/// Sector size of every device here, in bytes.
pub const SECTOR: usize = 512;

/// A random-access image. Offsets are bytes. A short read is an error.
pub trait BlockStore: Send {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()>;
    /// A read-only store refuses.
    fn write(&mut self, offset: u64, data: &[u8]) -> std::io::Result<()>;
    fn read_only(&self) -> bool;
}

/// An image held in memory (tests, and images given as a blob).
pub struct MemStore {
    data: Vec<u8>,
    read_only: bool,
}

impl MemStore {
    pub fn new(data: Vec<u8>, read_only: bool) -> Self {
        Self { data, read_only }
    }
    pub fn into_inner(self) -> Vec<u8> {
        self.data
    }
}

fn out_of_range() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "past the end of the image",
    )
}

impl BlockStore for MemStore {
    fn len(&self) -> u64 {
        self.data.len() as u64
    }
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let start = usize::try_from(offset).map_err(|_| out_of_range())?;
        let end = start.checked_add(buf.len()).ok_or_else(out_of_range)?;
        buf.copy_from_slice(self.data.get(start..end).ok_or_else(out_of_range)?);
        Ok(())
    }
    fn write(&mut self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        if self.read_only {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "read-only image",
            ));
        }
        let start = usize::try_from(offset).map_err(|_| out_of_range())?;
        let end = start.checked_add(data.len()).ok_or_else(out_of_range)?;
        self.data
            .get_mut(start..end)
            .ok_or_else(out_of_range)?
            .copy_from_slice(data);
        Ok(())
    }
    fn read_only(&self) -> bool {
        self.read_only
    }
}

/// An image on disk, read and written in place (never loaded whole).
pub struct FileStore {
    file: File,
    len: u64,
    read_only: bool,
}

impl FileStore {
    pub fn open(path: &std::path::Path, read_only: bool) -> std::io::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(!read_only)
            .open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            file,
            len,
            read_only,
        })
    }
}

impl BlockStore for FileStore {
    fn len(&self) -> u64 {
        self.len
    }
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        if offset
            .checked_add(buf.len() as u64)
            .is_none_or(|e| e > self.len)
        {
            return Err(out_of_range());
        }
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(buf)
    }
    fn write(&mut self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        if self.read_only {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "read-only image",
            ));
        }
        if offset
            .checked_add(data.len() as u64)
            .is_none_or(|e| e > self.len)
        {
            return Err(out_of_range());
        }
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(data)
    }
    fn read_only(&self) -> bool {
        self.read_only
    }
}
