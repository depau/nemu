//! nemu-firmware — load firmware images into flash-sized buffers.
//!
//! Format facts + confidence tags: docs/research/2026-12-26-firmware-formats.md.
//! Users supply firmware; nothing is downloaded or shipped here.

mod dct3;
mod fpsx;

pub use dct3::{load_fls, Dct3Error};
pub use fpsx::{load_fpsx, Certificate, FpsxError, FpsxImage, FpsxRecord};

/// Raw flash contents: offset into the chip + bytes.
#[derive(Debug, Clone)]
pub struct FlashChunk {
    pub offset: u32,
    pub data: Vec<u8>,
}
