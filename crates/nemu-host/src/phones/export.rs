//! A phone in one file, to keep or to take to another device. It is a ZIP file, which other
//! programs open as well, with the ending `.nemu`:
//!
//! | Entry | Content |
//! |---|---|
//! | `phone.json` | format, model, name, settings; which firmware is in the flash |
//! | `flash.bin` | the flash |
//! | `model.kdl` | the hardware, if the phone has a model file of the user's own |
//! | `clock.bin` | the four registers of the clock, at the time `saved` in `phone.json` |
//! | `sim.bin` | what the phone wrote to Nemu's SIM card, if it has one |
//! | `learned.bin` | what the JIT learned about the program, if there is any. Only hints |
//! | `card/00000` … | the memory card in pieces of 1 MB, without those that are all zeros |
//!
//! An import believes nothing in it: it knows how large each entry can be, and takes only those
//! with these names.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use std::convert::From;

use super::*;
use crate::catalog::{self, AddedModel};
use crate::model::Model;

/// Of the file. A later one says that this Nemu cannot read it.
const FORMAT: u64 = 1;
const PIECE: usize = 1 << 20;
/// Of a memory card that a phone takes.
const LARGEST_CARD: u64 = 32 << 30;
const LARGEST_JSON: u64 = 64 << 10;
const LARGEST_SIM: u64 = 64 << 10;
/// Longer texts in `phone.json` are not from Nemu.
const LONGEST: usize = 200;

const JSON: &str = "phone.json";
const FLASH: &str = "flash.bin";
const CLOCK: &str = "clock.bin";
const MODEL: &str = "model.kdl";
/// Of a model file; a profile must be shorter.
const LARGEST_MODEL: u64 = 1 << 20;
const LEARNED: &str = "learned.bin";
const SIM: &str = storage::SIM;

fn piece_name(n: u32) -> String {
    format!("card/{n:05}")
}

/// How far an export or import is, for another thread, which can also stop it.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancelled: AtomicBool,
}

impl Progress {
    pub(super) fn more(&self, bytes: usize) -> Result<(), Stopped> {
        self.done.fetch_add(bytes as u64, Ordering::Relaxed);
        if self.cancelled.load(Ordering::Relaxed) { Err(Stopped::Cancelled) } else { Ok(()) }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    Cancelled,
    /// A whole sentence for the user.
    Failed(String),
}

impl From<io::Error> for Stopped {
    fn from(e: io::Error) -> Self {
        sentence(&reason(&e))
    }
}

impl From<zip::result::ZipError> for Stopped {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(e) => e.into(),
            _ => stop("The file is damaged."),
        }
    }
}

/// For the texts that fit behind "The reason: ".
impl From<String> for Stopped {
    fn from(reason: String) -> Self {
        sentence(&reason)
    }
}

pub(crate) fn stop(sentence: impl Into<String>) -> Stopped {
    Stopped::Failed(sentence.into())
}

fn sentence(reason: &str) -> Stopped {
    let mut letters = reason.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    stop(format!("{first}{}.", letters.as_str().trim_end_matches('.')))
}

/// The pieces of a file that have something in them, as far as the system knows. Holes are not even
/// read.
pub(super) fn pieces(file: &mut File, size: u64) -> io::Result<Vec<u32>> {
    let last = size.div_ceil(PIECE as u64) as u32;
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    {
        use rustix::fs::{seek, SeekFrom};
        let (mut found, mut at) = (Vec::new(), 0);
        while at < size {
            let start = match seek(&*file, SeekFrom::Data(at)) {
                Ok(start) => start,
                Err(rustix::io::Errno::NXIO) => return Ok(found),
                Err(_) => return Ok((0..last).collect()), // this file system does not tell
            };
            let end = seek(&*file, SeekFrom::Hole(start))?;
            let first = ((start / PIECE as u64) as u32).max(found.last().map_or(0, |n| n + 1));
            found.extend(first..end.min(size).div_ceil(PIECE as u64) as u32);
            at = end;
        }
        Ok(found)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    {
        let _ = file;
        Ok((0..last).collect())
    }
}

/// How much more fits there. `None` if this system does not say it.
pub(super) fn room(folder: &Path) -> Option<u64> {
    #[cfg(unix)]
    return rustix::fs::statvfs(folder).ok().map(|s| s.f_bavail * s.f_frsize);
    #[cfg(target_family = "wasm")]
    {
        let _ = folder;
        None
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut bytes = 0;
        // SAFETY: the name ends with 0, and the others may be null
        let known = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(name.as_ptr(), &mut bytes, std::ptr::null_mut(), std::ptr::null_mut())
        };
        (known != 0).then_some(bytes)
    }
}

/// The new file. It goes when it is not finished.
pub(super) struct Part {
    pub(super) part: PathBuf,
    pub(super) to: PathBuf,
}

impl Part {
    /// Only the user can read it: it holds his messages.
    pub(super) fn new(to: &Path) -> io::Result<(Self, File)> {
        let name = to.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
        let part = to.with_file_name(format!(".{name}.{}.part", crate::system::process()));
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&part)?;
        Ok((Part { part, to: to.into() }, file))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.part); // not there after it was renamed
    }
}

/// What a file says about its phone, checked.
struct Contents {
    zip: ZipArchive<BufReader<File>>,
    json: Description,
    model: Arc<Model>,
    /// The user's model file that the phone has: its name and its text.
    hardware: Option<(String, String)>,
    /// The size of the memory card, and the pieces that are not all zeros.
    card: Option<(u64, Vec<u32>)>,
}

