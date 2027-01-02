//! Nemu itself as the computer at the end of an emulated phone's cable.

use std::time::Duration;

use nemu_core::usb::{UsbDevice, UsbHost};

use crate::files::{Client, Error, Outcome, Phone, Request};
use crate::{Link, Port, Status, Transfer};

/// The request that chooses the first configuration.
const CONFIGURE: u64 = 0;

/// What the phone offers now. It follows the mode that the user chooses on the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// No phone, or it is not ready yet.
    Nothing,
    /// PC Suite: [`Computer::request`] works. It does so before the user has answered the
    /// phone's question about the USB mode.
    Files,
    /// The phone gives away its card, sector by sector.
    Storage,
    /// Printing & media.
    Media,
    Unknown,
}

impl Offer {
    /// By the class, subclass and protocol of each interface. Product ids are other ones for each
    /// model.
    pub fn of(classes: impl Iterator<Item = [u8; 3]>) -> Self {
        classes.fold(Offer::Unknown, |offer, class| match class {
            [2, 0xFE, _] => Offer::Files,
            [8, 6, 0x50] => Offer::Storage,
            [6, 1, 1] => Offer::Media,
            _ => offer,
        })
    }
}

/// Put it on the cable with `plug_usb`.
#[derive(Default)]
pub struct Computer {
    port: Port,
    stage: Stage,
    /// Of phones that have gone.
    outcomes: Vec<(u64, Outcome)>,
    /// Numbers of requests go on when the phone comes back.
    base: u64,
    used: u64,
}

#[derive(Default)]
enum Stage {
    #[default]
    Absent,
    Configuring,
    Ready(Offer),
    Files(Box<Client>),
}

impl Computer {
    /// Write everything that crosses the cable to `to`, as text. It has the user's data in it.
    pub fn record(&mut self, to: Box<dyn std::io::Write + Send>) {
        self.port.record(to);
    }

    pub fn offer(&self) -> Offer {
        match &self.stage {
            Stage::Absent | Stage::Configuring => Offer::Nothing,
            Stage::Ready(offer) => *offer,
            Stage::Files(_) => Offer::Files,
        }
    }

    /// Ask for something; [`Computer::outcomes`] has the result later, under this number.
    pub fn request(&mut self, request: Request) -> u64 {
        let id = match &mut self.stage {
            Stage::Files(files) => self.base + files.request(request),
            _ => {
                self.outcomes.push((self.used, Err(Error::Gone)));
                self.used
            }
        };
        self.used = id + 1;
        if !matches!(self.stage, Stage::Files(_)) {
            self.base = self.used;
        }
        id
    }

    pub fn cancel(&mut self, id: u64) {
        if let (Stage::Files(files), Some(id)) = (&mut self.stage, id.checked_sub(self.base)) {
            files.cancel(id);
        }
    }

    /// The request that is running, and how many bytes it has copied, or contacts
    /// read. Do not pause the phone
    /// for the user while there is one.
    pub fn progress(&self) -> Option<(u64, u64)> {
        let Stage::Files(files) = &self.stage else {
            return None;
        };
        files.progress().map(|(id, bytes)| (self.base + id, bytes))
    }

    pub fn outcomes(&mut self) -> Vec<(u64, Outcome)> {
        if let Stage::Files(files) = &mut self.stage {
            let base = self.base;
            self.outcomes.extend(files.outcomes().into_iter().map(|(id, o)| (base + id, o)));
        }
        std::mem::take(&mut self.outcomes)
    }

    fn leave(&mut self) {
        if let Stage::Files(files) = std::mem::take(&mut self.stage) {
            let base = self.base;
            self.outcomes.extend(files.close().into_iter().map(|(id, o)| (base + id, o)));
            self.base = self.used;
        }
    }

    /// The phone is configured. See what it can do by its interfaces.
    fn look(&mut self) {
        let parts: Vec<(u8, Vec<u8>)> = self.port.parts().map(|(kind, d)| (kind, d.to_vec())).collect();
        let files = Client::open(Phone::Emulated, parts.iter().map(|(kind, d)| (*kind, &d[..])), &mut self.port);
        self.stage = files.map_or_else(
            || {
                let classes = parts.iter().filter(|(kind, d)| *kind == 4 && d.len() >= 6).map(|(_, d)| [d[3], d[4], d[5]]);
                Stage::Ready(Offer::of(classes.filter(|class| class[..2] != [2, 0xFE])))
            },
            |files| Stage::Files(Box::new(files)),
        );
    }
}

impl UsbHost for Computer {
    fn poll(&mut self, now: Duration, device: &mut dyn UsbDevice) {
        let finished = self.port.poll(now, device);
        if !self.port.ready() {
            return self.leave();
        }
        match &mut self.stage {
            Stage::Absent => {
                // the first configuration of every phone has the number 1
                self.port.submit(Transfer { id: CONFIGURE, request: [0, 9, 1, 0, 0, 0, 0, 0], ..Default::default() });
                self.stage = Stage::Configuring;
            }
            Stage::Configuring => match finished.first() {
                Some(f) if f.status == Status::Done => self.look(),
                Some(_) => self.stage = Stage::Ready(Offer::Unknown),
                None => {}
            },
            Stage::Files(files) => {
                if files.poll(now, finished, &mut self.port).is_err() {
                    self.leave();
                    self.port.reset();
                }
            }
            Stage::Ready(_) => {}
        }
    }
}
