//! The user's phones on the disk, for an app that shows them all. The format is that of the
//! Android app:
//!
//! | In the data folder | Content |
//! |---|---|
//! | `phones/<id>/phone.json` | name, skin, identifiers and so on; keys that are not known here stay |
//! | `phones/<id>/state` and the rest | see `storage.rs` |
//! | `phones/<id>/log.jsonl` | what the phone sent and got, see `phones/log.rs` |
//! | `firmware` | see `firmware.rs` |
//! | `phones.lock` | locked while anything in the list changes |
//!
//! Nothing is kept in memory, so several processes can share the folder. Beside `state` there may
//! be `deleted` or `copy`: then the folder is no phone, it is being deleted or not copied
//! completely. `erased` is what an erased phone had.

use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use nemu_firmware::colour;
use nemu_group::PhoneEntry;
use serde_json::{json, Map, Value};

use crate::system::{self, Lock};
use crate::device::Chosen;
use crate::downloads;
use crate::sharing::{Membership, Sharing};
use crate::code;
use crate::complain::complain;
use crate::phone::{milliseconds, Files, Owner, Phone};
use crate::firmware::{Added, Firmware, From, Store};
use crate::model::{self, known, models, Board, Model};
use crate::Key;
use crate::storage::{self, complete, new_identity, reason, saved_dir, Settings, Storage};
use crate::phone::{SnapshotError, SnapshotInfo};

mod calls;
mod export;
mod games;
mod card_image;
mod hardware;
mod log;
mod packages;
mod mail;
mod midlets;

pub use export::{Progress, Stopped};
pub use midlets::Apps;
pub(crate) use export::stop;
pub use packages::list_installers;
pub(crate) use mail::Mail;
pub(crate) use mail::multimedia::Centre;
pub(crate) use mail::hub::{Hub, Sending};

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

/// What the user chose for the Net Monitor: nothing at all when the key is missing or null, which
/// is how a phone whose choice nobody ever made reads.
fn monitor_choice(d: &Description) -> Option<bool> {
    d.get("net_monitor").and_then(|value| match value { Value::Null => None, value => value.as_bool() })
}

