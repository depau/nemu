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
//!
//! What it says about the firmware comes from the flash itself: [`Layout`] reads the chip's table
//! of contents, that of the secure ROM's applications in it, and the program's header.

use crate::{board::Board, NOR_BASE};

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

/// Tag list (r2 at entry) and image table, from the start of the SDRAM. The table must lie
/// inside the tag-4 SDRAM region: only then does the mapper (check at
/// 0xF0103AEC) identity-map the image span. Otherwise it identity-maps the
/// NOR bank gaps instead, and the gap at PA 0 hits the static section at VA 0
/// (assert at 0xF010368C) \[M, the firmware's code and runs with both layouts\].
const TAGS: u32 = 0x2_0000;
const IMAGE_TABLE: u32 = 0x1_0800;

/// The IRAM of the chipset: address and size. The firmware gets the size from tag 5 and maps no
/// more, so an access behind it is a data abort (seen at VA 0xFF004000, boot log) \[H\]. The
/// rings of the DSP fill its last 2 KB. Up to 2026-12-27 nemu had 1 MB here, for boot info that
/// no longer lies there; the reference run never touches the rest.
pub const IRAM: (u32, u32) = (0x0800_0000, 0x4000);

/// Where the flash points to its own table of contents: the TOC lies at
/// `0x480 + the word at 0x480`. RM-561: 0x40000, RM-146: 0x20000 \[H, both files\].
const CONTENTS_AT: u32 = 0x480;
/// Longer than any that was seen.
const MAX_ENTRIES: u32 = 64;

/// The flash does not hold a firmware that this phone can start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Unfit(pub(crate) String);

/// A part of the flash: offset and size.
type Part = (u32, u32);

/// Where the firmware is in the flash, by its own tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The program, in whole pages.
    pub mcusw: Part,
    /// Texts and fonts, in whole pages. The firmware reads it at a fixed address, as far from the
    /// program as in the flash (0xF061FEB8) \[M\].
    pub ppm: Part,
    /// The first instruction, from the start of the program.
    pub entry: u32,
    /// Applications of the secure ROM.
    pub pa_crypt: u32,
    pub pa_esn: u32,
    /// `u32::MAX` if there is none.
    pub pa_sl: u32,
    /// What else the image table must have: the parts the loader copies, after the
    /// applications. `NOR_DATA_CF` where the flash has one (RM-561); the parts that took
    /// its place otherwise, each only if the flash names it (RM-146 has `PMM_CONF` and
    /// `SBIF_CONF`) \[H, both files\].
    images: Vec<(&'static str, Part)>,
}

/// Where in the flash the table of contents puts the part with this name. The RM-146
/// package writes no address into its PAPUBKEYS certificate record (0xFFFFFFFF where
/// RM-561's has the address); where the flasher puts it is in the TOC like for any
/// other part \[H, both files\].
pub(crate) fn toc_address(flash: &[u8], name: &str) -> Result<u32, Unfit> {
    Ok(find(flash, CONTENTS_AT + word(flash, CONTENTS_AT)?, name)?.0)
}

fn word(flash: &[u8], at: u32) -> Result<u32, Unfit> {
    let bytes = flash.get(at as usize..).and_then(|rest| rest.first_chunk());
    bytes.map(|b| u32::from_le_bytes(*b)).ok_or_else(|| Unfit("a table in the flash points outside it".into()))
}

/// Look a name up in a table of the layout of [`ImageEntry`], with offsets from the table.
fn find(flash: &[u8], table: u32, name: &str) -> Result<Part, Unfit> {
    for entry in (table..).step_by(32).take(MAX_ENTRIES as usize) {
        let Some(found) = flash.get(entry as usize + 0x14..entry as usize + 32) else { break };
        if found[0] == 0xFF {
            break;
        }
        if found.split(|&b| b == 0).next() == Some(name.as_bytes()) {
            let (start, size) = (table.checked_add(word(flash, entry)?), word(flash, entry + 4)?);
            let fits = |start: &u32| u64::from(*start) + u64::from(size) <= flash.len() as u64;
            return match start.filter(fits) {
                Some(start) => Ok((start, size)),
                None => Err(Unfit(format!("the flash has no room for its part {name}"))),
            };
        }
    }
    Err(Unfit(format!("the flash has no part {name}; is this the firmware of another phone?")))
}

