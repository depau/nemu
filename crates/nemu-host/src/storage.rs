//! The folder of a saved phone:
//!
//! | File | Content |
//! |---|---|
//! | `state/nor.bin`, `state/rtc.bin` | the flash and the clock, as the Android app saves them |
//! | `state/sim.bin` | what the phone wrote to a SIM card that Nemu made, if it has one |
//! | `state/nor.hashes` | tells the next save whether the flash has changed |
//! | `state.before-charging` | a copy from before Nemu taught an old 3310 to charge |
//! | `state.before-flags` | a copy from before Nemu's first Net Monitor change of the flash |
//! | `card.img` | the memory card, if the phone has one |
//! | `internet-offered` | the phone has got its settings since the internet is on; empty |
//! | `internet-asked` | its user asked for them again, and it does not use them yet; empty |
//! | `phone.txt` | the identity and the fake SIM, see [`Settings`] |
//! | `snapshots/*.snap`, `snapshot-id` | versioned captures and this phone's snapshot identity |
//! | `state/snapshot-settings` | a committed restore whose two guest settings still need applying |
//! | `lock` | locked while a Nemu uses the folder |
//!
//! A save replaces `state` as a whole. If the folder holds `nor.bin` and `rtc.bin` itself, as
//! the app's own folder does, the phone starts from them; they are never written.

use std::fs::{self, File, TryLockError};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use nemu_core::block::BlockDevice;
use nemu_core::fat::format_fat32;
use nemu_family_rap::identity::{self, Identity};

use crate::system::{self, Lock};
use crate::complain::complain;
use crate::phone::milliseconds;

const RTC_SIZE: usize = 8;
pub(crate) const SIM: &str = "sim.bin";
/// Hashed at a time, to see whether the flash has changed. With another size in a later build the
/// next save writes all once more.
const BLOCK_SIZE: usize = 0x2_0000;
/// Of a new memory card. The file takes only the space that is used.
const CARD_SIZE: u64 = 1 << 30;

/// What a phone keeps besides its flash.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Rest {
    /// The registers of its clock, or whatever its family has in their place.
    pub rtc: [u16; 4],
    pub sim: Option<Vec<u8>>,
}

#[derive(PartialEq)]
pub(crate) struct Saved {
    pub flash: Vec<u8>,
    pub rest: Rest,
    /// When it was saved. It is the time of `rtc.bin`, so it survives a trip through the app.
    pub at: SystemTime,
}

/// What belongs to one phone and is not in its flash.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    pub identity: Identity,
    pub fake_sim: bool,
    /// A GSM network that leads nowhere, for a phone with the fake SIM.
    pub fake_network: bool,
    /// Let that network lead to the internet.
    pub internet: bool,
    /// The USB adapter that is the phone's Bluetooth, see [`crate::adapters`].
    pub adapter: Option<String>,
    pub https_proxy: bool,
    pub simplify_pages: bool,
    /// The Net Monitor, the firmware's display for technicians: `Some` is what the user chose for
    /// it, and `None` that they never did, so the phone's own value shows. A snapshot-restored phone
    /// chooses nothing (the snapshot is self-contained), so the phone's restored value stands.
    pub net_monitor: Option<bool>,
}

pub(crate) const BEFORE_CHARGING: &str = "state.before-charging";
/// A copy from before the first flash change of the Net Monitor switch, as the charging copy
/// is made before its mend: the flash as it would be with the switch off.
pub(crate) const BEFORE_FLAGS: &str = "state.before-flags";
const SETTINGS: &str = "phone.txt";
/// See [`Storage::was_offered`].
pub(crate) const OFFERED: &str = "internet-offered";
/// See [`Storage::was_asked`].
pub(crate) const ASKED: &str = "internet-asked";
pub(crate) const MMS_OFFERED: &str = "multimedia-offered";
/// A phone that has fetched or acknowledged its first multimedia message: its settings work.
pub(crate) const MMS_WORKS: &str = "multimedia-works";

/// Committed beside flash/SIM/clock, then applied idempotently to the phone's description.
const SNAPSHOT_SETTINGS: &str = "snapshot-settings";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapshotSettings {
    pub fake_sim: bool,
    pub fake_network: bool,
}

impl SnapshotSettings {
    fn bytes(self) -> [u8; 3] { [1, self.fake_sim.into(), self.fake_network.into()] }

    fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        match bytes {
            [1, sim @ 0..=1, network @ 0..=1] => Ok(Self { fake_sim: *sim != 0, fake_network: *network != 0 }),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "The restored settings are damaged.")),
        }
    }

    fn current(folder: &Path) -> io::Result<Option<Self>> {
        match fs::read(folder.join("phone.json")) {
            Ok(bytes) => {
                let d: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&bytes)?;
                Ok(Some(Self {
                    fake_sim: d.get("fake_sim").and_then(|v| v.as_bool()).unwrap_or(false),
                    fake_network: d.get("fake_network").and_then(|v| v.as_bool()).unwrap_or(true),
                }))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound =>
                Settings::read_raw(folder).map(|s| s.map(|s| Self { fake_sim: s.fake_sim, fake_network: s.fake_network })).map_err(io::Error::other),
            Err(e) => Err(e),
        }
    }
}

