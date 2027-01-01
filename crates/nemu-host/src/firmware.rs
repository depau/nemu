//! The firmwares that phones can be made from. Each is a set of files. For the 2700 classic these
//! are three: the program, the texts for some languages, and the content. The 3310 has all in one,
//! or in two as Nokia made them, see [`nemu_firmware::join_service`].
//! What a file is, and for which model and version, Nemu reads in the file itself; its name does
//! not matter.
//!
//! | In the data folder | Content |
//! |---|---|
//! | `firmware/RM-561/<id>.json` | one set: its files, and what a user has to know about it |
//! | `firmware/RM-561/parts/<CRC-32>` | a file; several sets can share it. The product profile (`.dcp`) is one, too |
//! | `firmware/bundled` | which files that came with the app were added already |
//!
//! The image of a 3310 can have somebody's settings at its end, with his names and his IMEI. They
//! are cut off before anything else is done with it.
//!
//! A phone needs its firmware only for a start without contents. After that it is in its flash.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use nemu_firmware::{about_file, about_fls, about_service, is_fls, is_service, load_fpsx, About, Part, Variant};
use serde_json::{json, Value};

use crate::model::Model;
use crate::storage::{self, reason};

/// No file of a firmware is longer: twice the largest flash.
pub(crate) const MAX_FILE: u64 = 256 << 20;
/// Folders in folders.
const DEPTH: usize = 8;

/// A set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firmware {
    pub id: String,
    /// The code of the model.
    pub model: String,
    /// Such as 9.98.
    pub version: String,
    /// Year, month and day.
    pub date: String,
    /// The letters of the language pack.
    pub languages: String,
    /// The languages in it, as in BCP 47.
    pub speaks: Vec<String>,
    /// The names of the games in the content.
    pub games: Vec<String>,
    /// The name of the content, such as "mh_black".
    pub content: String,
    /// The product codes that the package names for it, each with Nokia's description, if it had
    /// its list with it. The description can be empty.
    pub products: Vec<(String, String)>,
    /// It came with the app.
    pub bundled: bool,
    /// The name of the file that the user chose, or of the first one that was not there yet. Empty if it came with
    /// the app, or was added before Nemu kept this.
    pub file: String,
    /// When he added it, in milliseconds since 1970. 0 without a name.
    pub added: u64,
    /// CRC-32 of each part, in the order of [`Part::ALL`].
    parts: Vec<u32>,
    /// CRC-32 of the product profile, which has the certificates of a new phone. Files that came
    /// without their package have none.
    profile: Option<u32>,
}

impl Firmware {
    /// The files in the order of [`Part::ALL`]. If there is only one, everything is in it.
    fn new(files: &[&Found], products: Vec<(String, String)>) -> Self {
        let (program, texts) = (&files[0].about, &files.get(1).unwrap_or(&files[0]).about);
        let parts: Vec<_> = files.iter().map(|f| f.crc).collect();
        Firmware {
            id: id_of(&parts),
            model: program.model.clone(),
            version: program.version.clone(),
            date: program.date.clone(),
            languages: texts.name.clone(),
            speaks: texts.languages.clone(),
            games: files.get(2).map(|f| f.about.games.clone()).unwrap_or_default(),
            content: files.get(2).map(|f| f.about.name.clone()).unwrap_or_default(),
            products,
            bundled: false,
            file: String::new(),
            added: 0,
            parts,
            profile: None,
        }
    }

    fn from_json(id: &str, model: &str, v: &Value) -> Option<Self> {
        let text = |key: &str| Some(v[key].as_str()?.to_owned());
        let texts = |key: &str| v[key].as_array().into_iter().flatten().filter_map(|t| Some(t.as_str()?.to_owned())).collect();
        let parts = v["parts"].as_array()?.iter().map(|p| u32::from_str_radix(p.as_str()?, 16).ok());
        Some(Firmware {
            id: id.into(),
            model: model.into(),
            version: text("version")?,
            date: text("date")?,
            languages: text("languages")?,
            speaks: texts("speaks"),
            games: texts("games"),
            content: text("content")?,
            products: {
                let product = |(i, p): (usize, &Value)| Some((p.as_str()?.to_owned(), v["descriptions"][i].as_str().unwrap_or_default().to_owned()));
                v["products"].as_array()?.iter().enumerate().filter_map(product).collect()
            },
            bundled: v["bundled"] == true,
            file: text("file").unwrap_or_default(),
            added: v["added"].as_u64().unwrap_or_default(),
            parts: parts.collect::<Option<Vec<_>>>().filter(|parts| !parts.is_empty())?,
            profile: v["profile"].as_str().and_then(|p| u32::from_str_radix(p, 16).ok()),
        })
    }

    /// Was it added with everything that its package has for it?
    pub(crate) fn is_complete(&self) -> bool {
        self.profile.is_some() || self.parts.len() < Part::ALL.len()
    }

    /// Its files as in the list of a package, without a product code.
    fn as_list(&self) -> Variant {
        let files = Part::ALL.into_iter().zip(&self.parts).map(|(part, &crc)| (part, String::new(), crc)).collect();
        Variant {
            product: String::new(),
            model: self.model.clone(),
            version: self.version.clone(),
            description: String::new(),
            languages: Vec::new(),
            games: Vec::new(),
            files,
            profile: String::new(),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "version": self.version, "date": self.date, "languages": self.languages, "speaks": self.speaks, "games": self.games, "content": self.content,
            "products": self.products.iter().map(|p| &p.0).collect::<Vec<_>>(),
            "descriptions": self.products.iter().map(|p| &p.1).collect::<Vec<_>>(), "bundled": self.bundled,
            "file": self.file, "added": self.added, "parts": self.parts.iter().map(|&crc| name(crc)).collect::<Vec<_>>(),
            "profile": self.profile.map(name),
        })
    }

    /// The newest version first; 9.100 is newer than 9.98. Of one version, the lowest product code
    /// first: the plain model came before those for a country or a network.
    fn order(&self) -> (std::cmp::Reverse<Vec<u32>>, &[(String, String)], &str, &str) {
        let numbers = self.version.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        (std::cmp::Reverse(numbers), &self.products, &self.languages, &self.content)
    }
}

