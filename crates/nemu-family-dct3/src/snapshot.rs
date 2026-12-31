//! In-memory checkpoints for a standalone DCT3 machine.
//!
//! This layer owns no disk files, audio device or live host connections. A host must finish
//! its old saver, close connections and reject old replies, durably replace flash/SIM/clock,
//! then install the checkpoint and reset its save baseline before allowing execution again.
//! Calling `restore` alone does not roll back an application's files. Persistent phones use
//! nemu-host's transactional restore and versioned snapshot files.

use nemu_cpu_arm926::Arm7Snapshot;

use crate::{Board, Dct3Machine, Hardware};

/// The whole guest, not runtime wiring or compiled code. Owned data derives `Clone`, so new
/// data fields join the snapshot automatically. Shared sound samples are immutable.
///
/// Keep runtime handles out of `Hardware` and its children. The machine and CPU have
/// exhaustive capture patterns to make new runtime fields a compile-time decision.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    #[serde(with = "cpu_part")]
    cpu: Arm7Snapshot,
    #[serde(with = "hardware_part")]
    hardware: Hardware,
    /// The profile that shaped the saved hardware: its id and memory sizes. Corrections and
    /// new profile fields apply to restored phones, so only the identity of the model and
    /// the sizes of its memories are saved, never the rest of the profile.
    #[serde(with = "model_part")]
    model: Identity,
}

nemu_core::snapshot_part!(cpu_part, Arm7Snapshot, "CpuPart", 1);
nemu_core::snapshot_part!(hardware_part, Hardware, "HardwarePart", 1);
nemu_core::snapshot_part!(model_part, Identity, "ModelPart", 1);

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    pub id: String,
    pub flash_size: u32,
    pub ram_size: u32,
}

impl Snapshot {
    /// The identity of the model, as saved: the profile's id and the sizes of its memories.
    pub fn identity(&self) -> &Identity { &self.model }

    /// The stable storage part holds flash in guest byte order. It is not duplicated in the
    /// device part. In-memory snapshots already own it and do not need this step.
    pub fn attach_flash(&mut self, flash: &[u8], board: &Board) -> Result<(), &'static str> {
        if flash.len() != board.flash as usize || self.hardware.ram.len() != board.ram as usize
            || self.hardware.dsp.memory.len() != 0x1000 || self.hardware.pace.percent == 0
            || self.hardware.mad2.lcd.dimensions() != board.display()
        {
            return Err("The snapshot has damaged memory.");
        }
        self.hardware.flash.array = flash.to_vec();
        for word in self.hardware.flash.array.as_chunks_mut::<4>().0 {
            word.reverse();
        }
        Ok(())
    }

    /// Take the RAM for the host to write as its own binary section. The description keeps
    /// the size as the identity, not in the state, so a missing section is caught by
    /// [`Self::attach_ram`] rather than by running with empty memory.
    pub fn take_ram(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.hardware.ram)
    }

    /// Return the RAM that a file's binary section holds, before the snapshot can run.
    pub fn attach_ram(&mut self, ram: Vec<u8>, board: &Board) -> Result<(), &'static str> {
        if ram.len() != board.ram as usize { return Err("The snapshot has damaged memory."); }
        self.hardware.ram = ram;
        Ok(())
    }
}

// Also keep the saved graph suitable for background encoding. Accidentally adding the
// runtime's Rc/RefCell wiring or a host pointer to saved data must fail compilation.
const _: fn() = || {
    fn plain<T: Send + Sync>() {}
    plain::<Snapshot>();
};

impl Dct3Machine {
    /// Pause between `run` calls and capture all guest state. No work is added to execution
    /// when snapshots are not used. External sessions in this copy never resume on restore.
    pub fn snapshot(&self) -> Snapshot {
        let Self { cpu, hardware, board, can_charge: _ } = self;
        Snapshot {
            cpu: cpu.snapshot(),
            hardware: hardware.borrow().clone(),
            model: Identity { id: board.model.clone(),
                flash_size: board.flash, ram_size: board.ram },
        }
    }

