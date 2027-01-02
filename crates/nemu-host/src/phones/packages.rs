//! Adding firmware from packages, see [`crate::package`]: look inside, let the user choose, unpack
//! only that, and hand it to the store like any other files.
//!
//! What is unpacked lies in `unpacking/` in the data folder for a moment, so that it can be moved to
//! its place. Nothing there is of use after its package is closed.

use std::collections::hash_map::Entry;
use std::collections::HashSet;
use std::io::Read;

use nemu_firmware::{about_file, load_fpsx, Part, Variant};

use super::export::{room, stop};
use super::*;
use crate::downloads::{self, id, Installer};
use crate::firmware::{id_of, web_page, START};
use crate::package::{self, is_installer, is_list, Contents, Opened, Window, LONGEST};

/// The one variant of a package without lists.
const ALL: &str = "*";

#[derive(Default)]
pub(super) struct Packages {
    last: i64,
    open: HashMap<i64, Arc<Package>>,
}

struct Package {
    inside: Mutex<Inside>,
    /// It was closed while something still ran.
    closed: AtomicBool,
    folder: Temporary,
    /// What the user calls it.
    name: String,
}

struct Inside {
    contents: Contents,
    /// The installer that the user has chosen in a `.zip`.
    chosen: Option<Contents>,
    variants: Vec<Variant>,
    /// What Nemu knows of the installers in the `.zip`, each with the name of its installer.
    known: Vec<(Variant, String)>,
}

/// A folder for what is being unpacked. It goes with the package.
struct Temporary {
    path: PathBuf,
    lock: Option<crate::system::Lock>,
}

