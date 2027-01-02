//! What every frontend of Nemu needs around the emulated phone: its files, its pace, its
//! keys, picture and sound. No user interface, and nothing of one platform.
//!
//! [`Phone::open`] takes the folder of a saved phone and starts a thread for it; the
//! frontend sends orders and reads [`Phone::status`], [`Phone::frame`] and
//! [`Phone::mixer`]. [`Phones`] is for an app with a list of them. What is special about
//! a model comes from its profile, see [`Model`].

#[cfg_attr(target_family = "wasm", path = "no_adapter.rs")]
mod adapter;
mod apps;
mod cable;
mod complain;
#[cfg(all(nemu_jit_host, unix))]
mod code;
#[cfg(not(all(nemu_jit_host, unix)))]
mod no_code;
#[cfg(not(all(nemu_jit_host, unix)))]
use no_code as code;
mod device;
mod files;
mod downloads;
mod home;
#[cfg(target_family = "wasm")]
#[allow(dead_code)]
#[path = "no_interfaces.rs"]
mod if_addrs;
#[cfg(not(target_family = "wasm"))]
use ::if_addrs;
mod network;
mod package;
mod catalog;
mod firmware;
mod internet;
mod https;
mod legacy_tls;
mod certificates;
mod simple;
mod wap;
mod web;
#[cfg(test)]
mod fuzz;
mod machine;
mod model;
mod phone;
mod phones;
mod radio;
mod range;
#[cfg(not(target_family = "wasm"))]
mod real;
mod saver;
mod sharing;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod no_serial;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod serial;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use no_serial as serial;
pub mod record;
mod sound;
mod speed;
mod storage;
mod system;

#[cfg(target_os = "android")]
pub use adapter::{adapter_plugged, adapter_unplugged};
pub use adapter::{adapters, AdapterState, FoundAdapter, Problem as AdapterProblem};
pub use apps::{copy_apps, list_apps};
pub use complain::hear_complaints;
pub use cable::{Cable, End, Ports, BUS_ID};
pub use device::{device, set_device, set_device_headset};
pub use files::contact_request;
pub use nemu_usb::files::{Place, Request, Store};
pub use nemu_usb::{contacts, Offer};
pub use network::addresses;
pub use phone::{Files, Frame, Phone, RestoreOutcome, Snapshot, SnapshotError, SnapshotInfo, State, Status};
pub use downloads::known_firmware;
pub use phones::{list_installers, Apps, Legacy, Phones, Progress, Stopped};
pub use range::{InRange, RangeProblem, Waiting};
#[cfg(target_os = "android")]
pub use real::{real_phone_plugged, real_phone_unplugged};
#[cfg(not(target_family = "wasm"))]
pub use real::{real_phones, FoundPhone, Problem as RealPhoneProblem, RealPhone};
pub use record::Recording;
pub use sharing::Sharing;
pub use firmware::{Added, Firmware, Incomplete};
pub use model::{known as known_model, models, Model};
pub use sound::Mixer;
pub use storage::{new_identity, reason};
pub use nemu_core::{CameraFrame, Plane};
pub use nemu_family_rap::identity::{Identity, Oddity};
pub use speed::NO_LIMIT;

/// The keys, by what they mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Key {
    /// 0 to 9.
    Digit(u8),
    Star,
    Hash,
    Up,
    Down,
    Left,
    Right,
    Centre,
    SoftLeft,
    SoftRight,
    Call,
    /// Also the power key, on phones that have no other.
    End,
    /// The big key of phones that have no selection keys.
    Menu,
    Clear,
}

impl Key {
    /// All of them, at the number that they have outside.
    pub const ALL: [Key; 31] = [
        Key::Digit(0),
        Key::Digit(1),
        Key::Digit(2),
        Key::Digit(3),
        Key::Digit(4),
        Key::Digit(5),
        Key::Digit(6),
        Key::Digit(7),
        Key::Digit(8),
        Key::Digit(9),
        Key::Star,
        Key::Hash,
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Centre,
        Key::SoftLeft,
        Key::SoftRight,
        Key::Call,
        Key::End,
        Key::Menu,
        Key::Clear,
        Key::POWER,
        Key::VOLUME_UP,
        Key::VOLUME_DOWN,
        Key::PLAY,
        Key::FORWARD,
        Key::REWIND,
        Key::CAMERA,
        Key::HEADSET,
    ];

    /// The power key of phones that have one besides the end key. Not a case of its own: that would change the
    /// format of released snapshots, which have the keys that are held.
    pub const POWER: Key = Key::Digit(10);
    /// The two halves of a key at the side, in the same way.
    pub const VOLUME_UP: Key = Key::Digit(11);
    pub const VOLUME_DOWN: Key = Key::Digit(12);
    /// The keys for music.
    pub const PLAY: Key = Key::Digit(13);
    pub const FORWARD: Key = Key::Digit(14);
    pub const REWIND: Key = Key::Digit(15);
    /// The key on the cable of a headset. It is not one of the phone's own, so its model does not list it.
    pub const HEADSET: Key = Key::Digit(16);
    /// The key of the camera.
    pub const CAMERA: Key = Key::Digit(17);

    /// As skins call it.
    pub fn name(self) -> String {
        match self {
            Key::POWER => "power",
            Key::VOLUME_UP => "volume_up",
            Key::VOLUME_DOWN => "volume_down",
            Key::PLAY => "play",
            Key::FORWARD => "forward",
            Key::REWIND => "rewind",
            Key::HEADSET => "headset",
            Key::CAMERA => "camera",
            Key::Digit(n) => return n.to_string(),
            Key::Star => "star",
            Key::Hash => "hash",
            Key::Up => "up",
            Key::Down => "down",
            Key::Left => "left",
            Key::Right => "right",
            Key::Centre => "centre",
            Key::SoftLeft => "soft_left",
            Key::SoftRight => "soft_right",
            Key::Call => "call",
            Key::End => "end",
            Key::Menu => "menu",
            Key::Clear => "clear",
        }
        .into()
    }
}
