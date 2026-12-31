use super::*;
use nemu_cpu_arm926::Reg;
use nemu_firmware::load_fpsx;
use std::hash::{DefaultHasher, Hash, Hasher};

const OTHER_FILES: [&str; 2] = ["ppm_mh", "image_mh_blac"];

/// Boot to the idle screen the way `nemu-boot-rm561` does. None without the firmware, which is not in the repository.
pub(crate) fn booted() -> Option<RapMachine> {
    let firmware = |name: &str| {
        let file = std::fs::read(format!(
            "{}/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.{name}",
            env!("CARGO_MANIFEST_DIR")
        ));
        file.inspect_err(|_| eprintln!("skipped: retail firmware not present")).ok().map(|f| load_fpsx(&f).unwrap())
    };
    let mut board = Board::rm561();
    // The boot needs a DRM key in group 24; this is nemu's own, like the example.
    board.synthetic_drm_key = true;
    let files = OTHER_FILES.into_iter().chain(["mcusw"]).map(firmware).collect::<Option<Vec<_>>>()?;
    let nor = nor_from_fpsx(&board, &files).unwrap();
    let mut machine = RapMachine::new(&board, nor).unwrap();
    // Boot until well into the idle state.
    machine.run(3_000_000_000).unwrap();
    // A key press; a phone sitting still never changes, which a restorer must not rely on.
    machine.set_key("up", true);
    machine.run(10_000_000).unwrap();
    machine.set_key("up", false);
    machine.run(10_000_000).unwrap();
    Some(machine)
}

/// One number for registers, RAM, the screen and the flash, before and after.
fn state_hash(m: &RapMachine) -> u64 {
    let mut h = DefaultHasher::new();
    for reg in (66..=78).map(Reg).chain([RegisterARM::CPSR, RegisterARM::SPSR]) {
        m.cpu.reg_read(reg).unwrap().hash(&mut h);
    }
    let bus = m.bus.borrow();
    for window in &bus.windows {
        if let Backing::Ram(bytes) = &window.backing {
            bytes.hash(&mut h);
        }
    }
    bus.nor.array().hash(&mut h);
    let lcd = m.lcd.lock().unwrap();
    lcd.frame.hash(&mut h);
    lcd.on.hash(&mut h);
    h.finish()
}

#[test]
fn a_snapshot_of_a_booted_phone_restores_the_same_state() {
    let Some(mut machine) = booted() else { return };
    let before = state_hash(&machine);
    let snapshot = machine.snapshot();
    machine.run(30_000_000).unwrap();
    assert_ne!(state_hash(&machine), before);
    machine.restore(&snapshot).unwrap();
    assert_eq!(state_hash(&machine), before);
    machine.run(30_000_000).unwrap();
    assert_ne!(state_hash(&machine), before);
}

#[test]
fn the_ram_section_round_trips_the_sparse_windows() {
    let Some(mut machine) = booted() else { return };
    let mut snapshot = machine.snapshot();
    let ram = snapshot.take_ram();
    assert!(!ram.is_empty(), "a booted phone has RAM windows with pages");
    let back = Snapshot::decode_ram(&Snapshot::encode_ram(&ram)).unwrap();
    assert_eq!(back.len(), ram.len());
    for (window, rebuilt) in ram.iter().zip(&back) {
        assert_eq!((window.base, window.length, &window.pages), (rebuilt.base, rebuilt.length, &rebuilt.pages));
    }
    snapshot.give_ram(back);
    machine.run(30_000_000).unwrap();
    machine.restore(&snapshot).unwrap();
    machine.run(10_000_000).unwrap();
    // A section cut short, and a page outside its window, are damage.
    let section = Snapshot::encode_ram(&ram);
    for damage in [&section[..4], &section[..0]] {
        assert!(Snapshot::decode_ram(damage).is_err());
    }
    let mut trailing = section.clone();
    trailing.extend_from_slice(&8u64.to_le_bytes());
    assert!(Snapshot::decode_ram(&trailing).is_err());
}

#[test]
fn restore_returns_the_snapshot_undone_again() {
    let Some(mut machine) = booted() else { return };
    let snapshot = machine.snapshot();
    machine.run(30_000_000).unwrap();
    let there = state_hash(&machine);
    let undo = machine.restore(&snapshot).unwrap();
    assert_ne!(state_hash(&machine), there);
    machine.restore(&undo).unwrap();
    assert_eq!(state_hash(&machine), there);
    machine.run(10_000_000).unwrap();
}