/// Also held by the settings page's read-modify-write. A restore only replaces its two
/// guest settings, never a concurrently changed name, skin, identity or other host field.
pub(crate) fn settings_lock(folder: &Path) -> io::Result<Lock> {
    system::lock(&folder.join("settings.lock"))
}

pub(crate) fn apply_snapshot_settings(folder: &Path) -> io::Result<()> {
    if !folder.join("state").join(SNAPSHOT_SETTINGS).exists() { return Ok(()); }
    let _lock = settings_lock(folder)?;
    apply_snapshot_settings_locked(folder)
}

/// Caller holds settings_lock. Every ordinary save resolves this first, never carrying an
/// unapplied journal into another generation or dropping it with the replaced directory.
pub(crate) fn apply_snapshot_settings_locked(folder: &Path) -> io::Result<()> {
    let path = folder.join("state").join(SNAPSHOT_SETTINGS);
    let mut bytes = Vec::new();
    match File::open(&path) {
        Ok(file) => { file.take(4).read_to_end(&mut bytes)?; }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    let settings = SnapshotSettings::from_bytes(&bytes)?;
    let description = folder.join("phone.json");
    match fs::read(&description) {
        Ok(bytes) => {
            let mut d: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&bytes)?;
            d.insert("fake_sim".into(), settings.fake_sim.into());
            d.insert("fake_network".into(), settings.fake_network.into());
            replace(&description, &serde_json::to_vec_pretty(&d)?)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut d = match Settings::read_raw(folder).map_err(io::Error::other)? {
                Some(settings) => settings,
                None => Settings {
                    identity: new_identity().map_err(io::Error::other)?, fake_sim: false, fake_network: true,
                    internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None,
                },
            };
            d.fake_sim = settings.fake_sim;
            d.fake_network = settings.fake_network;
            replace(&folder.join(SETTINGS), d.to_text().as_bytes())?;
        }
        Err(e) => return Err(e),
    }
    #[cfg(test)]
    testing::checkpoint("settings-written")?;
    fs::remove_file(path)?;
    sync_folder(&folder.join("state"))?;
    #[cfg(test)]
    testing::checkpoint("settings-cleared")?;
    Ok(())
}

impl Settings {
    /// Take over what only Nemu itself reads, so a phone that runs has it at once. The rest is in the phone, which
    /// reads it when it starts. Returns whether anything is new.
    pub fn take_live(&mut self, wanted: &Settings) -> bool {
        let live = |s: &Settings| (s.fake_network, s.internet, s.simplify_pages);
        let new = live(self) != live(wanted);
        (self.fake_network, self.internet, self.simplify_pages) = live(wanted);
        new
    }

    /// `None` if the folder has none.
    pub fn read(folder: &Path) -> Result<Option<Self>, String> {
        apply_snapshot_settings(folder).map_err(|e| reason(&e))?;
        Self::read_raw(folder)
    }

    fn read_raw(folder: &Path) -> Result<Option<Self>, String> {
        let path = folder.join(SETTINGS);
        let settings = match fs::read_to_string(&path) {
            Ok(text) => Self::from_text(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => Err(e.to_string()),
        };
        settings.map(Some).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn to_text(&self) -> String {
        let mut text = String::new();
        let mut line = |name: &str, value: Option<String>| {
            if let Some(value) = value {
                text += &format!("{name} = {value}\n");
            }
        };
        line("imei", self.identity.imei.map(|v| v.to_string()));
        line("bluetooth", self.identity.bluetooth.map(|v| v.to_string()));
        line("serial", self.identity.serial.map(|v| v.to_string()));
        line("long-serial", self.identity.long_serial.map(|v| v.to_string()));
        line("fake-sim", Some(if self.fake_sim { "yes" } else { "no" }.into()));
        line("fake-network", Some(if self.fake_network { "yes" } else { "no" }.into()));
        line("internet", Some(if self.internet { "yes" } else { "no" }.into()));
        line("adapter", self.adapter.clone());
        line("https-proxy", Some(if self.https_proxy { "yes" } else { "no" }.into()));
        line("simplify-pages", Some(if self.simplify_pages { "yes" } else { "no" }.into()));
        line("net-monitor", self.net_monitor.map(|on| if on { "yes" } else { "no" }.into()));
        text
    }

    fn from_text(text: &str) -> Result<Self, String> {
        let mut settings = Settings { identity: Identity::default(), fake_sim: false, fake_network: true, internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None };
        for line in text.lines().filter(|l| !l.is_empty()) {
            let (name, value) = line.split_once(" = ").ok_or_else(|| format!("not \"name = value\": {line}"))?;
            let unfit = |e: identity::Unfit| format!("{line}: {e}");
            match (name, value) {
                ("imei", v) => settings.identity.imei = Some(v.parse().map_err(unfit)?),
                ("bluetooth", v) => settings.identity.bluetooth = Some(v.parse().map_err(unfit)?),
                ("serial", v) => settings.identity.serial = Some(v.parse().map_err(unfit)?),
                ("long-serial", v) => settings.identity.long_serial = Some(v.parse().map_err(unfit)?),
                // from when Nemu's own card was a choice
                ("emulated-sim", _) => {}
                ("fake-sim", "yes") => settings.fake_sim = true,
                ("fake-sim", "no") => settings.fake_sim = false,
                ("fake-network", "yes") => settings.fake_network = true,
                ("fake-network", "no") => settings.fake_network = false,
                ("internet", "yes") => settings.internet = true,
                ("internet", "no") => settings.internet = false,
                ("adapter", v) => settings.adapter = Some(v.into()),
                ("https-proxy", "yes") => settings.https_proxy = true,
                ("https-proxy", "no") => settings.https_proxy = false,
                ("simplify-pages", "yes") => settings.simplify_pages = true,
                ("simplify-pages", "no") => settings.simplify_pages = false,
                ("net-monitor", "yes") => settings.net_monitor = Some(true),
                ("net-monitor", "no") => settings.net_monitor = Some(false),
                _ => return Err(format!("unknown: {line}")),
            }
        }
        Ok(settings)
    }
}

/// A failed rollback is safe to resume only when recovery kept the previous complete save.
#[derive(Debug)]
pub(crate) struct RestoreError {
    pub reason: String,
    pub pause: bool,
}

pub(crate) struct Storage {
    folder: PathBuf,
    _lock: Lock,
    /// Held while the saved phone is written, or read by somebody else.
    busy: Mutex<()>,
}

/// Lock the folder of a phone. An error that is `None` says that another Nemu has it.
pub(crate) fn lock(folder: &Path) -> Result<Lock, Option<io::Error>> {
    let until = Instant::now() + Duration::from_millis(200);
    loop {
        match system::try_lock(&folder.join("lock")) {
            Ok(lock) => return Ok(lock),
            // A list may be looking whether it is locked, which takes a moment.
            Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::WouldBlock) => return Err(None),
            Err(TryLockError::Error(e)) => return Err(Some(e)),
        }
    }
}

/// Where the saved phone in this folder is, if there is one.
pub(crate) fn saved_dir(folder: &Path) -> Option<PathBuf> {
    [folder.join("state"), folder.into()].into_iter().find(|dir| complete(dir))
}

impl Storage {
    /// Make the folder if there is none, lock it, and finish a save that was killed.
    pub fn open(folder: &Path) -> Result<Self, String> {
        let failed = |e: io::Error| format!("{}: {e}", folder.display());
        fs::create_dir_all(folder).map_err(failed)?;
        let lock = lock(folder).map_err(|e| match e {
            None => format!("{}: this phone is already open in another Nemu", folder.display()),
            Some(e) => failed(e),
        })?;
        let state = folder.join("state");
        recover(&state).map_err(failed)?;
        apply_snapshot_settings(folder).map_err(failed)?;
        // A save would replace it.
        if !complete(&state) && state.join("nor.bin").exists() {
            return Err(format!("{}: this is not a complete saved phone", state.display()));
        }
        Ok(Self { folder: folder.into(), _lock: lock, busy: Mutex::new(()) })
    }

