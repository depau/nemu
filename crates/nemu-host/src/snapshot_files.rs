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
//! - The section kind `1` is the data itself. The kind `2` is defined but not written yet:
//!   only the blocks of the flash that differ from a base capture named by its own SHA-256
//!   digest, for a day when the flash is too big to write whole. It begins with the 32-byte
//!   digest of the base, then alternating block index and the differing block's bytes.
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
const MAX_PICTURE: usize = 256 * 256 * 3;
const MAX_FILE: u64 = 48 << 20;
const MAX_TEXT: usize = 4 << 20;
/// How many sections the table may hold. A file with more is damage, so a lie never gets big.
const MAX_SECTIONS: usize = 32;

/// Section kinds. `1` is the data itself, `2` is flash blocks differing from a base.
const WHOLE: u8 = 1;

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

/// Read the header, the picture, the table and the section data of one file, and check the
/// digest. Nothing is decompressed yet: the sections keep their limits until one is needed.
fn envelope(storage: &Storage, id: &str) -> Result<Envelope, SnapshotError> {
    let file = File::open(path(storage, id)?)?;
    let mut whole = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut whole)?;
    if whole.len() as u64 > MAX_FILE || whole.len() < HEADER + DIGEST { return Err(SnapshotError::Damaged); }
    if &whole[..8] != MAGIC { return Err(SnapshotError::Damaged); }
    let u32_at = |i: usize| u32::from_le_bytes(whole[i..i+4].try_into().unwrap());
    let u64_at = |i: usize| u64::from_le_bytes(whole[i..i+8].try_into().unwrap());
    let (format, at) = (u32_at(8), u64_at(12));
    let display = [u32_at(36) as usize, u32_at(40) as usize];
    let (picture, count) = (u64_at(48) as usize, u32_at(56) as usize);
    if display.iter().any(|&v| v > 256) || picture > MAX_PICTURE
        || picture != display[0] * display[1] * 3 || count as usize > MAX_SECTIONS
        || whole[44] > 1 || whole[45..48] != [0; 3] || whole[60..64] != [0; 4]
    { return Err(SnapshotError::Damaged); }
    let table_end = HEADER + picture + count as usize * ENTRY;
    if whole.len() < table_end + DIGEST { return Err(SnapshotError::Damaged); }
    let mut sections = Vec::with_capacity(count as usize);
    for entry in whole[HEADER + picture..table_end].chunks_exact(ENTRY) {
        sections.push(Section {
            name: entry[..NAME].try_into().unwrap(),
            version: u32::from_le_bytes(entry[NAME..NAME+4].try_into().unwrap()),
            kind: entry[NAME+4],
            length: u64::from_le_bytes(entry[NAME+5..NAME+13].try_into().unwrap()),
        });
    }
    let sum: u64 = sections.iter().map(|s| s.length).sum();
    if table_end as u64 + sum + DIGEST as u64 != whole.len() as u64 { return Err(SnapshotError::Damaged); }
    Ok(Envelope { at, automatic: whole[44] != 0, format, owner: whole[20..36].try_into().unwrap(),
        display, picture: whole[HEADER..HEADER + picture].to_vec(), bytes: whole.len() as u64,
        sections, whole })
}

/// The limits that the model puts on a section, so a small phone never allocates a big lie.
/// The limits come from the model that runs now, never from the file.
fn section_fits(model: &Model, section: &Section) -> bool {
    match (&section.name, section.kind) {
        (STORAGE, WHOLE) | (MACHINE, WHOLE) | (INPUT, WHOLE) | (SOUND, WHOLE) => section.length <= MAX_TEXT as u64,
        (FLASH, WHOLE) => section.length as u64 <= pack_limit(model.flash_size() as u64),
        (RAM, WHOLE) => section.length as u64 <= pack_limit(model.ram_size() as u64),
        _ => false,
    }
}

/// zlib's worst case is a small factor over the input, plus its header and trailer.
fn pack_limit(size: u64) -> u64 {
    (size + size / 10 + 64).min(MAX_FILE)
}

