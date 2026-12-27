//! BB5 FPSX container loader (type 0xB2: `mcusw`, `ppm_*`, `image_*`).
//!
//! Structure per docs/research/2026-12-26-firmware-formats.md §5 [H sources]:
//! - `+0`: type `0xB2`
//! - `+1`: `L` (u32be), tokens end at `5+L`
//! - `+5`: token count (u32be), tokens have variable length encodings
//! - then records: `54 01 BT ad ad ad ck ck 01 len(4be) addr(4be) hck | data`
//!   (19-byte NOR data header, block type 0x17 0x0E in practice)
//! - header checksum: ones' complement of byte sum from +1 (over the 19 bytes)
//! - data checksum: XOR of BE 16-bit words, stored at +7 (u16be)
//!
//! This parser is validated against the retail `rm561__09.98.mcusw`.

#[derive(Debug, thiserror::Error)]
pub enum FpsxError {
    #[error("not a BB5 0xB2 container: got type {0:#04x}")]
    BadType(u8),
    #[error("truncated at offset {0}: need {1} bytes")]
    Truncated(usize, usize),
    #[error("record at +{0}: header checksum mismatch")]
    HeaderChecksum(usize),
    #[error("record at +{0}: data checksum mismatch (xor16)")]
    DataChecksum(usize),
    #[error("unknown record tag {0:#04x} at +{1}")]
    UnknownRecord(u8, usize),
}

/// A NOR data record as it appears in the container.
#[derive(Debug, Clone)]
pub struct FpsxRecord {
    pub asic: u8,
    pub device: u8,
    pub index: u8,
    /// Flash address for this chunk's data.
    pub flash_addr: u32,
    pub data: Vec<u8>,
}

/// A parsed FPSX file: useful tokens + NOR data records.
#[derive(Debug, Clone, Default)]
pub struct FpsxImage {
    pub platform: Option<String>,
    pub flash_algorithm: Option<String>,
    pub builder: Option<String>,
    /// Erase areas (u32be inclusive pairs) from the C8 token, if present.
    pub erase_areas: Vec<(u32, u32)>,
    pub records: Vec<FpsxRecord>,
    pub certificates: Vec<Certificate>,
}

/// A certificate partition record (`5D/27`, `5D/28`).
#[derive(Debug, Clone)]
pub struct Certificate {
    /// Partition name: `NOLO`, `KEYS`, `PRIMAPP`, `PAPUBKEYS`, `UPAP`…
    pub name: String,
    pub flash_addr: u32,
    pub data: Vec<u8>,
}

fn trim_name(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).to_string()
}

