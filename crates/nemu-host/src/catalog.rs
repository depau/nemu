//! The model files of the user: descriptions of phones that Nemu does not have, or that say
//! something else than its own. A phone names the one that it uses and reads it at each start.
//!
//! They are at `models/<model>/<name>.kdl` in the data folder, under the name that the user gave
//! them. The same name for two models are two files.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use nemu_profile::{Profile, ProfileError};

use crate::model::Model;
use crate::storage::{self, reason};

/// Of a file. A profile must be shorter, which it says itself.
const MOST: u64 = 1 << 20;
/// Bytes in the name of a file; file systems take 255.
const LONGEST_NAME: usize = 100;

/// Why a file is no model file. Only the first mistake is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    /// 0: the whole file.
    pub line: u32,
    pub reason: String,
    /// The line.
    pub text: String,
}

impl Mistake {
    fn whole(reason: impl Into<String>) -> Self {
        Mistake { line: 0, reason: reason.into(), text: String::new() }
    }

    fn new(e: ProfileError, source: &str) -> Self {
        let line = source.lines().nth(e.line.saturating_sub(1) as usize).unwrap_or_default().trim();
        Mistake { line: e.line, reason: e.reason, text: line.chars().filter(|c| !c.is_control()).take(200).collect() }
    }
}

impl std::fmt::Display for Mistake {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self.line {
            0 => f.write_str(&self.reason),
            line => write!(f, "line {line}: {}", self.reason),
        }
    }
}

/// What became of a file that was to be added.
#[derive(Debug)]
pub enum AddedModel {
    Added { name: String, model: Arc<Model> },
    /// There is another one with this name for this model, and it was not to be replaced.
    Exists { name: String, model: String },
    Wrong(Mistake),
}

/// One that is there.
pub(crate) struct ModelFile {
    pub name: String,
    pub source: String,
    /// It was right when it was added, but another version of Nemu can see that differently.
    pub model: Result<Arc<Model>, Mistake>,
}

impl ModelFile {
    /// What is not as in Nemu's own, and what is missing, in words for the user.
    pub fn compare(&self, built_in: &str) -> (Vec<String>, Vec<String>) {
        let (Ok(ours), Ok(theirs)) = (Profile::load(&self.source), Profile::load(built_in)) else { return Default::default() };
        let (differs, missing) = ours.compare(&theirs);
        let words = |ids: Vec<String>| {
            let mut words: Vec<String> = Vec::new();
            for id in ids {
                let word = word(&id);
                if !words.contains(&word) {
                    words.push(word);
                }
            }
            words
        };
        (words(differs), words(missing))
    }
}

/// What a part of the phone is called on the page.
fn word(id: &str) -> String {
    let word = match id {
        "cpu" | "soc" => "processor",
        "nor-flash" => "storage",
        "sdram" | "sram" => "memory",
        "lcd" => "display",
        "avilma" | "betty" | "ccont" => "power chips",
        "lp5521" => "LED driver",
        "tpa6130a2" => "headphone amplifier",
        "bcm2048" => "Bluetooth",
        "vibra" => "vibration",
        "usb" => "USB",
        "card-slot" => "memory card",
        other => other, // keypad, battery, firmware, settings
    };
    word.into()
}

/// The name of a chosen file.
fn name_of(path: &Path) -> Result<String, Mistake> {
    check_name(path.file_name().and_then(|n| n.to_str()).unwrap_or_default())
}

/// Can it be the name of a model file in every file system?
pub(crate) fn check_name(name: &str) -> Result<String, Mistake> {
    let odd = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    if name.is_empty() || name.len() > LONGEST_NAME || name.starts_with(['.', ' ']) || name.contains(odd) {
        return Err(Mistake::whole("the file needs another name, shorter and without special characters"));
    }
    match name.len().checked_sub(4).and_then(|at| name.get(at..)) {
        Some(end) if end.eq_ignore_ascii_case(".kdl") && name.len() > 4 => Ok(name.into()),
        _ => Err(Mistake::whole("the name of a model file ends with .kdl")),
    }
}

/// Whoever changes something has the lock of the list of phones.
pub(crate) struct Catalog(pub PathBuf);

impl Catalog {
    /// The codes of the models with files.
    pub fn models(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut codes: Vec<_> = entries.filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect();
        codes.retain(|code| !self.names(code).is_empty());
        codes.sort();
        codes
    }

