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

    /// Tag 0x00: Physical NOR bank with manufacturer and device IDs.
    ///
    /// The firmware's NOR init reads these from the tag and compares them
    /// against expected values (Samsung 0xEC/0x220C for RM-561).
    pub fn nor_bank(&mut self, manid: u32, devid: u32) {
        let mut payload = [0u8; 8];
        payload[0..4].copy_from_slice(&manid.to_le_bytes());
        payload[4..8].copy_from_slice(&devid.to_le_bytes());
        self.push_tag(0x00, &payload);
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

    /// Tag 0x08: NOR subregion for VA calculation.
    ///
    /// The firmware computes: `VA = 0xC0000000 + (type8_base - type0_base)`.
    /// Multiple type-8 tags can be present for different partitions.
    ///
    /// `size` and `base` are the partition size and physical base.
    pub fn nor_subregion(&mut self, size: u32, base: u32) {
        let mut payload = [0u8; 8];
        payload[0..4].copy_from_slice(&size.to_le_bytes());
        payload[4..8].copy_from_slice(&base.to_le_bytes());
        self.push_tag(0x08, &payload);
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
/// The firmware reads entries until it finds one with offset -1 (0xFFFFFFFF).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageEntry {
    /// Flash offset of the image.
    pub offset: i32,
    /// Size of the image in bytes.
    pub size: u32,
    /// Load address (VA).
    pub load_addr: u32,
    /// Entry point or flags.
    pub entry_point: u32,
    /// Image name (12 bytes, null-padded).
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
            name: name_buf,
        }
    }

    /// Terminator entry (offset = -1).
    pub fn terminator() -> Self {
        Self {
            offset: -1,
            size: 0,
            load_addr: 0,
            entry_point: 0,
            name: [0; 12],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tag_format() {
        let mut builder = BootInfoBuilder::new();
        builder.nor_bank(0xEC, 0x220C);
        builder.end();

        let tags = builder.build();

        // First tag: type 0x00, size 16 (8 header + 8 payload)
        assert_eq!(&tags[0..4], &0x00u32.to_le_bytes());
        assert_eq!(&tags[4..8], &16u32.to_le_bytes());
        assert_eq!(&tags[8..12], &0xECu32.to_le_bytes()); // manid
        assert_eq!(&tags[12..16], &0x220Cu32.to_le_bytes()); // devid

        // End tag: type 0x02, size 8
        assert_eq!(&tags[16..20], &0x02u32.to_le_bytes());
        assert_eq!(&tags[20..24], &8u32.to_le_bytes());
        assert_eq!(tags.len(), 24);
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
        // Check name
        assert_eq!(&bytes[16..23], b"MCUSW\0\0");
    }

    #[test]
    fn test_image_table_terminator() {
        let term = ImageEntry::terminator();
        let bytes = term.as_bytes();
        assert_eq!(&bytes[0..4], &0xFFFFFFFFu32.to_le_bytes());
    }

    #[test]
    fn test_full_boot_info() {
        // Build a minimal boot info for RM-561
        let mut builder = BootInfoBuilder::new();

        // NOR bank (Samsung IDs)
        builder.nor_bank(0xEC, 0x220C);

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