/// Why a file cannot be imported, and the name of the model if this Nemu does not have it.
struct Refused(Stopped, String);

impl<T: Into<Stopped>> From<T> for Refused {
    fn from(why: T) -> Self {
        Refused(why.into(), String::new())
    }
}

impl Contents {
    fn open(from: &Path) -> Result<Self, Refused> {
        const FOREIGN: &str = "This is not a phone that Nemu has exported.";
        let file = File::open(from).map_err(|e| stop(format!("The file cannot be opened: {}.", reason(&e))))?;
        let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| match e {
            zip::result::ZipError::Io(e) if e.kind() != io::ErrorKind::UnexpectedEof => e.into(),
            _ => stop(FOREIGN),
        })?;
        let mut text = Vec::new();
        let entry = zip.by_name(JSON).map_err(|_| stop(FOREIGN))?;
        entry.take(LARGEST_JSON + 1).read_to_end(&mut text).map_err(|_| stop("The file is damaged."))?;
        let json: Option<Description> = serde_json::from_slice(&text).ok();
        let json = json.filter(|j| j.contains_key("nemu") && text.len() as u64 <= LARGEST_JSON).ok_or(stop(FOREIGN))?;
        match json.get("nemu").and_then(Value::as_u64) {
            Some(FORMAT) => {}
            Some(later) if later > FORMAT => return Err(stop("A newer Nemu made this file. Update Nemu to import it.").into()),
            _ => return Err(stop(FOREIGN).into()),
        }
        let code = short(&json, "model");
        let name = short(&json, "hardware");
        let (model, hardware) = if name.is_empty() {
            let model = known(&code).map_err(|_| {
                let name = Some(short(&json, "modelName")).filter(|n| !n.is_empty()).unwrap_or(code.clone());
                Refused(stop(format!("This Nemu does not know the model {name}.")), name)
            })?;
            (model, None)
        } else {
            let mut source = String::new();
            let entry = zip.by_name(MODEL).map_err(|_| stop("The file is damaged."))?;
            entry.take(LARGEST_MODEL).read_to_string(&mut source).map_err(|_| stop("The file is damaged."))?;
            let model = catalog::check_name(&name).and_then(|_| catalog::load(&source));
            let model = model.map_err(|m| stop(format!("Its model file {name} cannot be used: {m}.")))?;
            if model.model != code {
                return Err(stop("The file is damaged.").into());
            }
            (model, Some((name, source)))
        };
        let damaged = || stop("The file is damaged.");
        let size = |name: &str, zip: &mut ZipArchive<_>| zip.by_name(name).map(|e| e.size()).ok();
        if size(FLASH, &mut zip) != Some(model.flash_size() as u64) || size(CLOCK, &mut zip) != Some(8) {
            return Err(damaged().into());
        }
        let mut card = None;
        if let Some(bytes) = json.get("cardSize").and_then(Value::as_u64) {
            if !model.card_slot() || bytes == 0 || bytes > LARGEST_CARD || bytes % 512 != 0 {
                return Err(damaged().into());
            }
            let all = 0..bytes.div_ceil(PIECE as u64) as u32;
            card = Some((bytes, all.filter(|&n| zip.index_for_name(&piece_name(n)).is_some()).collect()));
        }
        Ok(Self { zip, json, model, hardware, card })
    }

    /// An entry of exactly this size, whatever its head says.
    fn read(&mut self, name: &str, size: usize, progress: &Progress) -> Result<Vec<u8>, Stopped> {
        let mut entry = self.zip.by_name(name)?;
        let mut data = vec![0; size];
        for part in data.chunks_mut(PIECE) {
            entry.read_exact(part).map_err(|_| stop("The file is damaged."))?;
            progress.more(part.len())?;
        }
        // the end, where the checksum is compared
        match entry.read(&mut [0]) {
            Ok(0) => Ok(data),
            _ => Err(stop("The file is damaged.")),
        }
    }

    fn piece_size(card: u64, n: u32) -> usize {
        (card - u64::from(n) * PIECE as u64).min(PIECE as u64) as usize
    }

    /// What the phone will take here, in bytes.
    fn size(&self) -> u64 {
        let card = self.card.iter().flat_map(|(size, pieces)| pieces.iter().map(|&n| Self::piece_size(*size, n) as u64));
        self.model.flash_size() as u64 + card.sum::<u64>()
    }
}

/// A text from `phone.json` that can be shown and kept.
fn short(json: &Description, key: &str) -> String {
    text(json, key).chars().filter(|c| !c.is_control()).take(LONGEST).collect()
}

/// The settings in `phone.json`, by the names in [`Phones::list`].
const KEPT: [&str; 10] =
    ["skin", "fakeSim", "fakeNetwork", "imei", "bluetooth", "serial", "longSerial", "firmware", "languages", "number"];

impl Phones {
    /// Write a phone to a file, with its memory card if there is one and `with_card`. The file is
    /// there only when it is complete, and replaces another one then.
    ///
    /// A phone that is on is saved first. It goes on, but with a card it stands still while that
    /// is read, so that both belong together.
    pub fn export(&self, id: &str, to: &Path, with_card: bool, progress: &Progress) -> Result<(), Stopped> {
        let dir = self.folder.dir(id)?;
        let mut card = None;
        if with_card {
            let file = card_file(&dir);
            if file.exists() {
                card = Some(File::open(file)?);
            }
        }
        match self.phone(self.handle(id)) {
            Some(phone) => {
                let held = match &card {
                    Some(_) => Some(phone.hold()?),
                    None => phone.save_state().map(|()| None)?,
                };
                phone.hold_storage(|| self.write_file(&dir, to, card, held, progress))
            }
            None => {
                let _lock = lock(&dir)?;
                self.write_file(&dir, to, card, (), progress)
            }
        }
    }