/// The id of a set with these parts.
pub(crate) fn id_of(parts: &[u32]) -> String {
    name(crc32(&parts.iter().flat_map(|crc| crc.to_be_bytes()).collect::<Vec<_>>()))
}

/// The name of a part in the store.
fn name(crc: u32) -> String {
    format!("{crc:08x}")
}

/// A file of a firmware.
#[derive(Clone)]
struct Found {
    path: PathBuf,
    crc: u32,
    /// How much of the file it is.
    size: usize,
    about: About,
    /// It needs no other file.
    whole: bool,
}

/// The firmware in what was read from a file, without anything that comes after it.
fn part_of(mut bytes: Vec<u8>, size: usize) -> Vec<u8> {
    bytes.truncate(size);
    bytes
}

/// What there is in some files and folders.
struct Look<'a> {
    /// Those that there are, one for each code.
    models: &'a [Arc<Model>],
    files: Vec<Found>,
    /// The lists of packages (.vpl).
    lists: Vec<Variant>,
    /// Product profiles (.dcp): for which variant, the CRC-32, and the file.
    profiles: Vec<(Variant, u32, PathBuf)>,
    /// One sentence for each file that cannot be used.
    problems: Vec<String>,
}

impl<'a> Look<'a> {
    fn at(models: &'a [Arc<Model>], paths: &[PathBuf]) -> Self {
        let mut look = Look { models, files: Vec::new(), lists: Vec::new(), profiles: Vec::new(), problems: Vec::new() };
        for path in paths {
            if path.is_dir() {
                look.folder(path, DEPTH);
            } else {
                look.file(path, true);
            }
        }
        look
    }

    fn folder(&mut self, folder: &Path, depth: usize) {
        let mut entries: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            match entry.file_type() {
                Ok(t) if t.is_dir() && depth > 1 => self.folder(&entry.path(), depth - 1),
                Ok(t) if t.is_file() => self.file(&entry.path(), false),
                _ => {} // no links, so no loops
            }
        }
    }

    /// `chosen`: the user wants this very file, so say why if it is none.
    fn file(&mut self, path: &Path, chosen: bool) {
        let mut problem = |what: &str| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.problems.push(format!("{name} was not added: {what}"));
        };
        let kind = match kind(path) {
            Ok(kind) => kind,
            Err(e) => return problem(&format!("it cannot be read ({}).", reason(&e))),
        };
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vpl")) {
            self.lists.extend(fs::read_to_string(path).ok().and_then(|text| Variant::parse(&text)));
            return;
        }
        if path.to_str().is_some_and(crate::package::is_profile) {
            if let Some((variant, bytes)) = crate::package::profile(path) {
                self.profiles.push((variant, crc32(&bytes), path.into()));
            }
            return;
        }
        let Some(kind) = kind else {
            if chosen {
                let mut start = Vec::new();
                let _ = File::open(path).and_then(|file| file.take(START as u64).read_to_end(&mut start));
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let size = path.metadata().map_or(0, |m| m.len());
                if let Some(why) = web_page(&start, &name).or_else(|| crate::downloads::cut_off(&name, size)) {
                    return self.problems.push(why);
                }
                problem("it is no firmware file.");
            }
            return;
        };
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) => return problem(&format!("it cannot be read ({}).", reason(&e))),
        };
        let about = match kind {
            Kind::Fpsx => {
                let Ok(image) = load_fpsx(&bytes) else { return problem("it is damaged.") };
                about_file(&image)
            }
            Kind::Fls => about_fls(&bytes),
            Kind::Service => about_service(&bytes),
        };
        match about {
            Some(about) => {
                let Some(model) = self.models.iter().find(|m| m.model == about.model) else {
                    return problem(&format!("it is for the {}, which Nemu does not know.", about.model));
                };
                let bytes = part_of(bytes, model.firmware_size());
                let found = Found { path: path.into(), crc: crc32(&bytes), size: bytes.len(), about, whole: matches!(kind, Kind::Fls) };
                if self.files.iter().all(|f| f.crc != found.crc) {
                    self.files.push(found);
                }
            }
            None if chosen => problem("Nemu does not find the version in it."),
            None => {}
        }
    }

    /// The files that make a firmware for this model: what each has, and how its name ends.
    fn parts(&self, model: &str) -> &'static [(&'static str, &'static str)] {
        self.models.iter().find(|m| m.model == model).map_or(&[], |m| m.firmware_parts())
    }

    /// The sets that these files make. Files of another version never belong together. If a list
    /// names a content, then only with the program and texts that it names.
    fn sets(&self) -> Vec<(Firmware, Vec<&Found>)> {
        let of = |part| self.files.iter().filter(move |f| f.about.part == part);
        let mut sets = Vec::new();
        for program in of(Part::Program) {
            if program.whole {
                sets.push((Firmware::new(&[program], Vec::new()), vec![program]));
                continue;
            }
            let fits = |f: &&Found| f.about.model == program.about.model && f.about.version == program.about.version;
            if self.parts(&program.about.model).len() == 1 {
                sets.extend(of(Part::Texts).filter(fits).map(|texts| (Firmware::new(&[program, texts], Vec::new()), vec![program, texts])));
                continue;
            }
            for texts in of(Part::Texts).filter(fits) {
                for content in of(Part::Content).filter(fits) {
                    let files = [program, texts, content];
                    let names = |list: &Variant, file: &Found| list.files.iter().any(|f| f.2 == file.crc || self.is_named(f, file));
                    let mut listed = self.lists.iter().filter(|l| names(l, content)).peekable();
                    let any = listed.peek().is_some();
                    let whole = listed.filter(|l| files.iter().all(|f| names(l, f)));
                    let mut products: Vec<_> = whole.map(|l| (l.product.clone(), l.description.clone())).collect();
                    let listed = !products.is_empty();
                    products.retain(|p| !p.0.is_empty());
                    products.sort();
                    products.dedup();
                    if !any || listed {
                        let mut set = Firmware::new(&files, products);
                        let fits = |v: &Variant| v.model == set.model && v.version == set.version && (set.products.is_empty() || set.products.iter().any(|p| p.0 == v.product));
                        set.profile = self.profiles.iter().find(|p| fits(&p.0)).map(|p| p.1);
                        sets.push((set, files.into()));
                    }
                }
            }
        }
        sets
    }

    /// Some lists of Nokia have the check sum of another build, so the name has to do.
    fn is_named(&self, (_, name, crc): &(Part, String, u32), file: &Found) -> bool {
        file.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)) && self.files.iter().all(|f| f.crc != *crc)
    }

    /// The versions with files that are in no set.
    fn incomplete(&self, sets: &[(Firmware, Vec<&Found>)]) -> Vec<Incomplete> {
        let mut all = Vec::<Incomplete>::new();
        for file in self.files.iter().filter(|file| sets.iter().all(|s| s.1.iter().all(|f| f.crc != file.crc))) {
            let (model, version) = (&file.about.model, &file.about.version);
            if self.parts(model).len() == 1 {
                continue; // see `halves`
            }
            if all.iter().any(|i| i.model == *model && i.version == *version) {
                continue;
            }
            let of = |part| move |f: &&Found| f.about.part == part && f.about.model == *model && f.about.version == *version;
            let file = |part| self.files.iter().find(of(part)).map(|f| f.path.clone());
            let files = Part::ALL.into_iter().zip(self.parts(model)).map(|(part, &(name, ending))| (name, ending, file(part))).collect();
            all.push(Incomplete { model: model.clone(), version: version.clone(), files });
        }
        all
    }

    /// Nokia's files of a 3310 whose other half is missing. The app shows one file for such a model,
    /// the whole one, so this is a sentence.
    fn halves(&self, sets: &[(Firmware, Vec<&Found>)]) -> Vec<String> {
        let alone = self.files.iter().filter(|f| self.parts(&f.about.model).len() == 1 && sets.iter().all(|s| s.1.iter().all(|other| other.crc != f.crc)));
        let mut all = Vec::new();
        for About { part, model, version, .. } in alone.map(|f| &f.about) {
            let (has, other) = if *part == Part::Program { ("the program", "a language pack") } else { ("a language pack", "the program") };
            let half = format!("Of version {version} for the {model} there is only {has}. Choose {other} together with it.");
            if !all.contains(&half) {
                all.push(half);
            }
        }
        all
    }
}

