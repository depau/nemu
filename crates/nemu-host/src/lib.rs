//! What every frontend of Nemu needs around the emulated phone: its files, its pace, its
//! keys, picture and sound. No user interface, and nothing of one platform.
//!
//! [`Phone::open`] takes the folder of a saved phone and starts a thread for it; the
//! frontend sends orders and reads [`Phone::status`], [`Phone::frame`] and
//! [`Phone::mixer`]. What is special about the one model there is lies in `rm561.rs`.

mod cable;
mod phone;
mod rm561;
mod saver;
mod sound;
mod speed;
mod storage;

pub use cable::{Cable, Ports, BUS_ID};
pub use phone::{Files, Frame, Phone, State, Status};
pub use rm561::{find_firmware, MODEL, NAME, SCREEN};
pub use sound::Mixer;
pub use speed::NO_LIMIT;

/// The keys, by what they mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// Also the power key.
    End,
}
