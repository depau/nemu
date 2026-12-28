//! Copy Java applications and their record stores between phones of one family.
//!
//! The phone's file server does all file access. The same code therefore works with any cable,
//! without reading a saved phone's flash or card behind its back.

use std::collections::{HashMap, HashSet};
use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nemu_usb::files::{Entry, Error, Place, Reply, Request, Store};
use serde_json::{json, Value};
use zip::ZipArchive;

use crate::model::{Board, Model};
use crate::phones::{stop, Progress, Stopped};
use crate::Phone;

const SOURCES: [(Store, &str); 4] = [
    (Store::Memory, "predefjava/predefgames"),
    (Store::Memory, "predefjava/predefcollections"),
    (Store::Memory, "predefgallery/Apps"),
    (Store::Card, "Apps"),
];
const MAX_APPS: usize = 256;
const MAX_FILE: u64 = 64 << 20;
const MAX_TEXT: usize = 1 << 20;
const MAX_SAVES: usize = 128;
const MAX_TOTAL: u64 = 512 << 20;

/// The cable operations that copying needs. A real phone can use the same implementation as an
/// emulated one; only the adapter that queues a request differs.
trait Access {
    fn ask(&self, request: Request, progress: &Progress, base: u64, size: u64) -> Result<Reply, Error>;
}

impl Access for Phone {
    fn ask(&self, request: Request, progress: &Progress, base: u64, size: u64) -> Result<Reply, Error> {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let (id, answer) = self.request_private(request);
        loop {
            if progress.cancelled.load(Ordering::Relaxed) {
                self.cancel(id);
                return Err(Error::Cancelled);
            }
            if let Some((_, amount)) = self.with_status(|status| status.progress).filter(|(running, _)| *running == id) {
                progress.done.store(base + amount.min(size), Ordering::Relaxed);
            }
            match answer.recv_timeout(Duration::from_millis(25)) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Gone),
            }
        }
    }
}

fn failed(error: Error) -> Stopped {
    match error {
        Error::Cancelled => Stopped::Cancelled,
        Error::Io(error) => error.into(),
        error => error.to_string().into(),
    }
}

struct Buffer(Arc<Mutex<Vec<u8>>>, u64);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut data = self.0.lock().unwrap();
        if (data.len() + bytes.len()) as u64 > self.1 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the file is larger than its directory entry"));
        }
        data.extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn entries(access: &impl Access, place: Place, progress: &Progress) -> Result<Vec<Entry>, Error> {
    match access.ask(Request::List(place), progress, 0, 0)? {
        Reply::Entries(entries) => Ok(entries),
        _ => Err(Error::Refused(0)),
    }
}

fn read(access: &impl Access, file: &SourceFile, progress: &Progress, base: u64) -> Result<Vec<u8>, Stopped> {
    read_limited(access, file, progress, base, MAX_FILE)
}

fn read_limited(access: &impl Access, file: &SourceFile, progress: &Progress, base: u64, limit: u64) -> Result<Vec<u8>, Stopped> {
    if file.size > limit {
        return Err(stop(format!("{} is too large to copy.", file.name)));
    }
    let data = Arc::new(Mutex::new(Vec::with_capacity(file.size as usize)));
    let writer = Buffer(data.clone(), limit);
    access
        .ask(Request::Get(file.place.clone(), Box::new(writer)), progress, base, file.size)
        .map_err(failed)?;
    progress.done.store(base + file.size, Ordering::Relaxed);
    let bytes = std::mem::take(&mut *data.lock().unwrap());
    Ok(bytes)
}

fn write(access: &impl Access, place: Place, bytes: Vec<u8>, progress: &Progress, base: u64) -> Result<(), Stopped> {
    let size = bytes.len() as u64;
    access.ask(Request::Put(place, Box::new(Cursor::new(bytes))), progress, base, size).map_err(failed)?;
    progress.done.store(base + size, Ordering::Relaxed);
    Ok(())
}

