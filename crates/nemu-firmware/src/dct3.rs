//! DCT3 `.fls` loader.
//!
//! A `.fls` is flat flash bytes with no header [H, S5/S20 in
//! docs/research/2026-12-26-firmware-formats.md]: file offset = CPU address
//! − 0x200000. Boot sector images are the 2 MB full-flash form; MCU-only
//! and PPM-only files exist and are placed by their own offsets.

use crate::FlashChunk;
use std::path::Path;

const FLASH_BASE: u32 = 0x200_000;

#[derive(Debug, thiserror::Error)]
pub enum Dct3Error {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("image larger than DCT3 flash (2 MB): {0} bytes")]
    TooBig(u64),
}

/// Load a raw `.fls` as flash contents.
///
/// MCU+PPM combined images and full 2 MB dumps map file offset → address
/// minus 0x200000. A trailing epsilon region (EEPROM emulation image files)
/// is not handled here — those load as separate chunks.
pub fn load_fls(path: &Path) -> Result<FlashChunk, Dct3Error> {
    let data = std::fs::read(path)?;
    if data.len() as u64 > 2 * 1024 * 1024 {
        return Err(Dct3Error::TooBig(data.len() as u64));
    }
    Ok(FlashChunk { offset: FLASH_BASE, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_offset_to_flash_base() {
        let dir = std::env::temp_dir().join("nemu-firmware-test");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.fls");
        std::fs::write(&f, [0x20u8, 0x40, 0x00, 0x00]).unwrap();
        let chunk = load_fls(&f).unwrap();
        assert_eq!(chunk.offset, 0x200000);
        assert_eq!(chunk.data, vec![0x20, 0x40, 0, 0]);
    }
}
