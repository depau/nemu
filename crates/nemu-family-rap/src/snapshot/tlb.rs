//! The two checks the whole-TLB-discard rule rests on, against stock firmware:
//! no firmware TLB lockdown in use, and no cached translation a fresh walk disagrees with.

use super::*;
use super::tests::booted;

/// The c10 value the firmware left, and the number of valid cached translations that a
/// fresh page-table walk contradicts. c10 starts at 0 on real hardware; a firmware
/// writing a nonzero lockdown base without the emulator modelling it cannot lock
/// entries into the TLB, so discarding the TLB stays lossless.
#[test]
fn the_firmware_neither_uses_lockdown_nor_differs_from_fresh_walks() {
    let Some(mut machine) = booted() else { return };
    let points = [
        ("idle", 0),
        ("menu opened by keys", 20_000_000),
        ("running snake", 200_000_000),
    ];
    for (name, more) in points {
        if more > 0 {
            machine.set_key("up", true);
            machine.run(10_000_000).unwrap();
            machine.set_key("up", false);
            machine.run(more).unwrap();
        }
        let c10 = machine.cpu.cp15(10, 0, 0).unwrap();
        let checked = machine.cpu.check_snapshot_translations().map_err(|(va, cached, walked)| {
            panic!("at {name}: va 0x{va:08X} cached pa 0x{cached:08X} walks to {walked:?}")
        }).unwrap();
        assert_eq!(c10, 0, "at {name}: firmware wrote a lockdown value into c10");
        assert!(checked > 0, "at {name}: no cached translations, the check saw nothing");
    }
}