    /// `held` is dropped when the card is read.
    fn write_file<T>(&self, dir: &Path, to: &Path, card: Option<File>, held: T, progress: &Progress) -> Result<(), Stopped> {
        self.folder.prepare(dir)?;
        let d = read(dir).ok_or(stop("The description of the phone is damaged."))?;
        let model = self.folder.model(&d)?;
        let hardware = self.folder.catalog().find(&model.model, text(&d, "hardware"));
        let saved = saved_dir(dir).ok_or(stop("The phone was never on, so there is nothing to export."))?;
        let mut flash = File::open(saved.join("nor.bin"))?;
        let clock = fs::read(saved.join("rtc.bin"))?;
        let at = milliseconds(fs::metadata(saved.join("rtc.bin"))?.modified()?);
        let mut card = match card {
            Some(mut file) => {
                let size = file.metadata()?.len();
                Some((pieces(&mut file, size)?, size, file))
            }
            None => None,
        };
        let total = model.flash_size() + card.as_ref().map_or(0, |c| c.0.len() * PIECE);
        progress.total.store(total as u64, Ordering::Relaxed);

        let mut json = json!({
            "nemu": FORMAT, "model": model.model, "modelName": model.name, "name": text(&d, "name"),
            "exported": now(), "saved": at, "content": text(&d, "content"), "simUsed": flag(&d, "sim_used"),
            "cardSize": card.as_ref().map(|c| c.1), "cardInside": self::super::card(dir, &d).0,
            "hardware": text(&d, "hardware"),
        });
        for key in KEPT {
            let ours = FIELDS.iter().find(|f| f.0 == key).map_or(key, |f| f.1);
            json[key] = d.get(ours).cloned().unwrap_or(Value::Null);
        }
        json["fakeNetwork"] = network(&d).into();

        let (part, file) = Part::new(to)?;
        let mut zip = ZipWriter::new(BufWriter::new(file));
        let packed = SimpleFileOptions::default().unix_permissions(0o600).compression_method(CompressionMethod::Deflated);
        zip.start_file(JSON, packed)?;
        zip.write_all(&serde_json::to_vec_pretty(&json).expect("it has only texts as keys"))?;
        if let Some(file) = hardware {
            zip.start_file(MODEL, packed)?;
            zip.write_all(file.source.as_bytes())?;
        }
        zip.start_file(CLOCK, packed)?;
        zip.write_all(&clock)?;
        if let Ok(sim) = fs::read(saved.join(SIM)) {
            zip.start_file(SIM, packed)?;
            zip.write_all(&sim)?;
        }
        if let Some(learned) = storage::learned(dir) {
            zip.start_file(LEARNED, packed)?;
            zip.write_all(&learned)?;
        }
        let mut buffer = vec![0; PIECE];
        if let Some((pieces, size, file)) = &mut card {
            for &n in &*pieces {
                let data = &mut buffer[..Contents::piece_size(*size, n)];
                file.seek(SeekFrom::Start(u64::from(n) * PIECE as u64))?;
                file.read_exact(data)?;
                let empty = data.iter().filter(|&&b| b == 0).count();
                if empty < data.len() {
                    // The phone waits. Pictures and music would not get smaller.
                    let quick = if empty > data.len() / 2 { packed.compression_level(Some(1)) } else { packed.compression_method(CompressionMethod::Stored) };
                    zip.start_file(piece_name(n), quick)?;
                    zip.write_all(data)?;
                }
                progress.more(PIECE)?;
            }
        }
        drop(held);
        zip.start_file(FLASH, packed)?;
        for _ in 0..model.flash_size() / PIECE {
            flash.read_exact(&mut buffer)?;
            zip.write_all(&buffer)?;
            progress.more(PIECE)?;
        }
        zip.finish()?.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()?;
        fs::rename(&part.part, &part.to)?;
        Ok(())
    }

    /// What is in a file, before it is imported, by the names of `Native.kt`.
    pub fn look_into(&self, from: &Path) -> Value {
        match Contents::open(from) {
            Err(Refused(why, model)) => {
                let why = if let Stopped::Failed(why) = why { why } else { String::new() };
                json!({"problem": why, "needsModel": model})
            }
            Ok(contents) => {
                let json = &contents.json;
                let theirs = settings(&description(json));
                let hardware = contents.hardware.as_ref();
                let name = hardware.map_or("", |h| &h.0);
                let ours = self.folder.catalog().same_name(&contents.model.model, name);
                let other = ours.filter(|ours| Some(&ours.source) != hardware.map(|h| &h.1));
                let same: Vec<_> = self.folder.dirs().into_iter().filter(|(_, dir)| is_phone(dir)).filter_map(|(id, dir)| {
                    let d = read(&dir)?;
                    let ours = settings(&d).identity;
                    let imei = ours.imei.is_some() && ours.imei == theirs.identity.imei;
                    let bluetooth = ours.bluetooth.is_some() && ours.bluetooth == theirs.identity.bluetooth;
                    (imei || bluetooth).then(|| json!({"id": id, "name": text(&d, "name")}))
                }).collect();
                json!({
                    "name": short(json, "name"), "model": contents.model.model, "modelName": contents.model.name,
                    "firmware": short(json, "firmware"), "exported": number(json, "exported"), "size": contents.size(),
                    "card": contents.card.as_ref().map_or(0, |c| c.0), "same": same,
                    "hardware": name, "otherHardware": other.is_some(),
                    "hardwarePhones": other.map_or(Vec::new(), |f| self.folder.users(&contents.model.model, &f.name)),
                    "problem": "", "needsModel": "",
                })
            }
        }
    }

