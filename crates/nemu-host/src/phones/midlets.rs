//! Java apps of a phone that is off, written to its saved flash by the same code the phone runs.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use nemu_family_dct3::{Board as Dct3Board, Dct3Machine, Refused};

use super::*;
use crate::storage::Saved;

/// What the Applications menu of a phone shows, and the room free for more.
#[derive(Debug, Clone, PartialEq)]
pub struct Apps {
    pub names: Vec<String>,
    /// Bytes free for suites, as the phone keeps them.
    pub free: usize,
}

/// Files larger than this cannot fit the phone, so they are never read whole.
const LARGEST_FILE: u64 = 1 << 20;
const NOT_APP: &str = "This is not a Java app.";
const DAMAGED: &str = "This file is damaged.";
const TOO_BIG: &str = "This app is too big for the 3410.";
const NOT_THIS_PHONE: &str = "This phone cannot take apps.";

impl Phones {
    /// The Java apps of one of `all`, also when it is not open. Only while the phone is off.
    pub fn apps(&self, id: &str) -> Result<Apps, String> {
        self.with_java(id, |board, saved| {
            let machine = Dct3Machine::new(board.clone(), &saved.flash);
            let apps = Apps { names: machine.apps(), free: machine.app_room().unwrap_or(0) };
            Ok((apps, false))
        })
    }

    /// Put the suites of `files` into the phone while it is off. A JAR goes with a JAD of the same
    /// name beside it or among the files; without one the phone makes it from the manifest. A suite
    /// of the same name replaces the old one. All of them go in, or none. Returns their names.
    pub fn add_app(&self, id: &str, files: &[PathBuf]) -> Result<Vec<String>, String> {
        let wanted = suites(files)?;
        let mut suites = Vec::new();
        for (jar, jad) in wanted {
            suites.push((read_suite(&jar)?, jad.as_deref().map(read_suite).transpose()?));
        }
        self.with_java(id, |board, saved| {
            let mut machine = Dct3Machine::new(board.clone(), &saved.flash);
            let mut names = Vec::new();
            for (jar, jad) in &suites {
                match machine.install(jar, jad.as_deref()) {
                    Ok(name) => names.push(name),
                    Err(error) => return Err(refused(error, &machine)),
                }
            }
            saved.flash = machine.flash();
            Ok((names, true))
        })
    }

    /// Take the suite of this name out of the phone while it is off. None of that name is not an error.
    pub fn delete_app(&self, id: &str, name: &str) -> Result<(), String> {
        self.with_java(id, |board, saved| {
            let mut machine = Dct3Machine::new(board.clone(), &saved.flash);
            if !machine.remove(name) {
                return Ok(((), false));
            }
            saved.flash = machine.flash();
            Ok(((), true))
        })
    }

    fn with_java<T>(
        &self, id: &str, work: impl FnOnce(&Dct3Board, &mut Saved) -> Result<(T, bool), String>,
    ) -> Result<T, String> {
        let dir = self.folder.dir(id)?;
        let description = read(&dir).ok_or("its description is damaged")?;
        let model = self.folder.model(&description)?;
        let board = match &model.board {
            Board::Dct3(board) if board.java() => board,
            _ => return Err(NOT_THIS_PHONE.into()),
        };
        match self.phone(self.handle(id)) {
            Some(phone) => phone.change_saved(|saved| work(board, saved)),
            None => Storage::open(&dir)?.change(|saved| work(board, saved)),
        }
    }
}

/// Why the phone did not take the suite, in words for the user.
fn refused(error: Refused, machine: &Dct3Machine) -> String {
    match error {
        Refused::NoRoom { needed, .. } => {
            let free = machine.app_room().unwrap_or(0);
            format!("Not enough memory. {} KB free, {} KB needed.", free / 1024, needed.div_ceil(1024))
        }
        Refused::TooBig => TOO_BIG.into(),
        Refused::NotAnApp => NOT_APP.into(),
        Refused::Broken => DAMAGED.into(),
        Refused::NotThisPhone => NOT_THIS_PHONE.into(),
    }
}

fn extension(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase()
}

fn stem(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned()
}

/// A file of the same name beside this one with another ending, if it is there.
fn beside(path: &Path, ending: &str) -> Option<PathBuf> {
    let same = path.with_extension(ending);
    if same.is_file() {
        return Some(same);
    }
    let upper = path.with_extension(ending.to_ascii_uppercase());
    upper.is_file().then_some(upper)
}