/// Some files of a version, but not all that a set needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incomplete {
    pub model: String,
    pub version: String,
    /// For each part of a firmware: what it is, how its name ends, and the file. If none is `None`,
    /// the list of the package names other files.
    pub files: Vec<(&'static str, &'static str, Option<PathBuf>)>,
}

impl std::fmt::Display for Incomplete {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let missing = self.files.iter().filter(|(_, _, file)| file.is_none());
        let missing: Vec<_> = missing.map(|(name, ending, _)| format!("{name} ({ending})")).collect();
        let missing = if missing.is_empty() { "the other files of its list (.vpl)".into() } else { missing.join(", ") };
        write!(f, "Version {} for the {} is not complete. Missing: {missing}.", self.version, self.model)
    }
}

#[derive(Clone, Copy)]
enum Kind {
    /// With a head and check sums, as Nokia gave it to its service shops.
    Fpsx,
    /// The flash of a DCT3 phone, as it is.
    Fls,
    /// The program or a language pack for one, as Nokia gave it to its service shops.
    Service,
}

/// What a file looks like from its start. `None`: like no firmware.
fn kind(path: &Path) -> io::Result<Option<Kind>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut start = Vec::new();
    file.by_ref().take(START as u64).read_to_end(&mut start)?;
    Ok(kind_of(&start, size))
}

/// Browsers save the page of a login or an error under the name of the file. Then this says so.
pub(crate) fn web_page(start: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(start).to_lowercase();
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let is_page = ["<!doctype html", "<html", "<head", "<?xml"].iter().any(|tag| text.starts_with(tag));
    let login = crate::downloads::login_host().map(|host| format!(" Log in at {host} first, then download it.")).unwrap_or_default();
    is_page.then(|| format!("{name} is a web page, not the firmware.{login}"))
}

/// The same from the first [`START`] bytes.
fn kind_of(start: &[u8], size: u64) -> Option<Kind> {
    match start.first() {
        Some(0xB2) if size <= MAX_FILE => Some(Kind::Fpsx),
        _ if is_fls(start, size) => Some(Kind::Fls),
        _ if is_service(start) && size <= MAX_FILE => Some(Kind::Service),
        _ => None,
    }
}

pub(crate) const START: usize = 0x40;

/// Can a file with this start and size be a file of a firmware?
pub(crate) fn may_be(start: &[u8], size: u64) -> bool {
    kind_of(start, size).is_some()
}

/// As the lists have it: that of zip and Ethernet.
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let (mut value, mut bit) = (i as u32, 0);
            while bit < 8 {
                value = value >> 1 ^ if value & 1 != 0 { 0xEDB8_8320 } else { 0 };
                bit += 1;
            }
            table[i] = value;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |crc, &b| crc >> 8 ^ TABLE[(crc as u8 ^ b) as usize])
}

/// Is there a file of a firmware in this folder, or in one inside it? Looks only at their starts.
pub fn has_firmware(folder: &Path) -> bool {
    fn inside(folder: &Path, depth: usize) -> bool {
        fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => depth > 1 && inside(&entry.path(), depth - 1),
            Ok(t) => t.is_file() && matches!(kind(&entry.path()), Ok(Some(_))),
            _ => false,
        })
    }
    inside(folder, DEPTH)
}

