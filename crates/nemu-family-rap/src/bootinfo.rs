//! Boot-info tag list builder for BB5/RAP firmware.
//!
//! The firmware expects a tag list passed in r2 at entry. The format is:
//! - Each tag: `{type: u32, size: u32, payload...}` (size includes header)
//! - Tag 0x02: end of list
//! - Tag 0x03: link to next list (payload[2] = next pointer)
//! - Tag 0x00: physical NOR bank (NOR IDs in payload)
//! - Tag 0x04: SDRAM region
//! - Tag 0x05: IRAM region
//! - Tag 0x08: NOR subregion (size, base for VA calculation)
//! - Tag 0x0A: image table pointer
//!
//! Evidence: docs/research/2026-12-26-c3emu-core-porting-inventory.md §2.2

/// A boot-info tag list builder.
#[derive(Debug, Clone)]
pub struct BootInfoBuilder {
    tags: Vec<u8>,
}

impl BootInfoBuilder {
    pub fn new() -> Self {
        Self { tags: Vec::new() }
    }

    /// Append a tag with raw payload bytes.
    fn push_tag(&mut self, tag_type: u32, payload: &[u8]) {
        let size = 8 + payload.len() as u32;
        self.tags.extend_from_slice(&tag_type.to_le_bytes());
        self.tags.extend_from_slice(&size.to_le_bytes());
        self.tags.extend_from_slice(payload);
    }

    /// Tag 0x00: Physical NOR bank, payload `[size, base, manid, devid, 0,
    /// 0, 0]` — seven words \[M, lori47 default_cfg; the report notes the
    /// tag must not be shorter or NOR init reads the ids from the next
    /// tag\]. Base 0 satisfies the type-8 VA formula
    /// `VA = 0xC0000000 + (type8_base - type0_base)`; size 0x40000000 is the
    /// constructed bank span containing every type-8 subregion \[M,
    /// lori47\]. The ids pick the NOR driver (0xF01993C0) \[M\].
    pub fn nor_bank(&mut self, size: u32, base: u32, manid: u32, devid: u32) {
        let mut payload = [0u32; 7];
        payload[0] = size;
        payload[1] = base;
        payload[2] = manid;
        payload[3] = devid;
        let bytes: Vec<u8> = payload.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.push_tag(0x00, &bytes);
    }

    /// Tag 0x07: reserved SDRAM region, payload `{size, base}` \[M, lori47
    /// default_cfg has one at {0x100000, 0x19E00000}; semantics unproven
    /// there\]. Without it the firmware hits an alloc assert (lr 0xF01C2DFD).
    pub fn reserved_sdram(&mut self, size: u32, base: u32) {
        let mut payload = [0u8; 8];
        payload[0..4].copy_from_slice(&size.to_le_bytes());
        payload[4..8].copy_from_slice(&base.to_le_bytes());
        self.push_tag(0x07, &payload);
    }

    /// Tag 0x04: SDRAM region.
    ///
    /// `size` and `base` are the physical size and base address.
    /// The firmware maps this to VA 0xD8000000.
    pub fn sdram(&mut self, size: u32, base: u32) {
        let mut payload = [0u8; 8];
        payload[0..4].copy_from_slice(&size.to_le_bytes());
        payload[4..8].copy_from_slice(&base.to_le_bytes());
        self.push_tag(0x04, &payload);
    }

    /// Tag 0x05: IRAM region.
    ///
    /// `size` and `base` are the physical size and base address.
    /// The firmware maps this to VA 0xFF000000 (static map).
    pub fn iram(&mut self, size: u32, base: u32) {
        let mut payload = [0u8; 8];
        payload[0..4].copy_from_slice(&size.to_le_bytes());
        payload[4..8].copy_from_slice(&base.to_le_bytes());
        self.push_tag(0x05, &payload);
    }

    /// Tag 0x08: NOR subregion inside the type-0 bank, payload `[size, base,
    /// 0, 0, 0, 0]` — six words \[M, lori47 default_cfg\].
    ///
    /// The firmware computes `VA = 0xC0000000 + (type8_base - type0_base)`
    /// and maps the subregion there, rewriting the tag's base PA -> VA.
    pub fn nor_subregion(&mut self, size: u32, base: u32) {
        let mut payload = [0u32; 6];
        payload[0] = size;
        payload[1] = base;
        let bytes: Vec<u8> = payload.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.push_tag(0x08, &bytes);
    }

    /// Tag 0x0A: Image table pointer.
    ///
    /// The payload is a single pointer (4 bytes) to an image table.
    /// The table has 0x20-byte entries and is terminated by 0xFF.
    pub fn image_table(&mut self, ptr: u32) {
        self.push_tag(0x0A, &ptr.to_le_bytes());
    }

