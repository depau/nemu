//! The user's phones on the disk, for an app that shows them all. The format is that of the
//! Android app:
//!
//! | In the data folder | Content |
//! |---|---|
//! | `phones/<id>/phone.json` | name, skin, identifiers and so on; keys that are not known here stay |
//! | `phones/<id>/state` and the rest | see `storage.rs` |
//! | `firmware/RM-561` | the firmware files |
//! | `phones.lock` | locked while anything in the list changes |
//!
//! Nothing is kept in memory, so several processes can share the folder. Beside `state` there may
//! be `deleted` or `copy`: then the folder is no phone, it is being deleted or not copied
//! completely. `erased` is what an erased phone had.

use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use nemu_firmware::load_fpsx;
use nemu_group::{Key as RangeKey, Names};
use serde_json::{json, Map, Value};

use crate::phone::{milliseconds, Files, Owner, Phone};
use crate::model::{self, find_firmware, foreign, known, models, Model};
use crate::Key;
use crate::storage::{self, complete, new_identity, reason, saved_dir, Settings, Storage};

const FILE: &str = "phone.json";
const DELETED: &str = "deleted";
const COPY: &str = "copy";
const ERASED: &str = "erased";
/// The skin that every app has.
const BUILT_IN: &str = "eu.depau.nemu.rm561-onyx";

type Description = Map<String, Value>;

fn failed(e: io::Error) -> String {
    reason(&e)
}

fn now() -> u64 {
    milliseconds(SystemTime::now())
}

