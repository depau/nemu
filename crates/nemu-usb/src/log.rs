//! A record of what crosses the cable, to find out why something hangs. It has everything that
//! computer and phone tell each other in it, such as contacts and files.
//!
//! One line for each event, with the phone's time in seconds:
//!
//! | Line | Meaning |
//! |---|---|
//! | `submit`, `cancel`, `finish` | what the computer asks for, by id and endpoint |
//! | `out`, `in`, `setup` | a packet that went through, by endpoint |
//! | `stall`, `reset`, `gone` | |
//! | `quiet` | nothing went through for 2 s, though something waits; then the phone's controller |

use std::io::Write;
use std::time::Duration;

use nemu_core::usb::{Answer, UsbDevice};

use crate::{Finished, Transfer};

const QUIET: Duration = Duration::from_secs(2);

pub(crate) struct Log {
    to: Box<dyn Write + Send>,
    now: Duration,
    moved: Duration,
    quiet: bool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Log {
    pub fn new(to: Box<dyn Write + Send>) -> Self {
        Log { to, now: Duration::ZERO, moved: Duration::ZERO, quiet: false }
    }

    fn line(&mut self, text: &str) {
        // a full disk must not stop the phone
        let _ = writeln!(self.to, "{:.6} {text}", self.now.as_secs_f64());
    }

    fn event(&mut self, text: &str) {
        (self.moved, self.quiet) = (self.now, false);
        self.line(text);
    }

    pub fn submit(&mut self, t: &Transfer) {
        let request = if t.endpoint & 0xF == 0 { hex(&t.request) } else { String::new() };
        self.line(&format!("submit {:x} ep {:02x} {request} fetch {} send {}", t.id, t.endpoint, t.length, t.data.len()));
    }

    pub fn cancel(&mut self, id: u64, fetched: Option<usize>) {
        self.line(&format!("cancel {id:x} {}", fetched.map_or("over already".into(), |n| format!("had {n}"))));
    }

    pub fn finish(&mut self, f: &Finished) {
        self.event(&format!("finish {:x} ep {:02x} {:?} {}", f.transfer.id, f.transfer.endpoint, f.status, f.length));
    }

    pub fn gone(&mut self) {
        self.event("gone");
    }

    /// Once for each time of the port. `waiting` tells what waits, if it is asked.
    pub fn tick(&mut self, now: Duration, device: &dyn UsbDevice, waiting: impl FnOnce() -> String) {
        self.now = now;
        // the time of a new phone starts again
        self.moved = self.moved.min(now);
        if !self.quiet && now - self.moved >= QUIET {
            self.quiet = true;
            self.line(&format!("quiet {}\n{}", waiting(), device.describe()));
            let _ = self.to.flush();
        }
    }
}

/// The device, with a log of its packets.
pub(crate) struct Logged<'a> {
    pub device: &'a mut dyn UsbDevice,
    pub log: &'a mut Log,
}

impl Logged<'_> {
    fn answered(&mut self, what: &str, endpoint: u8, answer: Answer, packet: &[u8]) -> Answer {
        match answer {
            Answer::Done => self.log.event(&format!("{what} {endpoint} {}", hex(packet))),
            Answer::Stalled => self.log.event(&format!("stall {what} {endpoint}")),
            Answer::NotReady => {}
        }
        answer
    }
}

impl UsbDevice for Logged<'_> {
    fn connected(&self) -> bool {
        self.device.connected()
    }

    fn reset(&mut self) {
        self.log.event("reset");
        self.device.reset();
    }

    fn setup(&mut self, request: [u8; 8]) -> Answer {
        let answer = self.device.setup(request);
        self.answered("setup", 0, answer, &request)
    }

    fn send(&mut self, endpoint: u8, packet: &[u8]) -> Answer {
        let answer = self.device.send(endpoint, packet);
        self.answered("out", endpoint, answer, packet)
    }

    fn receive(&mut self, endpoint: u8, packet: &mut Vec<u8>) -> Answer {
        let before = packet.len();
        let answer = self.device.receive(endpoint, packet);
        self.answered("in", endpoint, answer, &packet[before..])
    }

    fn describe(&self) -> String {
        self.device.describe()
    }
}