    /// Tag 0x0D: Power-on reason.
    pub fn power_on_reason(&mut self, reason: u32) {
        self.push_tag(0x0D, &reason.to_le_bytes());
    }

    /// Tag 0x10: Reserved region (needed for alloc to pass).
    pub fn reserved_region(&mut self, size: u32, base: u32) {
        let mut payload = [0u8; 8];
        payload[0..4].copy_from_slice(&size.to_le_bytes());
        payload[4..8].copy_from_slice(&base.to_le_bytes());
        self.push_tag(0x10, &payload);
    }

    /// Append the end-of-list tag (type 0x02, size 8).
    pub fn end(&mut self) {
        self.push_tag(0x02, &[]);
    }

    /// Build the tag list and return it as a byte vector.
    pub fn build(self) -> Vec<u8> {
        self.tags
    }

    /// Build the tag list and return it as a boxed slice.
    pub fn build_boxed(self) -> Box<[u8]> {
        self.tags.into_boxed_slice()
    }
}

impl Default for BootInfoBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Image table entry (0x20 bytes).
///
/// Evidence [M, lori47 report + firmware 0xF01031CC]: the name-search walks
/// 0x20-byte entries comparing the string at `+0x14` and stops when that byte
/// is 0xFF — the same layout as the real TOC at flash 0x400 (checked on the
/// retail 09.98 mcusw: entries "RAP3"/"TOC" with name at +0x14). The word at
/// +0x10 is a further field of unknown purpose [I] (0 in the real TOC's
/// pointer entries).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageEntry {
    /// Flash offset of the image; `find_image` returns base + offset.
    pub offset: i32,
    /// Size of the image in bytes.
    pub size: u32,
    /// Load address (VA) [I].
    pub load_addr: u32,
    /// Entry point or flags [I].
    pub entry_point: u32,
    /// Unknown fourth word [I]; 0 in the real TOC entries.
    pub flags: u32,
    /// Image name (12 bytes, null-padded), at offset +0x14 [M].
    pub name: [u8; 12],
}

impl ImageEntry {
    pub fn new(offset: u32, size: u32, load_addr: u32, entry_point: u32, name: &str) -> Self {
        let mut name_buf = [0u8; 12];
        let name_bytes = name.as_bytes();
        let copy_len = name_bytes.len().min(12);
        name_buf[..copy_len].copy_from_slice(&name_bytes[..copy_len]);

        Self {
            offset: offset as i32,
            size,
            load_addr,
            entry_point,
            flags: 0,
            name: name_buf,
        }
    }

    /// Terminator entry: the real TOC's erased entries are all 0xFF, and the
    /// firmware's walk stops on a 0xFF name byte [M], so fill the lot.
    pub fn terminator() -> Self {
        Self {
            offset: -1,
            size: u32::MAX,
            load_addr: u32::MAX,
            entry_point: u32::MAX,
            flags: u32::MAX,
            name: [0xFF; 12],
        }
    }

    /// Serialize the entry as bytes.
    pub fn as_bytes(&self) -> &[u8] {
        // Safety: ImageEntry is repr(C) with no padding
        unsafe { std::slice::from_raw_parts(self as *const _ as *const u8, 32) }
    }
}

/// Build an image table from a list of entries.
pub fn build_image_table(entries: &[ImageEntry]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(entries.len() * 32);
    for entry in entries {
        buf.extend_from_slice(entry.as_bytes());
    }
    buf
}

/// RM-561 tag list (r2 at entry) and image table addresses. The table must lie
/// inside the tag-4 SDRAM region: only then does the mapper (check at
/// 0xF0103AEC) identity-map the image span. Otherwise it identity-maps the
/// NOR bank gaps instead, and the gap at PA 0 hits the static section at VA 0
/// (assert at 0xF010368C) \[M, the firmware's code and runs with both layouts\].
pub const RM561_TAGS: u32 = 0x1802_0000;
pub const RM561_IMAGE_TABLE: u32 = 0x1801_0800;
/// RAM named by the boot tags, as (base, size): IRAM (tag 5; the window is larger than the
/// tag's 16 KB) and SDRAM (tag 4), which also holds the boot info.
pub const RM561_RAM: [(u32, u32); 2] = [(0x0800_0000, 0x10_0000), (0x1800_0000, 0x0200_0000)];