    pub(crate) fn folder(&self) -> &Path { &self.folder }

    pub fn hold(&self) -> MutexGuard<'_, ()> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// In milliseconds since 1970, 0 if Nemu has not saved it yet.
    pub fn saved_at(&self) -> u64 {
        saved_at(&self.folder.join("state"))
    }

    pub fn card(&self) -> PathBuf {
        self.folder.join("card.img")
    }

    /// Has the phone got the settings for the internet since its user switched that on?
    pub fn was_offered(&self) -> bool {
        self.folder.join(OFFERED).exists()
    }

    /// If this fails, the phone gets them once more.
    pub fn set_offered(&self, offered: bool) {
        let path = self.folder.join(OFFERED);
        let _ = if offered { fs::write(path, []) } else { fs::remove_file(path) };
    }

    /// Did the user ask for the settings again, and does the phone not use them yet?
    pub fn was_asked(&self) -> bool {
        self.folder.join(ASKED).exists()
    }

    /// If this fails, the phone goes on with the settings that its user selected, if they can work.
    pub fn set_asked(&self, asked: bool) {
        let path = self.folder.join(ASKED);
        let _ = if asked { fs::write(path, []) } else { fs::remove_file(path) };
    }

    pub fn was_mms_offered(&self) -> bool {
        self.folder.join(MMS_OFFERED).exists()
    }

    /// Send the settings message again at the next start.
    pub fn send_settings(&self) {
        self.set_offered(false);
        self.set_mms_offered(false);
        self.set_asked(true);
    }

    /// If this fails, the phone gets them once more, as the internet ones do: see
    /// [`Storage::set_offered`].
    pub fn set_mms_offered(&self, offered: bool) {
        let path = self.folder.join(MMS_OFFERED);
        let _ = if offered { fs::write(path, []) } else { fs::remove_file(path) };
    }

    pub fn is_new(&self) -> bool {
        saved_dir(&self.folder).is_none()
    }

    pub fn load(&self) -> Result<Option<Saved>, String> {
        let Some(dir) = saved_dir(&self.folder) else { return Ok(None) };
        let read = |name| fs::read(dir.join(name)).map_err(|e| format!("{}: {e}", dir.join(name).display()));
        let (flash, rtc) = (read("nor.bin")?, read("rtc.bin")?);
        let time = fs::metadata(dir.join("rtc.bin")).and_then(|m| m.modified());
        let at = time.map_err(|e| format!("{}: {e}", dir.display()))?;
        let rtc = std::array::from_fn(|i| u16::from_le_bytes([rtc[2 * i], rtc[2 * i + 1]]));
        let sim = match fs::read(dir.join(SIM)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            sim => Some(sim.map_err(|e| format!("{}: {e}", dir.join(SIM).display()))?),
        };
        Ok(Some(Saved { flash, at, rest: Rest { rtc, sim } }))
    }

