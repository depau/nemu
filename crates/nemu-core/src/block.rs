//! Storage that the host lends to a device: the content of a memory card.

use std::io::{self, Read, Seek, SeekFrom, Write};

/// Size of a block in bytes.
pub const BLOCK: usize = 512;

/// A disk of 512-byte blocks. The device passes every write on at once and in the order
/// of the guest, and keeps nothing back.
pub trait BlockDevice: Send {
    /// Number of whole blocks. It does not change while a device has the disk.
    fn blocks(&self) -> io::Result<u64>;
    /// Fill `data`, a whole number of blocks, from `block` on.
    fn read(&mut self, block: u64, data: &mut [u8]) -> io::Result<()>;
    /// Store `data`, a whole number of blocks, from `block` on.
    fn write(&mut self, block: u64, data: &[u8]) -> io::Result<()>;
}

/// A raw image, opened by the host. It may be sparse. A write is with the operating system
/// when it returns, so it survives the end of the process, but not a power cut.
impl BlockDevice for std::fs::File {
    fn blocks(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len() / BLOCK as u64)
    }

    fn read(&mut self, block: u64, data: &mut [u8]) -> io::Result<()> {
        self.seek(SeekFrom::Start(block * BLOCK as u64))?;
        self.read_exact(data)
    }

    fn write(&mut self, block: u64, data: &[u8]) -> io::Result<()> {
        self.seek(SeekFrom::Start(block * BLOCK as u64))?;
        self.write_all(data)
    }
}
