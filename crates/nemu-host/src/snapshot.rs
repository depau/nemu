//! In-memory host checkpoints. A new I/O instance is a new execution: its predecessors'
//! receivers are dropped, and the message centre keeps its non-rewindable delivery state.

use std::sync::Weak;

use super::*;

#[path = "snapshot_files.rs"]
mod files;
pub use files::{RestoreOutcome, SnapshotError, SnapshotInfo};

/// The running 3310. Cloning this in-memory handle does not copy its memory.
#[derive(Clone)]
pub struct Snapshot(Arc<Checkpoint>);

struct Checkpoint {
    owner: Weak<Shared>,
    data: Data,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Data {
    sim: bool,
    network: bool,
    #[serde(with = "machine_part")]
    machine: crate::machine::Dct3Snapshot,
    #[serde(with = "input_part")]
    input: Input,
    #[serde(with = "sound_part")]
    mixer: Mixer,
    percent: u32,
    device: Shown,
}

nemu_core::snapshot_part!(machine_part, crate::machine::Dct3Snapshot, "MachinePart", 1);
nemu_core::snapshot_part!(input_part, Input, "InputPart", 1);
nemu_core::snapshot_part!(sound_part, Mixer, "SoundPart", 1);

/// Guest-relative input. Host input arriving after the restore order belongs to the new run.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Input {
    pub keys: VecDeque<(Key, bool)>,
    pub held: Vec<Key>,
    pub pressed: Vec<(Key, u64)>,
}

fn configuration(settings: &Settings) -> (bool, bool) {
    (settings.fake_sim, settings.fake_network)
}

impl Snapshot {
    pub(super) fn input(&self) -> Input { self.0.data.input.clone() }
    pub(super) fn percent(&self) -> u32 { self.0.data.percent }

    pub(super) fn mixer(&self) -> Mixer {
        let mut mixer = self.0.data.mixer.clone();
        mixer.disconnect();
        mixer
    }
}

pub(super) enum Source {
    Memory(Snapshot),
    File { id: String, keep_automatic: bool },
}

pub(super) struct Prepared {
    pub snapshot: Snapshot,
    pub candidate: Machine,
    pub undo: Snapshot,
    pub outcome: RestoreOutcome,
}

impl Phone {
    /// Capture the running phone to a durable, independently versioned file.
    pub fn save_snapshot(&self) -> Result<SnapshotInfo, SnapshotError> {
        let (done, result) = mpsc::channel();
        self.order(Order::SaveSnapshot(done));
        result.recv().unwrap_or(Err(SnapshotError::NotRunning))
    }

    /// List this phone's files, including unavailable captures. Works while the phone is off.
    pub fn snapshots(&self) -> Result<Vec<SnapshotInfo>, SnapshotError> {
        let storage = self.storage.lock().unwrap();
        let storage = storage.as_ref().ok_or(SnapshotError::NotRunning)?;
        let model = self.shared.owner.model().map_err(SnapshotError::Restore)?;
        files::list(storage, &self.shared, &model)
    }

    /// Go back by id. Keep the existing automatic capture for repeated quick restores, or
    /// replace it with the current phone. Undo is the ordinary file marked `automatic`.
    pub fn restore_snapshot_file(&self, id: &str, keep_automatic: bool) -> Result<RestoreOutcome, SnapshotError> {
        let (done, result) = mpsc::channel();
        self.order(Order::Restore(Source::File { id: id.into(), keep_automatic }, done));
        result.recv().unwrap_or(Err(SnapshotError::NotRunning)).map(|(_, outcome)| outcome)
    }

    pub fn delete_snapshot(&self, id: &str) -> Result<(), SnapshotError> {
        let storage = self.storage.lock().unwrap();
        files::delete(storage.as_ref().ok_or(SnapshotError::NotRunning)?, id)
    }
}

impl Runner {
    pub(super) fn save_snapshot_file(&self, phone: &Machine, input: &Input, percent: u32) -> Result<SnapshotInfo, SnapshotError> {
        let snapshot = self.snapshot(phone, input, percent).map_err(SnapshotError::Restore)?;
        files::save(&self.storage, phone, &snapshot, &self.shared.frame.lock().unwrap(), false)
    }

    pub(super) fn prepare_source(&self, phone: &Machine, input: &Input, percent: u32, source: Source) -> Result<Prepared, SnapshotError> {
        if phone.machine.rap().is_some() { return Err(SnapshotError::NotSupported); }
        let model = self.shared.owner.model().map_err(SnapshotError::Restore)?;
        let (snapshot, outcome, keep) = match source {
            Source::Memory(snapshot) => (snapshot, RestoreOutcome::Resumed, false),
            Source::File { id, keep_automatic } => {
                let loaded = files::load(&self.storage, &id, &self.shared, &model)?;
                (loaded.snapshot, loaded.outcome, keep_automatic)
            }
        };
        let candidate = self.prepare_restore(phone, &snapshot).map_err(SnapshotError::Restore)?;
        let undo = self.snapshot(phone, input, percent).map_err(SnapshotError::Restore)?;
        if !keep || !files::keep_automatic(&self.storage, &self.shared, &model)? {
            files::save(&self.storage, phone, &undo, &self.shared.frame.lock().unwrap(), true)?;
        }
        Ok(Prepared { snapshot, candidate, undo, outcome })
    }

    pub(super) fn snapshot(&self, phone: &Machine, input: &Input, percent: u32) -> Result<Snapshot, String> {
        let machine = phone.snapshot()?;
        let booted = self.shared.booted.lock().unwrap();
        let (settings, _) = booted.as_ref().ok_or("The phone is not running.")?;
        let (sim, network) = configuration(settings);
        Ok(Snapshot(Arc::new(Checkpoint {
            owner: Arc::downgrade(&self.shared),
            data: Data {
                sim,
                network,
                machine,
                input: input.clone(),
                mixer: self.shared.mixer.lock().unwrap().clone(),
                percent,
                device: Shown::now(&self.shared.chosen.lock().unwrap()),
            },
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
        let board = Board::Dct3(saved.data.machine.core.board().clone());
        if board != hardware.board || board != model.board {
            return Err("The phone's hardware settings changed since this snapshot.".into());
        }
        let expected = (saved.data.sim, saved.data.network);
        if configuration(running) != expected || configuration(&latest) != expected {
            return Err("The SIM or network settings changed since this snapshot.".into());
        }
        drop(booted);
        let mut candidate = phone.restored(&saved.data.machine)?;
        // These are current host-owned values, not the snapshot's old directory or wall time.
        candidate.machine.update_names(&self.shared.owner.names());
        if let Some(number) = self.shared.owner.number() {
            candidate.machine.set_number(&number);
        }
        let chosen = Shown::now(&self.shared.chosen.lock().unwrap());
        if chosen != saved.data.device {
            chosen.tell(&mut candidate.machine);
        }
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