    /// Copy the saved phone to [`to`], unless there is such a copy.
    fn keep_before(&self, to: &str) -> Result<(), String> {
        let Some(from) = saved_dir(&self.folder) else { return Ok(()) };
        let (part, to) = (self.folder.join("state.copy"), self.folder.join(to));
        if complete(&to) {
            return Ok(());
        }
        let _ = fs::remove_dir_all(&part);
        let copied = (|| {
            fs::create_dir(&part)?;
            for name in ["nor.bin", SIM, "rtc.bin"].into_iter().filter(|name| from.join(name).exists()) {
                // with its time, which is that of the phone's clock
                write_as_of(&part.join(name), &fs::read(from.join(name))?, fs::metadata(from.join(name))?.modified()?)?;
            }
            sync_folder(&part)?;
            fs::rename(&part, &to)?;
            sync_folder(&self.folder)
        })();
        copied.map_err(|e| {
            let _ = fs::remove_dir_all(&part);
            reason(&e)
        })
    }

    /// See [`BEFORE_CHARGING`].
    pub fn keep_before_charging(&self) -> Result<(), String> {
        let _held = self.hold();
        self.keep_before(BEFORE_CHARGING)
    }

    /// See [`BEFORE_FLAGS`].
    pub fn keep_before_flags(&self) -> Result<(), String> {
        let _held = self.hold();
        self.keep_before(BEFORE_FLAGS)
    }

    /// `at` is when the clock was read, and `learned` what the JIT says, or nothing.
    pub fn save(&self, flash: &[u8], rest: &Rest, at: SystemTime, learned: &[u8]) -> Result<(), String> {
        let _held = self.hold();
        self.save_held(flash, rest, at, learned)
    }

    fn save_held(&self, flash: &[u8], rest: &Rest, at: SystemTime, learned: &[u8]) -> Result<(), String> {
        apply_snapshot_settings(&self.folder).map_err(|e| reason(&e))?;
        save(flash, rest, at, &self.folder.join("state"), false, None).map_err(|e| reason(&e))?;
        keep_learned(&self.folder, learned);
        Ok(())
    }

    /// Change the saved phone while nothing else reads or writes it. `work` sees it and returns
    /// whether its flash changed, which is saved with the rest as it was. A phone that has not
    /// started has nothing saved yet.
    pub(crate) fn change<T>(&self, work: impl FnOnce(&mut Saved) -> Result<(T, bool), String>) -> Result<T, String> {
        let _held = self.hold();
        let Some(mut saved) = self.load()? else { return Err("Start the phone once first.".into()) };
        let (value, changed) = work(&mut saved)?;
        if changed {
            let learned = self.learned().unwrap_or_default();
            self.save_held(&saved.flash, &saved.rest, saved.at, &learned)?;
        }
        Ok(value)
    }

    /// Commit the restored storage before its machine can be installed. Use the same
    /// directory transaction as ordinary saves, but never the clock-only shortcut.
    pub fn restore(&self, flash: &[u8], rest: &Rest, at: SystemTime, settings: Option<SnapshotSettings>) -> Result<(), RestoreError> {
        let _held = self.hold();
        apply_snapshot_settings(&self.folder).map_err(|e| RestoreError { reason: reason(&e), pause: true })?;
        let before = self.load().map_err(|reason| RestoreError { reason, pause: false })?;
        let configuration = SnapshotSettings::current(&self.folder).map_err(|e| RestoreError { reason: reason(&e), pause: false })?;
        let state = self.folder.join("state");
        if let Err(error) = save(flash, rest, at, &state, true, settings) {
            // A failed rename or sync may already have published the new generation.
            // Recover while no saver can run, then resume only if the old save survived.
            let recovered = recover(&state).and_then(|()| apply_snapshot_settings(&self.folder)).and_then(|()| sync_folder(&self.folder));
            let unchanged = recovered.is_ok() && self.load().is_ok_and(|after| after == before)
                && SnapshotSettings::current(&self.folder).is_ok_and(|after| after == configuration);
            let why = recovered.err().map(|e| format!(". Recovery failed: {}", reason(&e))).unwrap_or_default();
            return Err(RestoreError { reason: format!("{}{why}", reason(&error)), pause: !unchanged });
        }
        apply_snapshot_settings(&self.folder).map_err(|e| RestoreError { reason: reason(&e), pause: true })
    }

    pub fn learned(&self) -> Option<Vec<u8>> {
        learned(&self.folder)
    }