/// The JARs among the chosen files, each with its JAD if one was chosen too or lies beside it.
fn suites(files: &[PathBuf]) -> Result<Vec<(PathBuf, Option<PathBuf>)>, String> {
    let mut chosen = Vec::new();
    let mut jads = HashMap::new();
    for file in files {
        match extension(file).as_str() {
            "jar" => chosen.push(file.clone()),
            "jad" => { jads.insert(stem(file), file.clone()); }
            _ => {}
        }
    }
    let jars: Vec<PathBuf> = chosen.clone();
    let mut pairs = Vec::new();
    for jar in jars {
        let jad = jads.remove(&stem(&jar)).or_else(|| beside(&jar, "jad"));
        pairs.push((jar, jad));
    }
    // A chosen JAD may be alone only on a computer, where its JAR can lie beside it.
    for jad in jads.into_values() {
        if let Some(jar) = beside(&jad, "jar") {
            pairs.push((jar, Some(jad)));
        }
    }
    if pairs.is_empty() {
        return Err(NOT_APP.into());
    }
    Ok(pairs)
}

fn read_suite(path: &Path) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path).map_err(|_| "The file cannot be read.".to_string())?.len();
    if size > LARGEST_FILE {
        return Err(TOO_BIG.into());
    }
    fs::read(path).map_err(|_| "The file cannot be read.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{testing::Temp, Rest};
    use std::time::{Duration, SystemTime};

    const JAR: &[u8] = include_bytes!("../../../nemu-family-dct3/tests/fixtures/midlet/Nemu.jar");
    const JAD: &[u8] = include_bytes!("../../../nemu-family-dct3/tests/fixtures/midlet/Nemu.jad");

    fn started(temp: &Temp) -> (Phones, String, PathBuf) {
        let phones = Phones::new(&temp.0, None, None, Legacy::default()).unwrap();
        let id = phones.add("NHM-2", None, None, "Test", "skin").unwrap();
        let dir = temp.0.join("phones").join(&id);
        let flash = vec![0xFF; Dct3Board::nhm2().flash_size()];
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        Storage::open(&dir)
            .unwrap()
            .save(&flash, &Rest { rtc: [1, 2, 3, 4], sim: Some(vec![5, 6, 7]) }, at, b"learned")
            .unwrap();
        (phones, id, dir)
    }

    fn class(name: &str) -> Vec<u8> {
        String::from_utf8_lossy(JAD).replace("Nemu", name).into_bytes()
    }

    #[test]
    fn a_phone_that_has_not_started_has_no_apps_yet() {
        let temp = Temp::new("midlets-new");
        let phones = Phones::new(&temp.0, None, None, Legacy::default()).unwrap();
        let id = phones.add("NHM-2", None, None, "Test", "skin").unwrap();
        assert_eq!(phones.apps(&id).unwrap_err(), "Start the phone once first.");
        let jar = temp.0.join("Nemu.jar");
        fs::write(&jar, JAR).unwrap();
        assert_eq!(phones.add_app(&id, &[jar]).unwrap_err(), "Start the phone once first.");
        assert_eq!(phones.delete_app(&id, "Nemu").unwrap_err(), "Start the phone once first.");
        // A phone that has no Java storage does not say it can take apps.
        let other = phones.add("NHM-5", None, None, "Old", "skin").unwrap();
        assert_eq!(phones.apps(&other).unwrap_err(), NOT_THIS_PHONE);
    }

    #[test]
    fn apps_come_go_and_wait_while_the_phone_is_off() {
        let temp = Temp::new("midlets-apps");
        let (phones, id, dir) = started(&temp);
        let empty = phones.apps(&id).unwrap();
        assert!(empty.names.is_empty() && empty.free > 0);
        let state = dir.join("state");
        let (rtc, sim, learned) = (
            fs::metadata(state.join("rtc.bin")).unwrap().modified().unwrap(),
            fs::read(state.join("sim.bin")).unwrap(),
            fs::read(dir.join("learned.bin")).unwrap(),
        );

        // A JAR with a JAD beside it goes in as the JAD names it.
        let jar = temp.0.join("Nemu.jar");
        let jad = temp.0.join("Nemu.jad");
        fs::write(&jar, JAR).unwrap();
        fs::write(&jad, JAD).unwrap();
        let before = fs::read(state.join("nor.bin")).unwrap();
        assert_eq!(phones.add_app(&id, &[jar.clone()]).unwrap(), ["Nemu"]);
        let one = phones.apps(&id).unwrap();
        assert_eq!(one.names, ["Nemu"]);
        assert!(one.free < empty.free);
        assert_ne!(fs::read(state.join("nor.bin")).unwrap(), before);
        assert_eq!(fs::read(state.join("sim.bin")).unwrap(), sim);
        assert_eq!(fs::read(dir.join("learned.bin")).unwrap(), learned);
        assert_eq!(fs::metadata(state.join("rtc.bin")).unwrap().modified().unwrap(), rtc);
        // What was saved is what the phone reads at its next start.
        let saved = Storage::open(&dir).unwrap().load().unwrap().unwrap();
        assert_eq!(Dct3Machine::new(Dct3Board::nhm2(), &saved.flash).apps(), ["Nemu"]);

        // A chosen JAD goes with a chosen JAR of the same name, even in another folder.
        let (second, third) = (temp.0.join("one"), temp.0.join("two"));
        fs::create_dir_all(&second).unwrap();
        fs::create_dir_all(&third).unwrap();
        let second_jar = second.join("Second.jar");
        let third_jar = third.join("Third.jar");
        let third_jad = third.join("Third.JAD");
        fs::write(&second_jar, JAR).unwrap();
        fs::write(second.join("Second.jad"), class("Second")).unwrap();
        fs::write(&third_jar, JAR).unwrap();
        fs::write(&third_jad, class("Third")).unwrap();
        assert_eq!(phones.add_app(&id, &[second_jar]).unwrap(), ["Second"]);
        assert_eq!(phones.add_app(&id, &[third_jar, third_jad]).unwrap(), ["Third"]);
        assert_eq!(phones.apps(&id).unwrap().names, ["Nemu", "Second", "Third"]);

        // Replacing one of the same name leaves one, and removing takes only it.
        assert_eq!(phones.add_app(&id, &[jar]).unwrap(), ["Nemu"]);
        assert_eq!(phones.apps(&id).unwrap().names, ["Second", "Third", "Nemu"]);
        phones.delete_app(&id, "Second").unwrap();
        assert_eq!(phones.apps(&id).unwrap().names, ["Third", "Nemu"]);
        let kept = fs::read(state.join("nor.bin")).unwrap();
        phones.delete_app(&id, "Second").unwrap();
        assert_eq!(fs::read(state.join("nor.bin")).unwrap(), kept, "nothing to remove writes nothing");

        // A file that is not a suite is refused, and nothing changes.
        let notes = temp.0.join("notes.txt");
        fs::write(&notes, "not an app").unwrap();
        assert_eq!(phones.add_app(&id, &[notes]).unwrap_err(), "This is not a Java app.");
        let broken = temp.0.join("Broken.jar");
        fs::write(&broken, b"PK\x03\x04").unwrap();
        assert_eq!(phones.add_app(&id, &[broken]).unwrap_err(), "This file is damaged.");
        let nameless = temp.0.join("Nameless.jar");
        fs::write(&nameless, JAR).unwrap();
        fs::write(temp.0.join("Nameless.jad"), "MIDlet-Version: 1.0\r\n").unwrap();
        assert_eq!(phones.add_app(&id, &[nameless]).unwrap_err(), "This is not a Java app.");
        let big = temp.0.join("Big.jar");
        File::create(&big).unwrap().set_len(LARGEST_FILE + 1).unwrap();
        assert_eq!(phones.add_app(&id, &[big]).unwrap_err(), "This app is too big for the 3410.");
        assert_eq!(phones.apps(&id).unwrap().names, ["Third", "Nemu"]);

        // No room says how much is free and how much the suite needed. One that just fits the
        // catalogue in size still needs more than what is left after the other two.
        let free = phones.apps(&id).unwrap().free;
        let fill_jad = class("Fill");
        let needed = (free + 2048).min(0x10000 - 0x4000);
        assert!(needed > free);
        let fill_jar = temp.0.join("Fill.jar");
        fs::write(temp.0.join("Fill.jad"), &fill_jad).unwrap();
        fs::write(&fill_jar, vec![0; needed - fill_jad.len() - 0x400]).unwrap();
        let full = phones.add_app(&id, &[fill_jar]).unwrap_err();
        assert!(
            full.starts_with(&format!("Not enough memory. {} KB free, {} KB needed.", free / 1024, needed.div_ceil(1024))),
            "{full}",
        );
    }

    #[test]
    fn one_bad_suite_in_a_batch_adds_none() {
        let temp = Temp::new("midlets-batch");
        let (phones, id, _) = started(&temp);
        let good = temp.0.join("Good.jar");
        let bad = temp.0.join("Bad.jar");
        fs::write(&good, JAR).unwrap();
        fs::write(&bad, b"not a zip").unwrap();
        assert_eq!(phones.add_app(&id, &[good, bad]).unwrap_err(), "This file is damaged.");
        assert!(phones.apps(&id).unwrap().names.is_empty());
    }
}