fn be16(b: &[u8], o: usize) -> u32 {
    u32::from(b[o]) << 8 | u32::from(b[o + 1])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
/// XOR of big-endian 16-bit words.
fn xor16(b: &[u8]) -> u32 {
    b.chunks(2).fold(0u32, |a, c| match c {
        [x, y] => a ^ (u32::from(*x) << 8 | u32::from(*y)),
        [x] => a ^ (u32::from(*x) << 8),
        _ => a,
    })
}

/// Token length decoding: 1 byte by default; `EE`/`F3` u16be; `FA` zero pad
/// then u32be. [H, research §5.1]
fn token_len(bytes: &[u8], id: u8) -> Option<usize> {
    match id {
        0xEE | 0xF3 => Some(be16(bytes, 0) as usize),
        0xFA => {
            // value length prefixed by a zero byte, then u32be
            Some(be32(bytes, 1) as usize)
        }
        _ => Some(bytes[0] as usize),
    }
}

/// Parse a 0xB2 FPSX container.
pub fn load_fpsx(bytes: &[u8]) -> Result<FpsxImage, FpsxError> {
    if bytes.is_empty() {
        return Err(FpsxError::Truncated(0, 1));
    }
    if bytes[0] != 0xB2 {
        return Err(FpsxError::BadType(bytes[0]));
    }
    if bytes.len() < 9 {
        return Err(FpsxError::Truncated(0, 9));
    }
    let token_end = (be32(bytes, 1) as usize).saturating_add(5);
    let token_count = be32(bytes, 5) as usize;
    if bytes.len() < token_end {
        return Err(FpsxError::Truncated(bytes.len(), token_end));
    }

    let mut img = FpsxImage::default();
    let mut p = 9;
    for _ in 0..token_count {
        // the longest way to say a length has 5 bytes
        let (Some(&id), Some(rest)) = (bytes.get(p), bytes.get(p + 1..).filter(|rest| rest.len() >= 5)) else {
            return Err(FpsxError::Truncated(p, 6));
        };
        p += 1;
        let Some(len) = token_len(rest, id) else {
            return Err(FpsxError::Truncated(p, 4));
        };
        // data begins after the length encoding
        let dstart = match id {
            0xEE | 0xF3 => 2,
            0xFA => 5,
            _ => 1,
        };
        let Some(data) = rest.get(dstart..len.saturating_add(dstart)) else {
            return Err(FpsxError::Truncated(p, len));
        };
        match id {
            0xC2 => img.platform = Some(String::from_utf8_lossy(data).trim_end_matches('\0').to_string()),
            0xC3 => img.flash_algorithm = Some(String::from_utf8_lossy(data).trim_end_matches('\0').to_string()),
            0xF4 => img.builder = Some(String::from_utf8_lossy(data).trim_end_matches('\0').to_string()),
            0xC8 => parse_erase_areas(&mut img, data),
            _ => {}
        }
        p += dstart + len;
        if p > token_end {
            return Err(FpsxError::Truncated(token_end, p));
        }
    }

    // Records until EOF.
    while p < bytes.len() {
        // inter-record 0xFF padding runs (observed on retail mcusw between
        // certificate records); skip them.
        if bytes[p] == 0xFF {
            while p < bytes.len() && bytes[p] == 0xFF {
                p += 1;
            }
            continue;
        }
        let tag = bytes[p];
        match tag {
            0x54 => {
                if p + 19 > bytes.len() {
                    return Err(FpsxError::Truncated(p, 19));
                }
                let h = &bytes[p..p + 19];
                // header checksum (+0x12) is ones' complement of sum from +1
                let sum: u8 = h[1..18].iter().fold(0u8, |a, &b| a.wrapping_add(b));
                if !sum != h[18] {
                    return Err(FpsxError::HeaderChecksum(p));
                }
                let dlen = be32(h, 0xA) as usize;
                let flash_addr = be32(h, 0xE);
                if dlen > bytes.len() - p - 19 {
                    return Err(FpsxError::Truncated(p, dlen));
                }
                let data = &bytes[p + 19..p + 19 + dlen];
                if xor16(data) as u16 != be16(h, 7) as u16 {
                    return Err(FpsxError::DataChecksum(p));
                }
                img.records.push(FpsxRecord {
                    asic: h[4],
                    device: h[5],
                    index: h[6],
                    flash_addr,
                    data: data.to_vec(),
                });
                p += 19 + dlen;
            }
            0x5D => {
                // Certificate records, block types 0x27 (body 0x2D bytes) and
                // 0x28 (PAPUBKEYS, body 0x43: extra fields after the address):
                // +3 body length, +4 digest(20), +0x18 name(12), +0x24 asic(3),
                // +0x27 dchk(2), +0x29 dlen(4), +0x2D addr(4), then the header
                // checksum at 4+body, then the data.
                // Both checksums verified on retail rm561__09.98.mcusw.
                if p + 0x32 > bytes.len() {
                    return Err(FpsxError::Truncated(p, 0x32));
                }
                let hck = 4 + (bytes[p + 3] as usize).max(0x2D);
                let dlen = be32(bytes, p + 0x29) as usize;
                let start = p + hck + 1;
                if start.saturating_add(dlen) > bytes.len() {
                    return Err(FpsxError::Truncated(p, dlen));
                }
                let sum = bytes[p + 1..p + hck].iter().fold(0u8, |a, &b| a.wrapping_add(b));
                if !sum != bytes[p + hck] {
                    return Err(FpsxError::HeaderChecksum(p));
                }
                let data = &bytes[start..start + dlen];
                if xor16(data) != be16(bytes, p + 0x27) {
                    return Err(FpsxError::DataChecksum(p));
                }
                img.certificates.push(Certificate {
                    name: trim_name(&bytes[p + 0x18..p + 0x24]),
                    flash_addr: be32(bytes, p + 0x2D),
                    data: data.to_vec(),
                });
                p = start + dlen;
            }
            other => return Err(FpsxError::UnknownRecord(other, p)),
        }
    }
    Ok(img)
}

/// C8 erase areas: count, then entries of `0x12 | len | asic | device | index |
/// count | (u32be start, u32be end)*`. [H, research §5.1]
fn parse_erase_areas(img: &mut FpsxImage, data: &[u8]) {
    let mut p = 0;
    let Some(&count) = data.first() else { return };
    p += 1;
    for _ in 0..count {
        if p + 6 > data.len() || data[p] != 0x12 {
            break;
        }
        let len = data[p + 1] as usize;
        let pairs = data[p + 5] as usize;
        if pairs == 0 || len < 6 + pairs * 8 {
            break;
        }
        for i in 0..pairs {
            let o = p + 6 + i * 8;
            if o + 8 > data.len() {
                return;
            }
            img.erase_areas.push((be32(data, o), be32(data, o + 4)));
        }
        p += 2 + len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL_MCUSW: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.mcusw"
    );

    /// The user can choose any file.
    #[test]
    fn a_damaged_file_is_an_error() {
        let token = |id: u8, data: &[u8]| [&[id, data.len() as u8][..], data].concat();
        let tokens = [token(0xC2, b"BB5"), token(0xC8, &[1, 0x12, 11, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0xFF, 0xFF])].concat();
        let mut file = [&[0xB2][..], &(tokens.len() as u32 + 4).to_be_bytes(), &2u32.to_be_bytes(), &tokens].concat();
        let data = [1, 2, 3, 4];
        let mut record = vec![0x54, 1, 0x17, 0x0E, 0, 0, 0, 2, 6, 1, 0, 0, 0, 4, 0, 0x15, 0, 0];
        record.push(!record[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b)));
        file.extend(record.iter().chain(&data));
        assert_eq!(load_fpsx(&file).unwrap().records[0].data, data);
        for len in 0..file.len() {
            let _ = load_fpsx(&file[..len]);
            for value in [0, 1, 0x12, 0x5D, 0x7F, 0xEE, 0xFA, 0xFF] {
                let mut other = file.clone();
                other[len] = value;
                let _ = load_fpsx(&other);
            }
        }
    }

    #[test]
    fn parses_real_rm561_mcusw() {
        let Ok(bytes) = std::fs::read(REAL_MCUSW) else {
            eprintln!("skipping: retail mcusw not present");
            return;
        };
        let img = load_fpsx(&bytes).unwrap();
        assert_eq!(img.platform.as_deref(), Some("BB5"));
        assert_eq!(img.flash_algorithm.as_deref(), Some("BB5 ALGORITHM"));
        assert!(!img.records.is_empty());
        // flash_addr is a NOR-relative offset; MCUSW entry (0xF01003D0) sits
        // at offset 0x10003D0. Coverage sanity across the chip:
        let max_addr = img.records.iter().map(|r| r.flash_addr).max().unwrap();
        assert!(max_addr >= 0x1_000_000, "expected records spanning >16MB, max offset {max_addr:#x}");
        // certificate partitions present (NOLO, PAPUBKEYS)
        let names: Vec<&str> = img.certificates.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"NOLO"), "certificates: {names:?}");
        assert!(names.contains(&"PAPUBKEYS"), "certificates: {names:?}");
        // the MCUSW copy covers the entry point: flash 0x1403D0 holds the
        // first instruction, `sub r4, pc, #8`
        let mcusw = img.certificates.iter().find(|c| c.name == "MCUSW").unwrap();
        assert_eq!(mcusw.flash_addr, 0x14_0000);
        assert_eq!(mcusw.data[0x3D0..0x3D4], 0xE24F_4008u32.to_le_bytes());
        // duplicate-address copies exist (research §5.3: partitions repeat
        // per root-key hierarchy — on real files within certificate records)
        let mut addrs: Vec<u32> = img.certificates.iter().map(|c| c.flash_addr).collect();
        addrs.sort();
        let dups = addrs.windows(2).any(|w| w[0] == w[1]);
        assert!(dups, "expected repeated-partition copies at identical addresses");
        // all header + XOR-16 data checksums verified by reaching here
        let total: usize = img.records.iter().map(|r| r.data.len()).sum();
        assert!(total > 19 * 1024 * 1024, "expected ~19.2MB of NOR data, got {total}");
    }

    #[test]
    fn rejects_non_b2() {
        assert!(matches!(load_fpsx(&[0x01, 0xB2]), Err(FpsxError::BadType(0x01))));
    }

    #[test]
    fn catches_corrupt_data_checksum() {
        // build minimal container: type, L=0, count=0, one record with data
        let data = [0xAAu8, 0xBB];
        let mut sum = 0u8;
        let mut hdr = vec![0x54u8, 0x01, 0x17, 0x0E,
            0, 0, 0,               // asic device index
            (xor16(&data) >> 8) as u8, xor16(&data) as u8,
            0x01,
            0, 0, 0, data.len() as u8,      // len
            0xF0, 0x01, 0x00, 0x00,         // addr
            0];                             // hck placeholder
        for &b in &hdr[1..18] {
            sum = sum.wrapping_add(b);
        }
        hdr[18] = !sum;
        let mut v = vec![0xB2, 0, 0, 0, 0, 0, 0, 0, 0];
        v.extend_from_slice(&hdr);
        v.extend_from_slice(&data);
        assert!(load_fpsx(&v).is_ok());
        let n = v.len() - 1;
        v[n] ^= 0xFF;
        assert!(matches!(load_fpsx(&v), Err(FpsxError::DataChecksum(_))));
    }

    /// Certificate data starts after the header checksum byte, whose position
    /// depends on the body length (0x2D for type 27, 0x43 for type 28).
    #[test]
    fn certificate_data_follows_header_checksum() {
        for (kind, body) in [(0x27u8, 0x2Du8), (0x28, 0x43)] {
            let data = [0x11u8, 0x22, 0x33, 0x44];
            let mut rec = vec![0u8; 4 + body as usize];
            rec[..4].copy_from_slice(&[0x5D, 0x01, kind, body]);
            rec[0x18..0x1D].copy_from_slice(b"MCUSW");
            rec[0x27..0x29].copy_from_slice(&(xor16(&data) as u16).to_be_bytes());
            rec[0x2C] = data.len() as u8;
            rec[0x2D..0x31].copy_from_slice(&0x14_0000u32.to_be_bytes());
            rec.push(!rec[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b)));
            rec.extend_from_slice(&data);
            let mut file = vec![0xB2, 0, 0, 0, 0, 0, 0, 0, 0];
            file.extend_from_slice(&rec);
            let img = load_fpsx(&file).unwrap();
            assert_eq!(img.certificates[0].flash_addr, 0x14_0000);
            assert_eq!(img.certificates[0].data, data);
            *file.last_mut().unwrap() ^= 1;
            assert!(matches!(load_fpsx(&file), Err(FpsxError::DataChecksum(_))));
        }
    }

    #[test]
    fn catches_corrupt_header_checksum() {
        let data = [0xAAu8, 0xBB];
        let mut v = vec![0xB2, 0, 0, 0, 0, 0, 0, 0, 0,
            0x54, 0x01, 0x17, 0x0E, 0, 0, 0, 0x02, 0x03, 0x01,
            0, 0, 0, 2, 0xF0, 0x01, 0x00, 0x00, 0xFF];
        v.extend_from_slice(&data);
        assert!(matches!(load_fpsx(&v), Err(FpsxError::HeaderChecksum(_))));
    }
}