#[derive(Clone)]
struct SourceFile {
    name: String,
    place: Place,
    size: u64,
}

struct App {
    id: String,
    stem: String,
    name: String,
    version: String,
    size: u64,
    saved: bool,
    reason: Option<String>,
    download: Option<String>,
    files: Vec<SourceFile>,
}

impl App {
    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "version": self.version,
            "size": self.size,
            "saved": self.saved,
            "copyable": self.reason.is_none(),
            "reason": self.reason,
            "download": self.download,
        })
    }

    fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }
}

type Attributes = HashMap<String, String>;

fn attributes(bytes: &[u8]) -> Attributes {
    let text = String::from_utf8_lossy(bytes);
    let mut result = Attributes::new();
    let mut last = None;
    for line in text.lines() {
        if let Some(continued) = line.strip_prefix(' ') {
            if let Some(key) = &last {
                if let Some(value) = result.get_mut(key) {
                    value.push_str(continued);
                }
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let key = key.trim().trim_start_matches('\u{FEFF}').to_owned();
        result.insert(key.clone(), value.trim().to_owned());
        last = Some(key);
    }
    result
}

fn manifest(jar: &[u8]) -> Result<Attributes, ()> {
    let mut archive = ZipArchive::new(Cursor::new(jar)).map_err(|_| ())?;
    let mut manifest = match archive.by_name("META-INF/MANIFEST.MF") {
        Ok(manifest) => manifest,
        Err(zip::result::ZipError::FileNotFound) => return Ok(Attributes::new()),
        Err(_) => return Err(()),
    };
    let mut bytes = Vec::new();
    manifest.by_ref().take(MAX_TEXT as u64 + 1).read_to_end(&mut bytes).map_err(|_| ())?;
    if bytes.len() > MAX_TEXT {
        return Err(());
    }
    Ok(attributes(&bytes))
}

fn clean(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(most).collect()
}

fn saved_for(stem: &str, name: &str) -> bool {
    if !name.to_ascii_lowercase().ends_with(".rms") {
        return false;
    }
    let Some(rest) = name.strip_prefix(stem) else { return false };
    let rest = rest.strip_prefix('\u{7F}').unwrap_or(rest);
    rest.starts_with("_m_") || rest.starts_with("_s_")
}

fn source_file(folder: &Place, entry: &Entry) -> SourceFile {
    SourceFile {
        name: entry.name.clone(),
        place: Place::new(folder.store, format!("{}/{}", folder.path, entry.name)),
        size: entry.size.into(),
    }
}

fn describe(access: &impl Access, folder: &Place, jar: &Entry, siblings: &[Entry], progress: &Progress) -> Result<App, Stopped> {
    let stem = jar.name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(&jar.name).to_owned();
    let jad_name = format!("{stem}.jad");
    let jad = siblings.iter().find(|entry| !entry.folder && entry.name.eq_ignore_ascii_case(&jad_name));
    let jad_file = jad.map(|entry| source_file(folder, entry));
    if jad_file.as_ref().is_some_and(|file| file.size > MAX_TEXT as u64) {
        return Err(stop(format!("{jad_name} is too large to read.")));
    }
    let jad_bytes = jad_file.as_ref().map(|file| read_limited(access, file, progress, 0, MAX_TEXT as u64)).transpose()?;
    let jad_attributes = jad_bytes.as_deref().map(attributes).unwrap_or_default();

    let jar_file = source_file(folder, jar);
    let jar_bytes = read(access, &jar_file, progress, 0)?;
    let manifest = manifest(&jar_bytes);
    let manifest_attributes = manifest.as_ref().ok().cloned().unwrap_or_default();
    let attribute = |key: &str| jad_attributes.get(key).or_else(|| manifest_attributes.get(key));
    let name = attribute("MIDlet-Name").map(|name| clean(name, 200)).filter(|name| !name.is_empty()).unwrap_or_else(|| clean(&stem, 200));
    let version = attribute("MIDlet-Version").map_or_else(String::new, |version| clean(version, 100));
    let download = jad_attributes.get("MIDlet-Jar-URL").filter(|url| {
        (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= 2000 && !url.chars().any(|c| c.is_control())
    });

    let id = format!("{}:{}", if folder.store == Store::Card { "card" } else { "memory" }, jar_file.place.path);
    let saves: Vec<_> = siblings.iter().filter(|entry| !entry.folder && saved_for(&stem, &entry.name)).collect();
    if saves.len() > MAX_SAVES {
        return Err(stop(format!("{name} has too many record-store files.")));
    }
    let mut files = vec![jar_file];
    files.extend(jad_file);
    files.extend(saves.iter().map(|entry| source_file(folder, entry)));
    if files.iter().map(|file| file.size).sum::<u64>() > MAX_TOTAL {
        return Err(stop(format!("{name} is too large to copy.")));
    }
    let reason = if jar.read_only && folder.store == Store::Memory && folder.path.starts_with("predefjava/") {
        Some("Built into the firmware".into())
    } else if manifest.is_err() {
        Some("Locked to this phone".into())
    } else {
        None
    };
    Ok(App {
        id,
        stem,
        name,
        version,
        size: jar.size.into(),
        saved: !saves.is_empty(),
        reason,
        download: download.cloned(),
        files,
    })
}

fn list_with(access: &impl Access, progress: &Progress) -> Result<Vec<App>, Stopped> {
    let mut apps = Vec::new();
    for (store, path) in SOURCES {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(Stopped::Cancelled);
        }
        let folder = Place::new(store, path);
        let found = match entries(access, folder.clone(), progress) {
            Ok(found) => found,
            Err(Error::NotFound | Error::NoCard) => continue,
            Err(error) => return Err(failed(error)),
        };
        for jar in found.iter().filter(|entry| {
            !entry.folder && entry.name.rsplit_once('.').is_some_and(|(_, ending)| ending.eq_ignore_ascii_case("jar"))
        }) {
            if apps.len() == MAX_APPS {
                return Err(stop("There are too many Java applications to list."));
            }
            apps.push(describe(access, &folder, jar, &found, progress)?);
        }
    }
    apps.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(apps)
}

/// List the Java applications, including those that cannot be copied and why.
pub fn list_apps(phone: &Phone, progress: &Progress) -> Result<Value, Stopped> {
    Ok(list_with(phone, progress)?.iter().map(App::json).collect())
}

fn same_family(one: &Model, other: &Model) -> bool {
    matches!((&one.board, &other.board), (Board::Rap(_), Board::Rap(_)) | (Board::Dct3(_), Board::Dct3(_)))
}

fn belongs_to(name: &str, app: &App) -> bool {
    name.eq_ignore_ascii_case(&format!("{}.jar", app.stem))
        || name.eq_ignore_ascii_case(&format!("{}.jad", app.stem))
        || saved_for(&app.stem, name)
}

fn copy_with(
    source: &impl Access,
    target: &impl Access,
    ids: &[String],
    card: bool,
    overwrite: bool,
    progress: &Progress,
) -> Result<Value, Stopped> {
    let apps = list_with(source, progress)?;
    let mut selected = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(stop("An application is selected more than once."));
        }
        let app = apps.iter().find(|app| &app.id == id).ok_or_else(|| stop("An application is no longer on the source phone."))?;
        if let Some(reason) = &app.reason {
            return Err(stop(format!("{} cannot be copied: {reason}.", app.name)));
        }
        selected.push(app);
    }
    if selected.is_empty() {
        return Ok(json!({"copied": 0, "savedGames": 0, "bytes": 0}));
    }
    let bytes = selected.iter().map(|app| app.bytes()).sum::<u64>();
    if bytes > MAX_TOTAL {
        return Err(stop("The selected applications are too large to copy at once."));
    }
    progress.total.store(bytes * 2, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);

    let mut target_names = HashSet::new();
    for file in selected.iter().flat_map(|app| &app.files) {
        if !target_names.insert(file.name.to_lowercase()) {
            return Err(stop("Two selected applications use the same file name on the target phone."));
        }
    }

    let target_folder = Place::new(if card { Store::Card } else { Store::Memory }, if card { "Apps" } else { "predefgallery/Apps" });
    let target_entries = match entries(target, target_folder.clone(), progress) {
        Ok(found) => found,
        Err(Error::NotFound) => {
            target.ask(Request::MakeFolder(target_folder.clone()), progress, 0, 0).map_err(failed)?;
            Vec::new()
        }
        Err(error) => return Err(failed(error)),
    };
    let mut there = Vec::new();
    for app in &selected {
        let mut collisions = target_entries.iter().filter(|entry| belongs_to(&entry.name, app)).peekable();
        if collisions.peek().is_some() {
            there.push(&app.name);
        }
        if collisions.any(|entry| entry.folder) {
            return Err(stop(format!("A folder on the target phone uses the name of {}.", app.name)));
        }
    }
    if !there.is_empty() && !overwrite {
        return Ok(json!({"copied": 0, "savedGames": 0, "bytes": 0, "there": there}));
    }

    let mut base = 0;
    let mut saved_games = 0;
    for app in &selected {
        let mut payload = Vec::new();
        for file in &app.files {
            let bytes = read(source, file, progress, base)?;
            base += file.size;
            payload.push((file, bytes));
        }
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(Stopped::Cancelled);
        }
        if overwrite {
            for old in target_entries.iter().filter(|entry| belongs_to(&entry.name, app)) {
                let place = Place::new(target_folder.store, format!("{}/{}", target_folder.path, old.name));
                target.ask(Request::Delete(place), progress, 0, 0).map_err(failed)?;
            }
        }
        for (file, bytes) in payload {
            let place = Place::new(target_folder.store, format!("{}/{}", target_folder.path, file.name));
            write(target, place, bytes, progress, base)?;
            base += file.size;
        }
        saved_games += usize::from(app.saved);
    }
    Ok(json!({"copied": selected.len(), "savedGames": saved_games, "bytes": bytes}))
}