/// The files of the newest firmware for this model in a folder, or in one inside it.
pub(crate) fn newest_in(folder: &Path, model: &Arc<Model>) -> Result<Vec<PathBuf>, String> {
    let look = Look::at(std::slice::from_ref(model), &[folder.into()]);
    let model = &model.model[..];
    let mut sets = look.sets();
    sets.retain(|s| s.0.model == model);
    sets.sort_by(|a, b| a.0.order().cmp(&b.0.order()));
    let none = || look.problems.iter().cloned().chain(look.incomplete(&sets).iter().map(|i| i.to_string())).chain(look.halves(&sets)).next().unwrap_or_else(|| format!("there is no firmware for the {model}"));
    sets.first().map(|s| s.1.iter().map(|f| f.path.clone()).collect()).ok_or_else(none)
}

/// What became of files that were to be added.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Added {
    /// The new sets.
    pub added: Vec<Firmware>,
    /// Those that were there before.
    pub known: Vec<Firmware>,
    /// Files that are not kept, because others are missing.
    pub incomplete: Vec<Incomplete>,
    /// One sentence for each other problem.
    pub problems: Vec<String>,
}

impl Added {
    /// By the names of `Native.kt`.
    pub fn to_json(&self) -> Value {
        let ids = |sets: &[Firmware]| sets.iter().map(|f| json!({"model": f.model, "id": f.id})).collect::<Vec<_>>();
        let incomplete = self.incomplete.iter().map(|i| {
            let file = |f: &Option<PathBuf>| f.as_ref().map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let parts = i.files.iter().map(|(name, ending, f)| json!({"name": name, "ending": ending, "file": file(f)}));
            json!({"model": i.model, "version": i.version, "parts": parts.collect::<Vec<_>>()})
        });
        json!({
            "added": ids(&self.added), "known": ids(&self.known), "incomplete": incomplete.collect::<Vec<_>>(), "problems": self.problems,
        })
    }
}

/// The name that tells this set of the user's files from others: that of the first one that is in no
/// other set, such as the one that he has changed.
fn name_for(files: &[&Found], chosen: &[u32], known: &[Firmware]) -> String {
    let mut his = files.iter().filter(|f| chosen.contains(&f.crc));
    let first = his.clone().next();
    let file = his.find(|f| known.iter().all(|k| !k.parts.contains(&f.crc))).or(first);
    file.and_then(|f| f.path.file_name()).unwrap_or_default().to_string_lossy().into_owned()
}

/// Where files come from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    User,
    App,
    /// A folder of Nemu's own: move them instead of copying them.
    Own,
}

/// All firmwares. Whoever changes something has the lock of the list of phones.
pub(crate) struct Store {
    pub folder: PathBuf,
    /// One for each code.
    pub models: Vec<Arc<Model>>,
}

impl Store {
    fn folder(&self, model: &str) -> PathBuf {
        self.folder.join(model)
    }

    pub fn part(&self, model: &str, crc: u32) -> PathBuf {
        self.folder(model).join("parts").join(name(crc))
    }

    /// The files of a set, in the order of [`Part::ALL`].
    pub fn files(&self, set: &Firmware) -> Vec<PathBuf> {
        set.parts.iter().map(|&crc| self.part(&set.model, crc)).collect()
    }

    /// The text with the certificates of a new phone, if its package was added as a whole.
    pub fn authorities(&self, set: &Firmware) -> Option<String> {
        crate::package::authorities(File::open(self.part(&set.model, set.profile?)).ok()?)
    }

    /// The newest version first. Only those with all their files.
    pub fn list(&self, model: &str) -> Vec<Firmware> {
        let entries = fs::read_dir(self.folder(model)).into_iter().flatten().flatten();
        let read = |entry: fs::DirEntry| {
            let path = entry.path();
            let id = path.file_stem()?.to_str().filter(|_| path.extension().is_some_and(|e| e == "json"))?;
            Firmware::from_json(id, model, &serde_json::from_slice(&fs::read(&path).ok()?).ok()?)
        };
        let mut sets: Vec<_> = entries.filter_map(read).filter(|s| self.files(s).iter().all(|f| f.is_file())).collect();
        sets.sort_by(|a, b| a.order().cmp(&b.order()));
        sets
    }

    /// Add the sets in these files and folders, together with the files that are here already.
    pub fn add(&self, paths: &[PathBuf], from: From) -> Result<Added, String> {
        self.add_listed(paths, from, Vec::new(), "")
    }

    /// The same with lists that are in no file. `package` is the name of the file that all this was in.
    pub fn add_listed(&self, paths: &[PathBuf], from: From, lists: Vec<Variant>, package: &str) -> Result<Added, String> {
        let mut look = Look::at(&self.models, paths);
        look.lists.extend(lists);
        let new: Vec<u32> = look.files.iter().map(|f| f.crc).collect();
        let mut models: Vec<_> = look.files.iter().map(|f| f.about.model.clone()).collect();
        models.sort();
        models.dedup();
        let known: Vec<_> = models.iter().flat_map(|m| self.list(m)).collect();
        // a content that is here already belongs to the texts that it has
        look.lists.extend(known.iter().map(Firmware::as_list));
        look.files.extend(models.iter().flat_map(|m| self.parts(m, &known)).filter(|f| !new.contains(&f.crc)));

        let mut done = Added { problems: std::mem::take(&mut look.problems), ..Default::default() };
        let mut sets = look.sets();
        done.incomplete = look.incomplete(&sets);
        done.problems.extend(look.halves(&sets));
        sets.retain(|s| s.1.iter().any(|f| new.contains(&f.crc)));
        for (mut set, files) in sets {
            set.bundled = from == From::App && files.iter().all(|f| new.contains(&f.crc));
            set.file = if from == From::User { name_for(&files, &new, &known) } else { package.into() };
            if let Some(before) = known.iter().find(|k| k.id == set.id) {
                for product in &before.products {
                    match set.products.iter_mut().find(|p| p.0 == product.0) {
                        Some(p) if p.1.is_empty() => p.1.clone_from(&product.1),
                        Some(_) => {}
                        None => set.products.push(product.clone()),
                    }
                }
                set.products.sort();
                set.bundled |= before.bundled;
                if !before.file.is_empty() {
                    (set.file, set.added) = (before.file.clone(), before.added);
                }
                set.profile = set.profile.or(before.profile);
            }
            if set.bundled {
                set.file.clear();
            }
            if set.file.is_empty() {
                set.added = 0;
            } else if set.added == 0 {
                set.added = crate::phone::milliseconds(SystemTime::now());
            }
            if known.contains(&set) {
                done.known.push(set);
                continue;
            }
            for file in files {
                self.store(file, from == From::Own).map_err(|e| reason(&e))?;
            }
            if let Some((_, crc, path)) = look.profiles.iter().find(|p| Some(p.1) == set.profile) {
                fs::read(path).and_then(|bytes| storage::replace(&self.part(&set.model, *crc), &bytes)).map_err(|e| reason(&e))?;
            }
            let text = serde_json::to_vec_pretty(&set.to_json()).expect("it has only texts as keys");
            let path = self.folder(&set.model).join(format!("{}.json", set.id));
            storage::replace(&path, &text).map_err(|e| reason(&e))?;
            if known.iter().any(|k| k.id == set.id) { &mut done.known } else { &mut done.added }.push(set);
        }
        if from == From::Own {
            // what was in a set that is there already
            for file in look.files.iter().filter(|f| new.contains(&f.crc) && self.part(&f.about.model, f.crc).is_file()) {
                let _ = fs::remove_file(&file.path);
            }
        }
        for model in &models {
            self.tidy(model);
        }
        Ok(done)
    }