    /// Made at the first start. A new phone gets the fake SIM; one that was used without it
    /// does not, because its call log would be deleted.
    pub fn settings(&self) -> Result<Settings, String> {
        if let Some(settings) = Settings::read(&self.folder)? {
            return Ok(settings);
        }
        let settings = Settings { identity: new_identity()?, fake_sim: self.is_new(), fake_network: true, internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None };
        let path = self.folder.join(SETTINGS);
        replace(&path, settings.to_text().as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(settings)
    }
}

/// What the JIT learned about the phone's code, beside `state`. It only makes the next start faster,
/// so nobody hears of it when it is missing, damaged or cannot be written.
const LEARNED: &str = "learned.bin";
pub(crate) const LARGEST_LEARNED: u64 = 256 << 10;

/// From the folder of a phone. The file may be from anybody; the JIT looks whether it is any use.
pub(crate) fn learned(folder: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = File::open(folder.join(LEARNED)).ok()?;
    file.take(LARGEST_LEARNED + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LARGEST_LEARNED).then_some(bytes)
}

/// Without anything new, keep what there is.
pub(crate) fn keep_learned(folder: &Path, bytes: &[u8]) {
    if !bytes.is_empty() {
        if let Err(e) = replace(&folder.join(LEARNED), bytes) {
            complain(format_args!("{}: {e}", folder.join(LEARNED).display()));
        }
    }
}

/// A new one from the system's random numbers.
pub fn new_identity() -> Result<Identity, String> {
    let mut random = [0; identity::RANDOM];
    getrandom::fill(&mut random).map_err(|e| format!("random numbers: {e}"))?;
    Ok(Identity::from_random(random))
}

/// In words that fit behind "Could not save: ".
pub fn reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "not enough space on this device".into(),
        io::ErrorKind::PermissionDenied => "Nemu may not write to its storage".into(),
        _ => e.to_string(),
    }
}

/// See [`Storage::saved_at`]. Only Nemu's own saves have the hashes.
pub(crate) fn saved_at(state: &Path) -> u64 {
    let time = fs::metadata(state.join("rtc.bin")).and_then(|m| m.modified());
    time.ok().filter(|_| state.join("nor.hashes").exists()).map_or(0, milliseconds)
}

/// Write a small file so that a kill leaves the old one or the new one.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = path.with_extension("part");
    write(&part, bytes)?;
    fs::rename(&part, path)?;
    path.parent().map_or(Ok(()), sync_folder)
}

/// Open the image of a memory card for one phone, and make a formatted one if there is none.
pub(crate) fn open_card(path: &Path) -> Result<File, String> {
    let failed = |e: io::Error| format!("{}: {e}", path.display());
    let mut file =
        File::options().read(true).write(true).create(true).truncate(false).open(path).map_err(failed)?;
    #[cfg(not(target_family = "wasm"))] // there, each phone has only its own
    file.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => format!("{}: another phone has this memory card", path.display()),
        TryLockError::Error(e) => failed(e),
    })?;
    if file.metadata().map_err(failed)?.len() == 0 {
        let mut id = [0; 4];
        getrandom::fill(&mut id).map_err(|e| e.to_string())?;
        let made = file.set_len(CARD_SIZE).and_then(|()| format_fat32(&mut file, u32::from_le_bytes(id)));
        if let Err(e) = made {
            let _ = file.set_len(0); // the next try makes it again
            return Err(failed(e));
        }
    }
    // The phone would write into any other file that the user has chosen by mistake.
    let mut first = [0; 512];
    let read = BlockDevice::read(&mut file, 0, &mut first);
    if read.is_err() || first[510..] != [0x55, 0xAA] && first != [0; 512] {
        return Err(format!("{}: this is not the image of a memory card", path.display()));
    }
    Ok(file)
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_as_of(path, bytes, SystemTime::now())
}

fn write_as_of(path: &Path, bytes: &[u8], time: SystemTime) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.set_modified(time)?;
    file.sync_all()
}

/// Windows cannot open a folder like this, and has no need to.
pub(crate) fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}

/// One hash for each block of the flash. Another hash function in a later build only
/// costs one save that was not needed.
fn block_hashes(flash: &[u8]) -> Vec<u8> {
    flash
        .chunks(BLOCK_SIZE)
        .flat_map(|block| {
            let mut h = DefaultHasher::new();
            block.hash(&mut h);
            h.finish().to_le_bytes()
        })
        .collect()
}