impl Layout {
    pub fn read(flash: &[u8], extra_images: &[String]) -> Result<Self, Unfit> {
        // The flash says where its own TOC is, so different models can put it elsewhere.
        let contents = CONTENTS_AT + word(flash, CONTENTS_AT)?;
        let part = |name| find(flash, contents, name);
        let pages = |name| {
            let (start, size) = part(name)?;
            let size = size.next_multiple_of(0x1000);
            if start % 0x1000 != 0 || (start + size) as usize > flash.len() {
                return Err(Unfit(format!("the part {name} of the flash does not begin and end with a page")));
            }
            Ok((start, size))
        };
        // The certified parts are written in units of 0x40, without the erased rest.
        let written = |name| {
            let (start, size) = part(name)?;
            let bytes = &flash[start as usize..(start + size) as usize];
            let used = bytes.iter().rposition(|&b| b != 0xFF).map_or(0, |last| last as u32 + 1);
            Ok((name, (start, used.next_multiple_of(0x40))))
        };
        let (mcusw, ppm) = (pages("MCUSW")?, pages("PPM")?);
        let entry = word(flash, mcusw.0 + 0x148)?;
        if entry >= mcusw.1 || entry % 4 != 0 {
            return Err(Unfit("the program in the flash has no valid start".into()));
        }
        let applications = part("PASUBTOC")?.0;
        // RM-561's TOC names `NOR_DATA_CF` where RM-146's names `PMM_CONF` and `SBIF_CONF`
        // instead \[H, both files\]; whichever is there goes in, in that order.
        let mut images = vec![written("PASUBTOC")?, written("PAPUBKEYS")?];
        for name in ["NOR_DATA_CF", "PMM_CONF", "SBIF_CONF"] {
            if find(flash, contents, name).is_ok() {
                images.push(written(name)?);
            }
        }
        images.push(written("DSP0")?);
        for name in extra_images {
            // the table wants names for as long as the machine is built; the board outlives
            // every machine, so its declared names are simply kept
            let name: &'static str = Box::leak(name.clone().into_boxed_str());
            images.push(written(name)?);
        }
        Ok(Layout {
            mcusw,
            ppm,
            entry,
            pa_crypt: find(flash, applications, "PA_CRYPT")?.0,
            pa_esn: find(flash, applications, "PA_ESN")?.0,
            // not every model has it, or calls it the same
            pa_sl: find(flash, applications, "PA_SL").or_else(|_| find(flash, applications, "PA_SL3")).map_or(u32::MAX, |part| part.0),
            images,
        })
    }
}

/// The physical address that the firmware maps to `va`: `VA = 0xC0000000 + (type8_base -
/// type0_base)`, with 0 for the latter \[M, lori47\].
pub(crate) fn physical(va: u32) -> u32 {
    va - NOR_BASE
}