    fn store(&self, file: &Found, take: bool) -> io::Result<()> {
        let to = self.part(&file.about.model, file.crc);
        if to.is_file() {
            return Ok(());
        }
        fs::create_dir_all(to.parent().expect("it is in a folder"))?;
        if take && fs::metadata(&file.path)?.len() == file.size as u64 {
            return fs::rename(&file.path, to);
        }
        let bytes = part_of(fs::read(&file.path)?, file.size);
        if crc32(&bytes) != file.crc {
            return Err(io::Error::other("a file has just changed"));
        }
        storage::replace(&to, &bytes)
    }

    /// The files that are here. Those that no set needs are from a move that was killed.
    fn parts(&self, model: &str, sets: &[Firmware]) -> Vec<Found> {
        let mut found = Vec::<Found>::new();
        for set in sets.iter().filter(|s| s.model == model) {
            for (part, crc) in Part::ALL.into_iter().zip(set.parts.iter().copied()) {
                let name = match part {
                    Part::Program if set.parts.len() == 1 => &set.languages,
                    Part::Program => "",
                    Part::Texts => &set.languages,
                    Part::Content => &set.content,
                };
                let [model, version, date, name] = [model, &set.version, &set.date, name].map(String::from);
                let languages = if part == Part::Texts || set.parts.len() == 1 { set.speaks.clone() } else { Vec::new() };
                let games = if part == Part::Content { set.games.clone() } else { Vec::new() };
                if found.iter().all(|f| f.crc != crc) {
                    found.push(Found { path: self.part(&model, crc), crc, size: usize::MAX, about: About { part, model, version, date, name, languages, games }, whole: set.parts.len() == 1 });
                }
            }
        }
        let known: Vec<_> = found.iter().map(|f| f.path.clone()).collect();
        let others = fs::read_dir(self.folder(model).join("parts")).into_iter().flatten().flatten().map(|e| e.path());
        found.extend(Look::at(&self.models, &others.filter(|p| !known.contains(p)).collect::<Vec<_>>()).files);
        found
    }

    /// Delete a set, and its files if no other one needs them.
    pub fn remove(&self, model: &str, id: &str) -> Result<(), String> {
        // `id` comes from outside, and must not lead anywhere else
        let set = self.list(model).into_iter().find(|s| s.id == id).ok_or("this firmware is not there any more")?;
        fs::remove_file(self.folder(model).join(format!("{}.json", set.id))).map_err(|e| reason(&e))?;
        self.tidy(model);
        Ok(())
    }

