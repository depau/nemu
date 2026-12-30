//! One atomic file per capture. The envelope and storage part are deliberately independent
//! of device schemas, so metadata stays readable and an old device can fall back to a boot.

use std::{fmt, fs::{self, File}, io::{self, Read, Write}};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use super::*;

pub(crate) const DIRECTORY: &str = "snapshots";
const OWNER: &str = "snapshot-id";
const AUTOMATIC: &str = "automatic";
const MAGIC: &[u8; 8] = b"NEMUSNAP";
const FORMAT: u32 = 1;
const HEADER: usize = 64;
const DIGEST: usize = 32;
const MAX_PICTURE: usize = 256 * 256 * 3;
const MAX_FILE: usize = (16 << 20) + MAX_PICTURE + HEADER + DIGEST;
const MAX_STATE: u64 = 32 << 20;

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
    flash: Vec<u8>,
    sim: Option<Vec<u8>>,
    clock: [u16; 4],
}

#[derive(Serialize)]
struct Disk<'a> {
    storage: &'a StableStorage,
    state: &'a Data,
}

#[derive(Deserialize)]
struct ReadDisk<'a> {
    storage: StableStorage,
    #[serde(borrow)]
    state: &'a serde_json::value::RawValue,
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

fn storage_of(phone: &Machine, snapshot: &Snapshot) -> StableStorage {
    let (flash, rest) = phone.machine.saved();
    StableStorage {
        version: 1,
        model: snapshot.0.data.machine.core.board().model.clone(),
        fake_sim: snapshot.0.data.sim,
        fake_network: snapshot.0.data.network,
        flash: flash.to_vec(), sim: rest.sim, clock: rest.rtc,
    }
}

fn encode(owner: [u8; 16], at: u64, automatic: bool, display: [usize; 2], picture: &[u8], raw: &[u8]) -> Result<Vec<u8>, SnapshotError> {
    if raw.len() as u64 > MAX_STATE || display.iter().any(|&v| v > 256)
        || display[0] * display[1] * 3 != picture.len() || picture.len() > MAX_PICTURE
    { return Err(SnapshotError::Damaged); }
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
    packed.write_all(raw)?;
    let packed = packed.finish()?;
    let mut bytes = Vec::with_capacity(HEADER + picture.len() + packed.len() + DIGEST);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&FORMAT.to_le_bytes());
    bytes.extend_from_slice(&at.to_le_bytes());
    bytes.extend_from_slice(&owner);
    for side in display { bytes.extend_from_slice(&(side as u32).to_le_bytes()); }
    bytes.extend_from_slice(&[u8::from(automatic), 0, 0, 0]);
    bytes.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(picture.len() as u64).to_le_bytes());
    bytes.extend_from_slice(picture);
    bytes.extend_from_slice(&packed);
    let digest = Sha256::digest(&bytes);
    bytes.extend_from_slice(&digest);
    if bytes.len() > MAX_FILE { return Err(SnapshotError::Damaged); }
    Ok(bytes)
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
    let stable = storage_of(phone, snapshot);
    let raw = serde_json::to_vec(&Disk { storage: &stable, state: &snapshot.0.data }).map_err(|_| SnapshotError::Damaged)?;
    let bytes = encode(owner, at, automatic, frame.size, &frame.pixels, &raw)?;
    let directory = storage.folder().join(DIRECTORY);
    fs::create_dir_all(&directory)?;
    crate::storage::sync_folder(storage.folder())?;
    let target = path(storage, &id)?;
    if let Err(e) = crate::storage::replace(&target, &bytes) {
        let _ = fs::remove_file(target.with_extension("part"));
        return Err(e.into());
    }
    Ok(SnapshotInfo { id, at: at / 1_000_000, display: frame.size, picture: frame.pixels.clone(),
        bytes: bytes.len() as u64, automatic, unavailable: None, outcome: RestoreOutcome::Resumed })
}

struct Envelope {
    bytes: Vec<u8>,
    info: SnapshotInfo,
    at: u64,
    picture_end: usize,
    format: u32,
    owner: [u8; 16],
}

fn envelope(storage: &Storage, id: &str) -> Result<Envelope, SnapshotError> {
    let file = File::open(path(storage, id)?)?;
    if file.metadata()?.len() > MAX_FILE as u64 { return Err(SnapshotError::Damaged); }
    let mut bytes = Vec::new();
    file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() < HEADER + DIGEST || bytes.len() > MAX_FILE || &bytes[..8] != MAGIC { return Err(SnapshotError::Damaged); }
    let u32_at = |i| u32::from_le_bytes(bytes[i..i+4].try_into().unwrap());
    let u64_at = |i| u64::from_le_bytes(bytes[i..i+8].try_into().unwrap());
    let (format, at) = (u32_at(8), u64_at(12));
    let display = [u32_at(36) as usize, u32_at(40) as usize];
    let (packed, picture) = (u64_at(48), u64_at(56));
    if display.iter().any(|&v| v > 256) || picture > MAX_PICTURE as u64
        || picture != (display[0] * display[1] * 3) as u64
        || packed > MAX_FILE as u64 || HEADER as u64 + picture + packed + DIGEST as u64 != bytes.len() as u64
        || bytes[44] > 1 || bytes[45..48] != [0; 3]
    { return Err(SnapshotError::Damaged); }
    let picture_end = HEADER + picture as usize;
    let automatic = bytes[44] != 0;
    let info = SnapshotInfo { id: id.into(), at: at / 1_000_000, display,
        picture: bytes[HEADER..picture_end].to_vec(), bytes: bytes.len() as u64, automatic,
        unavailable: None, outcome: RestoreOutcome::Resumed };
    let owner = bytes[20..36].try_into().unwrap();
    Ok(Envelope { bytes, info, at, picture_end, format, owner })
}