/// The boot info that a stand-in boot loader hands to the firmware, as (address, bytes) blocks
/// to place in the SDRAM; the first is the tag list, for r2. The second is the image table.
///
/// The small images are read in place from NOR, like DSP0. lori47 copies them to
/// SDRAM at 0x18001000, but the firmware keeps only the page of the table itself
/// out of its allocator: it puts its page tables at 0x18000000 and over the copy
/// of PASUBTOC \[M, 0xF010339C and runs\].
pub(crate) fn boot_info(board: &Board, layout: &Layout) -> [(u32, Vec<u8>); 2] {
    let (ram, ram_size) = board.ram;
    let table = ram + IMAGE_TABLE;
    let entry = |name, addr: u32, size| ImageEntry::new(addr.wrapping_sub(table), size, 0, 0, name);
    let mut entries = vec![entry("MCUSW", board.program_va, layout.mcusw.1)];
    entries.extend(layout.images.iter().map(|&(name, (start, size))| entry(name, NOR_BASE + start, size)));
    entries.push(ImageEntry::terminator());

    let mcusw = physical(board.program_va);
    let ppm = ppm_physical(board, layout);
    let ram_end = ram + (ram_size - 1);
    let mut tags = BootInfoBuilder::new();
    tags.power_on_reason(1);
    tags.image_table(table);
    tags.iram(IRAM.1, IRAM.0);
    tags.sdram(ram_size, ram);
    tags.reserved_sdram(0x10_0000, ram_end - 0x1F_FFFF);
    tags.reserved_region(0x10_0000, ram_end - 0xF_FFFF);
    tags.nor_bank(0x4000_0000, 0, board.flash.ids[0], board.flash.ids[1]);
    tags.nor_subregion(layout.mcusw.1, mcusw);
    tags.nor_subregion(layout.ppm.1, ppm);
    // The certificates' subregion must also reach every image the loader lists below
    // its base, or the boot cannot read them through the window: RM-146's PASUBTOC
    // (0x29300) and PAPUBKEYS (0x38300) sit under 0x40000 and its boot walks PASUBTOC
    // through the window [H], while RM-561's parts are all at or above 0x40000 and
    // leave the subregion as it was.
    let mut certs_lo = 0x4_0000u32;
    for &(_name, (start, _size)) in layout.images.iter() {
        if start >= 0xB_000 && start < certs_lo {
            certs_lo = start & !0xF_FFF; // 64 KB
        }
    }
    tags.nor_subregion(0x10_0000, 0x4_0000); // -> VA 0xC0040000, certificates
    if certs_lo < 0x4_0000 {
        // a second subregion reaching down to the lowest image below the certificates:
        // like them it stays inside the same 1 MB slot, which the mapper only adds
        // pages to
        tags.nor_subregion(0x4_0000 - certs_lo, certs_lo);
    }
    // The DSP's program, read in place through its image-table entry at
    // `0xC0000000 + its start`, needs a page of its own whenever the whole-chip tag below
    // does not reach it: RM-146's DSP0 sits at 0x1E0000 and its boot touched
    // 0xC0200400 = DSP0 + 0x20400 \[H\], while RM-561's at 0x1380000 is already covered.
    let (_, (dsp0, dsp0_len)) = *layout.images.iter().find(|&&(name, _)| name == "DSP0").expect("the layout always has DSP0");
    if dsp0 < 0x0100_0000 {
        tags.nor_subregion(dsp0_len.next_multiple_of(0x1000), dsp0);
    }
    tags.nor_subregion(board.flash.size - 0x0100_0000, 0x0100_0000); // -> VA 0xC1000000
    tags.end();

    [(ram + TAGS, tags.build()), (table, build_image_table(&entries))]
}