fn display_bad(frame: &Frame) -> bool {
    frame.size.iter().any(|&v| v > 256) || frame.size[0] * frame.size[1] * 3 != frame.pixels.len()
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

pub(super) fn save(storage: &Storage, phone: &Machine, snapshot: &Snapshot, frame: &Frame, automatic: bool) -> Result<SnapshotInfo, SnapshotError> {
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
    let (flash, rest) = phone.machine.saved();
    let stable = StableStorage {
        version: 1,
        model: data.machine.core.identity().id.clone(),
        fake_sim: data.sim,
        fake_network: data.network,
        sim: rest.sim, clock: rest.rtc,
    };
    // The big memories leave the descriptions and become their own binary sections, so the
    // flash is never a JSON list and the RAM is never text. The input and sound parts stay
    // with the machine in the host's Data, and each becomes its own section here.
    let mut core = data.machine.core.clone();
    let ram = core.take_ram();
    let parts = [
        json_section(STORAGE, &serde_json::to_vec(&stable).map_err(|_| SnapshotError::Damaged)?)?,
        json_section(MACHINE, &serde_json::to_vec(&Dct3SnapshotPart {
            started: data.machine.started(), core,
        }).map_err(|_| SnapshotError::Damaged)?)?,
        json_section(INPUT, &serde_json::to_vec(&data.input).map_err(|_| SnapshotError::Damaged)?)?,
        json_section(SOUND, &serde_json::to_vec(&data.mixer).map_err(|_| SnapshotError::Damaged)?)?,
    ];
    let binary = [
        binary_section(FLASH, &flash)?,
        binary_section(RAM, &ram)?,
    ];
    if display_bad(frame) { return Err(SnapshotError::Damaged); }
    let directory = storage.folder().join(DIRECTORY);
    fs::create_dir_all(&directory)?;
    crate::storage::sync_folder(storage.folder())?;
    let target = path(storage, &id)?;
    let part = target.with_extension("part");
    let bytes = write_file(&part, owner, at, automatic, frame, &parts, &binary)?;
    fs::rename(&part, &target)?;
    crate::storage::sync_folder(&directory)?;
    Ok(SnapshotInfo { id, at: at / 1_000_000, display: frame.size, picture: frame.pixels.clone(),
        bytes, automatic, unavailable: None, outcome: RestoreOutcome::Resumed })
}

/// The machine section: the whole saved machine part, with its big memories as sections.
#[derive(Serialize, Deserialize)]
struct Dct3SnapshotPart {
    started: bool,
    #[serde(with = "machine_core")]
    core: nemu_family_dct3::Snapshot,
}

nemu_core::snapshot_part!(machine_core, nemu_family_dct3::Snapshot, "MachineCorePart", 1);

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
    let whole = &envelope.whole;
    if Sha256::digest(&whole[..whole.len()-DIGEST])[..] != whole[whole.len()-DIGEST..] { return Err(SnapshotError::Damaged); }
    if envelope.format > FORMAT { return Err(SnapshotError::NewerFormat); }
    if envelope.format != FORMAT { return Err(SnapshotError::Damaged); }
    if envelope.owner != owner { return Err(SnapshotError::WrongPhone); }
    let Board::Dct3(board) = &model.board else { return Err(SnapshotError::WrongModel); };
    for section in &envelope.sections {
        if !section_fits(model, section) { return Err(SnapshotError::Damaged); }
    }
    let storage_section = envelope.one(STORAGE)?.ok_or(SnapshotError::Damaged)?;
    if storage_section.version > 1 { return Err(SnapshotError::NewerFormat); }
    if storage_section.version != 1 { return Err(SnapshotError::Damaged); }
    let storage: StableStorage = serde_json::from_slice(
        &unpack(envelope.packed(STORAGE)?, MAX_TEXT as u64)?).map_err(|_| SnapshotError::Damaged)?;
    if storage.model != board.model { return Err(SnapshotError::WrongModel); }
    let machine_section = envelope.one(MACHINE)?;
    let (machine, outcome) = match machine_section {
        Some(section) if section.version == part_version(MACHINE) => {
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
            (crate::machine::Dct3Snapshot::new(part.core, part.started), RestoreOutcome::Resumed)
        }
        // An older machine section, or one this Nemu cannot read, keeps only the storage
        // description: the phone restarts from the flash that the binary section holds.
        _ => {
            let mut settings = shared.owner.settings().map_err(SnapshotError::Restore)?;
            settings.fake_sim = storage.fake_sim;
            settings.fake_network = storage.fake_network;
            let saved = Saved { flash: unpack(envelope.packed(FLASH)?, model.flash_size() as u64)?, at: SystemTime::now(),
                rest: crate::storage::Rest { rtc: storage.clock, sim: storage.sim.clone() } };
            let candidate = Machine::new(model, Some(saved), || Err("The snapshot has no firmware.".into()), &settings, false, None, None)
                .map_err(SnapshotError::Restore)?;
            (candidate.snapshot().map_err(SnapshotError::Restore)?, RestoreOutcome::Restarted)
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
        percent: 100,
        device: Shown::NEW,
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
        match envelope(storage, id) {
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
                    info.unavailable = answer(&envelope, model)?;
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
