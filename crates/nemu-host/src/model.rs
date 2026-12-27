//! The models of phones that there are, and all that is special about each. The rest of this crate
//! asks here, by the model's code.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use crate::Key;

/// A model, from its profile. [`Model::load`] makes one from a user's file, or says in which line
/// of it what is wrong.
// ponytail: an enum of the families once there is a second one
pub use nemu_family_rap::Board as Model;

/// Those that are part of the program. They are read once.
static MODELS: LazyLock<Vec<Arc<Model>>> = LazyLock::new(|| {
    nemu_profile::MODELS.iter().map(|source| Arc::new(Model::load(source).expect("a test loads them"))).collect()
});

/// The first one is that of phones from before there were several.
pub fn models() -> &'static [Arc<Model>] {
    &MODELS
}

pub fn first() -> Arc<Model> {
    MODELS[0].clone()
}

pub(crate) fn known(code: &str) -> Result<Arc<Model>, String> {
    let found = MODELS.iter().find(|m| m.model == code);
    found.cloned().ok_or_else(|| format!("this Nemu does not know the model {code}"))
}

/// What the phone can do, by the names of `Native.kt`.
pub(crate) fn can(model: &Model) -> Vec<&'static str> {
    let can = [
        ("card", model.card_slot()),
        ("cable", model.usb),
        ("bluetooth", model.bluetooth()),
        ("fakeSim", model.fake_sim),
        ("fakeNetwork", model.fake_sim), // a phone without a SIM does not look for one
    ];
    can.into_iter().filter(|c| c.1).map(|c| c.0).collect()
}

/// Which identifiers it has, by the names of `Native.kt`. Every phone of the family has all.
pub(crate) const IDENTIFIERS: [&str; 4] = ["imei", "bluetooth", "serial", "longSerial"];

pub(crate) fn keys(model: &Model) -> impl Iterator<Item = Key> + '_ {
    Key::ALL.into_iter().filter(|key| model.keys().any(|name| name == key.name()))
}

/// The folder with the firmware files: `folder` itself or one inside it.
pub fn find_firmware(model: &Model, folder: &Path) -> Option<PathBuf> {
    if model.files.iter().all(|name| folder.join(name).is_file()) {
        return Some(folder.into());
    }
    let mut inside: Vec<PathBuf> = fs::read_dir(folder).ok()?.flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir())) // no links, so no loops
        .map(|entry| entry.path())
        .collect();
    inside.sort();
    inside.iter().find_map(|folder| find_firmware(model, folder))
}

/// Why a file is not one of those that the model needs. `name` has only small letters.
pub(crate) fn foreign(model: &Model, name: &str) -> String {
    let code = name.strip_prefix("rm").map(|rest| rest.strip_prefix('-').unwrap_or(rest)).and_then(|rest| {
        let (digits, _) = rest.split_once('_')?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| format!("RM-{digits}"))
    });
    match code {
        None => format!("it is not one of the {} firmware files.", model.files.len()),
        Some(code) if code == model.model => {
            let mut kinds: Vec<_> = model.files.iter().filter_map(|f| f.rsplit_once('.')).map(|f| format!(".{}", f.1)).collect();
            let last = kinds.pop().unwrap_or_default();
            let kinds = if kinds.is_empty() { last } else { format!("{} and {last}", kinds.join(", ")) };
            format!("Nemu needs the {kinds} of version {}.", model.version)
        }
        Some(code) => format!("it is for another phone ({code})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_of_a_model_is_one_that_frontends_know() {
        for model in models() {
            assert_eq!(keys(model).count(), model.keys().count(), "{}", model.model);
        }
        assert!(Key::ALL.iter().map(|k| k.name()).eq(nemu_profile::KEYS));
    }
}