    /// Make a phone from a file. It is in the list only when it is complete. With `new_ones`, it
    /// gets identifiers of its own.
    ///
    /// The phone `replaces` is deleted after that. If the file has no memory card, the new phone
    /// gets that one's. Its model file goes to the others; one of the same name with another text is
    /// replaced only with `replace_hardware`.
    pub fn import(&self, from: &Path, name: &str, new_ones: bool, replaces: Option<&str>, replace_hardware: bool, progress: &Progress) -> Result<String, Stopped> {
        let mut contents = Contents::open(from).map_err(|r| r.0)?;
        let old = replaces.map(|id| self.replaceable(id)).transpose()?;
        let size = contents.size();
        progress.total.store(size, Ordering::Relaxed);
        if room(&self.folder.data).is_some_and(|room| room < size + PIECE as u64) {
            return Err(stop(format!("There is not enough space on this device: the phone needs {} MB.", size.div_ceil(1_000_000))));
        }
        let id = random_id()?;
        let dir = self.folder.root().join(&id);
        // While it has this, it is no phone.
        fs::create_dir_all(dir.join(COPY))?;
        let made = self.unpack(&mut contents, &dir, name, new_ones, old.as_deref(), replace_hardware, progress);
        if let Err(e) = made {
            let _ = fs::remove_dir_all(&dir);
            return Err(e);
        }
        if let (Some(id), Some(old)) = (replaces, old) {
            // Whatever happens in between, both phones are there and the card is with one of them.
            if own_card(&old).exists() && !own_card(&dir).exists() {
                fs::rename(own_card(&old), own_card(&dir))?;
            }
            self.delete(id)?;
        }
        // It keeps its number if no other phone here has it.
        self.folder.edit(&id, |d| self.folder.set_number(&id, d))?;
        Ok(id)
    }

    /// The folder of a phone that can be replaced now.
    fn replaceable(&self, id: &str) -> Result<PathBuf, Stopped> {
        let dir = self.folder.dir(id)?;
        match self.phone(self.handle(id)) {
            Some(phone) if phone.with_status(|s| s.state.on()) => Err(stop("The phone that is here is on. Turn it off first.")),
            Some(_) => Ok(dir),
            None => lock(&dir).map(|_| dir.clone()).map_err(Into::into),
        }
    }

    fn unpack(&self, contents: &mut Contents, dir: &Path, name: &str, new_ones: bool, old: Option<&Path>, replace_hardware: bool, progress: &Progress) -> Result<(), Stopped> {
        let storage = Storage::open(dir)?;
        let mut d = description(&contents.json);
        d.insert("name".into(), name.into());
        d.insert("used".into(), now().into());
        if new_ones {
            let new = Settings { identity: new_identity()?, ..settings(&d) };
            set_identity(&mut d, &new);
        }
        let clock = contents.read(CLOCK, 8, &Progress::default())?;
        let clock = std::array::from_fn(|i| u16::from_le_bytes([clock[2 * i], clock[2 * i + 1]]));
        // Not in the future, whatever the file says.
        let saved = SystemTime::UNIX_EPOCH + Duration::from_millis(number(&contents.json, "saved").min(now()));
        let flash = contents.read(FLASH, contents.model.flash_size(), progress)?;
        let mut optional = |name, largest| {
            let size = contents.zip.by_name(name).map(|e| e.size()).ok().filter(|&size| size <= largest);
            size.map(|size| contents.read(name, size as usize, &Progress::default())).transpose()
        };
        let (sim, learned) = (optional(SIM, LARGEST_SIM)?, optional(LEARNED, storage::LARGEST_LEARNED)?);
        storage.save(&flash, &storage::Rest { rtc: clock, sim }, saved, &learned.unwrap_or_default())?;
        drop(flash);
        if let Some((size, pieces)) = contents.card.take() {
            let mut card = File::create_new(own_card(dir))?;
            card.set_len(size)?;
            for n in pieces {
                let data = contents.read(&piece_name(n), Contents::piece_size(size, n), progress)?;
                card.seek(SeekFrom::Start(u64::from(n) * PIECE as u64))?;
                card.write_all(&data)?;
            }
            card.sync_all()?;
        } else if let Some(old) = old {
            let before = read(old).unwrap_or_default();
            for key in ["card", "card_file"] {
                d.insert(key.into(), before.get(key).cloned().unwrap_or(Value::Null));
            }
            d.retain(|_, value| !value.is_null());
        }
        if let Some((name, source)) = &contents.hardware {
            let _lock = self.folder.lock()?;
            match self.folder.catalog().add_text(name, source, replace_hardware)? {
                AddedModel::Added { name, .. } => d.insert("hardware".into(), name.into()),
                AddedModel::Exists { name, .. } => return Err(stop(format!("There is another model file {name}."))),
                AddedModel::Wrong(mistake) => return Err(stop(format!("Its model file cannot be used: {mistake}."))),
            };
        }
        write(dir, &d)?;
        self.folder.recognise(dir)?;
        storage::sync_folder(dir)?;
        fs::remove_dir(dir.join(COPY))?;
        Ok(())
    }
}

