//! Durable snapshot files, one atomic file per capture.
//!
//! The file is a small container, so a capture stays cheap even when the phone has many
//! megabytes of memory. It starts with a 64-byte header naming the format and the phone,
//! then a small RGB picture, then a table of named sections, then the sections themselves,
//! then one SHA-256 digest over the whole file before it:
//!
//! - The JSON sections describe the pieces that change with Nemu: the storage description
//!   (model identity, SIM and network choices, SIM file and clock, the flash as it is on
//!   disk), and the machine, input and sound parts, each independently versioned.
//! - The binary sections hold the big memories as raw bytes with their own compression:
//!   `flash` in guest order, and `ram`.
//! - Every section records a name, a kind, a version and a length in the table, checked
//!   against the model's limits before anything is allocated. The digest covers the header,
//!   the picture, the table and the section data, so any damage is caught at open time.
//! - Sections that a newer Nemu added are ignored by an old one; a missing section that the
//!   model needs is an error. A section with a newer version makes the file unreadable until
//!   a newer Nemu opens it, and an older version is answered by an explicit fresh boot.
//! - The section kind `1` is the data itself. The kind `2` holds only the blocks of the
//!   flash that differ from a base capture named by its own SHA-256 digest, for the phones
//!   whose flash is too big to write whole. It begins with the 32-byte digest of the base,
//!   then alternating block index and the differing block's
//!   bytes. Only the flash section uses it; a file of the whole-flash 3310 never does.
//!   The base is the flash of a first boot of the firmware the phone runs, made once per
//!   start and kept in memory; a file made from another base says so and stays closed.
//!
//! The envelope and the storage section stay independent of device part versions, so
//! metadata stays readable when an old device part cannot be converted and instead falls
//! back to a boot from the storage description.

use std::{fmt, fs::{self, File}, io::{self, Read, Write}};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use super::*;

pub(crate) const DIRECTORY: &str = "snapshots";
const OWNER: &str = "snapshot-id";
const AUTOMATIC: &str = "automatic";
const MAGIC: &[u8; 8] = b"NEMUSNAP";
const FORMAT: u32 = 2;
const HEADER: usize = 64;
const DIGEST: usize = 32;
const NAME: usize = 12;
const ENTRY: usize = NAME + 4 + 1 + 8 + 3;
const MAX_SIDE: usize = 1024;
const MAX_PICTURE: usize = 1 << 20;
const MAX_FILE: u64 = 48 << 20;
const MAX_TEXT: usize = 4 << 20;
/// How many sections the table may hold. A file with more is damage, so a lie never gets big.
const MAX_SECTIONS: usize = 32;

/// Section kinds. `1` is the data itself, `2` is flash blocks differing from a base.
const WHOLE: u8 = 1;
const DIFFERED: u8 = 2;

const STORAGE: &[u8; NAME] = b"storage\0\0\0\0\0";
const MACHINE: &[u8; NAME] = b"machine\0\0\0\0\0";
const INPUT: &[u8; NAME] = b"input\0\0\0\0\0\0\0";
const SOUND: &[u8; NAME] = b"sound\0\0\0\0\0\0\0";
const FLASH: &[u8; NAME] = b"flash\0\0\0\0\0\0\0";
const RAM: &[u8; NAME] = b"ram\0\0\0\0\0\0\0\0\0";

/// The reason a capture cannot be opened. Invalid files never change the running phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    InvalidId,
    NotFound,
    NotRunning,
    NotSupported,
    WrongPhone,
    WrongModel,
    NeedsFirmware,
    NewerFormat,
    Damaged,
    Io(String),
    Restore(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidId => "This snapshot id is not valid.",
            Self::NotFound => "This snapshot is gone.",
            Self::NotRunning => "The phone is not running.",
            Self::NotSupported => "Snapshots are not supported for this phone.",
            Self::WrongPhone => "This snapshot belongs to another phone.",
            Self::WrongModel => "This snapshot needs another phone model.",
            Self::NeedsFirmware => "This snapshot needs the firmware it was made with.",
            Self::NewerFormat => "This snapshot needs a newer Nemu.",
            Self::Damaged => "This snapshot is damaged or incomplete.",
            Self::Io(reason) | Self::Restore(reason) => reason,
        })
    }
}
impl std::error::Error for SnapshotError {}
impl From<io::Error> for SnapshotError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::NotFound { Self::NotFound } else { Self::Io(reason(&e)) }
    }
}

/// A successful restore never hides a restart needed by an unconvertible old device part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreOutcome { Resumed, Restarted }

/// Newest first. `picture` is RGB, `display` its dimensions, `bytes` the whole file size.
/// `at` is milliseconds since 1970. Automatic captures are separate from user captures.
#[derive(Clone, Debug)]
pub struct SnapshotInfo {
    pub id: String,
    pub at: u64,
    pub display: [usize; 2],
    pub picture: Vec<u8>,
    pub bytes: u64,
    pub automatic: bool,
    pub unavailable: Option<SnapshotError>,
    pub outcome: RestoreOutcome,
}

/// Never replace this representation with a live device type. Its fields and byte order
/// remain readable even when an old processor or device really cannot be converted.
#[derive(Serialize, Deserialize)]
struct StableStorage {
    version: u32,
    model: String,
    fake_sim: bool,
    fake_network: bool,
    sim: Option<Vec<u8>>,
    clock: [u16; 4],
}

pub(super) struct Loaded {
    pub snapshot: Snapshot,
    pub outcome: RestoreOutcome,
}

