use super::*;
use nemu_cpu_arm926::Reg;
use nemu_firmware::load_fpsx;
use std::hash::{DefaultHasher, Hash, Hasher};

const OTHER_FILES: [&str; 2] = ["ppm_mh", "image_mh_blac"];

/// Boot to the idle screen the way `nemu-boot-rm561` does, in a form usable from tests.
pub(crate) fn booted() -> RapMachine {
    let firmware = |name: &str| {
        std::fs::read(format!(
            "{}/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.{name}",
            env!("CARGO_MANIFEST_DIR")
        )).unwrap()
    };
    let mut board = Board::rm561();
    // The boot needs a DRM key in group 24; this is nemu's own, like the example.
    board.synthetic_drm_key = true;
    let files = OTHER_FILES.iter().map(|n| load_fpsx(&firmware(n)).unwrap())
        .chain([load_fpsx(&firmware("mcusw")).unwrap()])
        .collect::<Vec<_>>();
    let nor = nor_from_fpsx(&board, &files).unwrap();
    let mut machine = RapMachine::new(&board, nor).unwrap();
    // Boot until well into the idle state.
    machine.run(3_000_000_000).unwrap();
    // A key press; a phone sitting still never changes, which a restorer must not rely on.
    machine.set_key("up", true);
    machine.run(10_000_000).unwrap();
    machine.set_key("up", false);
    machine.run(10_000_000).unwrap();
    machine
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
    let mut machine = booted();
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
fn restore_returns_the_snapshot_undone_again() {
    let mut machine = booted();
    let snapshot = machine.snapshot();
    machine.run(30_000_000).unwrap();
    let there = state_hash(&machine);
    let undo = machine.restore(&snapshot).unwrap();
    assert_ne!(state_hash(&machine), there);
    machine.restore(&undo).unwrap();
    assert_eq!(state_hash(&machine), there);
    machine.run(10_000_000).unwrap();
}