    /// Go back between `run` calls and return the previous state for undo. The snapshot stays
    /// reusable. Serial is unplugged, radio connections end and firmware sees lost reception.
    ///
    /// # Persistence
    ///
    /// Memory only: this does **not** roll back disk files or stop host workers. Do not expose
    /// it on a persistent phone until the host can join its old saver, durably commit restored
    /// flash/SIM/clock, close real links, reject old replies and reset its save baseline.
    /// Persistent phones use `nemu_host::Phone::restore_snapshot`, not this method directly.
    ///
    /// # Errors
    ///
    /// Returns `Err` with the previous state neither changed nor captured when the snapshot is
    /// of another model, or its model's flash or RAM has another size: such state is not
    /// rewound through a profile it was not shaped by. Any correction or new field of the
    /// current profile applies, as at a normal start.
    #[must_use = "keep the returned snapshot to undo the restore"]
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<Snapshot, Snapshot> {
        let undo = self.snapshot();
        // The restored phone runs with the current profile, not the one at capture. Only the
        // identity of the model and the sizes of its memories ever refuse an old snapshot.
        let identity = snapshot.identity();
        if identity.id != self.board.model
            || identity.flash_size != self.board.flash || identity.ram_size != self.board.ram
        {
            return Err(undo);
        }
        // Finish allocations before replacing any live state. Invalidate cached host pointers
        // while the original memory is still alive. Existing hooks share this one owner.
        let mut next = snapshot.hardware.clone();
        next.mad2.configure(&self.board);
        next.dsp.configure(&self.board);
        next.dsp.disconnect(next.now);
        self.cpu.restore(&snapshot.cpu);
        let array = next.flash.array.clone();
        *self.hardware.borrow_mut() = next;
        self.can_charge = crate::can_charge(&self.board, &array);
        Ok(undo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FLASH, RAM};

    fn phone() -> Dct3Machine {
        let mut image = vec![0xFF; 0x40];
        // add r0, r0, #1; str r0, [r1]; b back to add
        image.extend([0xE280_0001_u32, 0xE581_0000, 0xEAFF_FFFC].into_iter().flat_map(u32::to_be_bytes));
        let mut phone = Dct3Machine::new(Board::nhm5(), &image);
        phone.cpu.reg_write(nemu_cpu_arm926::RegisterARM::R1, RAM.into()).unwrap();
        phone.insert_fake_sim(None);
        phone
    }

    #[test]
    fn storage_and_pending_flash_command_go_back_and_restore_can_be_undone() {
        let mut phone = phone();
        let at = FLASH + 0x1F_0000;
        // Pause after the program command, before its data. Also hold an unfinished SIM APDU.
        phone.cpu.bus_mut().write16(at, 0x40).unwrap();
        {
            let mut h = phone.hardware.borrow_mut();
            let card = h.mad2.simi.card.as_mut().unwrap();
            for byte in [0xA0, 0xA4, 0, 0, 2, 0x7F] {
                card.byte(byte);
            }
        }
        let (flash, sim, clock) = (phone.flash(), phone.sim(), phone.clock());
        let saved = phone.snapshot();
        phone.cpu.bus_mut().write16(at, 0x1234).unwrap();
        phone.update_names(&[(String::from("Friend"), String::from("12345"))]);
        phone.advance_clock(60);
        assert_ne!(phone.flash(), flash);
        assert_ne!(phone.sim(), sim);
        assert_ne!(phone.clock(), clock);
        let changed = phone.snapshot();
        let undo = phone.restore(&saved).unwrap();
        assert_eq!(undo, changed);
        assert_eq!(phone.snapshot(), saved);
        assert_eq!((phone.flash(), phone.sim(), phone.clock()), (flash, sim, clock));
        // The restored command is still waiting for its data, not another command.
        phone.cpu.bus_mut().write16(at, 0x1234).unwrap();
        let mut h = phone.hardware.borrow_mut();
        assert_eq!(&h.flash.array[(at - FLASH) as usize..][..2], &[0x34, 0x12]);
        assert_eq!(h.mad2.simi.card.as_mut().unwrap().byte(0x20), [0x9F, 22]);
        drop(h);
        drop(phone.restore(&undo).unwrap());
        assert_eq!(phone.snapshot(), changed);
    }

    #[test]
    fn restored_memory_invalidates_decoded_code_and_host_pointers() {
        let mut phone = phone();
        phone.run(2000).unwrap();
        let saved = phone.snapshot();
        phone.run(2000).unwrap();
        let continued = phone.snapshot();
        // This address was fetched before capture. Decode different code there after capture.
        phone.cpu.bus_mut().write32(0, 0xEAFF_FFFE).unwrap();
        phone.cpu.set_pc(0).unwrap();
        phone.run(1000).unwrap();
        drop(phone.restore(&saved).unwrap());
        phone.run(2000).unwrap();
        assert_eq!(phone.snapshot(), continued);
    }

    #[test]
    fn a_new_machine_rebuilds_wiring_without_sharing_mutable_state() {
        let mut original = phone();
        original.run(2000).unwrap();
        let saved = original.snapshot();
        let mut rebuilt = Dct3Machine::new(Board::nhm5(), &[]);
        drop(rebuilt.restore(&saved).unwrap());
        original.run(2000).unwrap();
        // Mutating the original must not mutate the snapshot or the rebuilt phone.
        assert!(rebuilt.snapshot() == saved);
        rebuilt.run(2000).unwrap();
        assert!(rebuilt.snapshot() == original.snapshot());
    }

    #[test]
    fn pending_timers_keys_sim_and_sound_replay_at_changed_cpu_speed() {
        let mut phone = phone();
        phone.run(1000).unwrap();
        phone.set_cpu_speed(173);
        phone.set_key("5", true);
        phone.set_outputs(true);
        {
            let mut h = phone.hardware.borrow_mut();
            let now = h.now;
            // A timer deadline, an ATR still on the SIM wire, an LCD cursor in bank 3,
            // a single buzzer frequency and vibration with events still waiting for the host.
            for (register, value) in [(0x0F, 3), (0x12, 0), (0x13, 10), (0x39, 0x81),
                (0x6E, 0x20), (0x6E, 0x0C), (0x6E, 0x43), (0x6E, 0x95), (0x2E, 0x55),
                (0x1C, 0x32), (0x1D, 0xC8), (0x1E, 0x80), (0x1B, 0x20), (0x15, 0x30)] {
                h.mad2.write(register, value, now);
            }
        }
        let saved = phone.snapshot();
        let advance = |phone: &mut Dct3Machine| {
            phone.set_key("5", false);
            phone.run(20_000).unwrap();
            let mut h = phone.hardware.borrow_mut();
            let now = h.now;
            h.mad2.write(0x2E, 0xAA, now);
            h.mad2.write(0x15, 0, now);
            assert_eq!(h.mad2.simi.read(0x3C), 1, "an ATR byte arrives at its saved deadline");
        };
        advance(&mut phone);
        let first = phone.snapshot();
        let sound = phone.take_outputs();
        assert!(sound.iter().any(|event| matches!(event.output, nemu_core::Output::Wave { .. })));
        assert!(sound.iter().any(|event| matches!(event.output, nemu_core::Output::Vibra { level: 0x7FFF })));
        drop(phone.restore(&saved).unwrap());
        advance(&mut phone);
        assert!(phone.snapshot() == first, "pending device state differs on replay");
        assert_eq!(phone.take_outputs(), sound);
    }

    #[test]
    fn undefined_instruction_limit_goes_back_with_the_cpu() {
        let mut phone = phone();
        let saved = phone.snapshot();
        phone.hardware.borrow_mut().undefined = crate::MAX_UNDEFINED;
        drop(phone.restore(&saved).unwrap());
        // An undefined instruction enters the guest handler, not a stale closure's limit.
        phone.cpu.bus_mut().write32(RAM, 0xE7FF_FFFF).unwrap();
        phone.cpu.step(RAM.into()).unwrap();
        assert_eq!(phone.hardware.borrow().undefined, 1);
    }

    #[test]
    fn target_profile_changes_apply_to_old_snapshots_and_other_models_refuse() {
        let mut current = phone();
        current.advance_clock(60);
        let saved = current.snapshot();
        // A later correction of the profile, or a new field of it, must not lock the phone out.
        let mut corrected = Board::nhm5();
        corrected.keys[2] = String::from("Green");
        corrected.colours = [[[9; 3]; 2]; 2];
        std::mem::swap(&mut current.board, &mut corrected);
        drop(current.restore(&saved).unwrap());
        std::mem::swap(&mut current.board, &mut corrected);
        let mut other = phone();
        other.board = Board { model: String::from("NHM-4"), ..Board::nhm5() };
        assert!(other.restore(&saved).is_err(), "another model's state is not rewound");
        let mut smaller_ram = phone();
        smaller_ram.board.ram = 32 * 1024;
        assert!(smaller_ram.restore(&saved).is_err(), "another RAM size is not rewound");
        let mut smaller_flash = phone();
        smaller_flash.board.flash = 1 << 20;
        assert!(smaller_flash.restore(&saved).is_err(), "another flash size is not rewound");
    }
}