fn path(storage: &Storage, id: &str) -> Result<PathBuf, SnapshotError> {
    if id != AUTOMATIC && !(id.len() == 49 && id.as_bytes()[16] == b'-'
        && id.bytes().enumerate().all(|(i, b)| i == 16 || b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    {
        return Err(SnapshotError::InvalidId);
    }
    Ok(storage.folder().join(DIRECTORY).join(format!("{id}.snap")))
}

fn identity(storage: &Storage, create: bool) -> Result<[u8; 16], SnapshotError> {
    let path = storage.folder().join(OWNER);
    let read = || {
        let mut bytes = Vec::new();
        File::open(&path)?.take(17).read_to_end(&mut bytes)?;
        Ok::<_, io::Error>(bytes)
    };
    match read() {
        Ok(bytes) => bytes.try_into().map_err(|_| SnapshotError::Damaged),
        Err(e) if e.kind() == io::ErrorKind::NotFound && create => {
            let mut id = [0; 16];
            getrandom::fill(&mut id).map_err(|e| SnapshotError::Io(e.to_string()))?;
            crate::storage::replace(&path, &id)?;
            Ok(id)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(SnapshotError::WrongPhone),
        Err(e) => Err(e.into()),
    }
}

/// A section as the table shows it: its name, version, kind and length.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Section {
    name: [u8; NAME],
    version: u32,
    kind: u8,
    length: u64,
}

impl Section {
    fn whole(name: &[u8; NAME], version: u32, length: u64) -> Self {
        Self { name: *name, version, kind: WHOLE, length }
    }
}

/// The version of a JSON part, as the table records it, straight from its saved wrapper.
fn part_version(name: &[u8; NAME]) -> u32 {
    match name {
        STORAGE => 1,
        MACHINE => 1,
        INPUT => super::input_part::VERSION,
        SOUND => super::sound_part::VERSION,
        _ => 1,
    }
}

/// What the header, picture and table say about the whole file. Listing answers from this
/// alone: it never opens, decompresses or parses a section, so no big memory is allocated.
struct Envelope {
    at: u64,
    automatic: bool,
    format: u32,
    owner: [u8; 16],
    display: [usize; 2],
    picture: Vec<u8>,
    bytes: u64,
    sections: Vec<Section>,
    /// The whole file, so opening does not read it twice.
    whole: Vec<u8>,
}

impl Envelope {
    /// The one section with this name. Two with one name, or none where one must be, is damage.
    fn one(&self, name: &[u8; NAME]) -> Result<Option<&Section>, SnapshotError> {
        let mut found = None;
        for section in &self.sections {
            if section.name == *name {
                if found.is_some() { return Err(SnapshotError::Damaged); }
                found = Some(section);
            }
        }
        Ok(found)
    }

    /// The packed bytes of one section, after the digest has covered the whole file.
    fn packed(&self, name: &[u8; NAME]) -> Result<&[u8], SnapshotError> {
        let mut at = self.header_table_end();
        for section in &self.sections {
            let end = at + section.length as usize;
            if section.name == *name { return Ok(&self.whole[at..end]); }
            at = end;
        }
        Err(SnapshotError::Damaged)
    }

    fn header_table_end(&self) -> usize {
        HEADER + self.picture.len() + self.sections.len() * ENTRY
    }
}

/// Read the header, the picture and the table of one file, and stop there. `bytes` is the
/// whole file's length, so the table can be checked against it without reading the sections.
/// A listing stops here. Nothing is decompressed yet: the sections keep their limits until
/// one is needed.
fn head(file: &mut File, bytes: u64) -> Result<Envelope, SnapshotError> {
    let mut top = vec![0; HEADER];
    file.read_exact(&mut top)?;
    if &top[..8] != MAGIC { return Err(SnapshotError::Damaged); }
    let u32_at = |i: usize| u32::from_le_bytes(top[i..i+4].try_into().unwrap());
    let u64_at = |i: usize| u64::from_le_bytes(top[i..i+8].try_into().unwrap());
    let (format, at) = (u32_at(8), u64_at(12));
    let display = [u32_at(36) as usize, u32_at(40) as usize];
    let (picture, count) = (u64_at(48) as usize, u32_at(56) as usize);
    if bytes > MAX_FILE || display.iter().any(|&v| v > MAX_SIDE) || picture > MAX_PICTURE
        || picture != display[0] * display[1] * 3 || count as usize > MAX_SECTIONS
        || top[44] > 1 || top[45..48] != [0; 3] || top[60..64] != [0; 4]
        || picture as u64 + count as u64 * ENTRY as u64 + DIGEST as u64 > bytes.saturating_sub(HEADER as u64)
    { return Err(SnapshotError::Damaged); }
    let table_end = HEADER + picture + count as usize * ENTRY;
    let mut picture_bytes = vec![0; picture];
    file.read_exact(&mut picture_bytes)?;
    let mut table = vec![0; count as usize * ENTRY];
    file.read_exact(&mut table)?;
    let mut sections = Vec::with_capacity(count as usize);
    for entry in table.chunks_exact(ENTRY) {
        sections.push(Section {
            name: entry[..NAME].try_into().unwrap(),
            version: u32::from_le_bytes(entry[NAME..NAME+4].try_into().unwrap()),
            kind: entry[NAME+4],
            length: u64::from_le_bytes(entry[NAME+5..NAME+13].try_into().unwrap()),
        });
    }
    // Each within the file, so that their sum cannot overflow.
    if sections.iter().any(|s| s.length > bytes) { return Err(SnapshotError::Damaged); }
    let sum: u64 = sections.iter().map(|s| s.length).sum();
    if table_end as u64 + sum + DIGEST as u64 != bytes { return Err(SnapshotError::Damaged); }
    let (automatic, owner) = (top[44] != 0, top[20..36].try_into().unwrap());
    top.extend_from_slice(&picture_bytes);
    top.extend_from_slice(&table);
    Ok(Envelope { at, automatic, format, owner, display, picture: picture_bytes, bytes, sections, whole: top })
}

/// Read one whole file and check its digest, so it can be opened, resumed or restarted.
fn envelope(storage: &Storage, id: &str) -> Result<Envelope, SnapshotError> {
    let mut file = File::open(path(storage, id)?)?;
    let bytes = file.metadata()?.len();
    let mut envelope = head(&mut file, bytes)?;
    let mut rest = Vec::with_capacity(bytes.saturating_sub(envelope.whole.len() as u64) as usize);
    file.take(MAX_FILE + 1).read_to_end(&mut rest)?;
    if envelope.whole.len() + rest.len() != bytes as usize || rest.len() < DIGEST { return Err(SnapshotError::Damaged); }
    envelope.whole.extend_from_slice(&rest);
    let digest: [u8; DIGEST] = Sha256::digest(&envelope.whole[..envelope.whole.len()-DIGEST]).into();
    if envelope.whole[envelope.whole.len()-DIGEST..] != digest { return Err(SnapshotError::Damaged); }
    Ok(envelope)
}

/// The limits that the model puts on a section, so a small phone never allocates a big lie.
/// The limits come from the model that runs now, never from the file.
fn section_fits(model: &Model, section: &Section) -> bool {
    let rap = match &model.board { crate::model::Board::Rap(board) => Some(board), _ => None };
    match (&section.name, section.kind) {
        (STORAGE, WHOLE) | (MACHINE, WHOLE) | (INPUT, WHOLE) | (SOUND, WHOLE) => section.length <= MAX_TEXT as u64,
        (FLASH, WHOLE) if rap.is_none() => section.length <= pack_limit(model.flash_size() as u64),
        (FLASH, DIFFERED) => rap.is_some_and(|b| section.length <= pack_limit(differed_limit(b.flash_size(), b.erase_block()))),
        (RAM, WHOLE) => section.length <= pack_limit(rap.map_or(model.ram_size() as u64, ram_limit)),
        // from a later Nemu, and never opened
        _ => true,
    }
}

/// zlib's worst case is a small factor over the input, plus its header and trailer.
fn pack_limit(size: u64) -> u64 {
    (size + size / 10 + 64).min(MAX_FILE)
}

fn display_bad(frame: &Frame) -> bool {
    frame.size.iter().any(|&v| v > MAX_SIDE) || frame.size[0] * frame.size[1] * 3 != frame.pixels.len()
        || frame.pixels.len() > MAX_PICTURE
}

/// Pack bytes as every section of this file is packed, in pieces so big inputs stay flat.
fn pack(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
    for piece in bytes.chunks(1 << 16) { packed.write_all(piece)?; }
    packed.finish()
}

/// Unpack one section, checked against its limit before anything is decompressed.
fn unpack(packed: &[u8], limit: u64) -> Result<Vec<u8>, SnapshotError> {
    let mut raw = Vec::new();
    ZlibDecoder::new(packed).take(limit.saturating_add(1)).read_to_end(&mut raw).map_err(|_| SnapshotError::Damaged)?;
    if raw.len() as u64 > limit { return Err(SnapshotError::Damaged); }
    Ok(raw)
}

/// One row of the table for a JSON part, which keeps its own version inside as well.
fn json_section(name: &[u8; NAME], text: &[u8]) -> Result<(Section, Vec<u8>), SnapshotError> {
    let packed = pack(text)?;
    Ok((Section::whole(name, part_version(name), packed.len() as u64), packed))
}

/// One row of the table for a binary section of the model's exact memory size.
fn binary_section(name: &[u8; NAME], bytes: &[u8]) -> Result<(Section, Vec<u8>), SnapshotError> {
    let packed = pack(bytes)?;
    Ok((Section::whole(name, 1, packed.len() as u64), packed))
}

/// The flash as the blocks that differ from the first boot's, after the digest of that one:
/// so a file that belongs to another firmware can be told from a damaged one.
fn diffed_section(flash: &[u8], base: &FlashBase, block: usize) -> Result<(Section, Vec<u8>), SnapshotError> {
    let mut bytes = base.digest.to_vec();
    for (index, (now, first)) in flash.chunks(block).zip(base.bytes.chunks(block)).enumerate() {
        if now != first {
            bytes.extend_from_slice(&(index as u64).to_le_bytes());
            bytes.extend_from_slice(now);
        }
    }
    let packed = pack(&bytes)?;
    Ok((Section { name: *FLASH, version: 1, kind: DIFFERED, length: packed.len() as u64 }, packed))
}

fn apply_differed(packed: &[u8], base: &FlashBase, block: usize) -> Result<Vec<u8>, SnapshotError> {
    let bytes = unpack(packed, differed_limit(base.bytes.len(), block))?;
    let (digest, blocks) = bytes.split_at_checked(DIGEST).ok_or(SnapshotError::Damaged)?;
    if digest != base.digest { return Err(SnapshotError::NeedsFirmware); }
    let mut flash = base.bytes.to_vec();
    for entry in blocks.chunks(8 + block) {
        let (index, now) = entry.split_at_checked(8).ok_or(SnapshotError::Damaged)?;
        let start = usize::try_from(u64::from_le_bytes(index.try_into().unwrap())).ok().and_then(|i| i.checked_mul(block));
        start.and_then(|start| flash.get_mut(start..start.checked_add(block)?))
            .filter(|_| now.len() == block).ok_or(SnapshotError::Damaged)?.copy_from_slice(now);
    }
    Ok(flash)
}

/// Every block has changed.
fn differed_limit(flash: usize, block: usize) -> u64 {
    (DIGEST + flash + flash.div_ceil(block) * 8) as u64
}

/// Every page is in use, each with its place and length.
fn ram_limit(board: &nemu_family_rap::Board) -> u64 {
    (board.ram_size() + board.ram_size() / 64 + 1024) as u64
}

pub(super) fn save(storage: &Storage, shared: &Arc<Shared>, phone: &Machine, snapshot: &Snapshot, frame: &Frame, automatic: bool) -> Result<SnapshotInfo, SnapshotError> {
    let _held = storage.hold();
    let owner = identity(storage, true)?;
    let at = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let at = u64::try_from(at).map_err(|_| SnapshotError::Io("The device clock is out of range.".into()))?;
    let id = if automatic { AUTOMATIC.into() } else {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|e| SnapshotError::Io(e.to_string()))?;
        format!("{at:016x}-{}", random.map(|v| format!("{v:02x}")).concat())
    };
    let data = &snapshot.0.data;
    // The storage description names the phone model, and the bigger memories become their
    // own sections: the flash of a 3310 whole, the flash of a 2700 as the blocks that
    // differ from a first boot, and the RAM as the sparse windows either family uses.
    let (stable, machine, binary): (StableStorage, Vec<u8>, Vec<(Section, Vec<u8>)>) = match (&data.machine, &shared.owner.model().map_err(SnapshotError::Restore)?.board) {
        (crate::machine::MachineSnapshot::Dct3(dct3), crate::model::Board::Dct3(_board)) => {
            let (flash, rest) = phone.machine.saved();
            let stable = StableStorage {
                version: 1,
                model: dct3.core.identity().id.clone(),
                fake_sim: data.sim,
                fake_network: data.network,
                sim: rest.sim, clock: rest.rtc,
            };
            let mut core = dct3.core.clone();
            let ram = core.take_ram();
            let machine = serde_json::to_vec(&Dct3SnapshotPart {
                started: dct3.started(), percent: data.percent, device: data.device, core,
            }).map_err(|_| SnapshotError::Damaged)?;
            let binary = vec![
                binary_section(FLASH, &flash)?,
                binary_section(RAM, &ram)?,
            ];
            (stable, machine, binary)
        }
        (crate::machine::MachineSnapshot::Rap(rap), crate::model::Board::Rap(board)) => {
            let (flash, rest) = phone.machine.saved();
            let stable = StableStorage {
                version: 1,
                model: board.model.clone(),
                fake_sim: data.sim,
                fake_network: data.network,
                sim: rest.sim, clock: rest.rtc,
            };
            let mut core = rap.core.clone();
            let ram = nemu_family_rap::Snapshot::encode_ram(&core.take_ram());
            let machine = serde_json::to_vec(&RapSnapshotPart {
                started: rap.started(), percent: data.percent, device: data.device, core,
            }).map_err(|_| SnapshotError::Damaged)?;
            let base = flash_base(shared, board)?;
            let binary = vec![
                diffed_section(&flash, &base, board.erase_block())?,
                binary_section(RAM, &ram)?,
            ];
            (stable, machine, binary)
        }
        _ => return Err(SnapshotError::WrongModel),
    };
    let parts = [
        json_section(STORAGE, &serde_json::to_vec(&stable).map_err(|_| SnapshotError::Damaged)?)?,
        json_section(MACHINE, &machine)?,
        json_section(INPUT, &serde_json::to_vec(&data.input).map_err(|_| SnapshotError::Damaged)?)?,
        json_section(SOUND, &serde_json::to_vec(&data.mixer).map_err(|_| SnapshotError::Damaged)?)?,
    ];
    let binary = &binary;
    if display_bad(frame) { return Err(SnapshotError::Damaged); }
    let directory = storage.folder().join(DIRECTORY);
    fs::create_dir_all(&directory)?;
    crate::storage::sync_folder(storage.folder())?;
    let target = path(storage, &id)?;
    let part = target.with_extension("part");
    let written = write_file(&part, owner, at, automatic, frame, &parts, &binary)
        .and_then(|bytes| { fs::rename(&part, &target).map_err(SnapshotError::from)?; Ok(bytes) });
    if written.is_err() { let _ = fs::remove_file(&part); }
    let bytes = written?;
    crate::storage::sync_folder(&directory)?;
    Ok(SnapshotInfo { id, at: at / 1_000_000, display: frame.size, picture: frame.pixels.clone(),
        bytes, automatic, unavailable: None, outcome: RestoreOutcome::Resumed })
}

/// The machine section: the whole saved machine part, with its big memories as sections.
#[derive(Serialize, Deserialize)]
struct Dct3SnapshotPart {
    started: bool,
    percent: u32,
    device: crate::device::Shown,
    #[serde(with = "machine_core")]
    core: nemu_family_dct3::Snapshot,
}

nemu_core::snapshot_part!(machine_core, nemu_family_dct3::Snapshot, "MachineCorePart", 1);

/// The machine section of the other family, in the same shape with its own name and core.
#[derive(Serialize, Deserialize)]
struct RapSnapshotPart {
    started: bool,
    percent: u32,
    device: crate::device::Shown,
    #[serde(with = "rap_core")]
    core: nemu_family_rap::Snapshot,
}

nemu_core::snapshot_part!(rap_core, nemu_family_rap::Snapshot, "RapMachineCorePart", 1);

/// The flash as a first boot of this phone's firmware finds it, and its digest.
pub(crate) struct FlashBase { bytes: Arc<[u8]>, digest: [u8; DIGEST] }

/// It is made once for as long as the phone is open.
fn flash_base(shared: &Arc<Shared>, board: &nemu_family_rap::Board) -> Result<Arc<FlashBase>, SnapshotError> {
    let mut held = shared.flash_base.lock().unwrap();
    if let Some(base) = &*held { return Ok(base.clone()); }
    let files = shared.owner.firmware().map_err(SnapshotError::Restore)?;
    let bytes = crate::machine::first_flash(board, &files)
        .map_err(|e| SnapshotError::Restore(format!("The firmware is damaged. {e}")))?;
    let base = Arc::new(FlashBase { digest: Sha256::digest(&bytes).into(), bytes });
    *held = Some(base.clone());
    Ok(base)
}

/// One pass writes the header, picture, table and every section, then the digest over all.
fn write_file(target: &Path, owner: [u8; 16], at: u64, automatic: bool, frame: &Frame,
    parts: &[(Section, Vec<u8>)], binary: &[(Section, Vec<u8>)]) -> Result<u64, SnapshotError> {
    let sections = parts.iter().chain(binary.iter()).map(|(s, _)| s.clone()).collect::<Vec<_>>();
    let mut file = File::create(target)?;
    let mut whole = Sha256::new();
    let mut head = Vec::with_capacity(HEADER);
    head.extend_from_slice(MAGIC);
    head.extend_from_slice(&FORMAT.to_le_bytes());
    head.extend_from_slice(&at.to_le_bytes());
    head.extend_from_slice(&owner);
    for side in frame.size { head.extend_from_slice(&(side as u32).to_le_bytes()); }
    head.extend_from_slice(&[u8::from(automatic), 0, 0, 0]);
    head.extend_from_slice(&(frame.pixels.len() as u64).to_le_bytes());
    head.extend_from_slice(&(sections.len() as u32).to_le_bytes());
    head.extend_from_slice(&[0; 4]);
    head.resize(HEADER, 0);
    whole.update(&head);
    file.write_all(&head)?;
    whole.update(&frame.pixels);
    file.write_all(&frame.pixels)?;
    let mut list = Vec::with_capacity(sections.len() * ENTRY);
    for section in &sections {
        list.extend_from_slice(&section.name);
        list.extend_from_slice(&section.version.to_le_bytes());
        list.push(section.kind);
        list.extend_from_slice(&section.length.to_le_bytes());
        list.extend_from_slice(&[0; 3]);
    }
    whole.update(&list);
    file.write_all(&list)?;
    for (_, bytes) in parts.iter().chain(binary.iter()) {
        whole.update(bytes);
        file.write_all(bytes)?;
    }
    let digest = whole.finalize();
    file.write_all(&digest)?;
    file.sync_all()?;
    Ok(file.metadata()?.len())
}

pub(super) fn load(storage: &Storage, id: &str, shared: &Arc<Shared>, model: &Model) -> Result<Loaded, SnapshotError> {
    let _held = storage.hold();
    let owner = identity(storage, false)?;
    let envelope = envelope(storage, id)?;
    decode(&envelope, owner, shared, model)
}

fn decode(envelope: &Envelope, owner: [u8; 16], shared: &Arc<Shared>, model: &Model) -> Result<Loaded, SnapshotError> {
    if envelope.format > FORMAT { return Err(SnapshotError::NewerFormat); }
    if envelope.format != FORMAT { return Err(SnapshotError::Damaged); }
    // A kind this Nemu does not read comes from a newer Nemu, so the file waits for it.
    // The differ kind belongs to the flash section of the other family only.
    let wrong_kind = |s: &Section| match (&model.board, &s.name, s.kind) {
        (crate::model::Board::Rap(_), FLASH, DIFFERED) => false,
        (_, _, WHOLE) => false,
        _ => true,
    };
    if envelope.sections.iter().any(wrong_kind) { return Err(SnapshotError::NewerFormat); }
    if envelope.owner != owner { return Err(SnapshotError::WrongPhone); }
    for section in &envelope.sections {
        if !section_fits(model, section) { return Err(SnapshotError::Damaged); }
    }
    let storage_section = envelope.one(STORAGE)?.ok_or(SnapshotError::Damaged)?;
    if storage_section.version > 1 { return Err(SnapshotError::NewerFormat); }
    if storage_section.version != 1 { return Err(SnapshotError::Damaged); }
    let storage: StableStorage = serde_json::from_slice(
        &unpack(envelope.packed(STORAGE)?, MAX_TEXT as u64)?).map_err(|_| SnapshotError::Damaged)?;
    let board_model = |b: &crate::model::Board| match b {
        crate::model::Board::Dct3(b) => b.model.clone(),
        crate::model::Board::Rap(b) => b.model.clone(),
    };
    if storage.model != board_model(&model.board) { return Err(SnapshotError::WrongModel); }
    let machine_section = envelope.one(MACHINE)?;
    if machine_section.is_some_and(|s| s.version > part_version(MACHINE)) { return Err(SnapshotError::NewerFormat); }
    let whole_flash = |envelope: &Envelope, model: &Model, base: Option<&FlashBase>, block: usize| -> Result<Vec<u8>, SnapshotError> {
        let section = envelope.one(FLASH)?.ok_or(SnapshotError::Damaged)?;
        match (section.kind, base) {
            (WHOLE, None) => unpack(envelope.packed(FLASH)?, model.flash_size() as u64),
            (DIFFERED, Some(base)) => apply_differed(envelope.packed(FLASH)?, base, block),
            (DIFFERED, None) | (WHOLE, Some(_)) => Err(SnapshotError::Damaged),
            _ => Err(SnapshotError::NewerFormat),
        }
    };
    let (machine, outcome, percent, device) = match (&model.board, machine_section) {
        // A machine section this Nemu can read gives the saved run back whole.
        (crate::model::Board::Dct3(board), Some(section)) if section.version == part_version(MACHINE) => {
            let part: Dct3SnapshotPart = serde_json::from_slice(
                &unpack(envelope.packed(MACHINE)?, MAX_TEXT as u64)?).map_err(|_| SnapshotError::Damaged)?;
            let mut part = part;
            part.core.attach_ram(unpack(envelope.packed(RAM)?, model.ram_size() as u64)?, board)
                .map_err(|_| SnapshotError::Damaged)?;
            let flash = unpack(envelope.packed(FLASH)?, model.flash_size() as u64)?;
            part.core.attach_flash(&flash, board).map_err(|_| SnapshotError::Damaged)?;
            if part.core.identity().flash_size as usize != model.flash_size()
                || part.core.identity().ram_size as usize != model.ram_size()
            { return Err(SnapshotError::WrongModel); }
            (crate::machine::MachineSnapshot::Dct3(crate::machine::Dct3Snapshot::new(part.core, part.started)),
                RestoreOutcome::Resumed, part.percent, part.device)
        }
        (crate::model::Board::Rap(board), Some(section)) if section.version == part_version(MACHINE) => {
            let part: RapSnapshotPart = serde_json::from_slice(
                &unpack(envelope.packed(MACHINE)?, MAX_TEXT as u64)?).map_err(|_| SnapshotError::Damaged)?;
            let mut part = part;
            let ram = nemu_family_rap::Snapshot::decode_ram(&unpack(envelope.packed(RAM)?, ram_limit(board))?)
                .map_err(|_| SnapshotError::Damaged)?;
            let base = flash_base(shared, board)?;
            let flash = whole_flash(envelope, model, Some(&base), board.erase_block())?;
            part.core.install_flash(Arc::from(flash), Vec::new());
            part.core.give_ram(ram);
            if !part.core.fits(board) { return Err(SnapshotError::WrongModel); }
            (crate::machine::MachineSnapshot::Rap(crate::machine::RapSnapshot::new(part.core, part.started)),
                RestoreOutcome::Resumed, part.percent, part.device)
        }
        // An older machine section, or one this Nemu cannot read, keeps only the storage
        // description: the phone restarts from the flash that the binary section holds.
        (board, _) => {
            let flash = match board {
                crate::model::Board::Rap(board) => {
                    let base = flash_base(shared, board)?;
                    whole_flash(envelope, model, Some(&base), board.erase_block())?
                }
                crate::model::Board::Dct3(_) => whole_flash(envelope, model, None, 0)?,
            };
            let mut settings = shared.owner.settings().map_err(SnapshotError::Restore)?;
            settings.fake_sim = storage.fake_sim;
            settings.fake_network = storage.fake_network;
            let saved = Saved { flash, at: SystemTime::now(),
                rest: crate::storage::Rest { rtc: storage.clock, sim: storage.sim.clone() } };
            let candidate = Machine::new(model, Some(saved), || Err("The snapshot has no firmware.".into()), &settings, false, None, None)
                .map_err(SnapshotError::Restore)?;
            (candidate.snapshot().map_err(SnapshotError::Restore)?, RestoreOutcome::Restarted, 100, Shown::NEW)
        }
    };
    let input = match envelope.one(INPUT)? {
        Some(section) if section.version == part_version(INPUT) =>
            serde_json::from_slice(&unpack(envelope.packed(INPUT)?, MAX_TEXT as u64)?).map_err(|_| SnapshotError::Damaged)?,
        _ => Input::default(),
    };
    let mixer = match envelope.one(SOUND)? {
        Some(section) if section.version == part_version(SOUND) =>
            serde_json::from_slice(&unpack(envelope.packed(SOUND)?, MAX_TEXT as u64)?).map_err(|_| SnapshotError::Damaged)?,
        _ => Mixer::new(),
    };
    let data = Data {
        sim: storage.fake_sim, network: storage.fake_network,
        machine,
        input, mixer,
        percent, device,
    };
    Ok(Loaded { snapshot: Snapshot(Arc::new(Checkpoint { owner: Arc::downgrade(shared), data })), outcome })
}

pub(super) fn list(storage: &Storage, _shared: &Arc<Shared>, model: &Model) -> Result<Vec<SnapshotInfo>, SnapshotError> {
    let _held = storage.hold();
    let directory = match fs::read_dir(storage.folder().join(DIRECTORY)) {
        Ok(directory) => directory,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let owner = identity(storage, false);
    let mut list = Vec::new();
    for file in directory {
        let file = file?;
        let name = file.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".snap")) else { continue };
        if path(storage, id).is_err() { continue; }
        // Only the header, the picture and the table are read. Damage inside a section is
        // found at open time; a list never opens one, so a phone with many big captures
        // still lists them without unpacking a single memory.
        let read = |id: &str| File::open(path(storage, id)?).map_err(SnapshotError::from)
            .and_then(|mut file| {
                let bytes = file.metadata().map_err(SnapshotError::from)?.len();
                head(&mut file, bytes)
            });
        match read(id) {
            Ok(envelope) => {
                let mut info = SnapshotInfo { id: id.into(), at: envelope.at / 1_000_000, display: envelope.display,
                    picture: envelope.picture.clone(), bytes: envelope.bytes, automatic: envelope.automatic,
                    unavailable: None, outcome: RestoreOutcome::Resumed };
                match &owner {
                    Ok(owner) if envelope.owner == *owner => {}
                    Ok(_) => info.unavailable = Some(SnapshotError::WrongPhone),
                    Err(error) => info.unavailable = Some(error.clone()),
                }
                if info.unavailable.is_none() {
                    info.unavailable = answer(&envelope, model).unwrap_or_else(Some);
                    if info.unavailable.is_none() {
                        info.outcome = outcome_of(&envelope, model);
                    }
                }
                list.push((envelope.at, info));
            }
            Err(error) => {
                let metadata = file.metadata()?;
                let at = metadata.modified().map(milliseconds).unwrap_or(0);
                list.push((at.saturating_mul(1_000_000), SnapshotInfo { id: id.into(), at, display: [0; 2], picture: Vec::new(),
                    bytes: metadata.len(), automatic: id == AUTOMATIC, unavailable: Some(error), outcome: RestoreOutcome::Resumed }));
            }
        }
    }
    list.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.id.cmp(&a.1.id)));
    Ok(list.into_iter().map(|(_, info)| info).collect())
}