impl Temporary {
    fn new(data: &Path) -> Result<Self, String> {
        let path = data.join("unpacking").join(random_id()?);
        fs::create_dir_all(&path).map_err(failed)?;
        let lock = storage::lock(&path).map_err(|e| e.map_or("it is locked".into(), failed))?;
        Ok(Temporary { path, lock: Some(lock) })
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        drop(self.lock.take()); // Windows does not delete an open file
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Delete what a Nemu that was killed has left.
pub(super) fn tidy(data: &Path) {
    let folder = data.join("unpacking");
    for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
        if let Ok(lock) = storage::lock(&entry.path()) {
            drop(lock);
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let _ = fs::remove_dir(folder);
}

/// Is there space for this? With some more, for the rest of the device.
fn check_room(folder: &Path, bytes: u64) -> Result<(), Stopped> {
    if room(folder).is_some_and(|room| room < bytes.saturating_add(16 << 20)) {
        let megabytes = bytes.div_ceil(1_000_000);
        return Err(stop(format!("There is not enough space on this device: {megabytes} MB are needed for a moment.")));
    }
    Ok(())
}

/// Write a file that is there only when it is complete.
fn unpack(folder: &Path, name: &str, from: &mut dyn Read) -> Result<(), Stopped> {
    if name.is_empty() || name.len() > 200 || name.starts_with('.') || name.contains(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c)) {
        return Ok(()); // no file of Nokia's is called like that
    }
    let part = folder.join(".part");
    let mut file = File::create(&part)?;
    if io::copy(&mut from.take(LONGEST + 1), &mut file)? > LONGEST {
        return Err(stop("The file is damaged, or not complete."));
    }
    fs::rename(part, folder.join(name))?;
    Ok(())
}

impl Package {
    /// For everything that takes long: how far it is, and whether to go on.
    fn tick<'a>(&'a self, progress: &'a Progress) -> impl Fn(u64) -> Result<(), Stopped> + 'a {
        move |bytes| {
            if self.closed.load(Ordering::Relaxed) {
                return Err(Stopped::Cancelled);
            }
            progress.more(bytes as usize)
        }
    }
}

/// The names in the messages are those that the user knows.
fn nothing_in(name: &str) -> Stopped {
    stop(format!("There is no firmware in {name}."))
}

impl Inside {
    /// Where the variants are.
    fn source(&mut self) -> &mut Contents {
        self.chosen.as_mut().unwrap_or(&mut self.contents)
    }
}

impl Phones {
    /// Look into a file that the user has chosen; `name` is its own. Returns by the names of
    /// `Native.kt` which installers there are, or which variants. `package` is 0 if it is no
    /// package at all, which takes no time to find out.
    pub fn open_package(&self, file: File, name: &str, progress: &Progress) -> Result<Value, Stopped> {
        // some apps give a stream instead of a file
        let window = file.metadata().ok().filter(|m| m.is_file()).and_then(|_| Window::new(file).ok()).filter(|w| w.peek(0, 1).is_ok());
        let Some(window) = window else { return Ok(json!({"package": 0, "copy": true})) };
        if let Some(why) = web_page(&window.peek(0, START)?, name) {
            return Err(stop(why));
        }
        let size = window.len();
        let contents = match package::open(window) {
            Ok(Opened::Contents(contents)) => contents,
            Ok(Opened::Other) => return Ok(json!({"package": 0})),
            Ok(Opened::Empty) => return Err(downloads::cut_off(name, size).map_or_else(|| nothing_in(name), stop)),
            Err(why) => return Err(downloads::cut_off(name, size).map_or(why, stop)),
        };
        let package = Arc::new(Package {
            inside: Mutex::new(Inside { contents, chosen: None, variants: Vec::new(), known: Vec::new() }),
            closed: AtomicBool::new(false),
            folder: Temporary::new(&self.folder.data)?,
            name: name.into(),
        });
        let mut inside = package.inside.lock().unwrap();
        let is_zip = matches!(inside.contents, Contents::Zip(_));
        let installers = inside.contents.entries().into_iter().filter(|f| is_zip && is_installer(&f.0));
        let (known, unknown): (Vec<_>, Vec<_>) = installers.map(|f| (downloads::find(f.1, f.2), f)).partition(|(known, _)| known.is_some());
        let mut shown = match &unknown[..] {
            [] if known.is_empty() => self.variants(&package, &mut inside, name, progress)?,
            // beside loose firmware, a program is something else
            [_] if known.is_empty() && inside.contents.files().iter().any(|f| package::is_firmware_name(&f.0)) => self.variants(&package, &mut inside, name, progress)?,
            [(_, (one, ..))] if known.is_empty() => self.choose(&package, &mut inside, one, progress)?,
            [] => json!({}),
            unknown => json!({"installers": unknown.iter().map(|(_, (name, size, _))| json!({"name": name, "size": size})).collect::<Vec<_>>()}),
        };
        if !known.is_empty() {
            let name_of = |i: &Installer| known.iter().find(|(_, f)| (f.1, f.2) == (i.size, i.crc)).map(|(_, f)| f.0.clone());
            let models = self.folder.models();
            let all = downloads::variants(known.iter().filter_map(|k| k.0)).into_iter().filter(|(v, _)| models.iter().any(|m| m.model == v.model));
            let all: Vec<_> = all.collect();
            shown["variants"] = self.show_known(&all);
            shown["from"] = known.len().into();
            inside.known = all.into_iter().filter_map(|(v, i)| Some((v.clone(), name_of(i)?))).collect();
            if inside.known.is_empty() && unknown.is_empty() {
                return Err(nothing_in(name));
            }
        }
        drop(inside);
        let mut packages = self.packages.lock().unwrap();
        packages.last += 1;
        shown["package"] = packages.last.into();
        let number = packages.last;
        packages.open.insert(number, package);
        Ok(shown)
    }

    fn package(&self, number: i64) -> Result<Arc<Package>, Stopped> {
        self.packages.lock().unwrap().open.get(&number).cloned().ok_or_else(|| stop("This file is closed already."))
    }

    /// Look into one of the installers in a `.zip`.
    pub fn open_installer(&self, number: i64, name: &str, progress: &Progress) -> Result<Value, Stopped> {
        let package = self.package(number)?;
        let mut inside = package.inside.lock().unwrap();
        let mut shown = self.choose(&package, &mut inside, name, progress)?;
        shown["package"] = number.into();
        Ok(shown)
    }

    /// What runs with this package ends soon, as if it was cancelled.
    pub fn close_package(&self, number: i64) {
        if let Some(package) = self.packages.lock().unwrap().open.remove(&number) {
            package.closed.store(true, Ordering::Relaxed);
        }
    }

    fn choose(&self, package: &Package, inside: &mut Inside, name: &str, progress: &Progress) -> Result<Value, Stopped> {
        let size = inside.contents.files().into_iter().find(|f| f.0 == name && is_installer(name)).ok_or_else(|| nothing_in(name))?.1;
        check_room(&self.folder.data, size)?;
        progress.total.fetch_add(size, Ordering::Relaxed);
        (inside.chosen, inside.variants) = (None, Vec::new());
        inside.contents.read(&|n| n == name, &package.tick(progress), &mut |_, _, from| unpack(&package.folder.path, "installer", from))?;
        let file = Window::new(File::open(package.folder.path.join("installer"))?)?;
        match package::open(file)? {
            Opened::Contents(contents) => inside.chosen = Some(contents),
            _ => return Err(nothing_in(name)),
        }
        self.variants(package, inside, name, progress)
    }

    /// Variants whose files are not known yet.
    fn show_known(&self, all: &[(&Variant, &Installer)]) -> Value {
        let store = self.folder.store();
        let there: Vec<_> = self.folder.models().iter().flat_map(|m| store.list(&m.model)).filter(Firmware::is_complete).collect();
        let shown = all.iter().map(|(v, i)| {
            let same = |f: &&Firmware| f.model == v.model && f.version == v.version && f.products.iter().any(|p| p.0 == v.product);
            json!({
                "id": id(v), "product": v.product, "model": v.model, "version": v.version,
                "description": v.description, "colour": v.colour(), "languages": v.languages, "games": v.games, "missing": [], "size": i.size,
                "firmwareId": there.iter().find(same).map(|f| &f.id[..]).unwrap_or_default(),
            })
        });
        shown.collect()
    }

    fn variants(&self, package: &Package, inside: &mut Inside, name: &str, progress: &Progress) -> Result<Value, Stopped> {
        let tick = package.tick(progress);
        let source = inside.source();
        let files = source.files();
        let all = || Ok(json!({"variants": [{
            "id": ALL, "product": "", "model": "", "version": "", "description": "", "colour": "", "languages": [], "games": [], "firmwareId": "", "missing": [],
            "size": files.iter().map(|f| f.1).sum::<u64>(),
        }]}));
        progress.total.fetch_add(source.work(&is_list), Ordering::Relaxed);
        let mut variants = source.variants(&tick)?;
        if let Contents::Zip(_) = source {
            // without lists it is like a folder
            let has = |f: &(Part, String, u32)| files.iter().any(|(name, _)| *name == f.1);
            variants.retain(|v| v.files.len() == Part::ALL.len() && v.files.iter().all(has));
            if variants.is_empty() {
                variants = source.language_packs(&tick)?;
            }
            if variants.is_empty() {
                return if source.has_firmware(&tick)? { all() } else { Err(nothing_in(name)) };
            }
        }
        if variants.is_empty() {
            return if files.iter().any(|f| package::is_firmware_name(&f.0)) { all() } else { Err(nothing_in(name)) };
        }
        let models = self.folder.models();
        let of = |v: &Variant| models.iter().find(|m| m.model == v.model);
        let other = variants[0].model.clone();
        variants.retain(|v| of(v).is_some());
        if variants.is_empty() {
            return Err(stop(format!("The firmware in {name} is for the {other}, which Nemu does not know.")));
        }
        let store = self.folder.store();
        let there: Vec<_> = models.iter().flat_map(|m| store.list(&m.model)).collect();
        let sizes: HashMap<_, _> = files.iter().map(|f| (&f.0[..], f.1)).collect();
        let shown: Vec<_> = variants.iter().map(|v| {
            let find = |part: Part| v.files.iter().find(|f| f.0 == part);
            let has = |part: Part| find(part).is_some_and(|f| sizes.contains_key(&f.1[..]) || store.part(&v.model, f.2).is_file());
            let parts = of(v).expect("the others are gone").firmware_parts();
            let missing: Vec<_> = Part::ALL.into_iter().zip(parts).filter(|(part, _)| !has(*part)).map(|(_, (name, _))| name).collect();
            let crcs: Vec<_> = Part::ALL.into_iter().filter_map(|part| Some(find(part)?.2)).collect();
            json!({
                "id": id(v), "product": v.product, "model": v.model, "version": v.version,
                "description": v.description, "colour": v.colour(), "languages": Some(&v.languages).filter(|l| !l.is_empty()).or(downloads::known(v).map(|v| &v.languages)), "games": downloads::known(v).map(|v| &v.games), "missing": missing,
                // one from before Nemu took the product profile gets it if it is added again
                "firmwareId": there.iter().find(|f| f.id == id_of(&crcs) && (f.is_complete() || v.profile.is_empty())).map(|f| &f.id[..]).unwrap_or_default(),
                "size": v.files.iter().filter_map(|f| sizes.get(&f.1[..])).sum::<u64>(),
            })
        }).collect();
        inside.variants = variants;
        Ok(json!({"variants": shown}))
    }

    /// Unpack these variants and add them. If it is cancelled, those that are complete stay.
    pub fn add_from_package(&self, number: i64, ids: &[String], progress: &Progress) -> Result<Added, Stopped> {
        let package = self.package(number)?;
        let mut inside = package.inside.lock().unwrap();
        if inside.known.iter().all(|(v, _)| !ids.contains(&id(v))) || inside.variants.iter().any(|v| ids.contains(&id(v))) {
            return self.add_chosen(&package, &mut inside, ids, progress);
        }
        let mut installers: Vec<_> = inside.known.iter().filter(|(v, _)| ids.contains(&id(v))).map(|k| k.1.clone()).collect();
        installers.sort();
        installers.dedup();
        let mut all = Added::default();
        for installer in installers {
            self.choose(&package, &mut inside, &installer, progress)?;
            let ids: Vec<_> = inside.known.iter().filter(|k| k.1 == installer).map(|k| id(&k.0)).filter(|id| ids.contains(id)).collect();
            let added = self.add_chosen(&package, &mut inside, &ids, progress);
            (inside.chosen, inside.variants) = (None, Vec::new());
            let _ = fs::remove_file(package.folder.path.join("installer"));
            let added = added?;
            all.added.extend(added.added);
            all.known.extend(added.known);
            all.incomplete.extend(added.incomplete);
            all.problems.extend(added.problems);
        }
        Ok(all)
    }

    /// The same from what is open.
    fn add_chosen(&self, package: &Package, inside: &mut Inside, ids: &[String], progress: &Progress) -> Result<Added, Stopped> {
        let (tick, folder) = (package.tick(progress), package.folder.path.join("files"));
        let store = self.folder.store();
        let chosen: Vec<_> = inside.variants.iter().filter(|v| ids.contains(&id(v))).cloned().collect();
        // Programs and texts are often there already. The last part, mostly the content, is always
        // unpacked, or the store would not know what is meant.
        let needed = |v: &Variant| {
            let last = if v.files.len() == 2 { Part::Texts } else { Part::Content };
            let needed = v.files.iter().filter(|f| f.0 == last || !store.part(&v.model, f.2).is_file());
            needed.map(|f| f.1.clone()).chain([v.profile.clone()].into_iter().filter(|p| !p.is_empty())).collect::<Vec<_>>()
        };
        let names: HashSet<_> = chosen.iter().flat_map(needed).collect();
        let all = ids.iter().any(|id| id == ALL);
        let wanted = |name: &str| all || names.contains(name);
        let source = inside.source();
        check_room(&self.folder.data, source.files().iter().filter(|f| wanted(&f.0)).map(|f| f.1).sum())?;
        progress.total.fetch_add(source.work(&wanted), Ordering::Relaxed);
        fs::create_dir_all(&folder)?;
        let done = if all {
            source.firmware(&tick, &mut |name, from| unpack(&folder, name, from))
        } else {
            source.read(&wanted, &tick, &mut |name, _, from| unpack(&folder, name, from))
        };
        let _ = fs::remove_file(folder.join(".part"));
        let added = self.take(&folder, chosen, &package.name);
        let _ = fs::remove_dir_all(&folder);
        done?;
        Ok(added?)
    }

    fn take(&self, folder: &Path, lists: Vec<Variant>, package: &str) -> Result<Added, String> {
        let _lock = self.folder.lock()?;
        let added = self.folder.store().add_listed(&[folder.into()], From::Own, lists, package)?;
        self.folder.recognise_all();
        self.folder.look();
        Ok(added)
    }
}

/// The files of a source in `models/downloads.json`, from an archive with installers, without what is in
/// damaged ones. In lines that people can read and correct.
pub fn list_installers(archive: &Path, model: &str) -> Result<String, Stopped> {
    let Opened::Contents(mut zip) = package::open(Window::new(File::open(archive)?)?)? else { return Err(nothing_in("the archive")) };
    let folder = Temporary::new(&crate::system::temporary().join("nemu-installers"))?;
    let mut entries: Vec<_> = zip.entries().into_iter().filter(|f| is_installer(&f.0)).collect();
    // rm561_CareDP_10[1].5_OperatorDP.exe is 10.5
    let version = |name: &str| {
        let name = name.replace("[1]", "").replace(".exe", "");
        let numbers = name.split('_').find(|w| w.contains('.') && w.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
        numbers.into_iter().flat_map(|w| w.split('.')).map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>()
    };
    entries.sort_by_cached_key(|f| version(&f.0));
    let (mut read, mut list) = (HashMap::new(), Vec::new());
    for (name, size, crc) in entries {
        zip.read(&|n| n == name, &|_| Ok(()), &mut |_, _, from| unpack(&folder.path, "installer", from))?;
        let head = format!("{{\"name\": {}, \"size\": {size}, \"crc\": \"{crc:08x}\", \"variants\": [", json!(name));
        list.push(format!("{head}]}}"));
        let Opened::Contents(mut inside) = package::open(Window::new(File::open(folder.path.join("installer"))?)?)? else { continue };
        let variants: Vec<_> = inside.variants(&|_| Ok(()))?.into_iter().filter(|v| v.model == model).collect();
        // all of them, even if another installer had them already: some installers are damaged
        let files: HashMap<_, _> = variants.iter().flat_map(|v| &v.files).map(|f| (&f.1[..], f.2)).collect();
        let done = inside.read(&|n| files.contains_key(n), &|_| Ok(()), &mut |name, _, from| {
            let mut bytes = Vec::new();
            from.read_to_end(&mut bytes)?;
            if let Entry::Vacant(entry) = read.entry(files[name]) {
                let about = load_fpsx(&bytes).ok().and_then(|image| about_file(&image));
                entry.insert(about.ok_or_else(|| stop(format!("Nemu does not find the version in {name}.")))?);
            }
            Ok(())
        });
        if let Err(Stopped::Failed(why)) = done {
            complain(format_args!("{name} is left out: {why}"));
            continue;
        }
        let mut lines = Vec::new();
        for v in &variants {
            let about = |part| v.files.iter().find(|f| f.0 == part).and_then(|f| read.get(&f.2)).ok_or_else(|| stop("A file is missing."));
            lines.push(format!(
                "  {{\"product\": {}, \"version\": {}, \"languages\": {}, \"games\": {}, \"description\": {}}}",
                json!(v.product), json!(v.version), json!(about(Part::Texts)?.languages), json!(about(Part::Content)?.games), json!(v.description),
            ));
        }
        if !lines.is_empty() {
            *list.last_mut().expect("it was just added") = format!("{head}\n{}\n]}}", lines.join(",\n"));
        }
    }
    Ok(list.join(",\n") + "\n")
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use flate2::write::DeflateEncoder;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    use zip::write::SimpleFileOptions;

    use super::super::tests::shown_2700;
    use super::*;
    use crate::firmware::testing::{part, service, set};
    use crate::storage::testing::Temp;

    fn list(product: &str, version: &str, files: &[PathBuf]) -> Vec<u8> {
        let file = |(path, kind): (&PathBuf, &str)| {
            let crc = crate::firmware::crc32(&fs::read(path).unwrap());
            let name = path.file_name().unwrap().to_str().unwrap();
            format!("<File><Name>{name}</Name><FileSubType>{kind}</FileSubType><Crc>{crc:08X}</Crc></File>")
        };
        let files: String = files.iter().zip(["Mcu", "Ppm", "Content"]).map(file).collect();
        format!("<Description>RM-561 EURO_AE_GRAY_LATIN_AUSTRI</Description><TypeDesignator>RM-561</TypeDesignator><ProductCode>{product}</ProductCode><SwVersion>0{version}</SwVersion>{files}").into_bytes()
    }

    fn seven(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut archive = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
        let entries = files.iter().map(|f| ArchiveEntry::new_file(f.0)).collect();
        let readers = files.iter().map(|f| Cursor::new(f.1.clone()).into()).collect();
        archive.push_archive_entries(entries, readers).unwrap();
        archive.finish().unwrap().into_inner()
    }

    fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            archive.start_file(*name, SimpleFileOptions::default()).unwrap();
            archive.write_all(bytes).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    /// An installer with this archive in its cabinet.
    fn installer(archive: &[u8]) -> Vec<u8> {
        let mut cabinet = vec![7; 100];
        for piece in archive.chunks(32 << 10) {
            let mut packed = DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            packed.write_all(piece).unwrap();
            let packed = packed.finish().unwrap();
            cabinet.extend((packed.len() as u16).to_le_bytes());
            cabinet.extend(packed);
        }
        let mut header = vec![0; 0x400];
        let mut put = |at: usize, bytes: &[u8]| header[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"ISc(");
        put(12, &0x100u32.to_le_bytes());
        put(0x10C, &0x80u32.to_le_bytes());
        put(0x128, &1u32.to_le_bytes());
        put(0x12C, &0x40u32.to_le_bytes());
        let entry = 0x1C0;
        put(entry, &4u16.to_le_bytes());
        put(entry + 2, &(archive.len() as u64).to_le_bytes());
        put(entry + 10, &(cabinet.len() as u64 - 100).to_le_bytes());
        put(entry + 18, &100u64.to_le_bytes());
        put(entry + 0x3A, &4u32.to_le_bytes());
        put(entry + 0x55, &2u16.to_le_bytes());
        put(0x184, b"archive.dpc\0");
        let mut exe = vec![0; 0x200];
        let mut put = |at: usize, bytes: &[u8]| exe[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3C, &[0x40]);
        put(0x40, b"PE\0\0");
        put(0x46, &[1]);
        put(0x40 + 24 + 16, &0x100u32.to_le_bytes());
        put(0x40 + 24 + 20, &0x100u32.to_le_bytes());
        for (name, bytes) in [("data1.hdr", header), ("data2.cab", cabinet)] {
            write!(exe, "{name}\0Disk1\\{name}\x001.0\0{}\0", bytes.len()).unwrap();
            exe.extend(bytes);
        }
        exe
    }

    struct Test {
        temp: Temp,
        phones: Phones,
    }

    impl Test {
        fn new(name: &str) -> Self {
            let temp = Temp::new(name);
            let phones = Phones::new(&temp.0.join("data"), None, None, Legacy::default()).unwrap();
            Test { temp, phones }
        }

        /// The archive of a package with two variants that have the program and the texts in common.
        fn archive(&self) -> Vec<u8> {
            let folder = self.temp.0.join("made");
            let [program, texts, black] = set(&folder, "9.97", "black");
            let [.., grey] = set(&folder, "9.97", "grey");
            let read = |path: &PathBuf| fs::read(path).unwrap();
            let lists = [list("0581007", "9.97", &[program.clone(), texts.clone(), grey.clone()]), list("0579811", "9.97", &[program.clone(), texts.clone(), black.clone()])];
            let [one, two] = lists;
            seven(&[
                ("x/9.97.mcusw", read(&program)),
                ("x/9.97.ppm", read(&texts)),
                ("x/9.97.black", read(&black)),
                ("x/9.97.grey", read(&grey)),
                ("x/a.vpl", one),
                ("x/b.vpl", two),
            ])
        }

        fn open(&self, bytes: &[u8]) -> Result<Value, Stopped> {
            let path = self.temp.0.join("package");
            fs::write(&path, bytes).unwrap();
            self.phones.open_package(File::open(path).unwrap(), "this.exe", &Progress::default())
        }

        fn add(&self, package: &Value, ids: &[&str]) -> Result<Added, Stopped> {
            let ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
            self.phones.add_from_package(package["package"].as_i64().unwrap(), &ids, &Progress::default())
        }

        fn unpacking(&self) -> usize {
            fs::read_dir(self.temp.0.join("data/unpacking")).map_or(0, |d| d.count())
        }
    }

    fn message(result: Result<impl Sized, Stopped>) -> String {
        match result {
            Err(Stopped::Failed(why)) => why,
            Err(Stopped::Cancelled) => "cancelled".into(),
            Ok(_) => "fine".into(),
        }
    }

    #[test]
    fn a_variant_comes_out_of_an_installer_alone() {
        let test = Test::new("package-installer");
        let package = test.open(&installer(&test.archive())).unwrap();
        let ids: Vec<_> = package["variants"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["0579811 9.97", "0581007 9.97"]);
        let grey = &package["variants"][1];
        assert_eq!((&grey["colour"], &grey["missing"], &grey["firmwareId"]), (&json!("grey"), &json!([]), &json!("")));

        let added = test.add(&package, &["0581007 9.97"]).unwrap();
        assert_eq!((added.added.len(), added.incomplete.len(), added.problems.len()), (1, 0, 0));
        let shown = shown_2700(&test.phones)["firmwares"].clone();
        assert_eq!((&shown[0]["products"], &shown[0]["descriptions"], &shown[0]["colour"]), (&json!(["0581007"]), &json!(["EURO AE GRAY LATIN AUSTRI"]), &json!("grey")));
        // the other one needs only its content, and this one is known now
        assert_eq!(test.add(&package, &["0579811 9.97", "0581007 9.97"]).unwrap().added.len(), 1);
        let again = test.open(&installer(&test.archive())).unwrap();
        assert_ne!(again["variants"][0]["firmwareId"], json!(""));

        assert_eq!(test.unpacking(), 2);
        test.phones.close_package(package["package"].as_i64().unwrap());
        test.phones.close_package(again["package"].as_i64().unwrap());
        assert_eq!(test.unpacking(), 0);
        assert_eq!(message(test.add(&package, &["0581007 9.97"])), "This file is closed already.");
    }

    #[test]
    fn two_language_packs_of_a_version_are_not_mixed() {
        let test = Test::new("package-packs");
        for name in ["one", "two"] {
            let folder = test.temp.0.join(name);
            let [program, texts, content] = set(&folder, "9.97", name);
            // the program is the same
            fs::write(&texts, fs::read(part(&folder, "texts", Part::Texts, "RM-561", "9.97", name)).unwrap()).unwrap();
            let files = [program, texts, content];
            let named: Vec<_> = files.iter().map(|f| (f.file_name().unwrap().to_str().unwrap(), fs::read(f).unwrap())).collect();
            let package = test.open(&seven(&[named, vec![("a.vpl", list(name, "9.97", &files))]].concat())).unwrap();
            assert_eq!(test.add(&package, &[&format!("{name} 9.97")]).unwrap().added.len(), 1, "{name}");
        }
        assert_eq!(shown_2700(&test.phones)["firmwares"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_zip_has_one_installer_or_several_or_plain_files() {
        let test = Test::new("package-zip");
        let one = installer(&test.archive());
        assert_eq!(test.open(&zip(&[("a/one.exe", one.clone())])).unwrap()["variants"].as_array().unwrap().len(), 2);

        let several = test.open(&zip(&[("one.exe", one), ("two.exe", b"MZ".to_vec()), ("readme.txt", vec![])])).unwrap();
        assert_eq!(several["installers"][1], json!({"name": "two.exe", "size": 2}));
        let number = several["package"].as_i64().unwrap();
        assert_eq!(message(test.phones.open_installer(number, "two.exe", &Progress::default())), "There is no firmware in two.exe.");
        test.phones.open_installer(number, "one.exe", &Progress::default()).unwrap();
        assert_eq!(test.add(&several, &["0579811 9.97"]).unwrap().added.len(), 1);

        let files = set(&test.temp.0.join("plain"), "9.98", "red");
        let listed: Vec<_> = files.iter().map(|f| (f.file_name().unwrap().to_str().unwrap(), fs::read(f).unwrap())).collect();
        let listed = zip(&[listed, vec![("a.vpl", list("0579811", "9.98", &files))]].concat());
        assert_eq!(test.open(&listed).unwrap()["variants"][0]["id"], "0579811 9.98");
        let [a, b, c] = files.map(|f| fs::read(f).unwrap());
        let named = ["a.mcusw", "a.ppm_a", "a.image_a"].into_iter().zip([a.clone(), b.clone(), c.clone()]);
        let beside: Vec<_> = named.chain([("Setup.exe", b"MZ".to_vec())]).collect();
        assert_eq!(test.open(&zip(&beside)).unwrap()["variants"][0]["id"], "*", "a program of somebody does not hide the firmware");
        let plain = test.open(&zip(&[("x/a", a), ("x/b", b), ("../c", c), ("x/holiday.jpg", vec![1; 99])])).unwrap();
        assert_eq!(plain["variants"][0]["id"], "*");
        let added = test.add(&plain, &["*"]).unwrap();
        assert_eq!((added.added.len(), added.problems.len()), (1, 0));
        assert_eq!(message(test.open(&zip(&[("holiday.jpg", vec![1; 99])]))), "There is no firmware in this.exe.");
    }

    #[test]
    fn each_language_pack_of_a_3310_is_a_variant() {
        let test = Test::new("package-3310");
        let files = [None, Some("C"), Some("B")].map(|pack| (pack.unwrap_or("0"), fs::read(service(&test.temp.0.join("made"), "6.39", pack)).unwrap()));
        let files = zip(&files);
        let package = test.open(&files).unwrap();
        let ids = |package: &Value| package["variants"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(ids(&package), ["B 6.39", "C 6.39"]);
        assert_eq!(package["variants"][0]["missing"], json!([]));
        assert_eq!(test.add(&package, &["C 6.39"]).unwrap().added.len(), 1);
        // the program is here already
        let added = test.add(&package, &["B 6.39"]).unwrap();
        assert_eq!((added.added.len(), added.problems.len(), &added.added[0].languages[..]), (1, 0, "B"));
        assert_ne!(test.open(&files).unwrap()["variants"][0]["firmwareId"], "");
    }

    /// The archives that Nemu names as a source: its list says what is in them.
    #[test]
    fn the_real_language_packs_are_as_listed() {
        for (model, file, count, version) in [
            ("NHM-5", "nhm5/files/Nokia 3310 v6.39 (MCU + all PPM).zip", 22, "6.39"),
            ("NHM-6", "nhm6/files/nhm6_416.zip", 10, "4.16"),
        ] {
            let path = format!("{}/../../firmware/{file}", env!("CARGO_MANIFEST_DIR"));
            let Ok(file) = File::open(&path) else {
                eprintln!("skipped: no {path}");
                continue;
            };
            let test = Test::new(&format!("package-real-{model}"));
            let package = test.phones.open_package(file, "x", &Progress::default()).unwrap();
            let listed = downloads::known_firmware(model);
            let packs = |all: &Value| all.as_array().unwrap().iter().filter(|v| v["product"] != "").map(|v| (v["id"].to_string(), v["languages"].to_string())).collect::<Vec<_>>();
            assert_eq!((packs(&package["variants"]).len(), packs(&package["variants"])), (count, packs(&listed)));
            assert_eq!(test.add(&package, &[&format!("C {version}"), &format!("J {version}")]).unwrap().added.len(), 2);
        }
    }

    /// The archive that Nemu names for the 5130, and the installer in it.
    #[test]
    fn the_5130_is_as_listed() {
        for name in ["Flash RM-495 7.97.7z", "rm495_CareDP_20.00_NDT_07.97_5130.exe"] {
            let path = format!("{}/../../firmware/rm495/{name}", env!("CARGO_MANIFEST_DIR"));
            let Ok(file) = File::open(&path) else {
                eprintln!("skipped: no {path}");
                continue;
            };
            let test = Test::new("package-real-5130");
            let package = test.phones.open_package(file, name, &Progress::default()).unwrap();
            let listed = downloads::known_firmware("RM-495");
            let variants = |all: &Value| all.as_array().unwrap().iter().map(|v| (v["id"].to_string(), v["languages"].to_string())).collect::<std::collections::BTreeSet<_>>();
            assert_eq!((variants(&package["variants"]).len(), variants(&package["variants"])), (105, variants(&listed)));
            let added = test.add(&package, &["0571940 7.97"]).unwrap();
            assert_eq!((added.added.len(), &added.problems[..]), (1, &[][..]));
            assert_eq!((&added.added[0].model[..], &added.added[0].games[..]), ("RM-495", &["Bounce Tales".to_owned(), "Snake III".into()][..]));
        }
    }

    /// The archive that Nemu names for the 8210. It also has settings of a phone, which are no firmware.
    #[test]
    fn the_8210_is_as_listed() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nsm3/files/noki8210.zip");
        let Ok(file) = File::open(path) else { return eprintln!("skipped: no firmware") };
        let test = Test::new("package-real-8210");
        let package = test.phones.open_package(file, "noki8210.zip", &Progress::default()).unwrap();
        let added = test.add(&package, &["*"]).unwrap();
        let listed = &downloads::known_firmware("NSM-3")[0];
        assert_eq!((added.added.len(), &added.problems[..]), (1, &[][..]));
        let added = &added.added[0];
        assert_eq!((&added.model[..], json!(added.version), json!(added.speaks)), ("NSM-3", listed["version"].clone(), listed["languages"].clone()));
    }

    #[test]
    fn damaged_files_are_refused_and_leave_nothing() {
        let test = Test::new("package-damaged");
        assert_eq!(test.open(b"\xB2 a firmware file").unwrap(), json!({"package": 0}));
        assert!(message(test.open(b"Rar!\x1A\x07")).starts_with("Nemu cannot unpack a .rar."));
        assert_eq!(message(test.open(b"\n<!DOCTYPE HTML>")), "this.exe is a web page, not the firmware. Log in at archive.org first, then download it.");
        let known = "rm561_CareDP_12.00_NDT_09.97.exe";
        assert_eq!(downloads::cut_off(known, 12_400_000).unwrap(), format!("{known} is not complete: 12 of 129 MB."));
        assert_eq!(downloads::cut_off(known, 129_214_454), None);
        assert_eq!(test.open(b"").unwrap(), json!({"package": 0}));
        let archive = test.archive();
        let halves = [None, Some("B")].map(|pack| (pack.unwrap_or("0"), fs::read(service(&test.temp.0.join("made"), "6.39", pack)).unwrap()));
        for whole in [installer(&archive), zip(&[("one.exe", installer(&archive))]), zip(&halves), archive] {
            let try_it = |bytes: &[u8]| {
                if let Ok(package) = test.open(bytes) {
                    let _ = test.add(&package, &["0581007 9.97", "0579811 9.97", "B 6.39", "*"]);
                    test.phones.close_package(package["package"].as_i64().unwrap());
                }
                assert_eq!(test.unpacking(), 0);
            };
            for part in 0..40 {
                try_it(&whole[..whole.len() * part / 40]);
            }
            // each byte of the tables, and some of the others
            for at in (0..whole.len()).step_by(whole.len() / 400 + 1) {
                for wrong in [0xFF, 0x7F] {
                    let mut bytes = whole.clone();
                    bytes[at] ^= wrong;
                    try_it(&bytes);
                }
            }
        }
        // whatever came through is complete
        assert!(shown_2700(&test.phones)["firmwares"].as_array().unwrap().len() <= 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_stream_has_to_be_copied_first() {
        let test = Test::new("package-stream");
        let (stream, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        let file = File::from(std::os::fd::OwnedFd::from(stream));
        let seen = test.phones.open_package(file, "x", &Progress::default()).unwrap();
        assert_eq!(seen, json!({"package": 0, "copy": true}));
    }

    #[test]
    fn it_can_be_cancelled_and_a_killed_nemu_leaves_nothing() {
        let test = Test::new("package-cancelled");
        let package = test.open(&test.archive()).unwrap();
        let progress = Progress::default();
        progress.cancelled.store(true, Ordering::Relaxed);
        let stopped = test.phones.add_from_package(package["package"].as_i64().unwrap(), &["0581007 9.97".into()], &progress);
        assert_eq!(message(stopped), "cancelled");
        assert_eq!(shown_2700(&test.phones)["firmwares"], json!([]));
        assert_eq!(test.add(&package, &["0581007 9.97"]).unwrap().added.len(), 1);

        let left = test.temp.0.join("data/unpacking/left");
        fs::create_dir_all(&left).unwrap();
        fs::write(left.join("installer"), "x").unwrap();
        // another Nemu with the same folder does not touch what is in use
        let _other = Phones::new(&test.temp.0.join("data"), None, None, Legacy::default()).unwrap();
        assert!(!left.exists() && test.unpacking() == 1);
        assert_eq!(test.add(&package, &["0579811 9.97"]).unwrap().added.len(), 1);
    }

    #[test]
    fn too_little_space_is_said_before() {
        let test = Test::new("package-space");
        fs::create_dir_all(&test.temp.0).unwrap();
        assert!(message(check_room(&test.temp.0, u64::MAX / 2)).starts_with("There is not enough space on this device: "));
        assert_eq!(message(check_room(&test.temp.0, 1)), "fine");
    }
}