fn text<'a>(d: &'a Description, key: &str) -> &'a str {
    d.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn flag(d: &Description, key: &str) -> bool {
    d.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn number(d: &Description, key: &str) -> u64 {
    d.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// The names in the file, by those in [`Phones::list`] and [`Phones::change`].
const FIELDS: [(&str, &str); 10] = [
    ("name", "name"),
    ("skin", "skin"),
    ("fakeSim", "fake_sim"),
    ("fakeNetwork", "fake_network"),
    ("imei", "imei"),
    ("bluetooth", "bluetooth"),
    ("serial", "serial"),
    ("longSerial", "long_serial"),
    ("card", "card"),
    ("cardFile", "card_file"),
];

fn set_identity(d: &mut Description, settings: &Settings) {
    let mut set = |key: &str, value: Option<String>| d.insert(key.into(), value.unwrap_or_default().into());
    set("imei", settings.identity.imei.map(|v| v.to_string()));
    set("bluetooth", settings.identity.bluetooth.map(|v| v.to_string()));
    set("serial", settings.identity.serial.map(|v| v.to_string()));
    set("long_serial", settings.identity.long_serial.map(|v| v.to_string()));
}

/// A description with everything that a new phone has.
fn describe(model: &Model, name: &str, skin: &str, settings: &Settings) -> Description {
    let mut d = Description::new();
    d.insert("name".into(), name.into());
    d.insert("model".into(), model.model[..].into());
    d.insert("firmware".into(), model.version[..].into());
    d.insert("skin".into(), skin.into());
    d.insert("fake_sim".into(), settings.fake_sim.into());
    d.insert("fake_network".into(), settings.fake_network.into());
    for key in ["sim_used", "packed", "failed", "moving"] {
        d.insert(key.into(), false.into());
    }
    d.insert("used".into(), now().into());
    d.insert("started".into(), 0.into());
    set_identity(&mut d, settings);
    d
}

/// Every phone has it, also those from before there was one.
fn network(d: &Description) -> bool {
    d.get("fake_network").and_then(Value::as_bool).unwrap_or(true)
}

/// What the phone reads at its start. It keeps what it has for a part that it cannot take.
fn settings(d: &Description) -> Settings {
    let identity = nemu_family_rap::identity::Identity {
        imei: text(d, "imei").parse().ok(),
        bluetooth: text(d, "bluetooth").parse().ok(),
        serial: text(d, "serial").parse().ok(),
        long_serial: text(d, "long_serial").parse().ok(),
    };
    // It needs the SIM. Without one, changing it changes nothing for the phone.
    let fake_sim = flag(d, "fake_sim");
    Settings { identity, fake_sim, fake_network: fake_sim && network(d) }
}

fn read(dir: &Path) -> Option<Description> {
    serde_json::from_slice(&fs::read(dir.join(FILE)).ok()?).ok()
}

fn write(dir: &Path, d: &Description) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(d).expect("it has only texts as keys");
    storage::replace(&dir.join(FILE), &text).map_err(failed)
}

/// The memory card that is kept with the phone.
fn own_card(dir: &Path) -> PathBuf {
    dir.join("card.img")
}

/// Is a card in the phone, and the file that the user has chosen for it, if it is not its own.
fn card(dir: &Path, d: &Description) -> (bool, Option<PathBuf>) {
    let file = Some(text(d, "card_file")).filter(|f| !f.is_empty()).map(PathBuf::from);
    // The window before this app put in the card that was there.
    let inside = d.get("card").and_then(Value::as_bool).unwrap_or_else(|| own_card(dir).exists());
    (inside, file)
}

fn is_phone(dir: &Path) -> bool {
    dir.join(FILE).exists() && !dir.join(DELETED).exists() && !dir.join(COPY).exists()
}

fn delete_all(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Delete the folder of a phone. Whenever this is killed, the rest is no phone either. The lock is
/// open, so it goes last, for Windows.
fn remove(dir: &Path, lock: File) -> io::Result<()> {
    let (state, deleted) = (dir.join("state"), dir.join(DELETED));
    if fs::rename(&state, &deleted).is_err() {
        fs::create_dir_all(&deleted)?;
    }
    for entry in fs::read_dir(dir)?.flatten() {
        let name = entry.file_name();
        if name == "lock" || name == DELETED {
            continue;
        }
        if entry.file_type()?.is_dir() {
            delete_all(&entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    drop(lock);
    // The mark is among the last things, and the folder is empty without it.
    delete_all(dir)
}

/// Copy a saved phone, with the time of its save, into a new folder.
fn copy_saved(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for name in ["nor.bin", "rtc.bin", "nor.hashes"] {
        let source = from.join(name);
        if name == "nor.hashes" && !source.exists() {
            continue;
        }
        fs::copy(&source, to.join(name))?;
        let copy = File::options().write(true).open(to.join(name))?;
        copy.set_modified(fs::metadata(&source)?.modified()?)?;
        copy.sync_all()?;
    }
    storage::sync_folder(to)
}

fn lock(dir: &Path) -> Result<File, String> {
    storage::lock(dir).map_err(|e| e.map_or("this phone is open in another Nemu".into(), failed))
}

/// Does a window have this phone, here or in another process?
fn is_open(dir: &Path) -> bool {
    File::open(dir.join("lock")).is_ok_and(|f| matches!(f.try_lock_shared(), Err(fs::TryLockError::WouldBlock)))
}

/// The phone of `nemu-desktop` after [`Phones`] has taken it over, so that this window still finds it.
pub fn taken_over(data: &Path) -> Option<PathBuf> {
    let dirs = fs::read_dir(data.join("phones")).ok()?.flatten().map(|e| e.path());
    let its = dirs.filter(|dir| is_phone(dir) && dir.join("phone.txt").exists());
    its.max_by_key(|dir| read(dir).map_or(0, |d| number(&d, "used")))
}

/// What the description of a phone says, if it has one.
pub(crate) fn described(dir: &Path) -> Option<Settings> {
    read(dir).as_ref().map(settings)
}

/// What the Java app knew about its only phone.
#[derive(Default)]
pub struct Legacy {
    pub skin: Option<String>,
    pub started: bool,
    pub failed: bool,
}

/// The folder with everything, shared by the list and the phones that are open.
struct Folder {
    data: PathBuf,
    /// Firmware that came with the app, and perhaps a phone.
    bundled: Option<PathBuf>,
    /// What the list looked like, and how often that has changed.
    seen: Mutex<(u64, u64)>,
    bell: Condvar,
    jit: AtomicBool,
    quick_start: AtomicBool,
}

impl Folder {
    fn root(&self) -> PathBuf {
        self.data.join("phones")
    }

    fn lock(&self) -> Result<File, String> {
        let options = File::options().create(true).truncate(false).write(true).open(self.data.join("phones.lock"));
        let lock = options.map_err(failed)?;
        lock.lock().map_err(failed)?;
        Ok(lock)
    }

    fn dirs(&self) -> Vec<(String, PathBuf)> {
        let entries = fs::read_dir(self.root()).into_iter().flatten().flatten();
        let dirs = entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
        dirs.filter_map(|e| Some((e.file_name().into_string().ok()?, e.path()))).collect()
    }

    /// The folder of a phone that there is. `id` comes from outside, and must not lead anywhere else.
    fn dir(&self, id: &str) -> Result<PathBuf, String> {
        let known = self.dirs().into_iter().find(|(name, dir)| name == id && is_phone(dir));
        known.map(|(_, dir)| dir).ok_or_else(|| "this phone does not exist any more".into())
    }

    fn edit(&self, id: &str, change: impl FnOnce(&mut Description)) -> Result<Description, String> {
        let _lock = self.lock()?;
        let dir = self.dir(id)?;
        let mut d = read(&dir).ok_or("its description is damaged")?;
        change(&mut d);
        write(&dir, &d)?;
        self.look();
        Ok(d)
    }

    /// Has anything changed, also by another process?
    fn look(&self) {
        let mut h = DefaultHasher::new();
        let mut dirs = self.dirs();
        dirs.sort();
        for (id, dir) in dirs.iter().filter(|d| is_phone(&d.1)) {
            let time = |name| fs::metadata(dir.join(name)).and_then(|m| m.modified()).ok();
            (id, time(FILE), time("state/rtc.bin"), is_open(dir), own_card(dir).exists()).hash(&mut h);
        }
        let now = h.finish();
        let mut seen = self.seen.lock().unwrap();
        if seen.0 != now {
            *seen = (now, seen.1 + 1);
            self.bell.notify_all();
        }
    }

    fn before(&self) -> PathBuf {
        self.data.join("app_state")
    }

    fn firmware(&self, model: &Model) -> PathBuf {
        self.data.join("firmware").join(&model.model)
    }

    /// The folder with this file that came with the app.
    fn bundled_firmware(&self, model: &Model) -> Option<PathBuf> {
        find_firmware(model, self.bundled.as_deref()?)
    }

    fn has_firmware(&self, model: &Model) -> bool {
        self.bundled_firmware(model).is_some() || model.files.iter().all(|name| self.firmware(model).join(name).exists())
    }

    /// Copy what is missing out of the app.
    fn unpack(&self, model: &Model) -> Result<(), String> {
        let Some(bundled) = self.bundled_firmware(model) else { return Ok(()) };
        fs::create_dir_all(self.firmware(model)).map_err(failed)?;
        for name in &model.files {
            let to = self.firmware(model).join(name);
            if !to.exists() {
                let bytes = fs::read(bundled.join(name)).map_err(failed)?;
                storage::replace(&to, &bytes).map_err(failed)?;
            }
        }
        Ok(())
    }

    fn bundled_state(&self) -> Option<PathBuf> {
        self.bundled.as_ref().map(|b| b.join("state")).filter(|state| complete(state))
    }

    /// The storage of a version that knew only one phone goes to its new place. Only with a
    /// description that says so, or the next start would not know whose storage it is.
    fn move_before(&self, dir: &Path, d: &mut Description) -> Result<(), String> {
        d.insert("moving".into(), true.into());
        write(dir, d)?;
        fs::rename(self.before(), dir.join("state")).map_err(failed)?;
        d.insert("moving".into(), false.into());
        write(dir, d)
    }

    fn has_storage(dir: &Path, d: &Description) -> bool {
        flag(d, "packed") || flag(d, "moving") || saved_dir(dir).is_some()
    }

    /// Make what a start needs. The caller has the lock of the phone.
    fn prepare(&self, dir: &Path) -> Result<(), String> {
        let mut d = read(dir).ok_or("its description is damaged")?;
        if flag(&d, "moving") {
            self.move_before(dir, &mut d)?;
        }
        if saved_dir(dir).is_some() {
            return Ok(());
        }
        if flag(&d, "packed") {
            let from = self.bundled_state().ok_or("the phone that came with the app is not there")?;
            let new = dir.join("state.new");
            let made = delete_all(&new).and_then(|()| copy_saved(&from, &new));
            return made.and_then(|()| storage::recover(&dir.join("state"))).map_err(failed);
        }
        self.unpack(&*known(&code(&d))?)
    }
}

/// Keeps the description of an open phone up to date.
struct Keeper {
    folder: Arc<Folder>,
    id: String,
}

impl Owner for Keeper {
    fn boots(&self) -> Result<Settings, String> {
        self.folder.prepare(&self.folder.dir(&self.id)?)?;
        let d = self.folder.edit(&self.id, |d| {
            d.insert("started".into(), now().into());
            d.insert("used".into(), now().into());
            if flag(d, "fake_sim") {
                d.insert("sim_used".into(), true.into());
            }
        })?;
        Ok(settings(&d))
    }

    fn jit(&self) -> bool {
        self.folder.jit.load(Ordering::Relaxed)
    }

    fn range(&self) -> Option<(RangeKey, Names)> {
        let d = read(&self.folder.dir(&self.id).ok()?)?;
        let phone = d.get("name").and_then(Value::as_str).unwrap_or_default().into();
        let names = Names { phone, model: known(&code(&d)).ok()?.name.clone(), device: "This device".into() };
        // Two processes may start at once. The phone also runs without the others.
        let _lock = self.folder.lock().inspect_err(|e| eprintln!("{e}")).ok()?;
        let key = RangeKey::load_or_create(&self.folder.data.join("range.key"));
        Some((key.inspect_err(|e| eprintln!("range.key: {e}")).ok()?, names))
    }

    fn quick_start(&self) -> bool {
        self.folder.quick_start.load(Ordering::Relaxed)
    }

    fn started(&self, well: bool) {
        let before = self.folder.dir(&self.id).ok().and_then(|dir| read(&dir)).map(|d| flag(&d, "failed"));
        if before != Some(!well) {
            let done = self.folder.edit(&self.id, |d| drop(d.insert("failed".into(), (!well).into())));
            if let Err(e) = done {
                eprintln!("{}: {e}", self.id);
            }
        }
    }
}

/// The list of phones, and those that are open.
pub struct Phones {
    folder: Arc<Folder>,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    last: i64,
    phones: HashMap<i64, (String, Arc<Phone>)>,
}

impl Phones {
    /// Finish or undo what an earlier Nemu was doing when it was killed, and take over the phones
    /// of the versions before.
    pub fn new(data: &Path, bundled: Option<&Path>, legacy: Legacy) -> Result<Self, String> {
        fs::create_dir_all(data).map_err(failed)?;
        let folder = Folder {
            data: data.into(),
            bundled: bundled.map(Into::into),
            seen: Mutex::new((0, 0)),
            bell: Condvar::new(),
            jit: AtomicBool::new(true),
            quick_start: AtomicBool::new(false),
        };
        let lock = folder.lock()?;
        let (firmware, before) = (folder.firmware(&model::first()), data.join("app_firmware"));
        if before.exists() && !firmware.exists() {
            fs::create_dir_all(data.join("firmware")).and_then(|()| fs::rename(before, firmware)).map_err(failed)?;
        }
        let first = !folder.root().exists();
        folder.take_desktop_phones()?;
        for (id, dir) in folder.dirs() {
            // Whoever has the lock is copying, deleting or running it.
            let Ok(lock) = storage::lock(&dir) else { continue };
            if let Err(e) = folder.tidy(&dir, lock) {
                eprintln!("phone {id}: {e}");
            }
        }
        folder.take_app_state(legacy)?;
        if first && folder.dirs().is_empty() && folder.bundled_state().is_some() {
            let mut d = describe(&model::first(), &model::first().name, BUILT_IN, &Settings { identity: new_identity()?, fake_sim: true, fake_network: true });
            d.insert("packed".into(), true.into());
            folder.create(&d)?;
        }
        fs::create_dir_all(folder.root()).map_err(failed)?;
        drop(lock);
        folder.look();
        Ok(Self { folder: Arc::new(folder), open: Mutex::default() })
    }

    /// Translate hot code of the phones, where the computer can. It counts from the next start of
    /// each phone; on at first.
    pub fn set_jit(&self, on: bool) {
        self.folder.jit.store(on, Ordering::Relaxed);
    }

    /// Start as fast as possible, in silence. It counts from the next start of each phone; off at first.
    pub fn set_quick_start(&self, on: bool) {
        self.folder.quick_start.store(on, Ordering::Relaxed);
    }

    // ---- Open phones ----

    /// Returns a handle, a number that is never used again.
    pub fn open(&self, id: &str) -> Result<i64, String> {
        let dir = self.folder.dir(id)?;
        let model = known(&code(&read(&dir).ok_or("its description is damaged")?))?;
        if self.handle(id) != 0 {
            return Err("this phone is open already".into());
        }
        drop(lock(&dir)?); // says it in a word
        let storage = Storage::open(&dir)?;
        let files = Files { firmware: Some(self.folder.firmware(&model)), ..Files::default() };
        let keeper = Keeper { folder: self.folder.clone(), id: id.into() };
        let phone = Arc::new(Phone::of(model, storage, files, Box::new(keeper))?);
        let (inside, file) = card(&dir, &read(&dir).unwrap_or_default());
        phone.set_card(inside, file);
        let mut open = self.open.lock().unwrap();
        open.last += 1;
        let handle = open.last;
        open.phones.insert(handle, (id.into(), phone));
        drop(open);
        self.folder.look();
        Ok(handle)
    }

    /// `None` if it is closed or never was.
    pub fn phone(&self, handle: i64) -> Option<Arc<Phone>> {
        self.open.lock().unwrap().phones.get(&handle).map(|p| p.1.clone())
    }

    /// Save the phone if it is on and `save`, turn it off and let go of it. If it cannot be saved
    /// it stays open.
    pub fn close(&self, handle: i64, save: bool) -> Result<(), String> {
        let Some(phone) = self.phone(handle) else { return Ok(()) };
        if save {
            phone.turn_off_and_wait()?;
        }
        phone.close();
        self.open.lock().unwrap().phones.remove(&handle);
        self.folder.look();
        Ok(())
    }

    /// 0 if the phone is not open here.
    fn handle(&self, id: &str) -> i64 {
        let open = self.open.lock().unwrap();
        open.phones.iter().find(|(_, p)| p.0 == id).map_or(0, |(&handle, _)| handle)
    }

    // ---- The list ----

    /// Wait until the list has changed since `seen`, at most this long. Returns the new count.
    pub fn wait(&self, seen: u64, most: Duration) -> u64 {
        let until = Instant::now() + most;
        loop {
            self.folder.look();
            let count = self.folder.seen.lock().unwrap();
            let left = until.saturating_duration_since(Instant::now());
            if count.1 != seen || left.is_zero() {
                let count = count.1;
                self.refresh();
                return count;
            }
            // Other processes do not ring the bell.
            drop(self.folder.bell.wait_timeout(count, left.min(Duration::from_secs(1))).unwrap());
        }
    }

    /// Tell the open phones what their description says: which card they have, and whether they
    /// run with the rest.
    fn refresh(&self) {
        let open: Vec<_> = self.open.lock().unwrap().phones.values().cloned().collect();
        for (id, phone) in open {
            let Ok(dir) = self.folder.dir(&id) else { continue };
            if let Some(d) = read(&dir) {
                phone.compare(&settings(&d));
                let (inside, file) = card(&dir, &d);
                phone.set_card(inside, file);
            }
        }
    }

    /// The one used last first.
    pub fn list(&self) -> Value {
        let models: Vec<_> = models().iter().map(|m| (m, self.folder.has_firmware(m))).collect();
        let dirs = self.folder.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        let mut phones: Vec<_> = dirs.filter_map(|(id, dir)| Some((read(&dir)?, id, dir))).collect();
        phones.sort_by_key(|p| std::cmp::Reverse(number(&p.0, "used")));
        let show = |(d, id, dir): (Description, String, PathBuf)| {
            let (handle, storage) = (self.handle(&id), Folder::has_storage(&dir, &d));
            let code = code(&d);
            let model = models.iter().find(|m| m.0.model == code);
            let can_start = model.is_some_and(|m| storage || m.1);
            let mut shown = json!({
                "id": id, "model": code, "firmware": model.map_or("", |m| &m.0.version),
                "open": handle != 0 || is_open(&dir), "handle": handle,
                "used": number(&d, "used"), "started": number(&d, "started"),
                "savedAt": storage::saved_at(&dir.join("state")), "failed": flag(&d, "failed"),
                "hasStorage": storage, "canStart": can_start, "simUsed": flag(&d, "sim_used"),
            });
            for (name, key) in FIELDS {
                shown[name] = d.get(key).cloned().unwrap_or(Value::Null);
            }
            shown["fakeNetwork"] = network(&d).into();
            let (inside, file) = card(&dir, &d);
            shown["card"] = inside.into();
            shown["cardFile"] = file.unwrap_or_default().to_string_lossy().into();
            shown["ownCard"] = own_card(&dir).exists().into();
            shown
        };
        phones.into_iter().map(show).collect()
    }

    pub fn add(&self, model: &str, name: &str, skin: &str) -> Result<String, String> {
        let model = known(model)?;
        let _lock = self.folder.lock()?;
        let d = describe(&model, name, skin, &Settings { identity: new_identity()?, fake_sim: true, fake_network: true });
        let id = self.folder.create(&d)?;
        self.folder.look();
        Ok(id)
    }

    /// `fields` has some of the names in [`FIELDS`].
    pub fn change(&self, id: &str, fields: &Map<String, Value>) -> Result<(), String> {
        for (name, value) in fields {
            let fits = if ["fakeSim", "fakeNetwork", "card"].contains(&&name[..]) { value.is_boolean() } else { value.is_string() };
            if !fits || !FIELDS.iter().any(|f| f.0 == name) {
                return Err(format!("{name} cannot be {value}"));
            }
        }
        self.folder.edit(id, |d| {
            for (name, key) in FIELDS {
                if let Some(value) = fields.get(name) {
                    d.insert(key.into(), value.clone());
                }
            }
        })?;
        self.refresh();
        Ok(())
    }

    /// Size and free space of the phone's memory card in bytes; the second is `None` if it cannot be
    /// told. `None` if there is no card yet.
    pub fn card_space(&self, id: &str) -> Result<Option<(u64, Option<u64>)>, String> {
        let dir = self.folder.dir(id)?;
        let file = card(&dir, &read(&dir).unwrap_or_default()).1.unwrap_or_else(|| own_card(&dir));
        let mut file = match File::open(file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            file => file.map_err(failed)?,
        };
        let size = file.metadata().map_err(failed)?.len();
        // A phone that has the card may be writing, or have it to itself.
        Ok(match nemu_core::fat::space(&mut file) {
            Ok(Some((size, free))) => Some((size, Some(free))),
            _ => Some((size, None)),
        })
    }

    /// Copy a phone, with identifiers of its own, without its memory card. Returns the id of the
    /// copy, and whether there was a card that it does not have.
    pub fn duplicate(&self, id: &str, name: &str) -> Result<(String, bool), String> {
        let dir = self.folder.dir(id)?;
        let had = own_card(&dir).exists() || card(&dir, &read(&dir).unwrap_or_default()).1.is_some();
        let copy = || self.folder.copy(&dir, name);
        let id = match self.phone(self.handle(id)) {
            Some(phone) => {
                phone.save()?;
                phone.hold_storage(copy)
            }
            None => {
                let _lock = lock(&dir)?;
                storage::recover(&dir.join("state")).map_err(failed)?;
                copy()
            }
        }?;
        self.folder.look();
        Ok((id, had))
    }

    /// Delete the contents. The next start is one with the firmware files.
    pub fn erase(&self, id: &str) -> Result<(), String> {
        let dir = self.folder.dir(id)?;
        let erase = || {
            let was = self.folder.dir(id).ok().and_then(|dir| read(&dir)).unwrap_or_default();
            delete_all(&dir.join(ERASED)).map_err(failed)?;
            if flag(&was, "moving") {
                delete_all(&self.folder.before()).map_err(failed)?;
            }
            if dir.join("state").exists() {
                fs::rename(dir.join("state"), dir.join(ERASED)).map_err(failed)?;
            }
            for name in ["nor.bin", "rtc.bin"] {
                if dir.join(name).exists() {
                    fs::remove_file(dir.join(name)).map_err(failed)?;
                }
            }
            self.folder.edit(id, |d| {
                for key in ["packed", "sim_used", "failed", "moving"] {
                    d.insert(key.into(), false.into());
                }
            })?;
            delete_all(&dir.join(ERASED)).map_err(failed)
        };
        match self.phone(self.handle(id)) {
            Some(phone) => {
                phone.discard();
                phone.hold_storage(erase)?;
                phone.was_erased();
            }
            None => {
                let _lock = lock(&dir)?;
                erase()?;
            }
        }
        self.folder.look();
        Ok(())
    }

    /// Delete a phone, with its memory card. If it is open, it ends without being saved.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let dir = self.folder.dir(id)?;
        self.close(self.handle(id), false)?;
        let lock = lock(&dir)?;
        if read(&dir).is_some_and(|d| flag(&d, "moving")) {
            delete_all(&self.folder.before()).map_err(failed)?;
        }
        let done = remove(&dir, lock).map_err(failed);
        self.folder.look();
        done
    }

    /// A name like `wanted` that no phone has: "Snake phone", "Snake phone 2", "Snake phone 3".
    pub fn free_name(&self, wanted: &str) -> String {
        let dirs = self.folder.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        let names: Vec<_> = dirs.filter_map(|(_, dir)| Some(text(&read(&dir)?, "name").to_owned())).collect();
        let taken = |name: &str| names.iter().any(|n| n == name);
        let shorter = wanted.trim_end_matches(|c: char| c.is_ascii_digit()).strip_suffix(' ').unwrap_or(wanted);
        let base = if shorter.len() + 1 < wanted.len() && taken(shorter) { shorter } else { wanted };
        let mut names = std::iter::once(base.to_owned()).chain((2..).map(|i| format!("{base} {i}")));
        names.find(|name| !taken(name)).expect("there is always another number")
    }

    // ---- Models and their firmware ----

    /// The models that there are, with all that an app has to know about them.
    pub fn models(&self) -> Value {
        let number = |key: Key| Key::ALL.iter().position(|k| *k == key);
        let show = |model: &Model| {
            let keys: Map<_, _> = model::keys(model).map(|key| (key.name(), number(key).into())).collect();
            let [width, height] = model.display();
            json!({
                "model": model.model, "name": model.name, "width": width, "height": height, "keys": keys,
                "can": model::can(model), "identifiers": model::IDENTIFIERS, "firmware": self.firmware(model),
            })
        };
        models().iter().map(|m| show(m)).collect()
    }

    fn firmware(&self, model: &Model) -> Value {
        let (folder, bundled) = (self.folder.firmware(model), self.folder.bundled_firmware(model));
        // The copy that was made of a bundled file is not the user's.
        let size = |path: PathBuf| fs::metadata(path).ok().map(|m| m.len());
        let added = model.files.iter().any(|name| {
            let own = size(folder.join(name));
            own.is_some() && own != bundled.as_ref().and_then(|b| size(b.join(name)))
        });
        let there = |name: &String| bundled.is_some() || folder.join(name).exists();
        let files: Vec<_> = model.files.iter().map(|n| json!({"name": n, "there": there(n)})).collect();
        json!({"version": model.version, "added": added, "files": files})
    }

    /// Check these files and install the good ones; to `replace`, all or none. Returns what was
    /// wrong, one sentence in each line.
    pub fn install_firmware(&self, model: &str, paths: &[PathBuf], replace: bool) -> Result<String, String> {
        let model = &*known(model)?;
        let _lock = self.folder.lock()?;
        let staging = self.folder.data.join("firmware/new");
        delete_all(&staging).and_then(|()| fs::create_dir_all(&staging)).map_err(failed)?;
        let (mut problems, mut good) = (Vec::new(), Vec::new());
        for path in paths {
            let shown = path.file_name().unwrap_or_default().to_string_lossy();
            let name = shown.to_lowercase();
            let refusal = match model.files.iter().find(|f| f.to_lowercase() == name) {
                None => foreign(model, &name),
                Some(name) => match fs::read(path) {
                    Err(e) => format!("it cannot be read ({e})."),
                    Ok(bytes) if load_fpsx(&bytes).is_err() => "it is damaged.".into(),
                    Ok(bytes) => {
                        storage::replace(&staging.join(name), &bytes).map_err(failed)?;
                        good.push(name);
                        continue;
                    }
                },
            };
            problems.push(format!("{shown} was not added: {refusal}"));
        }
        good.sort();
        good.dedup();
        if replace && good.len() < model.files.len() {
            let all = model.files.len();
            problems.push(format!("The firmware was not replaced: that needs all {all} files. Nothing has changed."));
        } else {
            fs::create_dir_all(self.folder.firmware(model)).map_err(failed)?;
            for name in good {
                fs::rename(staging.join(name), self.folder.firmware(model).join(name)).map_err(failed)?;
            }
        }
        delete_all(&staging).map_err(failed)?;
        Ok(problems.join("\n"))
    }
}

/// The code of a phone's model. The first descriptions had none.
fn code(d: &Description) -> String {
    d.get("model").and_then(Value::as_str).map_or_else(|| model::first().model.clone(), Into::into)
}

// Setting up, all with the lock of the list.
impl Folder {
    fn create(&self, d: &Description) -> Result<String, String> {
        let id = random_id()?;
        let dir = self.root().join(&id);
        fs::create_dir_all(&dir).map_err(failed)?;
        write(&dir, d).inspect_err(|_| drop(fs::remove_dir_all(&dir)))?;
        Ok(id)
    }

    /// A copy of the phone in `from`, whose storage nobody writes now.
    fn copy(&self, from: &Path, name: &str) -> Result<String, String> {
        let old = read(from).ok_or("its description is damaged")?;
        let settings = Settings { identity: new_identity()?, fake_sim: flag(&old, "fake_sim"), fake_network: network(&old) };
        let mut d = old.clone();
        d.extend(describe(&*known(&code(&old))?, name, text(&old, "skin"), &settings));
        d.remove("card");
        d.remove("card_file");
        for key in ["sim_used", "packed"] {
            d.insert(key.into(), flag(&old, key).into());
        }
        if flag(&old, "moving") {
            return Err("its contents could not be moved yet".into());
        }
        let id = random_id()?;
        let dir = self.root().join(&id);
        let copy = dir.join(COPY);
        let made = (|| {
            fs::create_dir_all(&copy)?;
            // Nobody takes it for a leftover while it is locked.
            let lock = storage::lock(&dir).map_err(|e| e.unwrap_or_else(|| io::ErrorKind::WouldBlock.into()))?;
            if let Some(saved) = saved_dir(from) {
                copy_saved(&saved, &copy)?;
            }
            storage::replace(&dir.join(FILE), &serde_json::to_vec_pretty(&d)?)?;
            fs::rename(&copy, dir.join("state"))?;
            storage::sync_folder(&dir)?;
            drop(lock);
            Ok(())
        })();
        made.map_err(|e| {
            let _ = fs::remove_dir_all(&dir);
            failed(e)
        })?;
        Ok(id)
    }

    /// Finish what was going on in the folder of a phone.
    fn tidy(&self, dir: &Path, lock: File) -> Result<(), String> {
        let state = dir.join("state");
        storage::recover(&state).map_err(failed)?;
        if dir.join(DELETED).exists() || dir.join(COPY).exists() {
            return remove(dir, lock).map_err(failed);
        }
        delete_all(&dir.join(ERASED)).map_err(failed)?;
        if read(dir).is_some() {
            return Ok(());
        }
        // A storage without a description is still the user's phone, and so is a memory card.
        let desktop = Settings::read(dir).ok().flatten();
        if saved_dir(dir).is_none() && desktop.is_none() && !dir.join("card.img").exists() {
            return match state.join("nor.bin").exists() {
                true => Err("this is not a complete phone; nothing was changed".into()),
                false => remove(dir, lock).map_err(failed),
            };
        }
        let settings = match desktop {
            Some(settings) => settings,
            None => Settings { identity: new_identity()?, fake_sim: false, fake_network: true },
        };
        self.adopt(dir, &model::first().name, &settings)
    }

    /// Describe a phone that was used without a description.
    fn adopt(&self, dir: &Path, name: &str, settings: &Settings) -> Result<(), String> {
        let mut d = describe(&model::first(), name, BUILT_IN, settings);
        let saved = saved_dir(dir).and_then(|s| fs::metadata(s.join("rtc.bin")).ok()?.modified().ok());
        let used = saved.map_or(0, milliseconds);
        d.insert("used".into(), used.into());
        d.insert("started".into(), used.into());
        d.insert("sim_used".into(), settings.fake_sim.into());
        write(dir, &d)
    }

    /// The phones of the window that came before this app: folders with a `phone.txt`.
    fn take_desktop_phones(&self) -> Result<(), String> {
        for entry in fs::read_dir(&self.data).map_err(failed)?.flatten() {
            let dir = entry.path();
            if !entry.file_type().is_ok_and(|t| t.is_dir()) || !dir.join("phone.txt").exists() {
                continue;
            }
            // The window may be open. Then the next start takes it.
            let Ok(lock) = storage::lock(&dir) else { continue };
            storage::recover(&dir.join("state")).map_err(failed)?;
            if let Some(settings) = Settings::read(&dir)?.filter(|_| read(&dir).is_none()) {
                let name = entry.file_name();
                let model = model::first();
                self.adopt(&dir, name.to_str().filter(|n| *n != model.model).unwrap_or(&model.name), &settings)?;
            }
            drop(lock); // Windows does not move a folder with an open file
            fs::create_dir_all(self.root()).map_err(failed)?;
            fs::rename(&dir, self.root().join(random_id()?)).map_err(failed)?;
        }
        Ok(())
    }

    /// The phone of an Android app that knew only one becomes the first. If this is killed or
    /// fails, the next start does the rest. Until then it is there, but cannot start.
    fn take_app_state(&self, legacy: Legacy) -> Result<(), String> {
        storage::recover(&self.before()).map_err(failed)?;
        let waits = self.before().exists();
        let mut begun = None;
        for (_, dir) in self.dirs() {
            let Some(mut d) = read(&dir).filter(|d| flag(d, "moving")) else { continue };
            if waits {
                begun = Some((dir, d));
            } else {
                d.insert("moving".into(), false.into()); // killed just after the move
                write(&dir, &d)?;
            }
        }
        if !waits {
            return Ok(());
        }
        let (dir, mut d) = match begun {
            Some(begun) => begun,
            None => {
                let skin = legacy.skin.as_deref().unwrap_or(BUILT_IN);
                let mut d = describe(&model::first(), &model::first().name, skin, &Settings { identity: new_identity()?, fake_sim: false, fake_network: true });
                let started = if legacy.started { now() } else { 0 };
                d.insert("started".into(), started.into());
                d.insert("failed".into(), legacy.failed.into());
                d.insert("moving".into(), true.into());
                let id = self.create(&d)?;
                (self.root().join(id), d)
            }
        };
        if let Err(e) = self.move_before(&dir, &mut d) {
            eprintln!("the phone in app_state was not moved: {e}");
        }
        Ok(())
    }
}

/// 32 hexadecimal digits.
fn random_id() -> Result<String, String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("random numbers: {e}"))?;
    Ok(bytes.map(|b| format!("{b:02x}")).concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = "RM-561";
    const NAME: &str = "Nokia 2700 classic";
    use crate::storage::testing::*;

    fn phones(temp: &Temp) -> Phones {
        Phones::new(&temp.0, None, Legacy::default()).unwrap()
    }

    /// The names, or something else.
    fn all(phones: &Phones, key: &str) -> Vec<Value> {
        phones.list().as_array().unwrap().iter().map(|p| p[key].clone()).collect()
    }

    fn dir(temp: &Temp, id: &str) -> PathBuf {
        temp.0.join("phones").join(id)
    }

    fn first_byte(state: &Path) -> u8 {
        let mut byte = [0];
        io::Read::read_exact(&mut File::open(state.join("nor.bin")).unwrap(), &mut byte).unwrap();
        byte[0]
    }

    #[test]
    fn a_change_keeps_what_it_does_not_know() {
        let temp = Temp::new("change");
        let phones = phones(&temp);
        let id = phones.add(MODEL, "Work", "skin").unwrap();
        let file = dir(&temp, &id).join(FILE);
        let mut d = read(&dir(&temp, &id)).unwrap();
        d.insert("from_the_future".into(), json!([1]));
        write(&dir(&temp, &id), &d).unwrap();
        let fields = |v: Value| v.as_object().unwrap().clone();
        phones.change(&id, &fields(json!({"name": "Snake", "fakeSim": false, "imei": "0044"}))).unwrap();
        let shown = &phones.list()[0];
        assert_eq!((&shown["name"], &shown["fakeSim"], &shown["imei"]), (&json!("Snake"), &json!(false), &json!("0044")));
        assert!(fs::read_to_string(&file).unwrap().contains("from_the_future"));
        for bad in [json!({"name": 1}), json!({"used": 5}), json!({"fakeSim": "no"})] {
            assert!(phones.change(&id, &fields(bad)).is_err());
        }
    }

    #[test]
    fn a_phone_of_a_later_nemu_is_left_alone() {
        let temp = Temp::new("model");
        let phones = phones(&temp);
        assert!(phones.add("NHM-5", "Old", "skin").is_err());
        fake(&dir(&temp, "x").join("state"), 1);
        fs::write(dir(&temp, "x").join(FILE), "{\"model\": \"NHM-5\", \"name\": \"Old\"}").unwrap();
        assert_eq!((all(&phones, "model"), all(&phones, "canStart")), (vec![json!("NHM-5")], vec![json!(false)]));
        assert!(phones.open("x").unwrap_err().contains("NHM-5"));
        assert_eq!(all(&self::phones(&temp), "name"), ["Old"]);
    }

    #[test]
    fn a_card_stays_in_or_out_and_its_space_is_known() {
        let temp = Temp::new("cards");
        let phones = phones(&temp);
        let id = phones.add(MODEL, "Work", "skin").unwrap();
        let object = |value: Value| value.as_object().unwrap().clone();
        assert_eq!((phones.list()[0]["card"].clone(), phones.card_space(&id).unwrap()), (json!(false), None));
        drop(storage::open_card(&own_card(&dir(&temp, &id))).unwrap());
        assert_eq!((all(&phones, "card"), all(&phones, "ownCard")), (vec![json!(true)], vec![json!(true)]));
        let (size, free) = phones.card_space(&id).unwrap().unwrap();
        assert!(size > 1_000_000_000 && free == Some(size - 4096), "{size} {free:?}");

        let handle = phones.open(&id).unwrap();
        let phone = phones.phone(handle).unwrap();
        let until = |inside| while phone.status().card != inside { std::thread::sleep(Duration::from_millis(1)) };
        phones.change(&id, &object(json!({"card": false}))).unwrap();
        until(false);
        // A file of another kind is not touched.
        let photo = temp.0.join("photo.jpg");
        fs::write(&photo, [7; 1000]).unwrap();
        assert!(storage::open_card(&photo).unwrap_err().contains("not the image"));
        phones.change(&id, &object(json!({"card": true, "cardFile": photo.to_str().unwrap()}))).unwrap();
        until(true);
        assert_eq!(phones.card_space(&id).unwrap(), Some((1000, None)));
        assert_eq!(fs::read(&photo).unwrap(), [7; 1000]);
        phones.close(handle, false).unwrap();
        assert_eq!(all(&self::phones(&temp), "cardFile"), [photo.to_str().unwrap()]);
        phones.delete(&id).unwrap();
        assert!(photo.exists());
    }

    #[test]
    fn an_id_leads_nowhere_else() {
        let temp = Temp::new("id");
        let phones = phones(&temp);
        let id = phones.add(MODEL, "Work", "skin").unwrap();
        for bad in ["..", "", ".", "../phones", &format!("../phones/{id}"), "nothing"] {
            assert!(phones.delete(bad).is_err() && phones.open(bad).is_err(), "{bad}");
        }
        assert_eq!(all(&phones, "id"), [json!(id)]);
    }

    #[test]
    fn free_names() {
        let temp = Temp::new("names");
        let phones = phones(&temp);
        for name in ["Snake", "Snake 2", "Nokia 3310"] {
            phones.add(MODEL, name, "skin").unwrap();
        }
        for (wanted, free) in [("Work", "Work"), ("Snake", "Snake 3"), ("Snake 2", "Snake 3"), ("Nokia 3310", "Nokia 3310 2")] {
            assert_eq!(phones.free_name(wanted), free);
        }
    }

    #[test]
    fn a_copy_is_another_phone_with_the_same_contents() {
        let temp = Temp::new("copy");
        let phones = phones(&temp);
        let id = phones.add(MODEL, "Work", "skin").unwrap();
        fake(&dir(&temp, &id).join("state"), 7);
        let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options().write(true).open(dir(&temp, &id).join("state/rtc.bin")).unwrap().set_modified(then).unwrap();
        fs::write(dir(&temp, &id).join("card.img"), "photos").unwrap();
        // Also while it is open.
        for open in [false, true] {
            if open {
                phones.open(&id).unwrap();
            }
            let (copy, without_card) = phones.duplicate(&id, "Copy").unwrap();
            assert!(without_card);
            assert_eq!(first_byte(&dir(&temp, &copy).join("state")), 7);
            let time = fs::metadata(dir(&temp, &copy).join("state/rtc.bin")).unwrap().modified().unwrap();
            assert_eq!(time, then, "or its clock would be behind");
            assert!(!dir(&temp, &copy).join("card.img").exists());
            let list = phones.list();
            let find = |id: &str| list.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
            assert_eq!(find(&copy)["name"], "Copy");
            assert_ne!(find(&copy)["bluetooth"], find(&id)["bluetooth"]);
        }
    }

    #[test]
    fn what_was_killed_is_no_phone_and_a_storage_always_is() {
        let temp = Temp::new("killed");
        let root = temp.0.join("phones");
        // While it was copied, before and after its description, and while it was deleted.
        fake(&root.join("copying/copy"), 1);
        fake(&root.join("copied/copy"), 1);
        fs::write(root.join("copied").join(FILE), "{\"name\": \"Copy\"}").unwrap();
        fake(&root.join("deleted/deleted"), 1);
        fs::write(root.join("deleted").join(FILE), "{}").unwrap();
        fs::create_dir_all(root.join("deleting/deleted")).unwrap();
        fake(&root.join("deleting/state"), 1);
        fs::create_dir_all(root.join("empty")).unwrap();
        // These have contents.
        fake(&root.join("no-description/state"), 2);
        fake(&root.join("damaged/state"), 3);
        fs::write(root.join("damaged").join(FILE), "{\"name\": ").unwrap();
        fake(&root.join("in-a-save/state.old"), 4);
        fake(&root.join("in-a-save/state.new"), 5);
        fs::create_dir_all(root.join("half/state")).unwrap();
        fs::write(root.join("half/state/nor.bin"), "half").unwrap();

        let phones = phones(&temp);
        let mut ids = all(&phones, "id");
        ids.sort_by_key(|id| id.to_string());
        assert_eq!(ids, ["damaged", "in-a-save", "no-description"]);
        assert_eq!(first_byte(&root.join("in-a-save/state")), 5);
        assert!(root.join("half/state/nor.bin").exists(), "nobody knows what it is");
        let mut left: Vec<_> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["damaged", "half", "in-a-save", "no-description"]);
    }

    #[test]
    fn the_phone_of_the_first_android_app_moves_whenever_it_is_killed() {
        for killed in ["never", "before the move", "after the move"] {
            let temp = Temp::new("app-state");
            let before = temp.0.join("app_state");
            fake(&before, 9);
            let legacy = || Legacy { skin: Some("mine".into()), started: true, failed: false };
            if killed != "never" {
                let d = json!({"name": "Mine", "skin": "mine", "moving": true, "used": 5, "started": 5});
                fs::create_dir_all(dir(&temp, "x")).unwrap();
                write(&dir(&temp, "x"), d.as_object().unwrap()).unwrap();
            }
            if killed == "after the move" {
                fs::rename(&before, dir(&temp, "x").join("state")).unwrap();
            }
            for _ in 0..2 {
                let phones = Phones::new(&temp.0, None, legacy()).unwrap();
                let list = phones.list();
                assert_eq!(list.as_array().unwrap().len(), 1, "{killed}");
                assert_eq!((&list[0]["skin"], &list[0]["fakeSim"] == &json!(true)), (&json!("mine"), false), "{killed}");
                let dir = dir(&temp, list[0]["id"].as_str().unwrap());
                assert_eq!(first_byte(&dir.join("state")), 9, "{killed}");
                assert!(!flag(&read(&dir).unwrap(), "moving") && !before.exists());
            }
        }
    }

    #[test]
    fn the_phones_of_the_first_window_are_taken_over() {
        let temp = Temp::new("window");
        // One that was saved, and one that was opened from a copy of the app's folder.
        let made: Vec<_> = [("RM-561", "state"), ("Pixel", "")]
            .map(|(name, state)| {
                fake(&temp.0.join(name).join(state), 6);
                Storage::open(&temp.0.join(name)).unwrap().settings().unwrap()
            })
            .into();
        let used = Storage::open(&temp.0.join("RM-561")).unwrap();
        assert_eq!(all(&phones(&temp), "name"), ["Pixel"], "a window has the other one");
        drop(used);
        let phones = phones(&temp);
        assert!(described(&taken_over(&temp.0).unwrap()).is_some_and(|s| made.iter().any(|m| m.identity == s.identity)));
        let mut names = all(&phones, "name");
        names.sort_by_key(|n| n.to_string());
        assert_eq!(names, [NAME, "Pixel"]);
        let list = phones.list();
        for settings in made {
            let imei = settings.identity.imei.unwrap().to_string();
            let phone = list.as_array().unwrap().iter().find(|p| p["imei"] == imei).expect("it keeps its identity");
            assert_eq!(phone["hasStorage"], true);
        }
    }

    #[test]
    fn erasing_keeps_the_card_and_deleting_leaves_nothing() {
        let temp = Temp::new("erase");
        let phones = phones(&temp);
        let id = phones.add(MODEL, "Work", "skin").unwrap();
        let dir = dir(&temp, &id);
        for open in [false, true] {
            fake(&dir.join("state"), 1);
            fake(&dir, 2);
            fs::write(dir.join("card.img"), "photos").unwrap();
            let handle = if open { phones.open(&id).unwrap() } else { 0 };
            phones.erase(&id).unwrap();
            assert_eq!(phones.list()[0]["hasStorage"], false);
            assert!(dir.join("card.img").exists() && !dir.join(ERASED).exists());
            assert_eq!(phones.phone(handle).is_some(), open);
        }
        let handle = phones.handle(&id);
        phones.delete(&id).unwrap();
        assert!(!dir.exists() && phones.phone(handle).is_none());
        assert_eq!(phones.list(), json!([]));
    }

    #[test]
    fn two_processes_share_the_phones() {
        let temp = Temp::new("two");
        let (one, other) = (phones(&temp), phones(&temp));
        let seen = other.wait(0, Duration::ZERO);
        let id = one.add(MODEL, "Work", "skin").unwrap();
        let now = other.wait(seen, Duration::from_secs(5));
        assert_ne!(now, seen);
        assert_eq!(other.wait(now, Duration::ZERO), now, "nothing new");

        let handle = one.open(&id).unwrap();
        assert!(one.open(&id).unwrap_err().contains("open already"));
        assert!(other.open(&id).unwrap_err().contains("another Nemu"));
        for refused in [other.erase(&id), other.delete(&id), other.duplicate(&id, "Copy").map(drop)] {
            assert!(refused.unwrap_err().contains("another Nemu"));
        }
        assert_ne!(other.wait(now, Duration::from_secs(5)), now, "it is open now");
        assert_eq!((all(&other, "open"), all(&other, "handle")), (vec![json!(true)], vec![json!(0)]));
        // A name can be changed anywhere.
        other.change(&id, json!({"name": "Home"}).as_object().unwrap()).unwrap();
        assert_eq!(all(&one, "name"), ["Home"]);

        one.close(handle, true).unwrap();
        one.close(handle, true).unwrap();
        assert!(one.phone(handle).is_none());
        let again = other.open(&id).unwrap();
        assert!(other.phone(again).is_some());
    }

    #[test]
    fn the_phone_in_the_app_is_made_once() {
        let (temp, app) = (Temp::new("packed"), Temp::new("packed-app"));
        fake(&app.0.join("state"), 8);
        let new = || Phones::new(&temp.0, Some(&app.0), Legacy::default()).unwrap();
        let phones = new();
        let id = all(&phones, "id")[0].as_str().unwrap().to_owned();
        assert!(!dir(&temp, &id).join("state").exists(), "not before it is needed");
        assert_eq!(phones.list()[0]["canStart"], true);
        phones.folder.prepare(&dir(&temp, &id)).unwrap();
        assert_eq!(first_byte(&dir(&temp, &id).join("state")), 8);
        phones.delete(&id).unwrap();
        assert_eq!(new().list(), json!([]), "it does not come back");
    }

    #[test]
    fn wrong_firmware_is_refused_with_the_reason() {
        let temp = Temp::new("firmware");
        let phones = phones(&temp);
        let folder = temp.0.join("chosen");
        fs::create_dir_all(&folder).unwrap();
        let paths: Vec<_> = ["RM561__09.98.mcusw", "rm561__09.97.mcusw", "rm-356_1.0.mcusw", "holiday.jpg"]
            .map(|name| {
                fs::write(folder.join(name), "text").unwrap();
                folder.join(name)
            })
            .into();
        let problems = phones.install_firmware(MODEL, &paths, true).unwrap();
        let expected = [
            "RM561__09.98.mcusw was not added: it is damaged.",
            "rm561__09.97.mcusw was not added: Nemu needs the .mcusw, .ppm_mh and .image_mh_blac of version 9.98.",
            "rm-356_1.0.mcusw was not added: it is for another phone (RM-356).",
            "holiday.jpg was not added: it is not one of the 3 firmware files.",
            "The firmware was not replaced: that needs all 3 files. Nothing has changed.",
        ];
        assert_eq!(problems.lines().collect::<Vec<_>>(), expected);
        let shown = phones.firmware(&model::first());
        assert!(shown["files"].as_array().unwrap().iter().all(|f| f["there"] == false) && shown["added"] == false);
    }
}