/// The card of a phone, its own or the one that the user has chosen.
fn card_file(dir: &Path) -> PathBuf {
    card(dir, &read(dir).unwrap_or_default()).1.unwrap_or_else(|| own_card(dir))
}

/// A description as this Nemu writes it, from `phone.json`.
fn description(json: &Description) -> Description {
    let mut d = Description::new();
    for key in ["packed", "failed", "moving"] {
        d.insert(key.into(), false.into());
    }
    d.insert("started".into(), 0.into());
    d.insert("model".into(), short(json, "model").into());
    d.insert("content".into(), short(json, "content").into());
    d.insert("sim_used".into(), flag(json, "simUsed").into());
    d.insert("card".into(), (flag(json, "cardInside") && json.get("cardSize").is_some_and(Value::is_u64)).into());
    for key in KEPT {
        let ours = FIELDS.iter().find(|f| f.0 == key).map_or(key, |f| f.1);
        let value = match json.get(key) {
            Some(Value::Bool(on)) => (*on).into(),
            _ => short(json, key).into(),
        };
        d.insert(ours.into(), value);
    }
    if !text(json, "skin").bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) || text(json, "skin").is_empty() {
        d.insert("skin".into(), BUILT_IN.into());
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{open_card, testing::{fake, Temp}};

    fn phones(temp: &Temp) -> Phones {
        Phones::new(&temp.0.join("data"), Some(&temp.0.join("data/cache")), None, Legacy::default()).unwrap()
    }

    fn dir(temp: &Temp, id: &str) -> PathBuf {
        temp.0.join("data/phones").join(id)
    }

    /// A phone with contents and a card that has something in two places.
    fn phone(phones: &Phones, temp: &Temp) -> String {
        let id = phones.add("RM-561", None, None, "Snake phone", BUILT_IN).unwrap();
        fake(&dir(temp, &id).join("state"), 7);
        let mut card = open_card(&own_card(&dir(temp, &id))).unwrap();
        card.seek(SeekFrom::Start(500 << 20)).unwrap();
        card.write_all(b"a photo").unwrap();
        id
    }

    fn failed_with(result: Result<impl Sized, Stopped>, words: &str) {
        match result.map(drop) {
            Err(Stopped::Failed(why)) => assert!(why.contains(words) && why.ends_with('.'), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    /// Write a ZIP with these entries, for what Nemu does not write itself.
    fn write_zip(to: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(to).unwrap());
        for (name, data) in entries {
            zip.start_file(*name, SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn a_phone_comes_back_as_it_was() {
        let temp = Temp::new("export");
        let phones = phones(&temp);
        let id = phone(&phones, &temp);
        fs::write(dir(&temp, &id).join("state/sim.bin"), b"card contents").unwrap();
        fs::write(dir(&temp, &id).join(LEARNED), "a hint").unwrap();
        fs::create_dir_all(dir(&temp, &id).join("snapshots")).unwrap();
        fs::write(dir(&temp, &id).join("snapshots/manual.snap"), "a saved game").unwrap();
        fs::write(dir(&temp, &id).join("snapshot-id"), [7; 16]).unwrap();
        let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options().write(true).open(dir(&temp, &id).join("state/rtc.bin")).unwrap().set_modified(then).unwrap();
        let (to, progress) = (temp.0.join("Snake phone.nemu"), Progress::default());
        fs::write(&to, "an older one").unwrap();
        phones.export(&id, &to, true, &progress).unwrap();
        assert_eq!(progress.done.into_inner(), progress.total.into_inner());
        let size = fs::metadata(&to).unwrap().len();
        assert!(size < 1 << 20, "an empty phone and card take {size} bytes");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&to).unwrap().permissions()) & 0o777, 0o600);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 2, "nothing else is left");

        let seen = phones.look_into(&to);
        assert_eq!((&seen["name"], &seen["model"], &seen["problem"]), (&json!("Snake phone"), &json!("RM-561"), &json!("")));
        assert_eq!((&seen["card"], &seen["same"]), (&json!(1 << 30), &json!([{"id": id, "name": "Snake phone"}])));

        for new_ones in [false, true] {
            let copy = phones.import(&to, "Again", new_ones, None, false, &Progress::default()).unwrap();
            let list = phones.list();
            let find = |id: &str| list.as_array().unwrap().iter().find(|p| p["id"] == *id).unwrap().clone();
            let (old, new) = (find(&id), find(&copy));
            for key in ["skin", "fakeSim", "fakeNetwork", "simUsed", "card"] {
                assert_eq!(old[key], new[key], "{key}");
            }
            assert_eq!((&new["name"], &new["hasStorage"]), (&json!("Again"), &json!(true)));
            assert_eq!(old["imei"] != new["imei"], new_ones);
            assert_ne!(old["number"], new["number"], "both are here");
            let files = |id: &str, name: &str| fs::read(dir(&temp, id).join(name)).unwrap();
            for name in ["state/nor.bin", "state/rtc.bin", "state/sim.bin", "card.img", LEARNED] {
                assert!(files(&id, name) == files(&copy, name), "{name}");
            }
            assert!(!dir(&temp, &copy).join("snapshots").exists());
            assert!(!dir(&temp, &copy).join("snapshot-id").exists());
            assert_eq!(fs::metadata(dir(&temp, &copy).join("state/rtc.bin")).unwrap().modified().unwrap(), then);
            #[cfg(target_os = "linux")]
            assert!(std::os::unix::fs::MetadataExt::blocks(&fs::metadata(dir(&temp, &copy).join("card.img")).unwrap()) < 32 << 11);
            phones.delete(&copy).unwrap();
        }
    }

    #[test]
    fn replacing_keeps_the_card_that_the_file_does_not_have() {
        let temp = Temp::new("replace");
        let phones = phones(&temp);
        let id = phone(&phones, &temp);
        let to = temp.0.join("x.nemu");
        phones.export(&id, &to, false, &Progress::default()).unwrap();
        assert_eq!(phones.look_into(&to)["card"], json!(0));
        fake(&dir(&temp, &id).join("state"), 9);
        let broken = temp.0.join("broken.nemu");
        fs::write(&broken, &fs::read(&to).unwrap()[..2000]).unwrap();
        failed_with(phones.import(&broken, "x", false, Some(&id), false, &Progress::default()), "not a phone");
        assert!(dir(&temp, &id).exists());
        let number = phones.list()[0]["number"].clone();
        let new = phones.import(&to, "Snake phone", false, Some(&id), false, &Progress::default()).unwrap();
        let list = phones.list();
        assert_eq!(list[0]["number"], number);
        assert_eq!((list.as_array().unwrap().len(), &list[0]["id"], &list[0]["ownCard"], &list[0]["card"]), (1, &json!(new), &json!(true), &json!(true)));
        let mut card = File::open(own_card(&dir(&temp, &new))).unwrap();
        let mut photo = [0; 7];
        card.seek(SeekFrom::Start(500 << 20)).unwrap();
        card.read_exact(&mut photo).unwrap();
        assert_eq!((&photo, fs::read(dir(&temp, &new).join("state/nor.bin")).unwrap()[0]), (b"a photo", 7));

        // The user's own image stays his.
        let image = temp.0.join("mine.img");
        fs::copy(own_card(&dir(&temp, &new)), &image).unwrap();
        phones.change(&new, json!({"cardFile": image.to_str().unwrap()}).as_object().unwrap()).unwrap();
        phones.import(&to, "Snake phone", false, Some(&new), false, &Progress::default()).unwrap();
        assert!(image.exists() && phones.list()[0]["cardFile"] == image.to_str().unwrap());
    }

    /// Whoever can bring compiled code runs it.
    #[cfg(target_os = "linux")]
    #[test]
    fn compiled_code_stays_with_its_phone_and_nothing_brings_any() {
        let temp = Temp::new("export-code");
        let phones = phones(&temp);
        let id = phone(&phones, &temp);
        let code = temp.0.join("data/cache/code");
        let there = || {
            let mut names: Vec<_> = fs::read_dir(&code).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        // On the way out it is in no file and no copy.
        phones.folder.code(&id).unwrap().write(b"compiled code");
        let to = temp.0.join("x.nemu");
        phones.export(&id, &to, true, &Progress::default()).unwrap();
        let names: Vec<_> = ZipArchive::new(File::open(&to).unwrap()).unwrap().file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!(names.iter().all(|n| [JSON, CLOCK, FLASH].contains(&&n[..]) || n.starts_with("card/")), "{names:?}");
        let copy = phones.duplicate(&id, "Copy").unwrap().0;
        assert_eq!(there(), [&id[..]]);

        // On the way in, neither names nor texts put anything there.
        let mut json = json!({"nemu": 1, "model": "RM-561", "name": id, "id": id, "set": id, "skin": "../../cache/code/x", "code": "code/x"});
        json["firmware"] = "../cache/code/x".into();
        let flash = vec![0; 64 << 20];
        let theirs = format!("cache/code/{id}");
        write_zip(&to, &[
            (JSON, json.to_string().as_bytes()), (CLOCK, &[0; 8]), (FLASH, &flash), (LEARNED, b"theirs"),
            ("code", b"evil"), (&id, b"evil"), (&theirs, b"evil"), (&format!("../../{theirs}"), b"evil"),
        ]);
        let new = phones.import(&to, &id, false, None, false, &Progress::default()).unwrap();
        assert_eq!(there(), [&id[..]]);
        assert!(phones.folder.code(&new).unwrap().take().is_none() && phones.folder.code(&copy).unwrap().take().is_none());
        let mut files: Vec<_> = fs::read_dir(dir(&temp, &new)).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files, ["learned.bin", "lock", "phone.json", "settings.lock", "state"]);

        // It goes with the phone, also when that is replaced.
        phones.import(&to, "x", false, Some(&id), false, &Progress::default()).unwrap();
        assert_eq!(there(), [""; 0]);
        phones.folder.code(&new).unwrap().write(b"compiled code");
        phones.delete(&new).unwrap();
        phones.folder.code(&copy).unwrap().write(b"compiled code");
        phones.erase(&copy).unwrap();
        assert_eq!(there(), [""; 0]);
        // What a phone left that is gone is cleaned up at the next start.
        fs::write(code.join("0123"), "old").unwrap();
        let _again = self::phones(&temp);
        assert_eq!(there(), [""; 0]);
    }

    #[test]
    fn a_phone_from_anybody_has_no_internet() {
        let temp = Temp::new("offline");
        let (phones, file) = (phones(&temp), temp.0.join("x.nemu"));
        let json = json!({"nemu": 1, "model": "RM-561", "fakeSim": true, "fakeNetwork": true, "internet": true, "httpsProxy": true, "offered": true,
            "realOutgoing": true, "realIncoming": true});
        write_zip(&file, &[
            (JSON, json.to_string().as_bytes()), (CLOCK, &[0; 8]), (FLASH, &vec![0; 64 << 20]),
            (storage::OFFERED, b""), ("phone.txt", b"fake-sim = yes\ninternet = yes\n"),
        ]);
        let id = phones.import(&file, "x", false, None, false, &Progress::default()).unwrap();
        let shown = &phones.list()[0];
        assert_eq!(
            (&shown["fakeSim"], &shown["internet"], &shown["httpsProxy"], &shown["realOutgoing"], &shown["realIncoming"]),
            (&json!(true), &json!(false), &json!(false), &json!(false), &json!(false)),
            "no phone sends through the real SIM by mistake",
        );
        assert!(!dir(&temp, &id).join(storage::OFFERED).exists() && !dir(&temp, &id).join("phone.txt").exists());
    }

    /// The phone's private key never leaves its folder: not in a file, not in a copy, not on another device.
    #[test]
    fn the_private_key_stays_with_the_phone() {
        use crate::certificates::KEY_FILE;

        let temp = Temp::new("key-life");
        let here = phones(&temp);
        let id = phone(&here, &temp);
        let folder = dir(&temp, &id);
        crate::certificates::make(&folder).unwrap();
        let key = fs::read(folder.join(KEY_FILE)).unwrap();

        let to = temp.0.join("Snake phone.nemu");
        here.export(&id, &to, true, &Progress::default()).unwrap();
        let mut zip = ZipArchive::new(File::open(&to).unwrap()).unwrap();
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!(!names.iter().any(|n| n == KEY_FILE), "the key is not in the file");
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            assert!(!bytes.windows(key.len()).any(|w| w == key), "the key is in no entry");
        }

        let (copy, _) = here.duplicate(&id, "Copy").unwrap();
        assert!(!dir(&temp, &copy).join(KEY_FILE).exists(), "the key is not in the copy");

        here.erase(&id).unwrap();
        assert!(folder.join(KEY_FILE).exists(), "erasing the contents keeps the key");

        let elsewhere = Temp::new("key-life-elsewhere");
        let other = phones(&elsewhere);
        let imported = other.import(&to, "Elsewhere", true, None, false, &Progress::default()).unwrap();
        let imported_folder = dir(&elsewhere, &imported);
        assert!(!imported_folder.join(KEY_FILE).exists(), "the key does not travel");
        crate::certificates::make(&imported_folder).unwrap();
        let new_key = fs::read(imported_folder.join(KEY_FILE)).unwrap();
        assert_ne!(key, new_key, "another device makes its own key");
    }

    /// Texts through the real SIM are money, not memory: they do not go out of this Nemu by file,
    /// nor into a copy of a phone. Nor does the log of what the phone sent and got.
    #[test]
    fn real_texts_do_not_travel() {
        for what in ["exported", "copied"] {
            let temp = Temp::new("real-travel");
            let phones = phones(&temp);
            let id = phone(&phones, &temp);
            phones.change(&id, json!({"realOutgoing": true, "realIncoming": true}).as_object().unwrap()).unwrap();
            let folder = dir(&temp, &id).join(mail::REALBOX);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("0123456789abcdef0123456789abcdef.json"), b"{}").unwrap();
            log::add(&dir(&temp, &id), &json!({"at": 1, "kind": "text", "text": "a secret"}));
            assert_eq!(phones.log(&id).unwrap()[0]["text"], "a secret");
            let (other, list, home) = match what {
                "exported" => {
                    let file = temp.0.join("x.nemu");
                    phones.export(&id, &file, true, &Progress::default()).unwrap();
                    assert!(!ZipArchive::new(File::open(&file).unwrap()).unwrap().file_names().any(|n| n.unwrap().contains("log")));
                    let to = Temp::new("real-travel-to");
                    let there = Phones::new(&to.0.join("data"), Some(&to.0.join("data/cache")), None, Legacy::default()).unwrap();
                    let other = there.import(&file, "x", false, None, false, &Progress::default()).unwrap();
                    (other, there.list(), to)
                }
                _ => (phones.duplicate(&id, "A copy").unwrap().0, phones.list(), temp),
            };
            let shown = &list.as_array().unwrap().iter().find(|p| p["id"] == other).unwrap();
            assert_eq!(
                (&shown["realOutgoing"], &shown["realIncoming"]),
                (&json!(false), &json!(false)),
                "nothing of the real SIM goes with a {what} phone",
            );
            assert!(!dir(&home, &other).join(mail::REALBOX).exists(), "no real box goes with a {what} phone");
            assert!(!dir(&home, &other).join(log::FILE).exists(), "no log goes with a {what} phone");
        }
    }

    #[test]
    fn the_model_file_goes_along() {
        let (temp, other) = (Temp::new("export-model"), Temp::new("export-model-to"));
        let from = phones(&temp);
        let id = phone(&from, &temp);
        let mine = nemu_profile::RM561.replace("size=0x2000000", "size=0x4000000");
        let file = temp.0.join("mine.kdl");
        fs::write(&file, &mine).unwrap();
        from.add_model_file(&file, false).unwrap();
        from.set_hardware(&id, Some("mine.kdl")).unwrap();
        let to = temp.0.join("x.nemu");
        from.export(&id, &to, false, &Progress::default()).unwrap();

        let there = phones(&other);
        let seen = there.look_into(&to);
        assert_eq!((&seen["hardware"], &seen["otherHardware"], &seen["problem"]), (&json!("mine.kdl"), &json!(false), &json!("")));
        there.import(&to, "First", true, None, false, &Progress::default()).unwrap();
        assert_eq!(there.model_file("RM-561", Some("mine.kdl")).unwrap(), mine);
        let first = there.list()[0].clone();
        assert_eq!((&first["hardware"], &first["hardwareMissing"]), (&json!("mine.kdl"), &json!(false)));

        fs::write(&file, nemu_profile::RM561).unwrap();
        there.add_model_file(&file, true).unwrap();
        let seen = there.look_into(&to);
        assert_eq!((&seen["otherHardware"], &seen["hardwarePhones"]), (&json!(true), &json!([first["id"]])));
        failed_with(there.import(&to, "Second", true, None, false, &Progress::default()), "another model file mine.kdl");
        assert_eq!(there.list().as_array().unwrap().len(), 1);
        there.import(&to, "Second", true, None, true, &Progress::default()).unwrap();
        assert_eq!(there.model_file("RM-561", Some("mine.kdl")).unwrap(), mine);
    }

    #[test]
    fn a_stopped_export_or_import_leaves_nothing() {
        let temp = Temp::new("stop");
        let phones = phones(&temp);
        let id = phone(&phones, &temp);
        let to = temp.0.join("x.nemu");
        let stopped = || Progress { cancelled: true.into(), ..Default::default() };
        assert_eq!(phones.export(&id, &to, true, &stopped()), Err(Stopped::Cancelled));
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
        phones.export(&id, &to, true, &Progress::default()).unwrap();
        assert_eq!(phones.import(&to, "x", false, None, false, &stopped()), Err(Stopped::Cancelled));
        assert_eq!(fs::read_dir(temp.0.join("data/phones")).unwrap().count(), 1);
        let empty = phones.add("RM-561", None, None, "Empty", BUILT_IN).unwrap();
        failed_with(phones.export(&empty, &to, true, &Progress::default()), "never on");
    }

    #[test]
    fn a_file_from_anybody_is_checked_before_anything_is_written() {
        let temp = Temp::new("foreign");
        let phones = phones(&temp);
        let file = temp.0.join("x.nemu");
        let good = json!({"nemu": 1, "model": "RM-561", "name": "x\u{7}y"});
        let with = |key: &str, value: Value| {
            let mut json = good.clone();
            json[key] = value;
            json.to_string()
        };
        let flash = vec![0; 64 << 20];
        let clock = [0; 8];
        let check = |json: String, flash: &[u8], clock: &[u8], words: &str| {
            write_zip(&file, &[(JSON, json.as_bytes()), (CLOCK, clock), (FLASH, flash), ("../../evil", b"x"), ("card/99999", b"x")]);
            let problem = phones.look_into(&file)["problem"].clone();
            assert!(problem.as_str().unwrap().contains(words) && problem != "", "{problem} {words}");
            failed_with(phones.import(&file, "x", false, None, false, &Progress::default()), words);
        };
        check(with("nemu", json!(2)), &flash, &clock, "newer Nemu");
        check(with("nemu", json!("1")), &flash, &clock, "not a phone");
        check(with("model", json!("XYZ-1")), &flash, &clock, "XYZ-1");
        check(good.to_string(), &flash[1..], &clock, "damaged");
        check(good.to_string(), &flash, &[0; 7], "damaged");
        check(with("cardSize", json!(1u64 << 40)), &flash, &clock, "damaged");
        check(with("name", json!("x".repeat(70_000))), &flash, &clock, "not a phone");
        write_zip(&file, &[("other.txt", b"hello")]);
        failed_with(phones.import(&file, "x", false, None, false, &Progress::default()), "not a phone");
        write_zip(&file, &[(JSON, with("modelName", json!("Nokia 1234")).replace("RM-561", "XYZ-1").as_bytes())]);
        assert_eq!(phones.look_into(&file)["needsModel"], "Nokia 1234");
        // A piece of the card that is longer than it can be.
        let long = vec![1; PIECE + 1];
        write_zip(&file, &[(JSON, with("cardSize", json!(4 << 20)).as_bytes()), (CLOCK, &clock), (FLASH, &flash), ("card/00001", &long)]);
        failed_with(phones.import(&file, "x", false, None, false, &Progress::default()), "damaged");
        // Too much of what helps the JIT is left out.
        let much = vec![1; (256 << 10) + 1];
        write_zip(&file, &[(JSON, good.to_string().as_bytes()), (CLOCK, &clock), (FLASH, &flash), (LEARNED, &much)]);
        let id = phones.import(&file, "x", false, None, false, &Progress::default()).unwrap();
        assert!(!dir(&temp, &id).join(LEARNED).exists());
        phones.delete(&id).unwrap();
        // One wrong bit.
        write_zip(&file, &[(JSON, good.to_string().as_bytes()), (CLOCK, &clock), (FLASH, &flash)]);
        let mut bytes = fs::read(&file).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0x10;
        fs::write(&file, bytes).unwrap();
        failed_with(phones.import(&file, "x", false, None, false, &Progress::default()), "damaged");
        assert_eq!(fs::read_dir(temp.0.join("data/phones")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 2);

        write_zip(&file, &[(JSON, good.to_string().as_bytes()), (CLOCK, &clock), (FLASH, &flash)]);
        assert_eq!(phones.look_into(&file)["name"], "xy");
        phones.import(&file, "Fine", false, None, false, &Progress::default()).unwrap();
    }
}
