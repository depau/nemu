//! DCT3 `.fls` loader.
//!
//! A `.fls` is flat flash bytes with no header [H, S5/S20 in
//! docs/research/2026-12-26-firmware-formats.md]: file offset = CPU address
//! − 0x200000. Boot sector images are the 2 MB full-flash form; MCU-only
//! and PPM-only files exist and are placed by their own offsets.

use crate::FlashChunk;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Dct3Error {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("image larger than DCT3 flash (2 MB): {0} bytes")]
    TooBig(u64),
}

/// Load a raw `.fls` as flash contents.
///
/// The file is the chip from its first byte: MCU+PPM images of 0x1D0000 bytes and full 2 MB
/// dumps. The CPU sees the chip at 0x200000. An image of the EEPROM area alone needs
/// [`load_fls_at`].
pub fn load_fls(path: &Path) -> Result<FlashChunk, Dct3Error> {
    load_fls_at(path, 0)
}

/// Load a raw `.fls` placed at a given chip offset (e.g. an EEPROM-only
/// image at 0x1D0000).
pub fn load_fls_at(path: &Path, chip_offset: u32) -> Result<FlashChunk, Dct3Error> {
    let data = std::fs::read(path)?;
    if data.len() as u64 > 2 * 1024 * 1024 {
        return Err(Dct3Error::TooBig(data.len() as u64));
    }
    Ok(FlashChunk { offset: chip_offset, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_offset_zero_and_custom() {
        let dir = std::env::temp_dir().join("nemu-firmware-test");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.fls");
        std::fs::write(&f, [0x20u8, 0x40, 0x00, 0x00]).unwrap();
        let chunk = load_fls(&f).unwrap();
        assert_eq!(chunk.offset, 0);
        assert_eq!(chunk.data, vec![0x20, 0x40, 0, 0]);
        let eep = load_fls_at(&f, 0x1D0000).unwrap();
        assert_eq!(eep.offset, 0x1D0000);
    }
}