/// Where the PPM must be so that the firmware finds it. [`crate::RapMachine::new`] checks that it
/// fits there.
pub(crate) fn ppm_physical(board: &Board, layout: &Layout) -> u32 {
    physical(board.program_va).wrapping_add(layout.ppm.0.wrapping_sub(layout.mcusw.0))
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

    /// The tables of mcusw 09.98 in a small flash, without the parts themselves.
    fn flash() -> Vec<u8> {
        let mut flash = vec![0xFF; 0x0400_0000];
        let mut table = |at: usize, entries: &[(&str, u32, u32)]| {
            for (i, &(name, start, size)) in entries.iter().enumerate() {
                let entry = ImageEntry::new(start, size, 0, 0, name);
                flash[at + 32 * i..][..32].copy_from_slice(entry.as_bytes());
            }
        };
        table(0x4_0000, &[
            ("SWBL", 0, 0x8_0000),
            ("PASUBTOC", 0x92C0, 0xEA30),
            ("PAPUBKEYS", 0x1_82C0, 0x1000),
            ("DSP0", 0x134_0000, 0x18_B444),
            ("MCUSW", 0x10_0000, 0x115_1AC4),
            ("NOR_DATA_CF", 0x1_92C0, 0x484),
            ("PPM", 0x14E_0000, 0x8A_0000),
        ]);
        table(0x4_92C0, &[("PA_ESN", 0x1A0, 0xBE0), ("PA_CRYPT", 0x6F10, 0x7F0), ("PA_SL3", 0x2240, 0x9F0)]);
        for last in [0x4_92C0 + 0xEA2B, 0x5_82C0 + 0x5C7, 0x138_0000 + 0x18_B443, 0x5_92C0 + 0x483] {
            flash[last] = 0;
        }
        // the pointer to the TOC, as the retail flash has it at 0x480
        flash[0x480..][..4].copy_from_slice(&(0x4_0000u32 - 0x480).to_le_bytes());
        flash[0x14_0148..][..4].copy_from_slice(&0x3D0u32.to_le_bytes());
        flash
    }

    #[test]
    fn the_layout_comes_from_the_tables_of_the_flash() {
        let layout = Layout::read(&flash(), &[]).unwrap();
        assert_eq!((layout.mcusw, layout.ppm), ((0x14_0000, 0x115_2000), (0x152_0000, 0x8A_0000)));
        assert_eq!((layout.entry, layout.pa_crypt, layout.pa_esn, layout.pa_sl), (0x3D0, 0x5_01D0, 0x4_9460, 0x4_B500));
        // as long as in the records of the firmware's files
        let sizes = [("PASUBTOC", 0xEA40), ("PAPUBKEYS", 0x600), ("NOR_DATA_CF", 0x4C0), ("DSP0", 0x18_B480)];
        assert_eq!(layout.images.iter().map(|(name, (_, size))| (*name, *size)).collect::<Vec<_>>(), sizes);
    }

    #[test]
    fn tables_that_lie_are_refused() {
        let refused = |at: usize, value: u32| {
            let mut flash = flash();
            flash[at..at + 4].copy_from_slice(&value.to_le_bytes());
            Layout::read(&flash, &[]).unwrap_err().to_string()
        };
        let mcusw = 0x4_0000 + 4 * 32;
        assert_eq!(refused(mcusw, 0xFFFF_0000), "the flash has no room for its part MCUSW");
        assert_eq!(refused(mcusw + 4, u32::MAX), "the flash has no room for its part MCUSW");
        assert_eq!(refused(mcusw, 0x10_0040), "the part MCUSW of the flash does not begin and end with a page");
        assert_eq!(refused(0x14_0148, 0x8000_0000), "the program in the flash has no valid start");
        assert_eq!(refused(mcusw + 0x14, 0), "the flash has no part MCUSW; is this the firmware of another phone?");
        assert!(Layout::read(&[0xFF; 0x100], &[]).is_err());
    }

    #[test]
    fn images_resolve_inside_sdram() {
        let board = Board::rm561();
        let blocks = boot_info(&board, &Layout::read(&flash(), &[]).unwrap());
        let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());

        let tags = &blocks[0].1;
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
        assert_eq!(find("MCUSW"), 0xF010_0000);
        assert_eq!(find("DSP0"), 0xC138_0000);
        for (name, flash) in [("PASUBTOC", 0x492C0), ("PAPUBKEYS", 0x582C0), ("NOR_DATA_CF", 0x592C0)] {
            assert_eq!(find(name), 0xC000_0000 + flash, "{name}: in the flash's window");
        }
    }

    #[test]
    fn nor_subregions_map_to_the_addresses_the_firmware_uses() {
        let [(_, tags), _] = boot_info(&Board::rm561(), &Layout::read(&flash(), &[]).unwrap());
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
        // the firmware's formula (0xF0103B6A). RM-561's DSP0 already lies in the last 16 MB tag,
        // so its boot info stays as the retail loader left it.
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