fn number(d: &Description, key: &str) -> u64 {
    d.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// The names in the file, by those in [`Phones::list`] and [`Phones::change`].
const FIELDS: [(&str, &str); 25] = [
    ("name", "name"),
    ("skin", "skin"),
    ("fakeSim", "fake_sim"),
    ("fakeNetwork", "fake_network"),
    ("internet", "internet"),
    ("httpsProxy", "https_proxy"),
    ("simplifyPages", "simplify_pages"),
    ("netMonitor", "net_monitor"),
    ("imei", "imei"),
    ("bluetooth", "bluetooth"),
    ("serial", "serial"),
    ("longSerial", "long_serial"),
    ("card", "card"),
    ("cardFile", "card_file"),
    ("adapter", "adapter"),
    ("batteryLevel", "battery_level"),
    ("batteryVoltage", "battery_voltage"),
    ("batteryTemperature", "battery_temperature"),
    ("charger", "charger"),
    ("headset", "headset_mode"),
    ("signal", "signal"),
    ("signalLevel", "signal_level"),
    // Sending through the real SIM of the device, and taking what comes in, see `mail.rs`.
    ("realOutgoing", "real_outgoing"),
    ("realIncoming", "real_incoming"),
    // Answering the purchase texts of preinstalled games, see `games.rs`.
    ("gameUnlocks", "answer_games"),
];

/// The phone's date is still that of the factory: see [`Owner::needs_date`].
const NEEDS_DATE: &str = "needs_date";

/// Those that can be null, and from where to where the numbers go.
const CHOICES: [(&str, i64, i64); 5] =
    [("batteryLevel", 0, 100), ("batteryVoltage", 0, 6500), ("batteryTemperature", -40, 120), ("signal", 0, 4), ("signalLevel", -120, -40)];

/// Can this field have this value?
fn fits(name: &str, value: &Value) -> bool {
    match name {
        "fakeSim" | "fakeNetwork" | "internet" | "httpsProxy" | "simplifyPages" | "card" | "realOutgoing" | "realIncoming" | "gameUnlocks" => value.is_boolean(),
        // a null is also a choice: it takes the choice back, so the phone's own value shows
        "netMonitor" => value.is_boolean() || value.is_null(),
        "charger" | "headset" => value.is_boolean() || value.is_null(),
        _ => match CHOICES.iter().find(|c| c.0 == name) {
            Some(&(_, least, most)) => value.is_null() || value.as_i64().is_some_and(|n| (least..=most).contains(&n)),
            None => value.is_string(),
        },
    }
}

/// Old false was the default, not a choice to unplug. The new key also keeps an explicit null.
fn headset(d: &Description) -> Option<bool> {
    match d.get("headset_mode") {
        Some(value) => value.as_bool(),
        None => flag(d, "headset").then_some(true),
    }
}

/// What the user has chosen for its battery, its charger, its headset and its signal.
fn chosen(d: &Description) -> Chosen {
    fn number<T: TryFrom<i64>>(d: &Description, key: &str) -> Option<T> {
        d.get(key)?.as_i64()?.try_into().ok()
    }
    Chosen {
        percent: number(d, "battery_level"),
        millivolts: number(d, "battery_voltage"),
        celsius: number(d, "battery_temperature"),
        charger: d.get("charger").and_then(Value::as_bool),
        headset: headset(d),
        bars: number(d, "signal"),
        dbm: number(d, "signal_level"),
    }
}

fn set_identity(d: &mut Description, settings: &Settings) {
    let mut set = |key: &str, value: Option<String>| d.insert(key.into(), value.unwrap_or_default().into());
    set("imei", settings.identity.imei.map(|v| v.to_string()));
    set("bluetooth", settings.identity.bluetooth.map(|v| v.to_string()));
    set("serial", settings.identity.serial.map(|v| v.to_string()));
    set("long_serial", settings.identity.long_serial.map(|v| v.to_string()));
}

/// The firmware that a phone has, or will have after its first start. All but `set` stays if the
/// user removes that firmware.
fn set_firmware(d: &mut Description, firmware: &Firmware) {
    d.insert("set".into(), firmware.id[..].into());
    d.insert("firmware".into(), firmware.version[..].into());
    d.insert("languages".into(), firmware.languages[..].into());
    d.insert("content".into(), firmware.content[..].into());
}

/// A description with everything that a new phone has, but its firmware.
fn describe(model: &str, name: &str, skin: &str, settings: &Settings) -> Description {
    let mut d = Description::new();
    d.insert("name".into(), name.into());
    d.insert("model".into(), model.into());
    d.insert("skin".into(), skin.into());
    d.insert("fake_sim".into(), settings.fake_sim.into());
    d.insert("fake_network".into(), settings.fake_network.into());
    d.insert("internet".into(), settings.internet.into());
    d.insert("https_proxy".into(), settings.https_proxy.into());
    d.insert("simplify_pages".into(), settings.simplify_pages.into());
    if let Some(on) = settings.net_monitor {
        d.insert("net_monitor".into(), on.into());
    }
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

/// The USB adapter that is its Bluetooth.
fn adapter(d: &Description) -> Option<String> {
    Some(text(d, "adapter")).filter(|a| !a.is_empty()).map(Into::into)
}

/// What the phone reads at its start. It keeps what it has for a part that it cannot take.
fn settings(d: &Description) -> Settings {
    let identity = nemu_family_rap::identity::Identity {
        imei: text(d, "imei").parse().ok(),
        bluetooth: text(d, "bluetooth").parse().ok(),
        serial: text(d, "serial").parse().ok(),
        long_serial: text(d, "long_serial").parse().ok(),
    };
    // Keep the chosen network value even without a SIM, so a snapshot can restore it exactly.
    let fake_sim = flag(d, "fake_sim");
    Settings { identity, fake_sim, fake_network: network(d), internet: flag(d, "internet"), adapter: adapter(d), https_proxy: flag(d, "https_proxy"), simplify_pages: flag(d, "simplify_pages"), net_monitor: monitor_choice(d) }
}

fn read(dir: &Path) -> Option<Description> {
    storage::apply_snapshot_settings(dir).ok()?;
    read_raw(dir)
}

fn read_raw(dir: &Path) -> Option<Description> {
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

/// The bytes that a file really takes, without its holes where the system tells.
fn used(file: &fs::Metadata) -> u64 {
    #[cfg(unix)]
    return file.len().min(512 * std::os::unix::fs::MetadataExt::blocks(file));
    #[cfg(not(unix))]
    return file.len();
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
fn remove(dir: &Path, lock: Lock) -> io::Result<()> {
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
    for name in ["nor.bin", "rtc.bin", "nor.hashes", storage::SIM] {
        let source = from.join(name);
        if !["nor.bin", "rtc.bin"].contains(&name) && !source.exists() {
            continue;
        }
        fs::copy(&source, to.join(name))?;
        let copy = File::options().write(true).open(to.join(name))?;
        copy.set_modified(fs::metadata(&source)?.modified()?)?;
        copy.sync_all()?;
    }
    storage::sync_folder(to)
}

fn lock(dir: &Path) -> Result<Lock, String> {
    storage::lock(dir).map_err(|e| e.map_or("this phone is open in another Nemu".into(), failed))
}

/// Does a window have this phone, here or in another process?
fn is_open(dir: &Path) -> bool {
    system::is_locked(&dir.join("lock"))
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
    /// For compiled code, if the app gave a private folder.
    code: Option<Arc<code::Cache>>,
    sharing: Arc<Sharing>,
    /// For calls between the phones here.
    exchange: Arc<calls::Exchange>,
    /// What waits for each phone, from the last time the list was asked for, and what its mail
    /// folder looked like then. Read again only when that changed.
    waiting: Mutex<HashMap<String, ([u64; 2], Value)>>,
}

impl Folder {
    fn root(&self) -> PathBuf {
        self.data.join("phones")
    }

    fn lock(&self) -> Result<Lock, String> {
        system::lock(&self.data.join("phones.lock")).map_err(failed)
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
        let _settings = storage::settings_lock(&dir).map_err(failed)?;
        storage::apply_snapshot_settings_locked(&dir).map_err(failed)?;
        let mut d = read_raw(&dir).ok_or("its description is damaged")?;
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
            (time(mail::BOX), time(mail::multimedia::BOX)).hash(&mut h); // what waits for it
        }
        for code in self.codes() {
            self.store().list(&code).iter().for_each(|f| (&f.id, f.products.len()).hash(&mut h));
            self.catalog().stamps(&code).hash(&mut h);
        }
        let now = h.finish();
        let mut seen = self.seen.lock().unwrap();
        if seen.0 != now {
            *seen = (now, seen.1 + 1);
            self.bell.notify_all();
        }
    }

    fn code(&self, id: &str) -> Option<code::Place> {
        code::Place::new(self.code.as_ref()?, id)
    }

    fn before(&self) -> PathBuf {
        self.data.join("app_state")
    }

    fn store(&self) -> Store {
        Store { folder: self.data.join("firmware"), models: self.models() }
    }

    /// The firmware for a start without contents.
    fn firmware(&self, d: &Description) -> Result<Firmware, String> {
        let set = self.store().list(&code(d)).into_iter().find(|f| f.id == text(d, "set"));
        set.ok_or_else(|| match text(d, "firmware") {
            "" => format!("there is no firmware for the {}", code(d)),
            version => format!("its firmware {version} is not there any more"),
        })
    }

    fn recognise_all(&self) {
        for (id, dir) in self.dirs() {
            let Ok(_lock) = storage::lock(&dir) else { continue }; // it is on
            if let Err(e) = self.recognise(&dir) {
                complain(format_args!("phone {id}: {e}"));
            }
        }
    }

    /// Find out which firmware a phone has whose description does not say it: it is in its flash.
    /// One without contents gets the newest.
    fn recognise(&self, dir: &Path) -> Result<(), String> {
        let Some(mut d) = read(dir).filter(|d| text(d, "set").is_empty()) else { return Ok(()) };
        let before = d.clone();
        let sets = self.store().list(&code(&d));
        if !Self::has_storage(dir, &d) {
            // not if it had one that the user has removed
            if let Some(newest) = sets.first().filter(|_| !d.contains_key("content")) {
                set_firmware(&mut d, newest);
            }
        } else if !d.contains_key("content") {
            // it may not be unpacked or moved yet
            let packed = || flag(&d, "packed").then(|| self.bundled_state()).flatten();
            let Some(saved) = saved_dir(dir).or_else(packed) else { return Ok(()) };
            let flash = fs::read(saved.join("nor.bin")).map_err(failed)?;
            let model = self.models().into_iter().find(|m| m.model == code(&d));
            let found = model.map_or_else(Default::default, |model| model.firmware_in(&flash));
            for (key, value) in ["firmware", "languages", "content"].into_iter().zip(found) {
                d.insert(key.into(), value.into());
            }
        }
        let same = |f: &&Firmware| [&f.version, &f.languages, &f.content] == ["firmware", "languages", "content"].map(|key| text(&d, key));
        if let Some(set) = sets.iter().find(same) {
            set_firmware(&mut d, set);
        }
        if d == before { Ok(()) } else { write(dir, &d) }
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
        Ok(())
    }
}

/// Keeps the description of an open phone up to date.
struct Keeper {
    folder: Arc<Folder>,
    id: String,
}

impl Owner for Keeper {
    fn settings(&self) -> Result<Settings, String> {
        let dir = self.folder.dir(&self.id)?;
        let description = read(&dir).ok_or("its description is damaged")?;
        Ok(settings(&description))
    }

    fn took_monitor(&self, held: bool) {
        // Only the choice that was applied goes: one made again meanwhile is a new wish.
        if let Err(e) = self.folder.edit(&self.id, |d| {
            if d.get("net_monitor").is_some_and(|v| v == &serde_json::json!(held)) {
                drop(d.remove("net_monitor"));
            }
        }) {
            complain(format_args!("{}: {e}", self.id));
        }
    }

    fn restored_settings(&self, restored: storage::SnapshotSettings) -> Result<Settings, String> {
        let description = self.folder.edit(&self.id, |d| {
            d.insert("fake_sim".into(), restored.fake_sim.into());
            d.insert("fake_network".into(), restored.fake_network.into());
        })?;
        Ok(settings(&description))
    }

    fn boots(&self) -> Result<Settings, String> {
        let dir = self.folder.dir(&self.id)?;
        self.folder.prepare(&dir)?;
        // A new 3310 has the logo of Nemu's network. One from before gets it in a message, once.
        let (mut logo, used) = (false, saved_dir(&dir).is_some());
        let d = self.folder.edit(&self.id, |d| {
            if !flag(d, "logo") && self.folder.model(d).is_ok_and(|m| matches!(m.board, Board::Dct3(_))) {
                d.insert("logo".into(), true.into());
                logo = used;
            }
            self.folder.set_number(&self.id, d);
            d.insert("started".into(), now().into());
            d.insert("used".into(), now().into());
            if flag(d, "fake_sim") {
                d.insert("sim_used".into(), true.into());
            }
        })?;
        if logo {
            // a full box is no reason not to start
            let _ = self.folder.send(&self.id, Some(vec![nemu_family_dct3::logo_message()]));
        }
        Ok(settings(&d))
    }

    fn firmware(&self) -> Result<Vec<PathBuf>, String> {
        let d = read(&self.folder.dir(&self.id)?).ok_or("its description is damaged")?;
        Ok(self.folder.store().files(&self.folder.firmware(&d)?))
    }

    fn authorities(&self) -> Option<String> {
        let d = read(&self.folder.dir(&self.id).ok()?)?;
        self.folder.store().authorities(&self.folder.firmware(&d).ok()?)
    }

    fn model(&self) -> Result<Arc<Model>, String> {
        self.folder.model(&read(&self.folder.dir(&self.id)?).ok_or("its description is damaged")?)
    }

    fn jit(&self) -> bool {
        self.folder.jit.load(Ordering::Relaxed)
    }

    fn range(&self) -> Option<(Membership, String)> {
        let d = read(&self.folder.dir(&self.id).ok()?)?;
        Some((self.folder.sharing.place()?, text(&d, "name").into()))
    }

    fn met(&self, addresses: &[Ipv4Addr]) {
        self.folder.sharing.met(addresses);
    }

    fn needs_date(&self) -> bool {
        self.folder.dir(&self.id).ok().and_then(|dir| read(&dir)).is_some_and(|d| flag(&d, NEEDS_DATE))
    }

    fn has_date(&self) {
        if let Err(e) = self.folder.edit(&self.id, |d| drop(d.remove(NEEDS_DATE))) {
            complain(format_args!("{}: {e}", self.id));
        }
    }

    fn names(&self) -> Vec<(String, String)> {
        self.folder.names(&self.id)
    }

    fn number(&self) -> Option<String> {
        self.folder.dir(&self.id).ok().and_then(|dir| read(&dir)).map(|d| text(&d, "number").to_owned())
    }

    fn stations(&self) -> Vec<crate::radio::Station> {
        crate::radio::stations(&self.folder.data)
    }

    fn phone_id(&self) -> [u8; 16] {
        mail::id_bytes(&self.id).unwrap_or([0; 16])
    }

    fn directory(&self, remote: &[PhoneEntry]) -> (Vec<PhoneEntry>, Vec<PhoneEntry>) {
        self.folder.directory(remote)
    }

    fn mail(&self) -> Option<Mail> {
        Mail::new(self.folder.clone(), &self.id)
    }

    fn hub(&self) -> Option<Hub> {
        Hub::new(&self.folder, &self.id)
    }

    fn quick_start(&self) -> bool {
        self.folder.quick_start.load(Ordering::Relaxed)
    }

    fn code(&self) -> Option<code::Place> {
        self.folder.code(&self.id)
    }

    fn started(&self, well: bool) {
        let before = self.folder.dir(&self.id).ok().and_then(|dir| read(&dir)).map(|d| flag(&d, "failed"));
        if before != Some(!well) {
            let done = self.folder.edit(&self.id, |d| drop(d.insert("failed".into(), (!well).into())));
            if let Err(e) = done {
                complain(format_args!("{}: {e}", self.id));
            }
        }
    }
}

/// The list of phones, and those that are open.
pub struct Phones {
    folder: Arc<Folder>,
    open: Mutex<Open>,
    packages: Mutex<packages::Packages>,
}

#[derive(Default)]
struct Open {
    last: i64,
    phones: HashMap<i64, (String, Arc<Phone>)>,
}

impl Phones {
    /// Finish or undo what an earlier Nemu was doing when it was killed, and take over the phones
    /// of the versions before.
    ///
    /// `cache` is a folder of this user alone for compiled code, or `None` to keep none.
    pub fn new(data: &Path, cache: Option<&Path>, bundled: Option<&Path>, legacy: Legacy) -> Result<Self, String> {
        fs::create_dir_all(data).map_err(failed)?;
        let folder = Folder {
            data: data.into(),
            bundled: bundled.map(Into::into),
            seen: Mutex::new((0, 0)),
            bell: Condvar::new(),
            jit: AtomicBool::new(true),
            quick_start: AtomicBool::new(false),
            code: cache.and_then(code::Cache::new).map(Arc::new),
            sharing: Sharing::new(data.into()),
            exchange: Arc::default(),
            waiting: Mutex::new(HashMap::new()),
        };
        let lock = folder.lock()?;
        let (firmware, before) = (data.join("firmware").join(&model::first().model), data.join("app_firmware"));
        if before.exists() && !firmware.exists() {
            fs::create_dir_all(data.join("firmware")).and_then(|()| fs::rename(before, firmware)).map_err(failed)?;
        }
        // Without its firmware an app is still of use, and its phones with contents run.
        for model in models() {
            if let Err(e) = folder.store().take_files_from_before(&model.model).and_then(|()| folder.store().read_again(&model.model)) {
                complain(format_args!("firmware: {e}"));
            }
        }
        packages::tidy(data);
        let first = !folder.root().exists();
        folder.take_desktop_phones()?;
        for (id, dir) in folder.dirs() {
            // Whoever has the lock is copying, deleting or running it.
            let Ok(lock) = storage::lock(&dir) else { continue };
            if let Err(e) = folder.tidy(&dir, lock) {
                complain(format_args!("phone {id}: {e}"));
            }
        }
        folder.take_app_state(legacy)?;
        if first && folder.dirs().is_empty() && folder.bundled_state().is_some() {
            let mut d = describe(&model::first().model, &model::first().name, BUILT_IN, &Settings { identity: new_identity()?, fake_sim: true, fake_network: true, internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None });
            d.insert(NEEDS_DATE.into(), true.into());
            d.insert("packed".into(), true.into());
            folder.create(&d)?;
        }
        fs::create_dir_all(folder.root()).map_err(failed)?;
        if let Some(code) = &folder.code {
            code.tidy(&folder.dirs().into_iter().map(|(id, _)| id).collect::<Vec<_>>());
        }
        // A phone that never started gets the firmware from before, not one that comes only now.
        folder.recognise_all();
        if let Some(Err(e)) = folder.bundled.as_deref().map(|b| folder.store().take_bundled(b)) {
            complain(format_args!("firmware: {e}"));
        }
        folder.recognise_all();
        drop(lock);
        folder.look();
        Ok(Self { folder: Arc::new(folder), open: Mutex::default(), packages: Mutex::default() })
    }

    /// The Bluetooth range that all these phones are in.
    pub fn sharing(&self) -> &Arc<Sharing> {
        &self.folder.sharing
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
        let d = read(&dir).ok_or("its description is damaged")?;
        // If its model file is missing, it can be open, but the start says so.
        let model = self.folder.model(&d).or_else(|e| known(&code(&d)).map_err(|_| e))?;
        if self.handle(id) != 0 {
            return Err("this phone is open already".into());
        }
        drop(lock(&dir)?); // says it in a word
        let storage = Storage::open(&dir)?;
        let keeper = Keeper { folder: self.folder.clone(), id: id.into() };
        let phone = Arc::new(Phone::of(model, storage, Files::default(), Box::new(keeper))?);
        let (inside, file) = card(&dir, &read(&dir).unwrap_or_default());
        phone.set_card(inside, file);
        phone.choose(chosen(&d));
        let mut open = self.open.lock().unwrap();
        open.last += 1;
        let handle = open.last;
        open.phones.insert(handle, (id.into(), phone));
        drop(open);
        self.folder.look();
        Ok(handle)
    }

    /// Send the settings message again: a phone that is on gets it at once, one that is off at
    /// its next start.
    pub fn send_settings(&self, id: &str) -> Result<(), String> {
        let handle = self.handle(id);
        if let Some(phone) = self.phone(handle) {
            phone.send_settings();
            return Ok(());
        }
        Storage::open(&self.folder.dir(id)?)?.send_settings();
        Ok(())
    }

    /// `None` if it is closed or never was.
    pub fn phone(&self, handle: i64) -> Option<Arc<Phone>> {
        self.open.lock().unwrap().phones.get(&handle).map(|p| p.1.clone())
    }

    /// Save all that are open, while they go on: before the process ends.
    pub fn save_all(&self) {
        let open: Vec<_> = self.open.lock().unwrap().phones.values().map(|p| p.1.clone()).collect();
        for phone in open {
            let _ = phone.save(); // nobody is left to hear of it
        }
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
                phone.compare(&settings(&d), self.folder.model(&d).ok().as_deref());
                let (inside, file) = card(&dir, &d);
                phone.set_card(inside, file);
                phone.choose(chosen(&d));
            }
        }
    }

    /// The one used last first.
    pub fn list(&self) -> Value {
        let sets: Vec<_> = self.folder.codes().iter().flat_map(|code| self.folder.store().list(code)).collect();
        let dirs = self.folder.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        let mut phones: Vec<_> = dirs.filter_map(|(id, dir)| Some((read(&dir)?, id, dir))).collect();
        phones.sort_by_key(|p| std::cmp::Reverse(number(&p.0, "used")));
        let show = |(d, id, dir): (Description, String, PathBuf)| {
            let (handle, storage) = (self.handle(&id), Folder::has_storage(&dir, &d));
            let code = code(&d);
            let set = sets.iter().find(|f| f.model == code && f.id == text(&d, "set"));
            let hardware = text(&d, "hardware");
            let can_start = self.folder.model(&d).is_ok() && (storage || set.is_some());
            let mut shown = json!({
                "id": id, "model": code, "firmware": text(&d, "firmware"), "languages": text(&d, "languages"),
                "hardware": hardware, "hardwareMissing": hardware != "" && self.folder.catalog().find(&code, hardware).is_none(),
                "content": text(&d, "content"), "firmwareId": set.map_or("", |f| &f.id),
                "open": handle != 0 || is_open(&dir), "handle": handle,
                "used": number(&d, "used"), "started": number(&d, "started"),
                "savedAt": storage::saved_at(&dir.join("state")), "failed": flag(&d, "failed"),
                "hasStorage": storage, "canStart": can_start, "simUsed": flag(&d, "sim_used"),
            });
            for (name, key) in FIELDS {
                shown[name] = d.get(key).cloned().unwrap_or(Value::Null);
            }
            shown["fakeNetwork"] = network(&d).into();
            shown["number"] = text(&d, "number").into();
            shown["internet"] = flag(&d, "internet").into();
            shown["adapter"] = text(&d, "adapter").into();
            shown["headset"] = headset(&d).into();
            shown["httpsProxy"] = flag(&d, "https_proxy").into();
            shown["simplifyPages"] = flag(&d, "simplify_pages").into();
            shown["realOutgoing"] = flag(&d, "real_outgoing").into();
            shown["realIncoming"] = flag(&d, "real_incoming").into();
            shown["gameUnlocks"] = games::unlocks(&d).into();
            shown["mmsWorks"] = dir.join(storage::MMS_WORKS).exists().into();
            let (inside, file) = card(&dir, &d);
            shown["card"] = inside.into();
            shown["cardFile"] = file.as_deref().unwrap_or(Path::new("")).to_string_lossy().into();
            shown["ownCard"] = own_card(&dir).exists().into();
            shown["cardSize"] = fs::metadata(file.unwrap_or_else(|| own_card(&dir))).map_or(0, |m| used(&m)).into();
            shown["waiting"] = self.waiting(&id);
            shown
        };
        phones.into_iter().map(show).collect()
    }

    /// Add a phone with this firmware, or with the newest that there is. It can be added without any,
    /// but not start then. `hardware` is the name of a model file; without it, the phone gets
    /// Nemu's own, or the first one that there is.
    pub fn add(&self, model: &str, hardware: Option<&str>, firmware: Option<&str>, name: &str, skin: &str) -> Result<String, String> {
        let _lock = self.folder.lock()?;
        let hardware = match hardware {
            None if known(model).is_err() => self.folder.catalog().list(model).into_iter().find(|f| f.model.is_ok()).map(|f| f.name),
            hardware => hardware.map(Into::into),
        }.unwrap_or_default();
        let model = self.folder.hardware(model, &hardware)?;
        let mut d = describe(&model.model, name, skin, &Settings { identity: new_identity()?, fake_sim: true, fake_network: true, internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None });
        d.insert(NEEDS_DATE.into(), true.into());
        d.insert("hardware".into(), hardware.into());
        let sets = self.folder.store().list(&model.model);
        let set = match firmware {
            Some(id) => Some(sets.iter().find(|f| f.id == id).ok_or("this firmware is not there any more")?),
            None => sets.first(),
        };
        if let Some(set) = set {
            set_firmware(&mut d, set);
        }
        let id = self.folder.create(&d)?;
        self.folder.look();
        Ok(id)
    }

    /// What the FM radio plays, and whether a list of the user's own is there: as JSON,
    /// `{"own": false, "stations": [{"mhz": 90.6, "name": "RAI 1", "stream": "…"}, …]}`. What a phone
    /// hears is `crate::radio::stations`; `own` is true whenever there is such a file, also one
    /// that is damaged, so that the user can go back to Nemu's own.
    pub fn stations(&self) -> Value {
        let stations = crate::radio::stations(&self.folder.data);
        let own = self.folder.data.join("stations.json").exists();
        crate::radio::shown(&stations, own)
    }

    /// The new list, as `stations.json` in form. A wrong entry is a reason for the user; only then
    /// is the whole of it taken, at once. Phones that are on hear it, too.
    pub fn set_stations(&self, json: &str) -> Result<(), String> {
        let stations = crate::radio::checked(json)?;
        let bytes = crate::radio::saved(&stations).to_string();
        {
            let _lock = self.folder.lock()?;
            storage::replace(&self.folder.data.join("stations.json"), bytes.as_bytes()).map_err(failed)?;
        }
        self.change_stations();
        Ok(())
    }

    /// Back to the stations of Nemu itself: the user's file is deleted.
    pub fn own_stations(&self) -> Result<(), String> {
        {
            let _lock = self.folder.lock()?;
            match fs::remove_file(self.folder.data.join("stations.json")) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(failed(e)),
                _ => {}
            }
        }
        self.change_stations();
        Ok(())
    }

    fn change_stations(&self) {
        self.open.lock().unwrap().phones.values().for_each(|(_, phone)| phone.change_stations());
    }

    /// Whether this stream can be heard: a sentence. Waits for at most a few seconds.
    pub fn try_station(&self, stream: &str) -> String {
        crate::radio::try_address(stream)
    }

    /// `fields` has some of the names in [`FIELDS`].
    pub fn change(&self, id: &str, fields: &Map<String, Value>) -> Result<(), String> {
        for (name, value) in fields {
            if !fits(name, value) || !FIELDS.iter().any(|f| f.0 == name) {
                return Err(format!("{name} cannot be {value}"));
            }
        }
        self.folder.edit(id, |d| {
            for (name, key) in FIELDS {
                if let Some(value) = fields.get(name) {
                    d.insert(key.into(), value.clone());
                    if name == "headset" {
                        d.remove("headset");
                    }
                }
            }
        })?;
        self.refresh();
        Ok(())
    }

    /// This phone's snapshot files, newest first, also when it is closed. For one that is open,
    /// the open phone knows them with its storage; a closed one opens the folder's storage in its
    /// place, like [Phones::send_settings] does.
    pub fn snapshots(&self, id: &str) -> Result<Vec<SnapshotInfo>, SnapshotError> {
        if let Some(phone) = self.phone(self.handle(id)) {
            return phone.snapshots();
        }
        let dir = self.folder.dir(id).map_err(SnapshotError::Restore)?;
        let (storage, model) = Storage::open(&dir).map_err(SnapshotError::Restore).and_then(|storage| {
            let d = read(&dir).ok_or_else(|| SnapshotError::Restore("its description is damaged".into()))?;
            Ok((storage, self.folder.model(&d).map_err(SnapshotError::Restore)?))
        })?;
        crate::phone::snapshot::files::list(&storage, &model)
    }

    /// Delete one of this phone's snapshot files, open or not.
    pub fn delete_snapshot(&self, id: &str, snapshot: &str) -> Result<(), SnapshotError> {
        if let Some(phone) = self.phone(self.handle(id)) {
            return phone.delete_snapshot(snapshot);
        }
        let dir = self.folder.dir(id).map_err(SnapshotError::Restore)?;
        let storage = Storage::open(&dir).map_err(SnapshotError::Restore)?;
        crate::phone::snapshot::files::delete(&storage, snapshot)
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

    /// The USB Bluetooth adapters that are plugged in, and which phones are to use each.
    pub fn adapters(&self) -> Value {
        let dirs = self.folder.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        let chosen: Vec<_> = dirs.filter_map(|(id, dir)| Some((id, adapter(&read(&dir)?)?))).collect();
        let show = |found: crate::FoundAdapter| {
            let phones: Vec<_> = chosen.iter().filter(|c| c.1 == found.id).map(|c| &c.0).collect();
            json!({
                "id": found.id, "name": found.name, "system": found.system, "phones": phones,
                "problem": found.problem.map(|p| p.show()),
            })
        };
        crate::adapters().into_iter().map(show).collect()
    }

    /// Copy a phone, with identifiers of its own, without its memory card. Returns the id of the
    /// copy, and whether there was a card that it does not have. Snapshots stay with the original.
    pub fn duplicate(&self, id: &str, name: &str) -> Result<(String, bool), String> {
        let dir = self.folder.dir(id)?;
        let had = own_card(&dir).exists() || card(&dir, &read(&dir).unwrap_or_default()).1.is_some();
        let copy = || self.folder.copy(&dir, name);
        let id = match self.phone(self.handle(id)) {
            Some(phone) => {
                phone.save_state()?;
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
            for name in ["nor.bin", "rtc.bin", storage::OFFERED, storage::ASKED, storage::MMS_OFFERED, storage::MMS_WORKS, log::FILE] {
                if dir.join(name).exists() {
                    fs::remove_file(dir.join(name)).map_err(failed)?;
                }
            }
            delete_all(&dir.join(storage::BEFORE_CHARGING)).map_err(failed)?;
            delete_all(&dir.join(storage::BEFORE_FLAGS)).map_err(failed)?;
            delete_all(&dir.join("snapshots")).map_err(failed)?;
            delete_all(&dir.join(mail::BOX)).map_err(failed)?;
            delete_all(&dir.join(mail::REALBOX)).map_err(failed)?;
            delete_all(&dir.join(mail::multimedia::BOX)).map_err(failed)?;
            self.folder.edit(id, |d| {
                for key in ["packed", "sim_used", "failed", "moving", "real_outgoing", "real_incoming"] {
                    d.insert(key.into(), false.into());
                }
                d.insert(NEEDS_DATE.into(), true.into());
            })?;
            if let Some(code) = self.folder.code(id) {
                code.delete();
            }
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
        if let Some(code) = self.folder.code(id) {
            code.delete();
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
        let dirs = self.folder.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        let phones: Vec<_> = dirs.filter_map(|(id, dir)| Some((id, read(&dir)?))).collect();
        self.folder.codes().iter().map(|code| self.show_model(code, &phones)).collect()
    }

    fn show_model(&self, code: &str, phones: &[(String, Description)]) -> Value {
        let own = known(code).ok();
        let model = own.clone().or_else(|| self.folder.models().into_iter().find(|m| m.model == code));
        let files = self.folder.catalog().list(code).into_iter().map(|file| {
            let used = phones.iter().filter(|(_, d)| self::code(d) == code && text(d, "hardware") == file.name);
            let (differs, missing) = model::source(code).map_or_else(Default::default, |source| file.compare(source));
            let mut shown = hardware(file.model.as_deref().ok());
            shown["phones"] = used.map(|p| &p.0[..]).collect();
            shown["name"] = file.name.into();
            (shown["differs"], shown["missing"]) = (differs.into(), missing.into());
            shown["error"] = file.model.err().map_or(Value::Null, |m| json!({"line": m.line, "reason": m.reason, "text": m.text}));
            shown
        });
        let mut shown = hardware(model.as_deref());
        shown["model"] = code.into();
        shown["name"] = model.as_ref().map_or(code, |m| &m.name).into();
        shown["builtIn"] = own.is_some().into();
        shown["files"] = files.collect();
        shown["firmwares"] = self.firmwares(code, phones);
        shown
    }

    /// The firmwares for a model, the newest version first, and which phones were made with each.
    fn firmwares(&self, model: &str, phones: &[(String, Description)]) -> Value {
        let show = |set: Firmware| {
            let made = phones.iter().filter(|(_, d)| code(d) == set.model && text(d, "set") == set.id);
            json!({
                "id": set.id, "version": set.version, "date": set.date, "languages": set.languages, "speaks": set.speaks, "games": set.games,
                "changed": downloads::changed(&set.id),
                "content": set.content,
                "products": set.products.iter().map(|p| &p.0).collect::<Vec<_>>(),
                "descriptions": set.products.iter().map(|p| &p.1).collect::<Vec<_>>(),
                "colour": set.products.iter().map(|p| colour(&p.1)).find(|c| !c.is_empty()).unwrap_or_default(),
                "bundled": set.bundled, "file": set.file, "added": set.added, "phones": made.map(|p| &p.0).collect::<Vec<_>>(),
            })
        };
        self.folder.store().list(model).into_iter().map(show).collect()
    }

    /// Add the firmwares in these files, and in these folders and those inside them. Files that are
    /// here already can complete a set.
    pub fn add_firmware(&self, paths: &[PathBuf]) -> Result<Added, String> {
        let _lock = self.folder.lock()?;
        let added = self.folder.store().add(paths, From::User)?;
        self.folder.recognise_all(); // phones that waited for one
        self.folder.look();
        Ok(added)
    }

    /// Phones that have contents go on without it.
    pub fn remove_firmware(&self, model: &str, id: &str) -> Result<(), String> {
        let _lock = self.folder.lock()?;
        self.folder.store().remove(model, id)?;
        self.folder.look();
        Ok(())
    }

    /// Let a phone without contents start with another firmware.
    pub fn set_firmware(&self, id: &str, firmware: &str) -> Result<(), String> {
        let _lock = self.folder.lock()?;
        let dir = self.folder.dir(id)?;
        let mut d = read(&dir).ok_or("its description is damaged")?;
        if Folder::has_storage(&dir, &d) {
            return Err("a phone keeps its firmware until it is erased".into());
        }
        let set = self.folder.store().list(&code(&d)).into_iter().find(|f| f.id == firmware);
        set_firmware(&mut d, &set.ok_or("this firmware is not there any more")?);
        write(&dir, &d)?;
        self.folder.look();
        Ok(())
    }
}

/// What an app has to know about a model or a file of it. All is empty for a file that is not right.
fn hardware(model: Option<&Model>) -> Value {
    let Some(model) = model else {
        return json!({
            "year": "", "width": 0, "height": 0, "pixelShape": [1, 1], "keys": {}, "can": [], "battery": null, "identifiers": [], "firmwareParts": [], "firmwareLinks": [],
        });
    };
    let number = |key: Key| Key::ALL.iter().position(|k| *k == key);
    let keys: Map<_, _> = model::keys(model).map(|key| (key.name(), number(key).into())).collect();
    let [width, height] = model.display();
    json!({
        "year": model.released.get(..4).unwrap_or_default(), "width": width, "height": height, "pixelShape": model.pixel_shape(), "keys": keys,
        "can": model::can(model), "battery": model::battery(model), "identifiers": model::identifiers(model),
        "firmwareParts": model.firmware_parts().iter().map(|(name, ending)| json!({"name": name, "ending": ending})).collect::<Vec<_>>(),
        "firmwareLinks": downloads::pages(&model.model).iter().chain(&model.firmware_links).map(|l| {
            json!({"address": l.address, "host": l.host(), "label": l.label})
        }).collect::<Vec<_>>(),
    })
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
        let mut d = d.clone();
        self.set_number(&id, &mut d);
        write(&dir, &d).inspect_err(|_| drop(fs::remove_dir_all(&dir)))?;
        Ok(id)
    }

    /// A copy of the phone in `from`, whose storage nobody writes now.
    fn copy(&self, from: &Path, name: &str) -> Result<String, String> {
        let old = read(from).ok_or("its description is damaged")?;
        let settings = Settings { identity: new_identity()?, fake_sim: flag(&old, "fake_sim"), fake_network: network(&old), internet: flag(&old, "internet"), adapter: None, https_proxy: flag(&old, "https_proxy"), simplify_pages: flag(&old, "simplify_pages"), net_monitor: monitor_choice(&old) };
        let mut d = old.clone();
        d.extend(describe(&code(&old), name, text(&old, "skin"), &settings));
        d.remove("card");
        d.remove("card_file");
        d.remove("adapter"); // it serves one phone
        // its texts through the real SIM do not go with the copy: they are money, not memory
        d.remove("real_outgoing");
        d.remove("real_incoming");
        for key in ["sim_used", "packed"] {
            d.insert(key.into(), flag(&old, key).into());
        }
        if flag(&old, "moving") {
            return Err("its contents could not be moved yet".into());
        }
        let id = random_id()?;
        d.remove("number");
        self.set_number(&id, &mut d);
        let dir = self.root().join(&id);
        let copy = dir.join(COPY);
        let made = (|| {
            fs::create_dir_all(&copy)?;
            // Nobody takes it for a leftover while it is locked.
            let lock = storage::lock(&dir).map_err(|e| e.unwrap_or_else(|| io::ErrorKind::WouldBlock.into()))?;
            if let Some(saved) = saved_dir(from) {
                copy_saved(&saved, &copy)?;
            }
            storage::learned(from).inspect(|bytes| storage::keep_learned(&dir, bytes));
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
    fn tidy(&self, dir: &Path, lock: Lock) -> Result<(), String> {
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
            None => Settings { identity: new_identity()?, fake_sim: false, fake_network: true, internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None },
        };
        self.adopt(dir, &model::first().name, &settings)
    }

    /// Describe a phone that was used without a description.
    fn adopt(&self, dir: &Path, name: &str, settings: &Settings) -> Result<(), String> {
        let mut d = describe(&model::first().model, name, BUILT_IN, settings);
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
                let mut d = describe(&model::first().model, &model::first().name, skin, &Settings { identity: new_identity()?, fake_sim: false, fake_network: true, internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None });
                let started = if legacy.started { now() } else { 0 };
                d.insert("started".into(), started.into());
                d.insert("failed".into(), legacy.failed.into());
                d.insert("moving".into(), true.into());
                let id = self.create(&d)?;
                (self.root().join(id), d)
            }
        };
        if let Err(e) = self.move_before(&dir, &mut d) {
            complain(format_args!("the phone in app_state was not moved: {e}"));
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
    use crate::firmware;

    pub const MODEL: &str = "RM-561";
    const NAME: &str = "Nokia 2700 classic";
    use crate::storage::testing::*;

    pub fn phones(temp: &Temp) -> Phones {
        Phones::new(&temp.0, None, None, Legacy::default()).unwrap()
    }

    /// What an app is told about [`MODEL`].
    pub fn shown_2700(phones: &Phones) -> Value {
        phones.models().as_array().unwrap().iter().find(|m| m["model"] == MODEL).unwrap().clone()
    }

    /// The names, or something else.
    fn all(phones: &Phones, key: &str) -> Vec<Value> {
        phones.list().as_array().unwrap().iter().map(|p| p[key].clone()).collect()
    }

    pub fn dir(temp: &Temp, id: &str) -> PathBuf {
        temp.0.join("phones").join(id)
    }

    #[test]
    fn a_phone_that_is_off_gets_the_settings_at_its_next_start() {
        let temp = Temp::new("send-settings");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, NAME, BUILT_IN).unwrap();
        for open in [false, true] {
            let storage = Storage::open(&dir(&temp, &id)).unwrap();
            storage.set_offered(true);
            storage.set_mms_offered(true);
            drop(storage);
            if open { phones.open(&id).unwrap(); }
            phones.send_settings(&id).unwrap();
            if open { phones.close(phones.handle(&id), false).unwrap(); }
            let storage = Storage::open(&dir(&temp, &id)).unwrap();
            assert!(!storage.was_offered() && !storage.was_mms_offered(), "open: {open}");
            assert!(storage.was_asked(), "open: {open}");
        }
    }

    fn first_byte(state: &Path) -> u8 {
        let mut byte = [0];
        io::Read::read_exact(&mut File::open(state.join("nor.bin")).unwrap(), &mut byte).unwrap();
        byte[0]
    }

    /// The list of the radio, written and taken back.
    #[test]
    fn stations_can_be_changed_and_brought_back() {
        let temp = Temp::new("stations");
        let phones = phones(&temp);
        let first = phones.stations();
        assert_eq!(first["own"], json!(false));
        assert_eq!(first["stations"].as_array().unwrap().len(), 7);

        // a wrong one is refused, and nothing is written
        let wrong = r#"{"format": 1, "stations": [{"mhz": 98.0, "name": "A", "stream": "https://a/"}]}"#;
        assert!(phones.set_stations(r#"{"stations": []}"#).is_err());
        assert!(phones.set_stations(r#"{"format": 1, "stations": [{"mhz": 150.0, "name": "A", "stream": "https://a/"}]}"#).is_err());
        assert!(!temp.0.join("stations.json").exists());

        // the whole list at once
        phones.set_stations(wrong).unwrap();
        assert_eq!(phones.stations()["own"], json!(true));
        let second = phones.stations();
        assert_eq!(second["stations"].as_array().unwrap().len(), 1);
        assert_eq!(second["stations"][0]["name"], json!("A"));
        assert!(fs::read_to_string(temp.0.join("stations.json")).unwrap().contains("98.0"));

        // back to Nemu's own, written file deleted
        phones.own_stations().unwrap();
        let third = phones.stations();
        assert_eq!(third["own"], json!(false));
        assert_eq!(third["stations"], first["stations"]);
        phones.own_stations().unwrap(); // there is nothing to delete, and that is all right
    }

    #[test]
    fn a_change_keeps_what_it_does_not_know() {
        let temp = Temp::new("change");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, "Work", "skin").unwrap();
        let file = dir(&temp, &id).join(FILE);
        let mut d = read(&dir(&temp, &id)).unwrap();
        d.insert("from_the_future".into(), json!([1]));
        write(&dir(&temp, &id), &d).unwrap();
        let fields = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(phones.list()[0]["httpsProxy"], json!(false));
        assert_eq!(phones.list()[0]["simplifyPages"], json!(false));
        phones.change(&id, &fields(json!({"name": "Snake", "fakeSim": false, "imei": "0044", "httpsProxy": true, "simplifyPages": true}))).unwrap();
        let shown = &phones.list()[0];
        assert_eq!((&shown["name"], &shown["fakeSim"], &shown["imei"], &shown["httpsProxy"], &shown["simplifyPages"]), (&json!("Snake"), &json!(false), &json!("0044"), &json!(true), &json!(true)));
        assert!(fs::read_to_string(&file).unwrap().contains("from_the_future"));
        phones.change(&id, &fields(json!({"batteryLevel": 7, "batteryTemperature": -5, "charger": true, "headset": true, "signal": 0}))).unwrap();
        phones.change(&id, &fields(json!({"batteryLevel": null, "batteryVoltage": 3200}))).unwrap();
        assert_eq!((&all(&phones, "batteryLevel")[0], &all(&phones, "batteryVoltage")[0]), (&Value::Null, &json!(3200)));
        let d = read(&phones.folder.dir(&id).unwrap()).unwrap();
        assert_eq!(chosen(&d), Chosen { millivolts: Some(3200), celsius: Some(-5), charger: Some(true), headset: Some(true), bars: Some(0), ..Chosen::default() });
        let bad = [json!({"name": 1}), json!({"used": 5}), json!({"fakeSim": "no"}), json!({"batteryLevel": 101}), json!({"charger": 1}), json!({"signalLevel": -40.5})];
        for bad in bad {
            assert!(phones.change(&id, &fields(bad)).is_err());
        }
    }

    #[test]
    fn old_headsets_and_all_three_new_choices_survive_a_reload() {
        let temp = Temp::new("headset");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, "Radio", "skin").unwrap();
        let folder = phones.folder.dir(&id).unwrap();
        assert_eq!(phones.list()[0]["headset"], Value::Null);
        assert_eq!(chosen(&read(&folder).unwrap()).headset, None);
        for (old, expected) in [(false, None), (true, Some(true))] {
            let mut d = read(&folder).unwrap();
            d.insert("headset".into(), old.into());
            write(&folder, &d).unwrap();
            assert_eq!(self::phones(&temp).list()[0]["headset"], json!(expected));
            assert_eq!(chosen(&read(&folder).unwrap()).headset, expected);
        }
        // Even a null overrides the old true. False must not become Auto after a restart.
        for mode in [Value::Null, json!(false), json!(true)] {
            phones.change(&id, &json!({"headset": mode}).as_object().unwrap().clone()).unwrap();
            let d = read(&folder).unwrap();
            assert!(!d.contains_key("headset"));
            assert_eq!(d["headset_mode"], mode);
            assert_eq!(chosen(&d).headset, mode.as_bool());
            assert_eq!(self::phones(&temp).list()[0]["headset"], mode);
        }
        assert!(phones.change(&id, &json!({"headset": "auto"}).as_object().unwrap().clone()).is_err());
    }

    #[test]
    fn a_phone_of_a_later_nemu_is_left_alone() {
        let temp = Temp::new("model");
        let phones = phones(&temp);
        assert!(phones.add("XYZ-1", None, None, "Old", "skin").is_err());
        fake(&dir(&temp, "x").join("state"), 1);
        fs::write(dir(&temp, "x").join(FILE), "{\"model\": \"XYZ-1\", \"name\": \"Old\"}").unwrap();
        assert_eq!((all(&phones, "model"), all(&phones, "canStart")), (vec![json!("XYZ-1")], vec![json!(false)]));
        assert!(phones.open("x").unwrap_err().contains("XYZ-1"));
        assert_eq!(all(&self::phones(&temp), "name"), ["Old"]);
    }

    #[test]
    fn a_card_stays_in_or_out_and_its_space_is_known() {
        let temp = Temp::new("cards");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, "Work", "skin").unwrap();
        let object = |value: Value| value.as_object().unwrap().clone();
        assert_eq!((phones.list()[0]["card"].clone(), phones.card_space(&id).unwrap()), (json!(false), None));
        drop(storage::open_card(&own_card(&dir(&temp, &id))).unwrap());
        assert_eq!((all(&phones, "card"), all(&phones, "ownCard")), (vec![json!(true)], vec![json!(true)]));
        let (size, free) = phones.card_space(&id).unwrap().unwrap();
        assert!(size > 1_000_000_000 && free == Some(size - 4096), "{size} {free:?}");
        let used = phones.list()[0]["cardSize"].as_u64().unwrap();
        assert!(used > 0 && used <= 1 << 30);
        #[cfg(target_os = "linux")]
        assert!(used < 32 << 20, "an empty card takes {used} bytes");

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
    fn an_adapter_belongs_to_one_phone_and_not_to_its_copy() {
        let temp = Temp::new("adapter");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, "Work", "skin").unwrap();
        fake(&dir(&temp, &id).join("state"), 1);
        phones.change(&id, json!({"adapter": "0a12:0001@3-1"}).as_object().unwrap()).unwrap();
        assert_eq!(settings(&read(&dir(&temp, &id)).unwrap()).adapter.as_deref(), Some("0a12:0001@3-1"));
        phones.duplicate(&id, "Copy").unwrap();
        let mut chosen = all(&phones, "adapter");
        chosen.sort_by_key(|a| a.to_string());
        assert_eq!(chosen, ["", "0a12:0001@3-1"]);
        assert!(phones.change(&id, json!({"adapter": 5}).as_object().unwrap()).is_err());
    }

    #[test]
    fn an_id_leads_nowhere_else() {
        let temp = Temp::new("id");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, "Work", "skin").unwrap();
        for bad in ["..", "", ".", "../phones", &format!("../phones/{id}"), "nothing"] {
            assert!(phones.delete(bad).is_err() && phones.open(bad).is_err(), "{bad}");
        }
        assert_eq!(all(&phones, "id"), [json!(id)]);
    }

    #[test]
    fn free_names() {
        let temp = Temp::new("names");
        let phones = phones(&temp);
        for name in ["Snake", "Snake 2", "Nokia 1234"] {
            phones.add(MODEL, None, None, name, "skin").unwrap();
        }
        for (wanted, free) in [("Work", "Work"), ("Snake", "Snake 3"), ("Snake 2", "Snake 3"), ("Nokia 1234", "Nokia 1234 2")] {
            assert_eq!(phones.free_name(wanted), free);
        }
    }

    #[test]
    fn a_copy_is_another_phone_with_the_same_contents() {
        let temp = Temp::new("copy");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, "Work", "skin").unwrap();
        fake(&dir(&temp, &id).join("state"), 7);
        let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options().write(true).open(dir(&temp, &id).join("state/rtc.bin")).unwrap().set_modified(then).unwrap();
        fs::write(dir(&temp, &id).join("learned.bin"), "a hint").unwrap();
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
            assert_eq!(fs::read(dir(&temp, &copy).join("learned.bin")).unwrap(), b"a hint");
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
                let phones = Phones::new(&temp.0, None, None, legacy()).unwrap();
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
        let id = phones.add(MODEL, None, None, "Work", "skin").unwrap();
        let dir = dir(&temp, &id);
        for open in [false, true] {
            fake(&dir.join("state"), 1);
            fake(&dir, 2);
            fs::write(dir.join("card.img"), "photos").unwrap();
            fs::create_dir_all(dir.join("snapshots")).unwrap();
            fs::write(dir.join("snapshots/manual.snap"), "a saved game").unwrap();
            fs::write(dir.join("snapshot-id"), [7; 16]).unwrap();
            let (copy, _) = phones.duplicate(&id, "Copy").unwrap();
            assert!(!self::dir(&temp, &copy).join("snapshots").exists());
            assert!(!self::dir(&temp, &copy).join("snapshot-id").exists());
            phones.delete(&copy).unwrap();
            let handle = if open { phones.open(&id).unwrap() } else { 0 };
            phones.erase(&id).unwrap();
            assert_eq!(phones.list()[0]["hasStorage"], false);
            assert!(dir.join("card.img").exists() && !dir.join(ERASED).exists());
            assert!(!dir.join("snapshots").exists(), "erasing contents must also erase saved copies");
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
        let id = one.add(MODEL, None, None, "Work", "skin").unwrap();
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
        let mut flash = File::options().write(true).open(app.0.join("state/nor.bin")).unwrap();
        io::Write::write_all(&mut flash, b"\x08 Content: red\nV 09.97\n06-09-10\nRM-561\n(c) Nokia ").unwrap();
        let new = || Phones::new(&temp.0, None, Some(&app.0), Legacy::default()).unwrap();
        let phones = new();
        let id = all(&phones, "id")[0].as_str().unwrap().to_owned();
        assert!(!dir(&temp, &id).join("state").exists(), "not before it is needed");
        assert_eq!((&phones.list()[0]["canStart"], &phones.list()[0]["content"]), (&json!(true), &json!("red")));
        phones.folder.prepare(&dir(&temp, &id)).unwrap();
        assert_eq!(first_byte(&dir(&temp, &id).join("state")), 8);
        phones.delete(&id).unwrap();
        assert_eq!(new().list(), json!([]), "it does not come back");
    }

    #[test]
    fn a_phone_keeps_its_firmware_until_it_is_erased() {
        let temp = Temp::new("sets");
        let phones = phones(&temp);
        let chosen = temp.0.join("chosen");
        let waiting = phones.add(MODEL, None, None, "Waiting", "skin").unwrap();
        let shown = |id: &str, key: &str| {
            let list = phones.list();
            list.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()[key].clone()
        };
        assert_eq!((shown(&waiting, "canStart"), shown(&waiting, "firmware")), (json!(false), json!("")));

        phones.add_firmware(&firmware::testing::set(&chosen, "9.97", "red")).unwrap();
        assert_eq!((shown(&waiting, "canStart"), shown(&waiting, "firmware")), (json!(true), json!("9.97")));
        phones.add_firmware(&firmware::testing::set(&chosen, "9.98", "black")).unwrap();
        let sets = shown_2700(&phones)["firmwares"].clone();
        assert_eq!((&sets[0]["version"], &sets[1]["version"]), (&json!("9.98"), &json!("9.97")));
        assert_eq!((&sets[0]["phones"], &sets[1]["phones"]), (&json!([]), &json!([waiting])));

        let id = |n: usize| sets[n]["id"].as_str().unwrap();
        let old = phones.add(MODEL, None, Some(id(1)), "Old", "skin").unwrap();
        let new = phones.add(MODEL, None, None, "New", "skin").unwrap();
        assert_eq!((shown(&old, "content"), shown(&new, "content")), (json!("red"), json!("black")));
        assert!(phones.add(MODEL, None, Some("none"), "None", "skin").is_err());

        fake(&dir(&temp, &old).join("state"), 1);
        phones.remove_firmware(MODEL, id(1)).unwrap();
        assert_eq!((shown(&old, "canStart"), shown(&old, "firmware")), (json!(true), json!("9.97")));
        assert!(phones.set_firmware(&old, id(0)).is_err(), "it has contents");
        phones.erase(&old).unwrap();
        assert_eq!(shown(&old, "canStart"), json!(false));
        let error = phones.folder.firmware(&read(&dir(&temp, &old)).unwrap()).unwrap_err();
        assert_eq!(error, "its firmware 9.97 is not there any more");
        phones.set_firmware(&old, id(0)).unwrap();
        assert_eq!((shown(&old, "canStart"), shown(&old, "firmware")), (json!(true), json!("9.98")));
    }

    #[test]
    fn the_firmware_of_a_phone_from_before_is_read_in_its_flash() {
        let temp = Temp::new("sets-before");
        let id = {
            let phones = phones(&temp);
            phones.add_firmware(&firmware::testing::set(&temp.0.join("a"), "9.98", "black")).unwrap();
            phones.add(MODEL, None, None, "Old", "skin").unwrap()
        };
        let folder = dir(&temp, &id);
        let mut d = read(&folder).unwrap();
        for key in ["set", "firmware", "languages", "content"] {
            d.remove(key);
        }
        write(&folder, &d).unwrap();
        fake(&folder.join("state"), 0xFF);
        let mut flash = File::options().write(true).open(folder.join("state/nor.bin")).unwrap();
        let about = |version| format!("V {version}\n06-09-10\nRM-561\n(c) Nokia ");
        let texts = format!("..{}\0MPP{:.<60}E\0\0\0Content: red\n{}", about("09.97"), about("09.97"), about("09.97"));
        io::Write::write_all(&mut flash, texts.as_bytes()).unwrap();
        drop(flash);
        let shown = &phones(&temp).list()[0];
        assert_eq!([&shown["firmware"], &shown["languages"], &shown["content"], &shown["firmwareId"]], ["9.97", "E", "red", ""]);
    }
}
