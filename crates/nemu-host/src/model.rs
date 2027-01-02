//! The models of phones that there are, and all that is special about each. The rest of this crate
//! asks here, by the model's code.

use std::sync::{Arc, LazyLock};

use nemu_family_rap::Hz;
use nemu_firmware::{about_flash, about_fls};
use nemu_profile::{Link, Profile, ProfileError};
use serde_json::{json, Value};

use crate::Key;

/// A model, from its profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The maker's code, such as RM-561.
    pub model: String,
    pub name: String,
    /// Year and month in which it was first sold, or empty.
    pub released: String,
    /// Pages where a user can get its firmware.
    pub firmware_links: Vec<Link>,
    /// The unit of its time.
    pub hz: Hz,
    pub usb: bool,
    pub(crate) board: Board,
}

/// What only its family knows. [`crate::machine`] has the machines for it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Board {
    Rap(nemu_family_rap::Board),
    Dct3(nemu_family_dct3::Board),
}

impl Model {
    /// From a user's file, or say in which line of it what is wrong.
    pub fn load(source: &str) -> Result<Self, ProfileError> {
        let mut profile = Profile::load(source)?;
        let released = std::mem::take(&mut profile.released);
        Ok(if profile.family == "dct3" {
            let b = nemu_family_dct3::Board::new(profile)?;
            Model {
                model: b.model.clone(),
                name: b.name.clone(),
                released,
                firmware_links: b.firmware_links.clone(),
                hz: Hz(nemu_family_dct3::mad2::CLOCK),
                usb: false,
                board: Board::Dct3(b),
            }
        } else {
            let b = nemu_family_rap::Board::new(profile)?;
            Model {
                model: b.model.clone(),
                name: b.name.clone(),
                released,
                firmware_links: b.firmware_links.clone(),
                hz: b.hz,
                usb: b.usb,
                board: Board::Rap(b),
            }
        })
    }

    /// Width and height of the display in pixels, with its border.
    pub fn display(&self) -> [usize; 2] {
        match &self.board {
            Board::Rap(b) => b.display(),
            Board::Dct3(b) => std::array::from_fn(|i| b.display()[i] + 2 * b.border[i]),
        }
    }

    /// Width and height of a pixel, in relation to each other.
    pub fn pixel_shape(&self) -> [u32; 2] {
        match &self.board {
            Board::Rap(_) => [1, 1],
            Board::Dct3(b) => b.pixel_shape,
        }
    }