/// Copy selected application ids from [`list_apps`]. Existing applications are touched only with
/// `overwrite`; without it nothing is copied if there are any, and `there` has their names.
pub fn copy_apps(
    source: &Phone,
    target: &Phone,
    ids: &[String],
    card: bool,
    overwrite: bool,
    progress: &Progress,
) -> Result<Value, Stopped> {
    if std::ptr::eq(source, target) {
        return Err(stop("Choose two different phones."));
    }
    if !same_family(source.model(), target.model()) {
        return Err(stop("The phones are not of the same family."));
    }
    copy_with(source, target, ids, card, overwrite, progress)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;

    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    use super::*;

    struct FakeFile {
        bytes: Vec<u8>,
        read_only: bool,
    }

    #[derive(Default)]
    struct Fake {
        files: Mutex<HashMap<String, FakeFile>>,
        folders: Mutex<HashSet<String>>,
        no_card: bool,
        cancelled: AtomicBool,
    }

    impl Fake {
        fn key(store: Store, path: &str) -> String {
            format!("{}:{path}", if store == Store::Card { "card" } else { "memory" })
        }

        fn add(&self, store: Store, path: &str, bytes: Vec<u8>, read_only: bool) {
            let mut at = String::new();
            for part in path.split('/').take(path.split('/').count() - 1) {
                at = if at.is_empty() { part.into() } else { format!("{at}/{part}") };
                self.folders.lock().unwrap().insert(Self::key(store, &at));
            }
            self.files.lock().unwrap().insert(Self::key(store, path), FakeFile { bytes, read_only });
        }

        fn bytes(&self, store: Store, path: &str) -> Option<Vec<u8>> {
            self.files.lock().unwrap().get(&Self::key(store, path)).map(|file| file.bytes.clone())
        }
    }

    impl Access for Fake {
        fn ask(&self, request: Request, progress: &Progress, base: u64, size: u64) -> Result<Reply, Error> {
            if self.cancelled.load(Ordering::Relaxed) || progress.cancelled.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let place = match &request {
                Request::List(place) | Request::MakeFolder(place) | Request::Delete(place) | Request::DeleteFolder(place) => place.clone(),
                Request::Get(place, _) | Request::Put(place, _) => place.clone(),
                _ => return Err(Error::Refused(0)),
            };
            if self.no_card && place.store == Store::Card {
                return Err(Error::NoCard);
            }
            let key = Self::key(place.store, &place.path);
            let reply = match request {
                Request::List(_) => {
                    if !place.path.is_empty() && !self.folders.lock().unwrap().contains(&key) {
                        return Err(Error::NotFound);
                    }
                    let prefix = if place.path.is_empty() { String::new() } else { format!("{}/", place.path) };
                    let files = self.files.lock().unwrap();
                    let entries = files.iter().filter_map(|(path, file)| {
                        let (store, full) = path.split_once(':')?;
                        if store != if place.store == Store::Card { "card" } else { "memory" } {
                            return None;
                        }
                        let name = full.strip_prefix(&prefix)?;
                        if name.is_empty() || name.contains('/') {
                            return None;
                        }
                        Some(Entry {
                            name: name.into(),
                            folder: false,
                            size: file.bytes.len() as u32,
                            changed: None,
                            read_only: file.read_only,
                            system: Place::new(place.store, full).is_system(),
                        })
                    });
                    Reply::Entries(entries.collect())
                }
                Request::Get(_, mut to) => {
                    let files = self.files.lock().unwrap();
                    let file = files.get(&key).ok_or(Error::NotFound)?;
                    to.write_all(&file.bytes)?;
                    Reply::Done
                }
                Request::Put(_, mut from) => {
                    if self.files.lock().unwrap().contains_key(&key) {
                        return Err(Error::Exists);
                    }
                    let mut bytes = Vec::new();
                    from.read_to_end(&mut bytes)?;
                    self.files.lock().unwrap().insert(key, FakeFile { bytes, read_only: false });
                    self.folders.lock().unwrap().insert(Self::key(place.store, &place.path.rsplit_once('/').map(|(folder, _)| folder).unwrap_or("")));
                    Reply::Done
                }
                Request::MakeFolder(_) => {
                    if !self.folders.lock().unwrap().insert(key) {
                        return Err(Error::Exists);
                    }
                    Reply::Done
                }
                Request::Delete(_) => {
                    self.files.lock().unwrap().remove(&key).ok_or(Error::NotFound)?;
                    Reply::Done
                }
                Request::DeleteFolder(_) => {
                    self.folders.lock().unwrap().remove(&key);
                    Reply::Done
                }
                _ => unreachable!(),
            };
            progress.done.store(base + size, Ordering::Relaxed);
            Ok(reply)
        }
    }

    fn jar(name: &str, version: &str) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file("META-INF/MANIFEST.MF", SimpleFileOptions::default()).unwrap();
        writer.write_all(format!("Manifest-Version: 1.0\r\nMIDlet-Name: {name}\r\nMIDlet-Version: {version}\r\n").as_bytes()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn source() -> Fake {
        let source = Fake::default();
        source.add(Store::Memory, "predefjava/predefgames/snake.jar", jar("Manifest snake", "1.0"), false);
        source.add(
            Store::Memory,
            "predefjava/predefgames/snake.jad",
            b"MIDlet-Name: Snake III\nMIDlet-Version: 3.1.0\nMIDlet-Jar-URL: https://example.test/snake.jar\n".to_vec(),
            false,
        );
        source.add(Store::Memory, "predefjava/predefgames/snake_m_save.rms", b"saved game".to_vec(), false);
        source.add(Store::Memory, "predefjava/predefgames/other_m_save.rms", b"other".to_vec(), false);
        source.add(Store::Memory, "predefjava/predefgames/built.jar", jar("Built in", "1"), true);
        source.add(Store::Memory, "predefjava/predefgames/locked.jar", b"not a zip".to_vec(), false);
        source.add(
            Store::Memory,
            "predefjava/predefgames/locked.jad",
            b"MIDlet-Name: Locked\nMIDlet-Version: 2\nMIDlet-Jar-URL: https://example.test/locked.jar\n".to_vec(),
            false,
        );
        source
    }

    #[test]
    fn lists_names_versions_saves_and_reasons() {
        let apps = list_with(&source(), &Progress::default()).unwrap();
        let shown: Vec<_> = apps.iter().map(App::json).collect();
        let snake = shown.iter().find(|app| app["name"] == "Snake III").unwrap();
        assert_eq!(snake["version"], "3.1.0");
        assert_eq!(snake["saved"], true);
        assert_eq!(snake["copyable"], true);
        assert_eq!(snake["size"], jar("Manifest snake", "1.0").len() as u64);
        assert!(shown.iter().any(|app| app["name"] == "Built in" && app["reason"] == "Built into the firmware"));
        let locked = shown.iter().find(|app| app["name"] == "Locked").unwrap();
        assert_eq!(locked["reason"], "Locked to this phone");
        assert_eq!(locked["download"], "https://example.test/locked.jar");
    }

    #[test]
    fn copies_saves_and_replaces_only_with_permission() {
        let source = source();
        let target = Fake::default();
        target.add(Store::Card, "Apps/snake_m_old.rms", b"old score".to_vec(), false);
        target.add(Store::Card, "Apps/unrelated.txt", b"keep".to_vec(), false);
        let ids = vec!["memory:predefjava/predefgames/snake.jar".to_string()];
        let asked = copy_with(&source, &target, &ids, true, false, &Progress::default()).unwrap();
        assert_eq!((&asked["copied"], &asked["there"]), (&json!(0), &json!(["Snake III"])));
        assert_eq!(target.bytes(Store::Card, "Apps/snake_m_old.rms"), Some(b"old score".to_vec()));
        assert_eq!(target.bytes(Store::Card, "Apps/snake.jar"), None);

        let result = copy_with(&source, &target, &ids, true, true, &Progress::default()).unwrap();
        assert_eq!(result, json!({"copied": 1, "savedGames": 1, "bytes": source.bytes(Store::Memory, "predefjava/predefgames/snake.jar").unwrap().len() + source.bytes(Store::Memory, "predefjava/predefgames/snake.jad").unwrap().len() + 10}));
        assert_eq!(target.bytes(Store::Card, "Apps/snake_m_save.rms"), Some(b"saved game".to_vec()));
        assert_eq!(target.bytes(Store::Card, "Apps/snake_m_old.rms"), None);
        assert_eq!(target.bytes(Store::Card, "Apps/unrelated.txt"), Some(b"keep".to_vec()));
    }

    #[test]
    fn copies_to_phone_memory_and_can_be_cancelled() {
        let source = source();
        let target = Fake::default();
        target.folders.lock().unwrap().insert(Fake::key(Store::Memory, "predefgallery"));
        let ids = vec!["memory:predefjava/predefgames/snake.jar".to_string()];
        copy_with(&source, &target, &ids, false, false, &Progress::default()).unwrap();
        assert!(target.bytes(Store::Memory, "predefgallery/Apps/snake.jar").is_some());

        let cancelled = Progress::default();
        cancelled.cancelled.store(true, Ordering::Relaxed);
        let other = Fake::default();
        assert!(matches!(copy_with(&source, &other, &ids, true, false, &cancelled), Err(Stopped::Cancelled)));
        assert!(other.files.lock().unwrap().is_empty());
    }
}