fn decode(envelope: &Envelope, owner: [u8; 16], shared: &Arc<Shared>, model: &Model) -> Result<Loaded, SnapshotError> {
    let bytes = &envelope.bytes;
    if Sha256::digest(&bytes[..bytes.len()-DIGEST])[..] != bytes[bytes.len()-DIGEST..] { return Err(SnapshotError::Damaged); }
    if envelope.format > FORMAT { return Err(SnapshotError::NewerFormat); }
    if envelope.format != FORMAT { return Err(SnapshotError::Damaged); }
    if envelope.owner != owner { return Err(SnapshotError::WrongPhone); }
    let Board::Dct3(board) = &model.board else { return Err(SnapshotError::WrongModel); };
    let mut raw = Vec::new();
    let decoder = ZlibDecoder::new(&bytes[envelope.picture_end..bytes.len()-DIGEST]);
    decoder.take(MAX_STATE + 1).read_to_end(&mut raw).map_err(|_| SnapshotError::Damaged)?;
    if raw.len() as u64 > MAX_STATE { return Err(SnapshotError::Damaged); }
    let disk: ReadDisk<'_> = serde_json::from_slice(&raw).map_err(|_| SnapshotError::Damaged)?;
    if disk.storage.version > 1 { return Err(SnapshotError::NewerFormat); }
    if disk.storage.version != 1 { return Err(SnapshotError::Damaged); }
    if disk.storage.model != board.model || disk.storage.flash.len() != model.flash_size() { return Err(SnapshotError::WrongModel); }
    let (data, outcome) = match serde_json::from_str::<Data>(disk.state.get()) {
        Ok(mut data) => {
            if data.machine.core.board() != board { return Err(SnapshotError::WrongModel); }
            data.machine.core.attach_flash(&disk.storage.flash).map_err(|_| SnapshotError::Damaged)?;
            if data.percent == 0 || data.sim != disk.storage.fake_sim || data.network != disk.storage.fake_network { return Err(SnapshotError::Damaged); }
            (data, RestoreOutcome::Resumed)
        }
        Err(e) if e.to_string().starts_with("newer snapshot part:") => return Err(SnapshotError::NewerFormat),
        Err(e) if e.to_string().starts_with("unreadable old snapshot part:") => {
            let mut settings = shared.owner.settings().map_err(SnapshotError::Restore)?;
            settings.fake_sim = disk.storage.fake_sim;
            settings.fake_network = disk.storage.fake_network;
            let saved = Saved { flash: disk.storage.flash, at: SystemTime::now(),
                rest: crate::storage::Rest { rtc: disk.storage.clock, sim: disk.storage.sim } };
            let candidate = Machine::new(model, Some(saved), || Err("The snapshot has no firmware.".into()), &settings, false, None, None)
                .map_err(SnapshotError::Restore)?;
            (Data { sim: settings.fake_sim, network: settings.fake_network, machine: candidate.snapshot().map_err(SnapshotError::Restore)?,
                input: Input::default(), mixer: Mixer::new(), percent: 100,
                device: Shown::NEW }, RestoreOutcome::Restarted)
        }
        Err(_) => return Err(SnapshotError::Damaged),
    };
    Ok(Loaded { snapshot: Snapshot(Arc::new(Checkpoint { owner: Arc::downgrade(shared), data })), outcome })
}

pub(super) fn load(storage: &Storage, id: &str, shared: &Arc<Shared>, model: &Model) -> Result<Loaded, SnapshotError> {
    let _held = storage.hold();
    let envelope = envelope(storage, id)?;
    decode(&envelope, identity(storage, false)?, shared, model)
}