    /// The names of the files for a model.
    fn names(&self, model: &str) -> Vec<String> {
        let entries = fs::read_dir(self.0.join(model)).into_iter().flatten().flatten();
        let mut names: Vec<_> = entries.filter_map(|e| name_of(&e.path()).ok()).collect();
        names.sort_by_key(|name| (name.to_lowercase(), name.clone()));
        names
    }

    /// Something that changes with the files.
    pub fn stamps(&self, model: &str) -> Vec<(String, Option<SystemTime>)> {
        let changed = |name: &String| fs::metadata(self.0.join(model).join(name)).and_then(|m| m.modified()).ok();
        self.names(model).into_iter().map(|name| (name.clone(), changed(&name))).collect()
    }

    pub fn list(&self, model: &str) -> Vec<ModelFile> {
        self.names(model).into_iter().filter_map(|name| self.find(model, &name)).collect()
    }

    /// `model` and `name` can come from outside: only a file that is in the list is found.
    pub fn find(&self, model: &str, name: &str) -> Option<ModelFile> {
        if model.contains(['/', '\\']) || model.starts_with('.') || !self.names(model).iter().any(|n| n == name) {
            return None;
        }
        let source = match read(&self.0.join(model).join(name)) {
            Ok(source) => source,
            Err(mistake) => return Some(ModelFile { name: name.into(), source: String::new(), model: Err(mistake) }),
        };
        let loaded = load(&source).and_then(|m| {
            let other = || Mistake::whole(format!("it describes the {}, not the {model}", m.model));
            if m.model == model { Ok(m.clone()) } else { Err(other()) }
        });
        Some(ModelFile { name: name.into(), source, model: loaded })
    }

    /// The one that a new file of this name would replace. Some file systems do not tell capital
    /// letters apart.
    pub fn same_name(&self, model: &str, name: &str) -> Option<ModelFile> {
        let before = self.names(model).into_iter().find(|n| n.to_lowercase() == name.to_lowercase())?;
        self.find(model, &before)
    }

    /// Check a file and add it. Its name stays.
    pub fn add(&self, path: &Path, replace: bool) -> Result<AddedModel, String> {
        match name_of(path).and_then(|name| read(path).map(|source| (name, source))) {
            Ok((name, source)) => self.add_text(&name, &source, replace),
            Err(mistake) => Ok(AddedModel::Wrong(mistake)),
        }
    }

    /// The same for what is not in a file.
    pub fn add_text(&self, name: &str, source: &str, replace: bool) -> Result<AddedModel, String> {
        let (name, model) = match check_name(name).and_then(|name| Ok((name, load(source)?))) {
            Ok(checked) => checked,
            Err(mistake) => return Ok(AddedModel::Wrong(mistake)),
        };
        let before = self.same_name(&model.model, &name);
        let same = before.as_ref().is_some_and(|f| f.source == source);
        let name = before.as_ref().map_or(name, |f| f.name.clone());
        if same {
            return Ok(AddedModel::Added { name, model });
        }
        if before.is_some() && !replace {
            return Ok(AddedModel::Exists { name, model: model.model.clone() });
        }
        self.write(&model.model, &name, source)?;
        Ok(AddedModel::Added { name, model })
    }

    fn write(&self, model: &str, name: &str, source: &str) -> Result<(), String> {
        let folder = self.0.join(model);
        fs::create_dir_all(&folder).and_then(|()| storage::replace(&folder.join(name), source.as_bytes())).map_err(|e| reason(&e))
    }

    pub fn remove(&self, model: &str, name: &str) -> Result<(), String> {
        self.find(model, name).ok_or("this model file is not there any more")?;
        fs::remove_file(self.0.join(model).join(name)).map_err(|e| reason(&e))?;
        let _ = fs::remove_dir(self.0.join(model)); // if it is empty
        Ok(())
    }
}

fn read(path: &Path) -> Result<String, Mistake> {
    let mut bytes = Vec::new();
    let done = File::open(path).and_then(|file| file.take(MOST).read_to_end(&mut bytes));
    done.map_err(|e: io::Error| Mistake::whole(format!("it cannot be read ({})", reason(&e))))?;
    String::from_utf8(bytes).map_err(|_| Mistake::whole("it is no text"))
}

