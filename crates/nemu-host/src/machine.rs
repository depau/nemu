//! The machine of a phone that is on, with what a frontend needs besides it.

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use chrono::Local;
use nemu_family_rap::{nor_from_fpsx, Network, RapMachine};
use nemu_firmware::load_fpsx;

use crate::model::Model;
use crate::storage::{Saved, Settings};
use crate::{Key, State};

/// The flash of a first boot.
fn first_flash(model: &Model, files: &[PathBuf]) -> Result<Rc<[u8]>, String> {
    let mut images = Vec::new();
    for path in files {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        images.push(load_fpsx(&bytes).map_err(|e| format!("{}: {e}", path.display()))?);
    }
    nor_from_fpsx(model, &images).map_err(|e| e.to_string())
}

pub(crate) struct Machine {
    pub machine: RapMachine,
    /// There has been a picture since the start.
    started: bool,
    /// Bytes that the display had received at the last [`Machine::new_picture`].
    received: u64,
}

impl Machine {
    /// From the saved phone, or as a new one from the files that `firmware` returns. Nothing is written if the
    /// model does not fit what is saved.
    pub fn new(
        model: &Model,
        saved: Option<Saved>,
        firmware: impl FnOnce() -> Result<[PathBuf; 3], String>,
        settings: &Settings,
        jit: bool,
        learned: Option<Vec<u8>>,
    ) -> Result<Self, String> {
        let (flash, clock) = match saved {
            Some(saved) => (saved.flash.into(), Some((saved.rtc, saved.at))),
            None => (first_flash(model, &firmware()?)?, None),
        };
        let mut machine = RapMachine::new(model, flash).map_err(|e| e.to_string())?;
        if let Some((rtc, at)) = clock {
            machine.cbus.lock().unwrap().set_rtc(rtc);
            // 0 if the computer's clock went back. The phone sets its clock once it has started.
            machine.advance_clock(SystemTime::now().duration_since(at).unwrap_or_default().as_secs());
        }
        // The boot needs a DRM key; this is Nemu's own (docs/architecture.md, decision 5).
        machine.synthetic_drm_key = true;
        machine.cpu.idle_skip = true;
        #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "aarch64")))]
        if jit {
            machine.cpu.jit = nemu_jit::Translator::new().map(|mut translator| {
                // If it is of no use, the phone learns again.
                let _ = learned.is_some_and(|bytes| translator.learn(&bytes));
                Box::new(translator) as _
            });
        }
        #[cfg(not(all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "aarch64"))))]
        let _ = (jit, learned);
        machine.set_outputs(true);
        machine.set_identity(settings.identity.clone());
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|e| format!("random numbers: {e}"))?;
        machine.set_random_seed(seed);
        if settings.fake_sim && model.fake_sim {
            machine.insert_fake_sim();
            if settings.fake_network {
                machine.start_network(Network::default());
                // The phone takes the time only if its user wants that.
                let now = Local::now();
                let zone = now.offset().local_minus_utc() / (15 * 60);
                machine.set_network_clock(now.timestamp().max(0) as u64, zone as i8);
            }
        }
        Ok(Self { machine, started: false, received: 0 })
    }

    pub fn set_key(&mut self, key: Key, down: bool) {
        self.machine.set_key(&key.name(), down);
    }

    /// Copy the picture into `frame` if it is another one.
    pub fn new_picture(&mut self, frame: &mut Vec<u8>) -> bool {
        let lcd = self.machine.lcd.lock().unwrap();
        if lcd.received == self.received {
            return false;
        }
        self.received = lcd.received;
        if *frame == lcd.frame {
            return false;
        }
        frame.clone_from(&lcd.frame);
        self.started |= is_picture(frame);
        true
    }

    /// Has the firmware switched the display on?
    pub fn lit(&self) -> bool {
        self.machine.lcd.lock().unwrap().on
    }

    pub fn state(&mut self) -> State {
        self.started |= self.machine.guest_time() > self.machine.board().started_after;
        match (self.started, self.machine.lcd.lock().unwrap().on) {
            (false, _) => State::Starting,
            (true, true) => State::Running,
            (true, false) => State::Sleeping,
        }
    }
}

/// While it starts, the firmware shows a logo for a moment and then white for 4 s. The first
/// screen after that, the question about the SIM card or the time, is mostly grey.
fn is_picture(frame: &[u8]) -> bool {
    frame.iter().filter(|&&b| b != 0 && b != 0xFF).count() > frame.len() / 4
}
