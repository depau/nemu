//! BB5 FPSX loader (Phoenix BB5 container, type 0xB2).
//!
//! Unencrypted [H]. Records: 9-byte header, tag 0x0B, 24-bit BE fields
//! (see docs/research/2026-12-26-firmware-formats.md §3-§5). The data
//! checksum is an XOR of big-endian 16-bit words over the payload [H],
//! *not* CRC16. File types: `mcusw`, `ppm_*`, `image_*` share the container;
//! their payloads carry their own headers inside the record data.

use crate::FlashChunk;

#[derive(Debug, thiserror::Error)]
pub enum FpsxError {
    #[error("truncated: need {0} more bytes at offset {1}")]
    Truncated(usize, usize),
    #[error("bad magic or container type: got {0:#04x} ({1})")]
    BadMagic(u8, &'static str),
    #[error("record {0}: data checksum mismatch (xor16)")]
    Checksum(usize),
}

/// A parsed FPSX file: record type + the raw payload.
#[derive(Debug, Clone)]
pub struct FpsxImage {
    pub partition_code: u8,
    /// 24-bit BE length (big-endian in the container).
    pub data_len: u32,
    pub data: Vec<u8>,
    /// XOR of BE 16-bit words over the *unparsed* record data: the container
    /// checksum covers the type/length prefix and the payload.
    pub checksum: u32,
}

fn be24(b: &[u8], off: usize) -> u32 {
    (u32::from(b[off]) << 16) | (u32::from(b[off + 1]) << 8) | u32::from(b[off + 2])
}

fn xor16(b: &[u8]) -> u32 {
    b.chunks(2).fold(0u32, |acc, c| match c {
        [x, y] => acc ^ (u32::from(*x) << 8 | u32::from(*y)),
        [x] => acc ^ (u32::from(*x) << 8),
        _ => acc,
    })
}

/// Parse one FPSX file image (already read from disk).
pub fn load_fpsx(bytes: &[u8]) -> Result<FpsxImage, FpsxError> {
    let need = |n: usize, off: usize| -> Result<(), FpsxError> {
        if bytes.len() < off + n {
            Err(FpsxError::Truncated(n, off))
        } else {
            Ok(())
        }
    };
    // Container prefix: 4-byte "type/version" header, then records.
    need(0x40, 0)?;
    let container_type = bytes[1];
    if container_type != 0xB2 {
        // 0xB1 = "ADL" containers appear too; only reject what we know is wrong
        if container_type != 0xB1 {
            return Err(FpsxError::BadMagic(container_type, "not BB5 FPSX/ADL"));
        }
    }
    // First record typically starts after a 0x40-byte prefix block
    // whose format varies; find marker by structure: tag 0x0B, then
    // partition, len, checksum as 24-bit BE.
    let off = 0x40;
    need(9, off)?;
    let tag = bytes[off];
    if tag != 0x0B {
        return Err(FpsxError::BadMagic(tag, "record tag != 0x0B"));
    }
    let partition_code = bytes[off + 1];
    let data_len = be24(bytes, off + 2);
    let stored_checksum = be24(bytes, off + 5);
    need(data_len as usize, off + 8)?;
    let data_end = off + 8 + data_len as usize;
    let data = bytes[off + 8..data_end].to_vec();
    // Checksum scope is [INFERENCE] pending a real-corpus round trip:
    // XOR of BE 16-bit words over tag+partition+len+payload (the 3
    // checksum bytes themselves excluded). The XOR-16 algorithm itself
    // is [H, S7]; only its coverage is guessed.
    let mut covered = Vec::with_capacity(8 + data.len());
    covered.extend_from_slice(&bytes[off..off + 5]);
    covered.extend_from_slice(&data);
    let computed = xor16(&covered);
    if computed as u32 & 0xFFFFFF != stored_checksum {
        return Err(FpsxError::Checksum(0));
    }
    Ok(FpsxImage { partition_code, data_len, data, checksum: stored_checksum })
}

/// Place a record's data into the 64 MB NOR at its partition offset.
/// Offsets for RM-561: docs/research (TOC at 0x40000; MCU area follows).
/// The mapping itself is model profile data, not this crate's business —
/// this helper just returns the chunk with the offset the caller specifies.
pub fn chunk_at(image: &FpsxImage, nor_offset: u32) -> FlashChunk {
    FlashChunk { offset: nor_offset, data: image.data.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_image(partition: u8, payload: &[u8]) -> Vec<u8> {
        let len = payload.len() as u32;
        let mut v = vec![0u8; 0x48];
        v[0] = 0x01;
        v[1] = 0xB2;
        let mut covered = vec![0x0Bu8, partition, (len >> 16) as u8, (len >> 8) as u8, len as u8];
        covered.extend_from_slice(payload);
        // pad to even length so every byte participates as a high byte
        if covered.len() % 2 != 0 {
            covered.push(0);
        }
        let ck = xor16(&covered) & 0xFFFFFF;
        v[0x40] = 0x0B;
        v[0x41] = partition;
        v[0x42] = (len >> 16) as u8;
        v[0x43] = (len >> 8) as u8;
        v[0x44] = len as u8;
        v[0x45] = (ck >> 16) as u8;
        v[0x46] = (ck >> 8) as u8;
        v[0x47] = ck as u8;
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn parses_fpsx_record() {
        let payload: &[u8] = &[0xAA, 0xBB, 0xCC, 0xDD, 0x11];
        let bytes = build_image(0x05, payload);
        let img = load_fpsx(&bytes).unwrap();
        assert_eq!(img.partition_code, 0x05);
        assert_eq!(img.data, payload);
    }

    #[test]
    fn rejects_bad_type() {
        let mut bytes = build_image(1, &[1, 2, 3, 4]);
        bytes[1] = 0x77;
        assert!(matches!(load_fpsx(&bytes), Err(FpsxError::BadMagic(..))));
    }

    #[test]
    fn rejects_corrupt_payload() {
        let mut bytes = build_image(1, &[1, 2, 3, 4]);
        let n = bytes.len();
        bytes[n - 1] ^= 0xFF;
        assert!(matches!(load_fpsx(&bytes), Err(FpsxError::Checksum(0))));
    }
}