pub(super) fn list(storage: &Storage, shared: &Arc<Shared>, model: &Model) -> Result<Vec<SnapshotInfo>, SnapshotError> {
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
        match envelope(storage, id) {
            Ok(mut envelope) => {
                match owner.clone().and_then(|owner| decode(&envelope, owner, shared, model)) {
                    Ok(loaded) => envelope.info.outcome = loaded.outcome,
                    Err(error) => envelope.info.unavailable = Some(error),
                }
                list.push((envelope.at, envelope.info));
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

pub(super) fn delete(storage: &Storage, id: &str) -> Result<(), SnapshotError> {
    let _held = storage.hold();
    fs::remove_file(path(storage, id)?)?;
    crate::storage::sync_folder(&storage.folder().join(DIRECTORY))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Released format samples are permanent compatibility evidence. Never regenerate them.
    // The tiny synthetic b . program contains no firmware and no user's phone data.
    const V1: &[u8] = include_bytes!("../tests/data/snapshots/v1.snap");
    const FIXTURE_ID: &str = "0000000000000001-00000000000000000000000000000000";

    #[test]
    fn released_snapshot_file_opens_and_runs_and_has_an_explicit_storage_fallback() {
        use super::super::tests::{initial, inspect, open};
        let temp = crate::storage::testing::Temp::new("snapshot-file-fixture");
        initial(&temp.0);
        fs::create_dir_all(temp.0.join(DIRECTORY)).unwrap();
        fs::write(temp.0.join(OWNER), &V1[20..36]).unwrap();
        let target = temp.0.join(DIRECTORY).join(format!("{FIXTURE_ID}.snap"));
        fs::write(&target, V1).unwrap();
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
        let mut raw = String::new();
        ZlibDecoder::new(&original.bytes[original.picture_end..original.bytes.len()-DIGEST]).read_to_string(&mut raw).unwrap();
        assert!(raw.contains(r#""cpu":{"version":1,"#));
        let old = raw.replacen(r#""cpu":{"version":1,"#, r#""cpu":{"version":0,"#, 1);
        let bytes = encode(original.owner, original.at, false, original.info.display, &original.info.picture, old.as_bytes()).unwrap();
        fs::write(&target, bytes).unwrap();
        let listed = phone.snapshots().unwrap().into_iter().find(|s| s.id == FIXTURE_ID).unwrap();
        assert!(listed.unavailable.is_none());
        assert_eq!(listed.outcome, RestoreOutcome::Restarted);
        assert_eq!(phone.restore_snapshot_file(FIXTURE_ID, false), Ok(RestoreOutcome::Restarted));
        assert_eq!(inspect(&phone, |p| p.machine.icount()), 0, "fallback is an explicit new boot, not a false resume");
        assert!(fs::read(temp.0.join("state/nor.bin")).unwrap() == image_from_fixture(&raw));
        let before = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
        for (raw, error) in [
            (raw.replacen(r#""cpu":{"version":1,"#, r#""cpu":{"version":2,"#, 1), SnapshotError::NewerFormat),
            ("not a snapshot".into(), SnapshotError::Damaged),
        ] {
            fs::write(&target, encode(original.owner, original.at, false, original.info.display, &original.info.picture, raw.as_bytes()).unwrap()).unwrap();
            assert_eq!(phone.restore_snapshot_file(FIXTURE_ID, false), Err(error));
            assert_eq!(inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap()), before);
        }
        let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
        for _ in 0..MAX_STATE / 4096 + 1 { packed.write_all(&[0; 4096]).unwrap(); }
        let packed = packed.finish().unwrap();
        let mut bomb = original.bytes[..original.picture_end].to_vec();
        bomb[48..56].copy_from_slice(&(packed.len() as u64).to_le_bytes());
        bomb.extend_from_slice(&packed);
        let digest = Sha256::digest(&bomb);
        bomb.extend_from_slice(&digest);
        fs::write(&target, bomb).unwrap();
        assert_eq!(phone.restore_snapshot_file(FIXTURE_ID, false), Err(SnapshotError::Damaged));
        assert_eq!(inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap()), before);
        phone.close();
    }

    fn image_from_fixture(raw: &str) -> Vec<u8> {
        serde_json::from_str::<ReadDisk<'_>>(raw).unwrap().storage.flash
    }

    #[test]
    fn snapshot_part_schema_requires_a_version_and_conversion() {
        let mut tracer = serde_reflection::Tracer::new(serde_reflection::TracerConfig::default().default_u32_value(1));
        // Direct enum traces visit every variant, even those absent from the sample game.
        // registry() rejects missing nested variants rather than silently weakening coverage.
        nemu_family_dct3::snapshot_schema(&mut tracer);
        crate::device::snapshot_schema(&mut tracer);
        tracer.trace_simple_type::<Key>().unwrap();
        tracer.trace_simple_type::<Data>().unwrap();
        tracer.trace_simple_type::<StableStorage>().unwrap();
        let schema = serde_json::to_vec_pretty(&tracer.registry().unwrap()).unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/snapshots/v1.schema.json");
        assert_eq!(schema, std::fs::read(path).unwrap(),
            "A saved part changed. Raise that part's version, convert the old representation, and add a new fixture. Never regenerate released fixtures.");
    }
}

pub(super) fn keep_automatic(storage: &Storage, shared: &Arc<Shared>, model: &Model) -> Result<bool, SnapshotError> {
    match load(storage, AUTOMATIC, shared, model) {
        Ok(_) => Ok(true),
        Err(SnapshotError::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}
