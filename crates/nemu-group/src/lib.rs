//! Groups of emulators. A group is what radio range is for real phones: the running phones of
//! its members find each other, and [`Participant`] carries the messages of their Bluetooth
//! controllers. Whether a phone can be seen or called is still decided on the phone.
//!
//! All members have the same [`Key`]. A new one gets it through an [`Invitation`]. Everything on
//! the network is encrypted with the Noise protocol, pattern `NNpsk0`: both sides must know the
//! same secret, and every connection gets fresh keys. A stranger fails at the first message and
//! gets no answer. Members cannot be told apart by their keys, only by what they say.
//!
//! A phone finds others on its own computer by itself. In a network it does so only where its
//! owner allows it, see [`Reach`].
//!
//! No thread runs all the time, only short ones that connect: the owner calls `step` or `poll` often. Design:
//! docs/research/2026-12-27-rm561-bluetooth.md, section 8.

mod invitation;
mod member;
mod network;
mod wire;
#[cfg(test)]
mod tests;

use std::io::{self, Read, Write};
use std::path::Path;

pub use invitation::{Invitation, Joining, LinkError, Progress};
pub use member::{Member, Names, Participant, PhoneEntry, Reach, TextEvent, TextPacket, Waiting, PORTS};
pub use network::Network;

/// The secret of a group. Whoever has it is a member.
#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; 32]);

impl Key {
    /// The key of a new group.
    pub fn random() -> Self {
        Key(random())
    }

    /// The key in a file, or `None` if there is no such file.
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        let mut bytes = Vec::new();
        match std::fs::File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            file => file?.read_to_end(&mut bytes)?,
        };
        let key = bytes.try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a group key"))?;
        Ok(Some(Key(key)))
    }

    /// Write the key to a file that only its owner can read. It replaces an older one as a
    /// whole.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let new = path.with_extension(format!("{:x}", u64::from_ne_bytes(random())));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        let written = file.write_all(&self.0).and_then(|()| file.sync_all());
        written.and_then(|()| std::fs::rename(&new, path)).inspect_err(|_| drop(std::fs::remove_file(&new)))
    }

    /// The key in a file, or that of a new group, which is then in the file. Two programs that
    /// do this at the same time get the same key: a file beside it, with the ending "lock",
    /// is locked meanwhile.
    pub fn load_or_create(path: &Path) -> io::Result<Self> {
        if let Some(key) = Key::load(path)? {
            return Ok(key);
        }
        // (a hard link would do without a lock, but Android forbids them)
        let lock = std::fs::File::options().create(true).truncate(false).write(true).open(path.with_extension("lock"))?;
        lock.lock()?;
        if let Some(key) = Key::load(path)? {
            return Ok(key);
        }
        let key = Key::random();
        key.save(path)?;
        Ok(key)
    }
}

/// Without the secret.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Key")
    }
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

/// A name that somebody else typed: no control characters, and not too long.
fn tidy(name: &[u8]) -> String {
    String::from_utf8_lossy(name).chars().filter(|c| !c.is_control()).take(40).collect()
}