    /// The names of all keys, as in [`nemu_profile::KEYS`].
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        let names: Vec<_> = match &self.board {
            Board::Rap(b) => b.keys().collect(),
            Board::Dct3(b) => b.key_names().collect(),
        };
        names.into_iter()
    }

    /// The key that switches the phone on and off.
    pub(crate) fn power_key(&self) -> Option<Key> {
        let name = match &self.board {
            Board::Rap(b) => b.power_key(),
            Board::Dct3(b) => b.power_key(),
        };
        Key::ALL.into_iter().find(|key| key.name() == name)
    }

    /// The size of the flash in bytes.
    pub fn flash_size(&self) -> usize {
        match &self.board {
            Board::Rap(b) => b.flash_size(),
            Board::Dct3(b) => b.flash_size(),
        }
    }

    /// The size of the RAM in bytes.
    pub fn ram_size(&self) -> usize {
        match &self.board {
            Board::Rap(_) => 0, // this family keeps its RAM behind services, not in the state
            Board::Dct3(b) => b.ram_size(),
        }
    }

    /// Hardware that a snapshot can rewind through: the model and the sizes of its memories.
    /// Any other correction of the profile still applies, as at a normal start.
    pub(crate) fn compatible_with(&self, other: &Model) -> bool {
        self.model == other.model
            && self.flash_size() == other.flash_size()
            && self.ram_size() == other.ram_size()
    }

    pub fn card_slot(&self) -> bool {
        matches!(&self.board, Board::Rap(b) if b.card_slot())
    }

    pub fn bluetooth(&self) -> bool {
        matches!(&self.board, Board::Rap(b) if b.bluetooth())
    }

    /// It can reach the internet, over Nemu's network.
    pub fn internet(&self) -> bool {
        matches!(self.board, Board::Rap(_)) || self.wap()
    }

    /// It gets its pages from Nemu's gateway.
    pub fn wap(&self) -> bool {
        matches!(&self.board, Board::Dct3(b) if b.wap())
    }

    /// It gets the settings for the internet in a message, which its user saves. Otherwise a new one has them.
    pub fn takes_settings(&self) -> bool {
        self.internet() && !matches!(&self.board, Board::Dct3(b) if !b.takes_settings())
    }

    pub fn camera(&self) -> bool {
        matches!(&self.board, Board::Rap(b) if b.camera())
    }

    /// The files of a firmware, in the order of [`nemu_firmware::Part::ALL`]: what each has, and how its name ends.
    pub fn firmware_parts(&self) -> &'static [(&'static str, &'static str)] {
        match self.board {
            Board::Rap(_) => &nemu_family_rap::FIRMWARE_PARTS,
            Board::Dct3(_) => &[("Program", ".fls")],
        }
    }

    /// How much of a file belongs to the firmware.
    pub(crate) fn firmware_size(&self) -> usize {
        match &self.board {
            Board::Rap(_) => usize::MAX,
            Board::Dct3(b) => b.firmware_size(),
        }
    }

    /// Version, languages and content of the firmware in the flash of a phone, each empty if unknown.
    pub(crate) fn firmware_in(&self, flash: &[u8]) -> [String; 3] {
        match self.board {
            Board::Rap(_) => {
                let [program, texts, content] = about_flash(flash).map(|a| a.map(|a| (a.version, a.name)).unwrap_or_default());
                [program.0, texts.1, content.1]
            }
            Board::Dct3(_) => about_fls(flash).map_or_else(Default::default, |a| [a.version, a.name, String::new()]),
        }
    }
}

/// Those that are part of the program. They are read once. The user's own are in [`crate::catalog`].
static MODELS: LazyLock<Vec<Arc<Model>>> = LazyLock::new(|| {
    nemu_profile::MODELS.iter().map(|source| Arc::new(Model::load(source).expect("a test loads them"))).collect()
});

/// The first one is that of phones from before there were several. To show them, see [`in_order`].
pub fn models() -> &'static [Arc<Model>] {
    &MODELS
}

/// As a user sees them, and as on the website: the oldest generation first, and in each the oldest model.
pub(crate) fn in_order() -> Vec<&'static Arc<Model>> {
    let mut models: Vec<_> = MODELS.iter().collect();
    models.sort_by_key(|m| (matches!(m.board, Board::Rap(_)), &m.released));
    models
}

pub fn first() -> Arc<Model> {
    MODELS[0].clone()
}

/// Find a model by its code, such as `NHM-5` for the 3310.
pub fn known(code: &str) -> Result<Arc<Model>, String> {
    let found = MODELS.iter().find(|m| m.model == code);
    found.cloned().ok_or_else(|| format!("this Nemu does not know the model {code}"))
}

/// The model file that is part of the program.
pub(crate) fn source(code: &str) -> Option<&'static str> {
    MODELS.iter().zip(nemu_profile::MODELS).find(|(m, _)| m.model == code).map(|(_, source)| source)
}

