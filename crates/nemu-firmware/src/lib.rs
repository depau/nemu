//! nemu-firmware — load firmware images into flash-sized buffers.
//!
//! Format facts + confidence tags: docs/research/2026-12-26-firmware-formats.md.
//! Users supply firmware; nothing is downloaded or shipped here.

mod about;
mod authorities;
mod dct3;
mod fpsx;
mod fat16;
mod games;
mod languages;
mod profile;
mod service;
mod vpl;

pub use about::{about_file, about_flash, About, Part};
pub use authorities::{add_authority, add_factory_authorities};
pub use dct3::{about_fls, is_fls, load_fls, Dct3Error};
pub use games::games;
pub use languages::languages;
pub use vpl::{colour, Variant};
pub use fpsx::{load_fpsx, Certificate, FpsxError, FpsxImage, FpsxRecord};
pub use service::{about_service, is_service, join_service};

/// Raw flash contents: offset into the chip + bytes.
#[derive(Debug, Clone)]
pub struct FlashChunk {
    pub offset: u32,
    pub data: Vec<u8>,
}