pub(crate) fn load(source: &str) -> Result<Arc<Model>, Mistake> {
    Model::load(source).map(Arc::new).map_err(|e| Mistake::new(e, source))
}

#[cfg(test)]
mod tests {
    use nemu_profile::RM561;

    use super::*;
    use crate::storage::testing::Temp;

    #[test]
    fn a_file_is_checked_added_and_replaced_only_on_request() {
        let temp = Temp::new("catalog");
        fs::create_dir_all(&temp.0).unwrap();
        let catalog = Catalog(temp.0.join("models"));
        let add = |name: &str, source: &str, replace| {
            fs::write(temp.0.join(name), source).unwrap();
            catalog.add(&temp.0.join(name), replace).unwrap()
        };
        let names = |model: &str| catalog.list(model).into_iter().map(|f| f.name).collect::<Vec<_>>();
        let larger = RM561.replace("size=0x2000000", "size=0x4000000");

        assert!(matches!(add("test.kdl", RM561, false), AddedModel::Added { name, .. } if name == "test.kdl"));
        assert!(matches!(add("test.kdl", RM561, false), AddedModel::Added { .. }), "the same again");
        assert!(matches!(add("TEST.kdl", &larger, false), AddedModel::Exists { name, model } if name == "test.kdl" && model == "RM-561"));
        assert_eq!(catalog.find("RM-561", "test.kdl").unwrap().source, RM561);
        assert!(matches!(add("test.kdl", &larger, true), AddedModel::Added { .. }));
        assert_eq!((names("RM-561"), catalog.models()), (vec!["test.kdl".into()], vec!["RM-561".into()]));

        let other = RM561.replace("model \"RM-561\"", "model \"RM-999\"");
        assert!(matches!(add("test.kdl", &other, false), AddedModel::Added { .. }), "of another model");
        assert_eq!(catalog.models(), ["RM-561", "RM-999"]);
        catalog.remove("RM-999", "test.kdl").unwrap();
        assert!(catalog.remove("RM-561/../RM-561", "test.kdl").is_err());
        assert!(catalog.find("RM-561", "../RM-561/test.kdl").is_none());
        assert_eq!(catalog.models(), ["RM-561"]);
    }

    #[test]
    fn a_wrong_file_is_refused_with_its_line() {
        let temp = Temp::new("catalog-wrong");
        fs::create_dir_all(&temp.0).unwrap();
        let catalog = Catalog(temp.0.join("models"));
        let wrong = |name: &str, bytes: &[u8]| {
            fs::write(temp.0.join(name), bytes).unwrap();
            match catalog.add(&temp.0.join(name), true).unwrap() {
                AddedModel::Wrong(mistake) => mistake,
                other => panic!("{other:?}"),
            }
        };
        let mistake = wrong("a.kdl", RM561.replace("component \"lcd\"", "component \"lcdd\"").as_bytes());
        let line = RM561.lines().position(|l| l.contains("component \"lcd\"")).unwrap() + 1;
        assert_eq!(mistake.line as usize, line);
        assert!(mistake.text.starts_with("component \"lcdd\""), "{mistake:?}");
        assert_eq!(wrong("a.kdl", &[0xFF, 0xFE]).to_string(), "it is no text");
        assert_eq!(wrong("a.txt", RM561.as_bytes()).to_string(), "the name of a model file ends with .kdl");
        assert_ne!(wrong("a.kdl", RM561.replace("family=\"rap\"", "family=\"other\"").as_bytes()).line, 0);
        assert!(catalog.models().is_empty());
    }

    #[test]
    fn the_differences_are_named_as_on_the_page() {
        let file = |source: String| ModelFile { name: "a.kdl".into(), model: load(&source), source };
        assert_eq!(file(format!("// mine\n{RM561}")).compare(RM561), (vec![], vec![]));
        let source = RM561.replace("size=0x2000000", "size=0x4000000").replace("chip-id", "chip-id  ");
        assert_eq!(file(source).compare(RM561), (vec!["memory".to_owned()], vec![]));
        let source = RM561.replace("    component \"usb\" evidence=\"H\"\n", "");
        assert_eq!(file(source).compare(RM561), (vec![], vec!["USB".to_owned()]));
    }
}