    /// Delete the files that no set needs.
    fn tidy(&self, model: &str) {
        let needed: Vec<_> = self.list(model).iter().flat_map(|s| s.parts.iter().copied().chain(s.profile)).map(name).collect();
        for entry in fs::read_dir(self.folder(model).join("parts")).into_iter().flatten().flatten() {
            if !needed.iter().any(|n| entry.file_name() == n[..]) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Before there were sets, the files of the only firmware lay in the folder of the model.
    pub fn take_files_from_before(&self, model: &str) -> Result<(), String> {
        let entries = fs::read_dir(self.folder(model)).into_iter().flatten().flatten();
        let old = |path: &PathBuf| path.is_file() && !path.extension().is_some_and(|e| e == "json" || e == "part");
        let files: Vec<_> = entries.map(|e| e.path()).filter(old).collect();
        if files.is_empty() { Ok(()) } else { self.add(&files, From::Own).map(drop) }
    }

    /// Before Nemu could read them, the sets did not say their languages and games.
    pub fn read_again(&self, model: &str) -> Result<(), String> {
        for mut set in self.list(model) {
            let path = self.folder(model).join(format!("{}.json", set.id));
            if fs::read_to_string(&path).is_ok_and(|text| text.contains("\"games\"")) {
                continue;
            }
            let look = Look::at(&self.models, &self.files(&set));
            set.speaks = look.files.iter().map(|f| &f.about.languages).find(|l| !l.is_empty()).cloned().unwrap_or_default();
            set.games = look.files.iter().map(|f| &f.about.games).find(|g| !g.is_empty()).cloned().unwrap_or_default();
            let text = serde_json::to_vec_pretty(&set.to_json()).expect("it has only texts as keys");
            storage::replace(&path, &text).map_err(|e| reason(&e))?;
        }
        Ok(())
    }

    /// Add what came with the app, once: the user can remove it.
    pub fn take_bundled(&self, bundled: &Path) -> Result<(), String> {
        if !has_firmware(bundled) {
            return Ok(());
        }
        let mut files = Vec::new();
        names(bundled, DEPTH, &mut files);
        files.sort();
        let (seen, now) = (self.folder.join("bundled"), files.join("\n"));
        if fs::read_to_string(&seen).is_ok_and(|before| before == now) {
            return Ok(());
        }
        self.add(&[bundled.into()], From::App)?;
        fs::create_dir_all(&self.folder).and_then(|()| storage::replace(&seen, now.as_bytes())).map_err(|e| reason(&e))
    }
}

/// Name and size of each firmware file in a folder, and in those inside it.
fn names(folder: &Path, depth: usize, all: &mut Vec<String>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(t) if t.is_dir() && depth > 1 => names(&entry.path(), depth - 1, all),
            Ok(t) if t.is_file() && matches!(kind(&entry.path()), Ok(Some(_))) => {
                let size = entry.metadata().map_or(0, |m| m.len());
                all.push(format!("{} {size}", entry.file_name().to_string_lossy()));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A file of a firmware with only the text that says what it is.
    pub fn part(folder: &Path, file: &str, part: Part, model: &str, version: &str, name: &str) -> PathBuf {
        let about = format!("V 0{version}\n06-09-10\n{model}\n(c) Nokia ");
        let data = match part {
            Part::Program => format!("  {about}"),
            Part::Texts => format!("\0MPP{about:\u{1}<60}{name:\0<4}"),
            Part::Content => format!("  Content: {name}\n{about}"),
        };
        let mut data = data.into_bytes();
        data.resize(data.len().next_multiple_of(2), 0);
        let sum = data.chunks(2).fold([0; 2], |s, w| [s[0] ^ w[0], s[1] ^ w[1]]);
        let len = (data.len() as u32).to_be_bytes();
        let mut record = [&[0x54, 1, 0x17, 0x0E, 0, 0, 0][..], &sum, &[1], &len, &[0; 4]].concat();
        record.push(!record[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b)));
        // only a program has certificates
        let mut certificate = [0; 0x31];
        (certificate[0], certificate[3], certificate[0x2C]) = (0x5D, 0x2D, 2);
        certificate[0x18..0x1D].copy_from_slice(b"MCUSW");
        let sum = !certificate[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        let certificate = if part == Part::Program { [&certificate[..], &[sum, 0, 0]].concat() } else { Vec::new() };
        fs::create_dir_all(folder).unwrap();
        let path = folder.join(file);
        fs::write(&path, [&[0xB2, 0, 0, 0, 4, 0, 0, 0, 0][..], &certificate, &record, &data].concat()).unwrap();
        path
    }

    /// The full image of a 3310, with this in its settings.
    pub fn image(path: &Path, version: &str, settings: u8) -> PathBuf {
        let mut image = vec![0xFF; 0x20_0000];
        image[0x1D_0000..].fill(settings);
        let texts = [&b"\0\x20\x02\x1C"[..], b"\0\x20\x01\xFC", format!("V 0{version}\n11-11-02\nNHM-5\n(c) NMP.\0").as_bytes(), b"PPM\0", b"N\0"].map(<[u8]>::to_vec);
        for (at, text) in [0x3C, 0x21C, 0x1FC, 0x14_0000, 0x14_0028].into_iter().zip(texts) {
            image[at..at + text.len()].copy_from_slice(&text);
        }
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, image).unwrap();
        path.into()
    }

    /// Nokia's file with the program of a 3310, or with this language pack.
    pub fn service(folder: &Path, version: &str, pack: Option<&str>) -> PathBuf {
        let text = format!("V 0{version}\n23-12-04\nNHM-5\n(c) NMP.\0");
        let (at, data) = match pack {
            Some(pack) => (0x34_0000u32, [&format!("PPM\0{text:\0<36}").into_bytes()[..], pack.as_bytes(), &[0]].concat()),
            None => {
                let mut program = vec![0xFF; 0x240];
                for (at, bytes) in [(0x3C, &b"\0\x20\x02\x1C"[..]), (0x21C, b"\0\x20\x01\xFC"), (0x1FC, text.as_bytes())] {
                    program[at..at + bytes.len()].copy_from_slice(bytes);
                }
                (0x20_0000, program)
            }
        };
        let sum = |bytes: &[u8]| bytes.iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
        let head = [&at.to_be_bytes()[1..], &[sum(&data).wrapping_neg()], &(data.len() as u32).to_be_bytes()[1..]].concat();
        fs::create_dir_all(folder).unwrap();
        let path = folder.join(format!("NHM5NY{}", pack.unwrap_or("0")));
        fs::write(&path, [&[0x0B][..], &head, &[!sum(&head)], &data].concat()).unwrap();
        path
    }

    /// The three files of a set, with this content.
    pub fn set(folder: &Path, version: &str, content: &str) -> [PathBuf; 3] {
        [
            part(folder, &format!("{version}.mcusw"), Part::Program, "RM-561", version, ""),
            part(folder, &format!("{version}.ppm"), Part::Texts, "RM-561", version, "MH"),
            part(folder, &format!("{version}.{content}"), Part::Content, "RM-561", version, content),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::model::{self, known};
    use crate::storage::testing::Temp;

    fn store(temp: &Temp) -> Store {
        Store { folder: temp.0.join("firmware"), models: model::models().to_vec() }
    }

    const MODEL: &str = "RM-561";

    fn shown(store: &Store) -> Vec<(String, String)> {
        store.list(MODEL).into_iter().map(|f| (f.version, f.content)).collect()
    }

    fn parts(store: &Store) -> usize {
        fs::read_dir(store.folder(MODEL).join("parts")).map_or(0, Iterator::count)
    }

    fn pair(version: &str, content: &str) -> (String, String) {
        (version.into(), content.into())
    }

    #[test]
    fn the_check_sum_is_that_of_the_lists() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn sets_share_files_and_the_last_one_takes_them_along() {
        let temp = Temp::new("firmware-share");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        let files = set(&chosen, "9.98", "black");
        let added = store.add(&files, From::User).unwrap();
        assert_eq!((added.added.len(), added.known.len(), added.problems.len()), (1, 0, 0));
        assert!(files[0].exists(), "a copy");
        assert_eq!(store.add(&files, From::User).unwrap().known.len(), 1);
        // only another content: the rest is here
        let grey = part(&chosen, "grey", Part::Content, MODEL, "9.98", "grey");
        assert_eq!(store.add(&[grey], From::User).unwrap().added.len(), 1);
        store.add(&set(&chosen, "9.100", "black"), From::User).unwrap();
        assert_eq!(shown(&store), [pair("9.100", "black"), pair("9.98", "black"), pair("9.98", "grey")]);
        assert_eq!(parts(&store), 3 + 4);

        let ids: Vec<_> = store.list(MODEL).into_iter().map(|f| f.id).collect();
        store.remove(MODEL, &ids[1]).unwrap();
        assert_eq!((shown(&store).len(), parts(&store)), (2, 6));
        store.remove(MODEL, &ids[2]).unwrap();
        assert_eq!((shown(&store).len(), parts(&store)), (1, 3));
        assert!(store.remove(MODEL, "../../chosen/x").is_err());
    }

    /// A user who has the firmware already adds the package again.
    #[test]
    fn the_profile_of_the_product_comes_along() {
        use std::io::Write;
        let temp = Temp::new("firmware-profile");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        store.add(&set(&chosen, "9.98", "black"), From::User).unwrap();
        assert!(!store.list(MODEL)[0].is_complete());

        let mut zip = zip::ZipWriter::new(File::create(chosen.join("a.dcp")).unwrap());
        let list = "<Variant><TypeDesignator>RM-561</TypeDesignator><ProductCode>0579811</ProductCode><SwVersion>09.98</SwVersion></Variant>";
        for (name, text) in [("09.98/Certificates_Global.xml", "the roots"), ("VariantConfiguration/0579811.xml", list)] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let added = store.add(&[chosen.clone()], From::User).unwrap();
        assert_eq!((added.known.len(), added.added.len()), (1, 0));
        let here = &store.list(MODEL)[0];
        assert!(here.is_complete());
        assert_eq!(store.authorities(here).as_deref(), Some("the roots"));
        assert_eq!((store.files(here).len(), parts(&store)), (3, 4));
        // files alone do not take it away
        store.add(&set(&chosen, "9.98", "black"), From::User).unwrap();
        assert!(store.list(MODEL)[0].is_complete());
        store.remove(MODEL, &here.id).unwrap();
        assert_eq!(parts(&store), 0);
    }

    #[test]
    fn what_does_not_fit_is_named() {
        let temp = Temp::new("firmware-wrong");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        let [_, texts, _] = set(&chosen, "9.98", "black");
        let [program, ..] = set(&chosen, "9.97", "black");
        let other = part(&chosen, "rm561__09.98.mcusw", Part::Program, "RM-356", "9.98", "");
        let (text, damaged) = (chosen.join("holiday.jpg"), chosen.join("half.ppm"));
        fs::write(&text, "a text").unwrap();
        fs::write(&damaged, &fs::read(&texts).unwrap()[..40]).unwrap();
        let added = store.add(&[program, texts, other, text, damaged], From::User).unwrap();
        assert_eq!(added.problems, [
            "rm561__09.98.mcusw was not added: it is for the RM-356, which Nemu does not know.",
            "holiday.jpg was not added: it is no firmware file.",
            "half.ppm was not added: it is damaged.",
        ]);
        let incomplete: Vec<_> = added.incomplete.iter().map(|i| i.to_string()).collect();
        assert_eq!(incomplete, [
            "Version 9.97 for the RM-561 is not complete. Missing: Languages (.ppm_…), Content (.image_…).",
            "Version 9.98 for the RM-561 is not complete. Missing: Program (.mcusw), Content (.image_…).",
        ]);
        assert_eq!((added.added.len(), parts(&store)), (0, 0));
    }

    #[test]
    fn the_image_of_a_3310_is_a_set_without_its_settings() {
        let temp = Temp::new("firmware-image");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        // the same firmware from two phones, and one with their settings in a folder from before
        let files = [image(&chosen.join("a.fls"), "5.79", 1), image(&chosen.join("b.bin"), "5.79", 2)];
        let added = store.add(&files, From::User).unwrap();
        assert_eq!((added.added.len(), &added.problems[..], &added.incomplete[..]), (1, &[][..], &[][..]));
        image(&store.folder("NHM-5").join("c.fls"), "5.13", 3);
        store.take_files_from_before("NHM-5").unwrap();
        let sets = store.list("NHM-5");
        assert_eq!(sets.iter().map(|s| [&s.version[..], &s.languages, &s.content]).collect::<Vec<_>>(), [["5.79", "N", ""], ["5.13", "N", ""]]);
        for set in &sets {
            assert_eq!(fs::metadata(&store.files(set)[0]).unwrap().len(), 0x1D_0000);
        }
        assert_eq!(store.add(&files[1..], From::User).unwrap().known.len(), 1);
        assert_eq!(newest_in(&chosen, &known("NHM-5").unwrap()).unwrap().len(), 1);
    }

    #[test]
    fn a_firmware_says_from_which_file_it_is() {
        let temp = Temp::new("firmware-file");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        let named = |store: &Store, model| store.list(model).into_iter().map(|f| (f.file, f.added > 0)).collect::<Vec<_>>();
        let wormy = image(&chosen.join("wormy.fls"), "5.79", 1);
        store.add(&[wormy.clone()], From::User).unwrap();
        assert_eq!(named(&store, "NHM-5"), [("wormy.fls".into(), true)]);
        // the same again with another name is no other firmware
        fs::rename(&wormy, chosen.join("copy.fls")).unwrap();
        assert_eq!(store.add(&[chosen.join("copy.fls")], From::User).unwrap().known.len(), 1);
        assert_eq!(named(&store, "NHM-5"), [("wormy.fls".into(), true)]);

        // of several files the first that was not there, and for a package its own name
        store.add(&set(&chosen, "9.98", "black"), From::User).unwrap();
        let grey = part(&chosen, "grey.image", Part::Content, MODEL, "9.98", "grey");
        store.add(&[chosen.join("9.98.mcusw"), chosen.join("9.98.ppm"), grey], From::User).unwrap();
        store.add_listed(&[part(&chosen, "red.image", Part::Content, MODEL, "9.98", "red")], From::Own, Vec::new(), "red.zip").unwrap();
        assert_eq!(named(&store, MODEL), ["9.98.mcusw", "grey.image", "red.zip"].map(|name| (name.to_owned(), true)));

        // one from before says nothing
        let path = store.folder("NHM-5").join(format!("{}.json", store.list("NHM-5")[0].id));
        let mut old: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        old.as_object_mut().unwrap().retain(|key, _| key != "file" && key != "added");
        fs::write(&path, old.to_string()).unwrap();
        assert_eq!(named(&store, "NHM-5"), [(String::new(), false)]);
    }

    #[test]
    fn a_3310_can_come_in_two_halves() {
        let temp = Temp::new("firmware-halves");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        let [program, b, c] = [None, Some("B"), Some("C")].map(|pack| service(&chosen, "6.39", pack));
        let alone = store.add(&[b.clone(), c.clone()], From::User).unwrap();
        assert_eq!(alone.problems, ["Of version 6.39 for the NHM-5 there is only a language pack. Choose the program together with it."]);
        let alone = store.add(&[program.clone()], From::User).unwrap();
        assert_eq!(alone.problems, ["Of version 6.39 for the NHM-5 there is only the program. Choose a language pack together with it."]);
        assert_eq!((alone.added.len(), alone.incomplete.len()), (0, 0));

        assert_eq!(store.add(&[b, program], From::User).unwrap().added.len(), 1);
        // the program is here now, and a whole one of the same version is another firmware
        let added = store.add(&[c, image(&chosen.join("whole.fls"), "6.39", 0)], From::User).unwrap();
        assert_eq!((added.added.len(), &added.problems[..]), (2, &[][..]));
        let shown: Vec<_> = store.list("NHM-5").iter().map(|f| (f.languages.clone(), store.files(f).len())).collect();
        assert_eq!(shown, [("B", 2), ("C", 2), ("N", 1)].map(|(pack, files)| (String::from(pack), files)));
        assert_eq!(fs::read_dir(store.folder("NHM-5").join("parts")).unwrap().count(), 4);
    }

    #[test]
    fn a_list_says_which_files_belong_together() {
        let temp = Temp::new("firmware-list");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        let [program, texts, black] = set(&chosen, "9.98", "black");
        let other = part(&chosen, "ppm_e", Part::Texts, MODEL, "9.98", "E");
        let file = |(kind, path): (&str, &Path)| {
            format!("<File><Name>x</Name><FileSubType>{kind}</FileSubType><Crc>{:08X}</Crc></File>", crc32(&fs::read(path).unwrap()))
        };
        let list = |product: &str, texts: &Path| {
            let files = [("Mcu", &*program), ("Ppm", texts), ("Content", &black)].map(file).concat();
            fs::write(chosen.join(format!("{product}.vpl")), format!("<Description>RM_x</Description><ProductCode>{product}</ProductCode>{files}")).unwrap();
        };
        list("0579811", &other);
        list("0579812", &other);
        store.add(&[chosen.clone()], From::User).unwrap();
        let sets = store.list(MODEL);
        assert_eq!(sets.len(), 1, "not with {texts:?}");
        assert_eq!((&sets[0].languages[..], &sets[0].products[..]), ("E", &["0579811", "0579812"].map(|p| (p.to_owned(), "RM x".to_owned()))[..]));
    }

    #[test]
    fn a_list_with_a_wrong_check_sum_names_the_file() {
        let temp = Temp::new("firmware-wrong-list");
        let (chosen, store) = (temp.0.join("chosen"), store(&temp));
        let names = set(&chosen, "9.98", "black").map(|f| f.file_name().unwrap().to_str().unwrap().to_owned());
        let files: String = names.iter().zip(["Mcu", "Ppm", "Content"]).map(|(name, kind)| format!("<File><Name>{name}</Name><FileSubType>{kind}</FileSubType><Crc>1</Crc></File>")).collect();
        fs::write(chosen.join("a.vpl"), format!("<ProductCode>0579811</ProductCode>{files}")).unwrap();
        store.add(&[chosen], From::User).unwrap();
        assert_eq!(store.list(MODEL)[0].products[0].0, "0579811");
    }

    #[test]
    fn the_files_from_before_move_and_those_of_the_app_come_once() {
        let temp = Temp::new("firmware-before");
        let (app, store) = (temp.0.join("app"), store(&temp));
        let old = set(&store.folder(MODEL), "9.98", "black");
        // killed after the first file
        let first = fs::read(&old[0]).unwrap();
        fs::create_dir_all(store.folder(MODEL).join("parts")).unwrap();
        fs::rename(&old[0], store.part(MODEL, crc32(&first))).unwrap();
        store.take_files_from_before(MODEL).unwrap();
        assert_eq!(shown(&store), [pair("9.98", "black")]);
        assert!(old.iter().all(|f| !f.exists()));

        set(&app, "9.98", "grey");
        store.take_bundled(&app).unwrap();
        assert_eq!(shown(&store).len(), 2);
        let grey = store.list(MODEL).pop().unwrap();
        assert!(grey.bundled && !store.list(MODEL)[0].bundled);
        assert!(store.list(MODEL).iter().all(|f| f.file.is_empty() && f.added == 0));
        store.remove(MODEL, &grey.id).unwrap();
        store.take_bundled(&app).unwrap();
        assert_eq!(shown(&store), [pair("9.98", "black")], "it does not come back");
    }

    #[test]
    fn the_newest_in_a_folder_is_for_a_phone_alone() {
        let temp = Temp::new("firmware-newest");
        set(&temp.0.join("a"), "9.98", "black");
        set(&temp.0.join("b"), "9.100", "black");
        assert!(has_firmware(&temp.0));
        assert_eq!(newest_in(&temp.0, &model::first()).unwrap()[0], temp.0.join("b/9.100.mcusw"));
        fs::create_dir_all(temp.0.join("c")).unwrap();
        assert_eq!(newest_in(&temp.0.join("c"), &model::first()).unwrap_err(), "there is no firmware for the RM-561");
    }
}