/// What the table says about opening this file, without opening any section.
fn answer(envelope: &Envelope, model: &Model) -> Result<Option<SnapshotError>, SnapshotError> {
    if envelope.format > FORMAT { return Ok(Some(SnapshotError::NewerFormat)); }
    if envelope.format != FORMAT { return Ok(Some(SnapshotError::Damaged)); }
    // A kind this Nemu does not read comes from a newer Nemu, so the file waits for it.
    // The differ kind belongs to the flash section of the other family only.
    let wrong_kind = |s: &Section| match (&model.board, &s.name, s.kind) {
        (crate::model::Board::Rap(_), FLASH, DIFFERED) => false,
        (_, _, WHOLE) => false,
        _ => true,
    };
    if envelope.sections.iter().any(wrong_kind) { return Ok(Some(SnapshotError::NewerFormat)); }
    for section in &envelope.sections {
        if !section_fits(model, section) { return Ok(Some(SnapshotError::Damaged)); }
    }
    let storage = envelope.one(STORAGE)?;
    let Some(storage) = storage else { return Ok(Some(SnapshotError::Damaged)); };
    if storage.version > 1 { return Ok(Some(SnapshotError::NewerFormat)); }
    if storage.version != 1 { return Ok(Some(SnapshotError::Damaged)); }
    if storage.kind != WHOLE { return Ok(Some(SnapshotError::Damaged)); }
    let flash = envelope.one(FLASH)?;
    let ram = envelope.one(RAM)?;
    if flash.is_none() || ram.is_none() { return Ok(Some(SnapshotError::Damaged)); }
    Ok(match envelope.one(MACHINE)? {
        Some(section) if section.version > part_version(MACHINE) => Some(SnapshotError::NewerFormat),
        _ => None,
    })
}

