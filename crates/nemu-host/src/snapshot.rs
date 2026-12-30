//! In-memory host checkpoints. A new I/O instance is a new execution: its predecessors'
//! receivers are dropped, and the message centre keeps its non-rewindable delivery state.

use std::sync::Weak;

use super::*;

/// The 3310 as it runs, owned by this open phone. Cloning the handle does not copy its memory.
/// No files or cross-version compatibility are provided yet.
#[derive(Clone)]
pub struct Snapshot(Arc<Checkpoint>);

struct Checkpoint {
    owner: Weak<Shared>,
    model: Arc<Model>,
    sim: bool,
    network: bool,
    machine: crate::machine::Dct3Snapshot,
    input: Input,
    mixer: Mixer,
    percent: u32,
}

/// Guest-relative input. Host input arriving after the restore order belongs to the new run.
#[derive(Clone, Default)]
pub(super) struct Input {
    pub keys: VecDeque<(Key, bool)>,
    pub held: Vec<Key>,
    pub pressed: Vec<(Key, u64)>,
}

fn configuration(settings: &Settings) -> (bool, bool) {
    (settings.fake_sim, settings.fake_sim && settings.fake_network)
}

impl Snapshot {
    pub(super) fn input(&self) -> Input { self.0.input.clone() }
    pub(super) fn percent(&self) -> u32 { self.0.percent }

    pub(super) fn mixer(&self) -> Mixer {
        let mut mixer = self.0.mixer.clone();
        mixer.disconnect();
        mixer
    }
}

impl Runner {
    pub(super) fn snapshot(&self, phone: &Machine, input: &Input, percent: u32) -> Result<Snapshot, String> {
        let machine = phone.snapshot()?;
        let booted = self.shared.booted.lock().unwrap();
        let (settings, model) = booted.as_ref().ok_or("The phone is not running.")?;
        let (sim, network) = configuration(settings);
        Ok(Snapshot(Arc::new(Checkpoint {
            owner: Arc::downgrade(&self.shared),
            model: model.clone(),
            sim,
            network,
            machine,
            input: input.clone(),
            mixer: self.shared.mixer.lock().unwrap().clone(),
            percent,
        })))
    }

    pub(super) fn prepare_restore(&self, phone: &Machine, snapshot: &Snapshot) -> Result<Machine, String> {
        if phone.machine.rap().is_some() {
            return Err("Snapshots are not supported for this phone.".into());
        }
        let saved = &snapshot.0;
        if !Weak::ptr_eq(&saved.owner, &Arc::downgrade(&self.shared)) {
            return Err("This snapshot belongs to another open phone.".into());
        }
        let latest = self.shared.owner.settings()?;
        let model = self.shared.owner.model()?;
        let booted = self.shared.booted.lock().unwrap();
        let (running, hardware) = booted.as_ref().ok_or("The phone is not running.")?;
        if saved.model.board != hardware.board || saved.model.board != model.board {
            return Err("The phone's hardware settings changed since this snapshot.".into());
        }
        let expected = (saved.sim, saved.network);
        if configuration(running) != expected || configuration(&latest) != expected {
            return Err("The SIM or network settings changed since this snapshot.".into());
        }
        drop(booted);
        let mut candidate = phone.restored(&saved.machine)?;
        // These are current host-owned values, not the snapshot's old directory or wall time.
        candidate.machine.update_names(&self.shared.owner.names());
        if let Some(number) = self.shared.owner.number() {
            candidate.machine.set_number(&number);
        }
        let chosen = Shown::now(&self.shared.chosen.lock().unwrap());
        chosen.tell(&mut candidate.machine);
        Ok(candidate)
    }

    pub(super) fn new_range(&self, radio: &Option<Radio>) -> Option<(Range, Instant)> {
        let (place, name) = self.shared.owner.range().filter(|_| radio.is_none())?;
        let (local, _) = self.shared.owner.directory(&[]);
        Some((Range::new(place, name, self.model.borrow().name.clone(), self.shared.owner.phone_id(), local), Instant::now()))
    }

    pub(super) fn disconnect(
        &self, phone: &mut Machine, cable: &mut Option<Plugged>, range: &mut Option<(Range, Instant)>,
        radio: &mut Option<Radio>, mail: &mut Option<Mail>,
    ) {
        self.cable(phone, cable, End::Nothing);
        self.carries.set(false);
        self.take_serial(phone, false);
        if let Some((old, _)) = range {
            old.leave_texts();
        }
        *range = None; // Drop the old participant and its receive queues before making another.
        *radio = None;
        if let Some(mail) = mail {
            mail.disconnect(self.shared.owner.number().as_deref());
        }
        *range = self.new_range(radio);
        self.shared.heard.lock().unwrap().clear();
        self.shared.files.lock().unwrap().clear();
        self.shared.update(|s| {
            (s.waiting, s.range_problem, s.adapter) = (None, None, None);
            (s.in_range, s.bluetooth) = (Arc::new([]), false);
        });
    }

    pub(super) fn restored_picture(&self, phone: &mut Machine) {
        let mut frame = self.shared.frame.lock().unwrap();
        phone.new_picture(&mut frame.pixels);
        frame.serial += 1;
        let serial = frame.serial;
        drop(frame);
        let mixer = self.shared.mixer.lock().unwrap();
        let (sounds, music) = mixer.heard();
        let vibra = if mixer.quiet { 0 } else { mixer.vibra };
        drop(mixer);
        self.shared.update(|s| {
            (s.pictures, s.composer) = (serial, phone.composer());
            (s.lit, s.light) = (phone.lit(), phone.light());
            (s.vibra, s.vibrating, s.sounds, s.music) = (vibra, vibra > 0, sounds, music);
        });
        self.shared.changed();
    }
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
