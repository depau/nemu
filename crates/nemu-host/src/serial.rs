//! The serial port of a DCT3 phone: its FBUS on a pseudo terminal of this computer.
//!
//! Only when the user asks for it. The terminal is the user's alone: whoever can open it talks
//! to the phone as its service tool, like Gammu. What the phone says goes out word by word at
//! the speed of the wire; what comes in is passed on with the clock of the phone, see
//! `Machine::exchange_serial`.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;

use rustix::fs::{chmod, fcntl_getfl, fcntl_setfl, open, Mode, OFlags};
use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};
use rustix::termios::{tcgetattr, tcsetattr, InputModes, OptionalActions, SpecialCodeIndex};

use nemu_family_dct3::mad2::CLOCK;

use std::os::fd::AsRawFd;

/// As many bytes as are taken from the terminal at once; the rest waits in it.
const READ: usize = 512;
/// After so many cycles of the phone without anything going through, what waits is dropped: a
/// listener that has gone must not stop the phone.
const STALL: u64 = CLOCK / 4;
/// One second of the phone's time, in cycles: after that much silence, the terminal is
/// marked free again for the next tool.
const CLEAR: u64 = CLOCK;

/// Gives back what a service tool such as Gammu leaves behind: it marks the terminal as its
/// own (TIOCEXCL), and that mark outlives the tool. Without this, the next tool could not
/// open it.
fn alone_again(slave: &File) {
    let not_exclusive = unsafe { libc::ioctl(slave.as_raw_fd(), libc::TIOCNXCL as _) };
    let _ = not_exclusive;
}

/// The serial port: the phone's end of the cable, on a terminal of this computer.
pub(crate) struct Serial {
    /// Nemu's end of the terminal.
    master: File,
    /// Kept open so that what the phone says is kept until a tool opens the other end, and so
    /// that Nemus remains able to free the terminal once a tool that marked it has gone.
    slave: File,
    /// The other end's path, for the user.
    path: PathBuf,
    /// What a write did not take, and since when nothing has gone through.
    pending: Option<(Vec<u8>, u64)>,
    /// When nothing last crossed the wire; `None` while something does.
    quiet_since: Option<u64>,
}