/// Whether opening would resume the saved run or restart from the storage description.
fn outcome_of(envelope: &Envelope, _model: &Model) -> RestoreOutcome {
    match envelope.one(MACHINE) {
        Ok(Some(section)) if section.version == part_version(MACHINE) => RestoreOutcome::Resumed,
        _ => RestoreOutcome::Restarted,
    }
}

pub(super) fn delete(storage: &Storage, id: &str) -> Result<(), SnapshotError> {
    let _held = storage.hold();
    fs::remove_file(path(storage, id)?)?;
    crate::storage::sync_folder(&storage.folder().join(DIRECTORY))?;
    Ok(())
}

pub(super) fn keep_automatic(storage: &Storage, shared: &Arc<Shared>, model: &Model) -> Result<bool, SnapshotError> {
    match load(storage, AUTOMATIC, shared, model) {
        Ok(_) => Ok(true),
        Err(SnapshotError::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    // Released format samples are permanent compatibility evidence. Never regenerate them.
    // The tiny synthetic program contains no firmware and no user's phone data.
    const V2: &[u8] = include_bytes!("../tests/data/snapshots/v2.snap");
    const FIXTURE_ID: &str = "0000000000000001-00000000000000000000000000000000";

    #[test]
    fn a_section_of_a_later_nemu_is_ignored_and_a_broken_file_hides_no_other() {
        use super::super::tests::{initial, open};
        let temp = crate::storage::testing::Temp::new("snapshot-file-extra");
        initial(&temp.0);
        fs::create_dir_all(temp.0.join(DIRECTORY)).unwrap();
        fs::write(temp.0.join(OWNER), &V2[20..36]).unwrap();
        let count = u32::from_le_bytes(V2[56..60].try_into().unwrap());
        let table_end = HEADER + u64::from_le_bytes(V2[48..56].try_into().unwrap()) as usize + count as usize * ENTRY;
        // the same file with one more section, `length` bytes long as the table says
        let with = |name: &[u8; NAME], length: u64| {
            let mut bytes = V2[..table_end].to_vec();
            bytes[56..60].copy_from_slice(&(count + 1).to_le_bytes());
            bytes.extend_from_slice(name);
            bytes.extend_from_slice(&1u32.to_le_bytes());
            bytes.push(WHOLE);
            bytes.extend_from_slice(&length.to_le_bytes());
            bytes.extend_from_slice(&[0; 3]);
            bytes.extend_from_slice(&V2[table_end..V2.len() - DIGEST]);
            bytes.extend_from_slice(b"hello");
            let digest = Sha256::digest(&bytes);
            bytes.extend_from_slice(&digest);
            bytes
        };
        let id = |n: u8| format!("{n:016x}-{:032x}", 0);
        let files = [with(b"later\0\0\0\0\0\0\0", 5), with(b"later\0\0\0\0\0\0\0", u64::MAX), with(STORAGE, 5)];
        for (n, file) in files.iter().enumerate() {
            fs::write(temp.0.join(DIRECTORY).join(format!("{}.snap", id(n as u8))), file).unwrap();
        }
        let (phone, _) = open(&temp.0);
        let listed = phone.snapshots().unwrap();
        let of = |n: u8| listed.iter().find(|s| s.id == id(n)).unwrap().unavailable.clone();
        assert_eq!((of(0), of(1), of(2)), (None, Some(SnapshotError::Damaged), Some(SnapshotError::Damaged)));
        assert_eq!(phone.restore_snapshot_file(&id(0), false), Ok(RestoreOutcome::Resumed));
        phone.close();
    }

    #[test]
    fn released_snapshot_file_opens_and_runs_and_has_an_explicit_storage_fallback() {
        use super::super::tests::{initial, inspect, open};
        let temp = crate::storage::testing::Temp::new("snapshot-file-fixture");
        initial(&temp.0);
        fs::create_dir_all(temp.0.join(DIRECTORY)).unwrap();
        fs::write(temp.0.join(OWNER), &V2[20..36]).unwrap();
        let target = temp.0.join(DIRECTORY).join(format!("{FIXTURE_ID}.snap"));
        fs::write(&target, V2).unwrap();
        let (phone, _) = open(&temp.0);
        assert_eq!(phone.restore_snapshot_file(FIXTURE_ID, false), Ok(RestoreOutcome::Resumed));
        let before = inspect(&phone, |p| p.machine.icount());
        phone.pause(false);
        for _ in 0..1000 {
            if inspect(&phone, |p| p.machine.icount()) != before { break; }
            std::thread::yield_now();
        }
        assert!(inspect(&phone, |p| p.machine.icount()) > before);
        phone.pause(true);
        inspect(&phone, |_| ());
        let storage = phone.storage.lock().unwrap().as_ref().unwrap().clone();
        let original = envelope(&storage, FIXTURE_ID).unwrap();
        // A machine section this Nemu cannot read keeps the storage description and the
        // saved flash: the file opens with an explicit restart, never a false resume.
        let restart = rewrite(&original.whole, &original.sections, MACHINE, 0);
        fs::write(&target, restart).unwrap();
        let listed = phone.snapshots().unwrap().into_iter().find(|s| s.id == FIXTURE_ID).unwrap();
        assert!(listed.unavailable.is_none());
        assert_eq!(listed.outcome, RestoreOutcome::Restarted);
        assert_eq!(phone.restore_snapshot_file(FIXTURE_ID, false), Ok(RestoreOutcome::Restarted));
        assert_eq!(inspect(&phone, |p| p.machine.icount()), 0, "fallback is an explicit new boot, not a false resume");
        let flash: Vec<u8> = unpack(original.packed(FLASH).unwrap(), 1 << 21).unwrap();
        assert_eq!(inspect(&phone, |p| p.machine.saved().0.to_vec()), flash);
        // A machine section from a newer Nemu refuses the file until that Nemu opens it.
        let newer = rewrite(&original.whole, &original.sections, MACHINE, 256);
        fs::write(&target, newer).unwrap();
        assert_eq!(phone.restore_snapshot_file(FIXTURE_ID, false), Err(SnapshotError::NewerFormat));
        let listed = phone.snapshots().unwrap().into_iter().find(|s| s.id == FIXTURE_ID).unwrap();
        assert_eq!(listed.unavailable, Some(SnapshotError::NewerFormat));
        assert_eq!(listed.picture, original.picture);
        phone.close();
    }

    /// The table row of one section with another version, over a fresh digest of the file.
    fn rewrite(whole: &[u8], sections: &[Section], name: &[u8; NAME], version: u32) -> Vec<u8> {
        let picture = u64::from_le_bytes(whole[48..56].try_into().unwrap()) as usize;
        let mut whole = whole[..whole.len()-DIGEST].to_vec();
        for (i, section) in sections.iter().enumerate() {
            if section.name == *name {
                let at = HEADER + picture + i * ENTRY + NAME;
                whole[at..at+4].copy_from_slice(&version.to_le_bytes());
            }
        }
        whole.extend_from_slice(&Sha256::digest(&whole));
        whole
    }

    #[test]
    fn snapshot_part_schema_requires_a_version_and_conversion() {
        let mut tracer = serde_reflection::Tracer::new(serde_reflection::TracerConfig::default().default_u32_value(1));
        // Direct enum traces visit every variant, even those absent from the sample game.
        // registry() rejects missing nested variants rather than silently weakening coverage.
        nemu_family_dct3::snapshot_schema(&mut tracer);
        crate::device::snapshot_schema(&mut tracer);
        tracer.trace_simple_type::<Key>().unwrap();
        tracer.trace_simple_type::<StableStorage>().unwrap();
        tracer.trace_simple_type::<Dct3SnapshotPart>().unwrap();
        tracer.trace_simple_type::<Input>().unwrap();
        tracer.trace_simple_type::<Mixer>().unwrap();
        let schema = serde_json::to_vec_pretty(&tracer.registry().unwrap()).unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/snapshots/v2.schema.json");
        assert_eq!(schema, std::fs::read(path).unwrap(),
            "A saved part changed. Raise that part's version, convert the old representation, and add a new fixture. Never regenerate released fixtures.");
    }

    #[test]
    fn rap_snapshot_part_schema_requires_a_version_and_conversion() {
        let mut tracer = serde_reflection::Tracer::new(serde_reflection::TracerConfig::default().default_u32_value(1));
        nemu_family_rap::snapshot_schema(&mut tracer);
        crate::device::snapshot_schema(&mut tracer);
        tracer.trace_simple_type::<Key>().unwrap();
        tracer.trace_simple_type::<StableStorage>().unwrap();
        tracer.trace_simple_type::<RapSnapshotPart>().unwrap();
        tracer.trace_simple_type::<Input>().unwrap();
        tracer.trace_simple_type::<Mixer>().unwrap();
        let schema = serde_json::to_vec_pretty(&tracer.registry().unwrap()).unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/snapshots/rap.schema.json");
        if !path.exists() {
            // Made only once, then held in the tree byte for byte, like v2.schema.json.
            std::fs::write(&path, &schema).unwrap();
            panic!("rap.schema.json pinned: commit {} bytes", schema.len());
        }
        assert_eq!(schema, std::fs::read(path).unwrap(),
            "A saved part of the 2700 changed. Raise that part's version, convert the old representation, and add a new fixture. Never regenerate released fixtures.");
    }
}