/// Write the files into a new directory, move the old one aside, put the new one in its
/// place. Every step leaves one complete save; [`recover`] finishes what a kill interrupted.
/// If flash and SIM card have not changed, only the clock is written, or the phone's clock would
/// go back at the next start.
fn save(flash: &[u8], rest: &Rest, at: SystemTime, dir: &Path, whole: bool, settings: Option<SnapshotSettings>) -> io::Result<()> {
    #[cfg(test)]
    testing::checkpoint("before")?;
    let (mut hashes, rtc) = (block_hashes(flash), rest.rtc.map(u16::to_le_bytes));
    hashes.extend(rest.sim.iter().flat_map(|sim| block_hashes(sim)));
    if !whole && fs::read(dir.join("nor.hashes")).is_ok_and(|saved| saved == hashes) {
        let part = dir.join("rtc.part");
        write_as_of(&part, rtc.as_flattened(), at)?;
        fs::rename(part, dir.join("rtc.bin"))?;
        return sync_folder(dir);
    }
    let (new, old) = (dir.with_extension("new"), dir.with_extension("old"));
    let _ = fs::remove_dir_all(&new);
    let written = (|| {
        fs::create_dir(&new)?;
        write(&new.join("nor.bin"), flash)?;
        if let Some(sim) = &rest.sim {
            write(&new.join(SIM), sim)?;
        }
        if let Some(settings) = settings {
            write(&new.join(SNAPSHOT_SETTINGS), &settings.bytes())?;
        }
        write_as_of(&new.join("rtc.bin"), rtc.as_flattened(), at)?;
        write(&new.join("nor.hashes"), &hashes)?;
        sync_folder(&new)
    })();
    if let Err(e) = written {
        let _ = fs::remove_dir_all(&new); // gives the space back
        return Err(e);
    }
    #[cfg(test)]
    testing::checkpoint("staged")?;
    if dir.exists() {
        let _ = fs::remove_dir_all(&old);
        fs::rename(dir, &old)?;
    }
    #[cfg(test)]
    testing::checkpoint("old-moved")?;
    if let Err(e) = fs::rename(&new, dir) {
        let _ = fs::rename(&old, dir);
        return Err(e);
    }
    #[cfg(test)]
    testing::checkpoint("new-moved")?;
    if let Some(parent) = dir.parent() {
        sync_folder(parent)?;
    }
    #[cfg(test)]
    testing::checkpoint("synced")?;
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

pub(crate) fn complete(dir: &Path) -> bool {
    let size = |name| fs::metadata(dir.join(name)).map_or(0, |m| m.len());
    // The size of a flash is a power of 2. `rtc.bin` comes after it, so it is there only if all of
    // the flash is. Whether it is the size that the phone needs is known when it starts.
    let flash = size("nor.bin");
    flash >= 1 << 20 && flash.is_power_of_two() && size("rtc.bin") == RTC_SIZE as u64
}

/// Finish or undo a save that was killed while it swapped the directories.
pub(crate) fn recover(dir: &Path) -> io::Result<()> {
    let (new, old) = (dir.with_extension("new"), dir.with_extension("old"));
    let mut changed = false;
    if !complete(dir) {
        // The old one was moved away only after the new one was complete.
        if let Some(best) = [&new, &old].into_iter().find(|d| complete(d)) {
            if dir.exists() {
                fs::remove_dir_all(dir)?;
            }
            fs::rename(best, dir)?;
            changed = true;
        }
    }
    for rest in [new, old] {
        if rest.exists() {
            fs::remove_dir_all(rest)?;
            changed = true;
        }
    }
    if let Some(parent) = dir.parent().filter(|_| changed) {
        sync_folder(parent)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub const FLASH: usize = 64 << 20;

    thread_local! {
        static FAIL: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
    }

    pub fn fail_next(point: &'static str) {
        FAIL.with(|fail| fail.set(Some(point)));
    }

    /// Fault injection is thread-local, except the subprocess-only crash switch.
    /// Production builds contain neither state nor checkpoint calls.
    pub fn checkpoint(point: &str) -> io::Result<()> {
        if std::env::var("NEMU_STORAGE_CRASH").as_deref() == Ok(point) {
            std::process::exit(86);
        }
        let fails = FAIL.with(|fail| {
            if fail.get() == Some(point) { fail.set(None); true } else { false }
        });
        if fails { Err(io::Error::other(format!("injected at {point}"))) } else { Ok(()) }
    }

    /// A folder that is deleted at the end.
    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nemu-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A complete save whose flash is all `byte`, without using the disk for it.
    pub fn fake(dir: &Path, byte: u8) {
        fs::create_dir_all(dir).unwrap();
        let mut nor = File::create(dir.join("nor.bin")).unwrap();
        nor.write_all(&[byte]).unwrap();
        nor.set_len(FLASH as u64).unwrap();
        fs::write(dir.join("rtc.bin"), [byte; RTC_SIZE]).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn rtc(rtc: [u16; 4]) -> Rest {
        Rest { rtc, sim: None }
    }

    #[test]
    fn a_save_replaces_the_old_one_or_leaves_it() {
        let temp = Temp::new("save");
        let dir = temp.0.join("state");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("nor.bin"), b"from the app").unwrap();
        let mut flash = vec![0xFF; 2 * BLOCK_SIZE];

        save(&flash, &rtc([1, 2, 3, 4]), SystemTime::now(), &dir, false, None).unwrap();
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap(), flash);
        assert_eq!(fs::read(dir.join("rtc.bin")).unwrap(), [1, 0, 2, 0, 3, 0, 4, 0]);

        // The same flash: only the clock is written.
        fs::write(dir.join("nor.bin"), b"untouched").unwrap();
        save(&flash, &rtc([9; 4]), SystemTime::now(), &dir, false, None).unwrap();
        assert_eq!(fs::read(dir.join("rtc.bin")).unwrap()[0], 9);
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap(), b"untouched");

        // The new directory cannot be made: the old save stays.
        flash[BLOCK_SIZE] = 0;
        fs::write(dir.with_extension("new"), b"in the way").unwrap();
        assert!(save(&flash, &rtc([9; 4]), SystemTime::now(), &dir, false, None).is_err());
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap(), b"untouched");

        fs::remove_file(dir.with_extension("new")).unwrap();
        save(&flash, &rtc([9; 4]), SystemTime::now(), &dir, false, None).unwrap();
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap()[BLOCK_SIZE], 0);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1, "a leftover");

        // The same flash, but another SIM card.
        for sim in [b"one", b"two"] {
            save(&flash, &Rest { sim: Some(sim.into()), ..rtc([9; 4]) }, SystemTime::now(), &dir, false, None).unwrap();
            assert_eq!(fs::read(dir.join(SIM)).unwrap(), sim);
        }
    }

    #[test]
    fn snapshot_storage_crashes_select_one_complete_generation() {
        for (point, managed) in ["before", "staged", "old-moved", "new-moved", "synced", "settings-written", "settings-cleared"]
            .into_iter().flat_map(|point| [false, true].map(|managed| (point, managed))) {
            let temp = Temp::new(&format!("snapshot-crash-{point}-{managed}"));
            let storage = Storage::open(&temp.0).unwrap();
            storage.save(&vec![1; 2 << 20], &Rest { rtc: [1; 4], sim: Some(vec![1; 13]) }, SystemTime::now(), &[]).unwrap();
            storage.settings().unwrap();
            if managed {
                replace(&temp.0.join("phone.json"), br#"{"name":"Current","skin":"skin","fake_sim":false,"fake_network":true}"#).unwrap();
            }
            drop(storage);
            let exit = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "storage::tests::snapshot_storage_crash_child", "--nocapture"])
                .env("NEMU_STORAGE_CRASH_DIR", &temp.0).env("NEMU_STORAGE_CRASH", point).status().unwrap();
            assert_eq!(exit.code(), Some(86), "{point}");
            let storage = Storage::open(&temp.0).unwrap();
            let saved = storage.load().unwrap().unwrap();
            let expected = if matches!(point, "before" | "staged") { 1 } else { 2 };
            assert!(saved.flash == vec![expected; 2 << 20], "{point}: mixed flash");
            assert_eq!(saved.rest.sim, Some(vec![expected; 13]), "{point}: mixed SIM");
            assert_eq!(saved.rest.rtc, [u16::from(expected); 4], "{point}: mixed clock");
            assert_eq!(SnapshotSettings::current(&temp.0).unwrap(), Some(SnapshotSettings {
                fake_sim: expected == 2, fake_network: expected == 1,
            }), "{point}: storage and settings must select the same generation");
            assert!(!temp.0.join("state").join(SNAPSHOT_SETTINGS).exists());
            if managed {
                let d: serde_json::Value = serde_json::from_slice(&fs::read(temp.0.join("phone.json")).unwrap()).unwrap();
                assert_eq!(d["name"], "Current");
                assert_eq!(d["skin"], "skin");
            }
            assert!(!temp.0.join("state.new").exists() && !temp.0.join("state.old").exists());
        }
    }

    #[test]
    fn snapshot_settings_journal_is_applied_before_an_ordinary_save() {
        let temp = Temp::new("snapshot-settings-save");
        let storage = Storage::open(&temp.0).unwrap();
        storage.settings().unwrap();
        let flash = vec![1; 2 << 20];
        storage.save(&flash, &rtc([1; 4]), SystemTime::now(), &[]).unwrap();
        let target = SnapshotSettings { fake_sim: false, fake_network: false };
        fail_next("settings-written");
        assert!(storage.restore(&flash, &rtc([2; 4]), SystemTime::now(), Some(target)).is_err());
        assert!(temp.0.join("state").join(SNAPSHOT_SETTINGS).exists());
        storage.save(&flash, &rtc([3; 4]), SystemTime::now(), &[]).unwrap();
        assert_eq!(SnapshotSettings::current(&temp.0).unwrap(), Some(target));
        assert!(!temp.0.join("state").join(SNAPSHOT_SETTINGS).exists());
        assert_eq!(storage.load().unwrap().unwrap().rest.rtc, [3; 4]);
    }

    #[test]
    fn snapshot_storage_crash_child() {
        let Some(folder) = std::env::var_os("NEMU_STORAGE_CRASH_DIR") else { return };
        let storage = Storage::open(Path::new(&folder)).unwrap();
        storage.restore(&vec![2; 2 << 20], &Rest { rtc: [2; 4], sim: Some(vec![2; 13]) }, SystemTime::now(),
            Some(SnapshotSettings { fake_sim: true, fake_network: false })).unwrap();
        panic!("the selected checkpoint must terminate the child");
    }

    #[test]
    fn a_killed_save_leaves_the_old_phone_or_the_new_one() {
        // (complete before the kill, begun but incomplete, whose phone is there afterwards)
        for (saves, begun, expected) in [
            (&[("state", 1)][..], Some("state.new"), Some(1)),
            (&[("state", 1), ("state.new", 2)], None, Some(1)),
            (&[("state.old", 1), ("state.new", 2)], None, Some(2)),
            (&[("state.old", 1), ("state", 2)], None, Some(2)),
            (&[("state.new", 2)], None, Some(2)),
            (&[], Some("state.new"), None),
        ] {
            let temp = Temp::new("kill");
            saves.iter().for_each(|&(name, byte)| fake(&temp.0.join(name), byte));
            if let Some(name) = begun {
                fs::create_dir_all(temp.0.join(name)).unwrap();
                fs::write(temp.0.join(name).join("nor.bin"), b"half").unwrap();
            }
            let storage = Storage::open(&temp.0).unwrap();
            assert_eq!(storage.load().unwrap().map(|s| s.flash[0]), expected, "{saves:?} {begun:?}");
            assert!(!temp.0.join("state.new").exists() && !temp.0.join("state.old").exists());
        }
    }

    #[test]
    fn a_folder_is_used_once_at_a_time() {
        let temp = Temp::new("lock");
        let first = Storage::open(&temp.0).unwrap();
        assert!(Storage::open(&temp.0).err().unwrap().contains("already open"));
        drop(first);
        Storage::open(&temp.0).unwrap();
    }

    #[test]
    fn a_copy_from_before_is_made_once() {
        let temp = Temp::new("before");
        let storage = Storage::open(&temp.0).unwrap();
        for kept in [storage.keep_before_charging(), storage.keep_before_flags()] {
            kept.unwrap(); // nothing is saved yet
        }
        let copy = temp.0.join(BEFORE_CHARGING);
        assert!(!copy.exists());
        let then = SystemTime::now() - Duration::from_secs(5000);
        for byte in [1, 2] {
            storage.save(&vec![byte; 1 << 20], &Rest { rtc: [byte.into(); 4], sim: Some(vec![byte; 9]) }, then, &[]).unwrap();
            storage.keep_before_charging().unwrap();
        }
        let read = |name| fs::read(copy.join(name)).unwrap();
        assert!(read("nor.bin") == vec![1; 1 << 20] && read(SIM) == [1; 9] && read("rtc.bin") == [1, 0].repeat(4));
        assert_eq!(fs::metadata(copy.join("rtc.bin")).unwrap().modified().unwrap(), then);
        assert_eq!(storage.load().unwrap().unwrap().flash[0], 2);
        assert!(!temp.0.join("state.copy").exists());
        // the switch has its own copy, older than any of its changes; the first keep
        // sees the flash with the chargers already learned, and stays
        storage.keep_before_flags().unwrap();
        let flags = temp.0.join(BEFORE_FLAGS);
        assert!(fs::read(flags.join("nor.bin")).unwrap() == vec![2; 1 << 20]);
        storage.save(&vec![3; 1 << 20], &Rest { rtc: [3; 4], sim: None }, then, &[]).unwrap();
        storage.keep_before_flags().unwrap();
        assert!(fs::read(flags.join("nor.bin")).unwrap() == vec![2; 1 << 20]);
    }

    #[test]
    fn a_phone_remembers_when_it_was_saved() {
        let temp = Temp::new("when");
        let storage = Storage::open(&temp.0).unwrap();
        let at = |seconds| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        let flash = vec![1; FLASH];
        for time in [at(1_000_000_000), at(1_100_000_000)] {
            // the second one writes only the clock
            storage.save(&flash, &rtc([0; 4]), time, &[]).unwrap();
            assert_eq!(storage.load().unwrap().unwrap().at, time);
        }
    }

    #[test]
    fn a_card_is_made_once_and_used_by_one_phone() {
        let temp = Temp::new("card");
        fs::create_dir_all(&temp.0).unwrap();
        let path = temp.0.join("card.img");
        let first = open_card(&path).unwrap();
        assert_eq!(first.metadata().unwrap().len(), CARD_SIZE);
        assert!(open_card(&path).unwrap_err().contains("another phone"));
        drop(first);
        let made = fs::read(&path).unwrap();
        open_card(&path).unwrap();
        assert!(fs::read(&path).unwrap() == made, "it is not formatted again");
    }

    #[test]
    fn a_damaged_phone_is_not_replaced_by_a_new_one() {
        let temp = Temp::new("damaged");
        fs::create_dir_all(temp.0.join("state")).unwrap();
        fs::write(temp.0.join("state/nor.bin"), b"half").unwrap();
        assert!(Storage::open(&temp.0).is_err());
        assert_eq!(fs::read(temp.0.join("state/nor.bin")).unwrap(), b"half");
    }

    #[test]
    fn what_the_jit_learned_stays_until_it_says_more() {
        let temp = Temp::new("learned");
        let storage = Storage::open(&temp.0).unwrap();
        assert_eq!(storage.learned(), None);
        let flash = vec![1; 1 << 20];
        for (learned, kept) in [(&b"one"[..], b"one"), (b"", b"one"), (b"two", b"two")] {
            storage.save(&flash, &rtc([0; 4]), SystemTime::now(), learned).unwrap();
            assert_eq!(storage.learned().unwrap(), kept);
        }
        let file = File::options().write(true).open(temp.0.join(LEARNED)).unwrap();
        file.set_len(LARGEST_LEARNED).unwrap();
        assert_eq!(storage.learned().unwrap().len() as u64, LARGEST_LEARNED);
        file.set_len(LARGEST_LEARNED + 1).unwrap();
        assert_eq!(storage.learned(), None, "nobody reads a huge file");
    }

    #[test]
    fn settings_are_made_once_and_kept() {
        let temp = Temp::new("settings");
        let storage = Storage::open(&temp.0).unwrap();
        let settings = storage.settings().unwrap();
        assert!(settings.fake_sim, "a new phone has it");
        fake(&temp.0.join("state"), 1);
        assert_eq!(storage.settings().unwrap(), settings);
        fs::write(temp.0.join("phone.txt"), "imei = nonsense\n").unwrap();
        assert!(storage.settings().is_err());
    }

    #[test]
    fn the_folder_of_the_app_opens_and_stays_as_it_is() {
        let temp = Temp::new("app");
        fake(&temp.0, 7);
        let storage = Storage::open(&temp.0).unwrap();
        assert!(!storage.settings().unwrap().fake_sim, "it was used without one");
        assert_eq!(storage.load().unwrap().unwrap().flash[0], 7);
        storage.save(&vec![8; FLASH], &rtc([0; 4]), SystemTime::now(), &[]).unwrap();
        assert_eq!(storage.load().unwrap().unwrap().flash[0], 8);
        let mut first = [0];
        io::Read::read_exact(&mut File::open(temp.0.join("nor.bin")).unwrap(), &mut first).unwrap();
        assert_eq!(first, [7]);
    }
}