/// What the phone can do, by the names of `Native.kt`.
pub(crate) fn can(model: &Model) -> Vec<&'static str> {
    let can = [
        ("card", model.card_slot()),
        ("cable", model.usb),
        ("bluetooth", model.bluetooth()),
        ("camera", model.camera()),
        ("fakeSim", true),
        // a phone without a SIM does not look for one
        ("fakeNetwork", true),
        ("internet", model.internet()),
        ("wap", model.wap()), // Nemu opens its pages
        ("settingsMessage", model.takes_settings()),
        ("charger", true),
        ("headset", matches!(&model.board, Board::Rap(b) if b.headset)),
        ("slider", matches!(&model.board, Board::Rap(b) if b.slides())), // the keys below it only work while it is open
        ("signal", matches!(model.board, Board::Rap(_))), // and the temperature of the battery
        ("serial", matches!(model.board, Board::Dct3(_))), // its service cable, over FBUS
        ("composer", matches!(&model.board, Board::Dct3(b) if b.composer())),
        ("tunes", matches!(model.board, Board::Dct3(_))), // ringing tones in messages
        ("netMonitor", matches!(model.board, Board::Dct3(_))),
        ("apps", matches!(&model.board, Board::Dct3(b) if b.java())),
        ("httpsProxy", matches!(model.board, Board::Rap(_))),
        ("simplifyPages", matches!(model.board, Board::Rap(_))),
        ("gameUnlocks", matches!(model.board, Board::Rap(_))), // its games stop after some plays
        ("snapshots", true),
    ];
    can.into_iter().filter(|c| c.1).map(|c| c.0).collect()
}

/// What its battery can have, by the names of `Native.kt`. The firmware decides that; measured with it, in mV.
pub(crate) fn battery(model: &Model) -> Value {
    match model.board {
        Board::Rap(_) => json!({"least": 2580, "most": 5250, "off": 3299, "noStart": 3299, "offAfter": 30}),
        Board::Dct3(_) => json!({"least": 140, "most": 6500, "off": 3100, "noStart": 3200, "offAfter": 480}),
    }
}

/// Which identifiers it can be given, by the names of `Native.kt`.
pub(crate) fn identifiers(model: &Model) -> &'static [&'static str] {
    match model.board {
        Board::Rap(_) => &["imei", "bluetooth", "serial", "longSerial"],
        Board::Dct3(_) => &[],
    }
}

pub(crate) fn keys(model: &Model) -> impl Iterator<Item = Key> + '_ {
    Key::ALL.into_iter().filter(|key| model.keys().any(|name| name == key.name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_are_shown_from_the_oldest_to_the_newest() {
        let shown = in_order();
        assert!(shown.iter().all(|m| !m.released.is_empty()), "a model file lacks `released=`");
        let codes: Vec<_> = shown.iter().map(|m| &m.model[..]).collect();
        assert_eq!(codes, ["NSM-3", "NHM-5", "NHM-6", "NHM-2", "RM-146", "RM-217", "RM-303", "RM-495", "RM-561"]);
    }

    #[test]
    fn every_key_of_a_model_is_one_that_frontends_know() {
        for model in models() {
            assert_eq!(keys(model).count(), model.keys().count(), "{}", model.model);
        }
        assert_eq!(first().model, "RM-561");
        let shows = can(&known("NHM-5").unwrap());
        assert_eq!(shows, vec!["fakeSim", "fakeNetwork", "charger", "serial", "composer", "tunes", "netMonitor", "snapshots"]);
        assert!(can(&first()).contains(&"camera"));
        let shows = can(&known("NHM-2").unwrap());
        assert!(["apps", "internet", "wap", "settingsMessage"].iter().all(|c| shows.contains(c)) && !shows.contains(&"httpsProxy"));
        let shows = can(&known("NHM-6").unwrap());
        assert!(["internet", "wap"].iter().all(|c| shows.contains(c)) && !shows.contains(&"settingsMessage"));
        assert!(!can(&known("NHM-5").unwrap()).contains(&"apps"));
        assert!(!can(&known("NSM-3").unwrap()).contains(&"composer"));
        assert!(can(&known("NHM-6").unwrap()).contains(&"netMonitor"));
        assert!(!can(&first()).contains(&"netMonitor"));
        assert!(Key::ALL.iter().map(|k| k.name()).eq(nemu_profile::KEYS.into_iter().chain(["headset"])));
    }
}
