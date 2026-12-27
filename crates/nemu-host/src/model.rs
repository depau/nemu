//! The models of phones that there are, and all that is special about each. The rest of this crate
//! asks here, by the model's code.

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