impl Serial {
    /// On a new pseudo terminal, at 115200 baud, raw. Only the user may read what crosses it:
    /// the terminal is his alone.
    pub(crate) fn new() -> Result<Self, String> {
        let tell = |e: rustix::io::Errno| e.to_string();
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).map_err(tell)?;
        grantpt(&master).map_err(tell)?;
        unlockpt(&master).map_err(tell)?;
        let path = ptsname(&master, Vec::new()).map_err(tell)?;
        let path = PathBuf::from(path.to_string_lossy().into_owned());
        let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
        let slave = open(&path, flags, Mode::empty()).map_err(tell)?;
        // Whoever can read the terminal talks to the phone, so the user alone may.
        chmod(&path, Mode::RUSR | Mode::WUSR).map_err(tell)?;
        let mut raw = tcgetattr(&master).map_err(tell)?;
        raw.make_raw();
        raw.input_modes &= !(InputModes::IXON | InputModes::IXOFF | InputModes::IXANY);
        raw.set_speed(115_200).map_err(tell)?;
        raw.special_codes[SpecialCodeIndex::VMIN] = 0;
        raw.special_codes[SpecialCodeIndex::VTIME] = 0;
        tcsetattr(&master, OptionalActions::Now, &raw).map_err(tell)?;
        fcntl_setfl(&master, fcntl_getfl(&master).map_err(tell)? | OFlags::NONBLOCK).map_err(tell)?;
        Ok(Serial {
            master: File::from(master),
            slave: File::from(slave),
            path,
            pending: None,
            quiet_since: None,
        })
    }

    /// The path of the other end, for the user.
    pub(crate) fn place(&self) -> String {
        self.path.display().to_string()
    }

    /// What has come in; nothing if none has or the tool is not there. The phone paces it.
    pub(crate) fn read(&mut self, now: u64) -> Option<Vec<u8>> {
        let mut came = [0; READ];
        let came = match self.master.read(&mut came) {
            Ok(0) | Err(_) => None,
            Ok(n) => Some(came[..n].to_vec()),
        };
        self.heard(now, came.is_some());
        came
    }

    /// What the phone has put on the wire. What the tool does not take now is tried again with
    /// the next write, and dropped if nothing goes through for [`STALL`].
    pub(crate) fn write(&mut self, bytes: &[u8], now: u64) {
        // a write would only fill the terminal's own buffer and be dropped when it goes
        let (mut all, since) = match self.pending.take() {
            Some((left, since)) if now.saturating_sub(since) < STALL => (left, since),
            _ => (Vec::new(), now),
        };
        all.extend_from_slice(bytes);
        let sent = match self.master.write(&all) {
            Ok(sent) => sent,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                self.pending = Some((all, since));
                return;
            }
            Err(_) => return, // the terminal has gone: nothing is written any more
        };
        self.heard(now, true);
        if sent < all.len() {
            self.pending = Some((all[sent..].to_vec(), since));
        }
    }

    /// Whether an old tool's mark must be lifted: after [`CLEAR`] of silence, the terminal is
    /// marked free again, so that the next tool can open it.
    fn heard(&mut self, now: u64, anything: bool) {
        if anything {
            self.quiet_since = None;
            return;
        }
        match self.quiet_since {
            None => self.quiet_since = Some(now),
            Some(quiet) if now.saturating_sub(quiet) >= CLEAR => {
                self.quiet_since = Some(now);
                alone_again(&self.slave);
            }
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The terminal belongs to this user alone.
    /// Opens the terminal as a service tool does, but not as the terminal of this process: its end would end the
    /// tests too.
    fn open_as_tool(serial: &Serial) -> std::io::Result<std::fs::File> {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::File::options().read(true).write(true).custom_flags(OFlags::NOCTTY.bits() as i32).open(serial.place())
    }

    #[test]
    fn the_terminal_is_the_user_s_alone() {
        let serial = Serial::new().unwrap();
        let on = serial.place();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&on).unwrap().permissions().mode() & 0o777, 0o600);
        assert_ne!(on, ""); // /dev/pts/N
    }

    /// What the phone says, the tool on the other end reads.
    #[test]
    fn what_the_phone_says_the_tool_reads() {
        let mut serial = Serial::new().unwrap();
        serial.write(b"Nemu", 0);
        let mut tool = open_as_tool(&serial).unwrap();
        let mut came = [0; 4];
        Read::read_exact(&mut tool, &mut came).unwrap();
        assert_eq!(&came, b"Nemu");
    }

    /// What a tool leaves behind, the next tool can still open: the mark a tool puts on the
    /// terminal (TIOCEXCL) is lifted once the line has been quiet.
    #[test]
    fn a_gone_tool_does_not_keep_the_terminal() {
        let mut serial = Serial::new().unwrap();
        let tool = open_as_tool(&serial).unwrap();
        let marked = unsafe { libc::ioctl(tool.as_raw_fd(), libc::TIOCEXCL as _) };
        assert_eq!(marked, 0);
        drop(tool);
        // while the tool is not there, the phone hears nothing; after a second of that,
        // the terminal is free again
        let mut heard = false;
        for tick in 0.. {
            if serial.read(tick * CLOCK / 10).is_some() {
                heard = true;
            }
            if open_as_tool(&serial).is_ok() {
                break;
            }
            assert!(tick < 40, "the terminal was never free again, heard = {heard}");
        }
    }
    /// With no tool there, the port takes what the phone says and does not block it.
    #[test]
    fn without_a_tool_the_phone_goes_on() {
        let mut serial = Serial::new().unwrap();
        for word in 0..1000 {
            serial.write(&[word as u8], word as u64 * CLOCK / 10); // more than a quarter second
        }
        serial.write(b"again", CLOCK); // the old bytes are gone, the new ones wait
        assert!(serial.read(CLOCK).is_none());
    }
}