/// The boot info a stand-in boot loader hands the RM-561 firmware, as
/// (address, bytes) blocks to place in SDRAM: tag list and image table.
///
/// The small images are read in place from NOR, like DSP0. lori47 copies them to
/// SDRAM at 0x18001000, but the firmware keeps only the page of the table itself
/// out of its allocator: it puts its page tables at 0x18000000 and over the copy
/// of PASUBTOC \[M, 0xF010339C and runs\].
pub fn rm561_boot_info() -> Vec<(u32, Vec<u8>)> {
    let entry = |name, addr: u32, size| ImageEntry::new(addr.wrapping_sub(RM561_IMAGE_TABLE), size, 0, 0, name);
    let entries = [
        entry("MCUSW", crate::MCUSW_BASE, crate::MCUSW_SIZE),
        entry("PASUBTOC", 0xC004_92C0, 0xEA40),
        entry("PAPUBKEYS", 0xC005_82C0, 0x600),
        entry("NOR_DATA_CF", 0xC005_92C0, 0x4C0),
        entry("DSP0", 0xC138_0000, 0x18_B480),
        ImageEntry::terminator(),
    ];

    let mut tags = BootInfoBuilder::new();
    tags.power_on_reason(1);
    tags.image_table(RM561_IMAGE_TABLE);
    tags.iram(0x4000, 0x0800_0000);
    tags.sdram(0x0200_0000, 0x1800_0000);
    tags.reserved_sdram(0x10_0000, 0x19E0_0000);
    tags.reserved_region(0x10_0000, 0x19F0_0000);
    // The IDs from the flashing log of a real phone; the firmware has a driver
    // for this chip (0xF01994CC) [H]. lori47's harness reports a Samsung part.
    tags.nor_bank(0x4000_0000, 0, 0x89, 0x8982);
    tags.nor_subregion(crate::MCUSW_SIZE, crate::MCUSW_PA_BASE); // -> VA 0xF0100000
    tags.nor_subregion(crate::PPM_SIZE, crate::PPM_PA_BASE); // -> VA 0xF14E0000
    tags.nor_subregion(0x10_0000, 0x4_0000); // -> VA 0xC0040000, certificates
    tags.nor_subregion(0x0300_0000, 0x0100_0000); // -> VA 0xC1000000
    tags.end();

    vec![(RM561_TAGS, tags.build()), (RM561_IMAGE_TABLE, build_image_table(&entries))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tag_format() {
        let mut builder = BootInfoBuilder::new();
        builder.nor_bank(0x0400_0000, 0, 0xEC, 0x220C);
        builder.end();

        let tags = builder.build();

        // First tag: type 0x00, size 36 (8 header + 28 payload: seven words)
        assert_eq!(&tags[0..4], &0x00u32.to_le_bytes());
        assert_eq!(&tags[4..8], &36u32.to_le_bytes());
        assert_eq!(&tags[8..12], &0x0400_0000u32.to_le_bytes()); // size
        assert_eq!(&tags[12..16], &0u32.to_le_bytes()); // base
        assert_eq!(&tags[16..20], &0xECu32.to_le_bytes()); // manid
        assert_eq!(&tags[20..24], &0x220Cu32.to_le_bytes()); // devid
        assert_eq!(&tags[24..28], &0u32.to_le_bytes()); // tail zeroes

        // End tag: type 0x02, size 8, right after the 36-byte type-0 tag
        assert_eq!(&tags[36..40], &0x02u32.to_le_bytes());
        assert_eq!(&tags[40..44], &8u32.to_le_bytes());
        assert_eq!(tags.len(), 44);
    }

    #[test]
    fn test_image_entry_format() {
        let entry = ImageEntry::new(0x140000, 0x1152000, 0xF0100000, 0xF01003D0, "MCUSW");

        let bytes = entry.as_bytes();
        assert_eq!(bytes.len(), 32);

        // Check offset (little-endian)
        assert_eq!(&bytes[0..4], &0x00140000u32.to_le_bytes());
        // Check size
        assert_eq!(&bytes[4..8], &0x01152000u32.to_le_bytes());
        // Check load address
        assert_eq!(&bytes[8..12], &0xF0100000u32.to_le_bytes());
        // Check entry point
        assert_eq!(&bytes[12..16], &0xF01003D0u32.to_le_bytes());
        // Check name: at +0x14, not +0x10 [M, firmware 0xF01031CC]
        assert_eq!(&bytes[16..20], &0u32.to_le_bytes());
        assert_eq!(&bytes[20..27], b"MCUSW\0\0");
    }

    #[test]
    fn test_image_table_terminator() {
        let term = ImageEntry::terminator();
        let bytes = term.as_bytes();
        assert_eq!(&bytes[0..4], &0xFFFFFFFFu32.to_le_bytes());
        // The firmware's walk stops on a 0xFF name byte at +0x14 [M]
        assert_eq!(&bytes[20..24], &[0xFF; 4]);
    }

    #[test]
    fn rm561_images_resolve_inside_sdram() {
        let blocks = rm561_boot_info();
        let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());

        let tags = &blocks.iter().find(|b| b.0 == RM561_TAGS).unwrap().1;
        let tag = |ty| {
            let mut pos = 0;
            while word(tags, pos) != ty {
                pos += word(tags, pos + 4) as usize;
            }
            pos + 8
        };
        let table_addr = word(tags, tag(0x0A));
        let (size, base) = (word(tags, tag(0x04)), word(tags, tag(0x04) + 4));
        // the firmware's own test at 0xF0103AEC: strictly above the base
        assert!(table_addr > base && table_addr < base + size);

        // blocks lie in SDRAM and do not overlap
        let mut spans: Vec<_> = blocks.iter().map(|(a, d)| (*a, a + d.len() as u32)).collect();
        spans.sort();
        assert!(spans[0].0 >= base && spans.last().unwrap().1 <= base + size);
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0), "{spans:X?}");

        // look images up like the firmware: name at +0x14, table + offset
        let table = &blocks.iter().find(|b| b.0 == table_addr).unwrap().1;
        let find = |name: &str| {
            let e = table
                .chunks(32)
                .take_while(|e| e[0x14] != 0xFF)
                .find(|e| e[0x14..].starts_with(name.as_bytes()))
                .unwrap();
            table_addr.wrapping_add(word(e, 0))
        };
        assert_eq!(table[table.len() - 12], 0xFF, "terminator name byte");
        assert_eq!(find("MCUSW"), crate::MCUSW_BASE);
        assert_eq!(find("DSP0"), 0xC138_0000);
        for (name, flash) in [("PASUBTOC", 0x492C0), ("PAPUBKEYS", 0x582C0), ("NOR_DATA_CF", 0x592C0)] {
            assert_eq!(find(name), 0xC000_0000 + flash, "{name}: in the flash's window");
        }
    }

    #[test]
    fn rm561_nor_subregions_map_to_the_addresses_the_firmware_uses() {
        let tags = rm561_boot_info().remove(0).1;
        let mut words = tags.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        let (mut bank, mut regions) = (None, Vec::new());
        while let (Some(ty), Some(size)) = (words.next(), words.next()) {
            let payload: Vec<u32> = words.by_ref().take(size as usize / 4 - 2).collect();
            match ty {
                0 => bank = Some(payload[1]),
                8 => regions.push((payload[1], payload[0])),
                _ => {}
            }
        }
        // the firmware's formula (0xF0103B6A)
        let mapped = regions.iter().map(|(base, size)| (0xC000_0000 + (base - bank.unwrap()), *size));
        assert_eq!(
            mapped.collect::<Vec<_>>(),
            [
                (0xF010_0000, 0x0115_2000),
                (0xF14E_0000, 0x008A_0000),
                (0xC004_0000, 0x0010_0000),
                (0xC100_0000, 0x0300_0000),
            ]
        );
    }

    #[test]
    fn test_full_boot_info() {
        // Build a minimal boot info for RM-561
        let mut builder = BootInfoBuilder::new();

        // NOR bank (Samsung IDs)
        builder.nor_bank(0x0400_0000, 0, 0xEC, 0x220C);

        // IRAM
        builder.iram(0x4000, 0x08000000);

        // SDRAM
        builder.sdram(0x02000000, 0x18000000);

        // NOR subregions for VA calculation
        builder.nor_subregion(0x01152000, 0x30100000); // MCUSW
        builder.nor_subregion(0x03000000, 0x01000000); // NOR partition

        // Reserved region (needed for alloc)
        builder.reserved_region(0x100000, 0x19F00000);

        // Power-on reason
        builder.power_on_reason(1);

        builder.end();

        let tags = builder.build();

        // Verify structure: should have 7 tags (nor_bank, iram, sdram, 2x nor_subregion,
        // reserved_region, power_on_reason, end)
        let mut pos = 0;
        let mut tag_count = 0;
        while pos + 8 <= tags.len() {
            let tag_type = u32::from_le_bytes([tags[pos], tags[pos + 1], tags[pos + 2], tags[pos + 3]]);
            let tag_size = u32::from_le_bytes([tags[pos + 4], tags[pos + 5], tags[pos + 6], tags[pos + 7]]);

            if tag_type == 0x02 {
                break; // end tag
            }

            assert!(tag_size >= 8, "tag size must be at least 8");
            pos += tag_size as usize;
            tag_count += 1;
        }

        assert_eq!(tag_count, 7, "expected 7 tags before end");
    }
}
