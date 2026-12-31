//! The NOR base: shared while a snapshot exists, released when the last one goes, and no
//! copy of the image for a phone whose snapshots are all gone.

use super::tests::booted;
use super::*;

#[test]
fn the_base_lives_while_a_snapshot_holds_it_and_not_after() {
    let Some(machine) = booted() else { return };
    // The machine itself does not hold its own flash alive for a snapshot.
    let held = machine.snapshot_base.borrow().clone();
    assert!(held.upgrade().is_none(), "no snapshot, no base");

    let first = machine.snapshot();
    let base = machine.snapshot_base.borrow().upgrade().expect("the snapshot made a base");
    // The image is shared with the phone, and the base is shared with the flash part.
    assert!(Arc::ptr_eq(&base.image, machine.bus.borrow().nor.array()));

    let second = machine.snapshot();
    drop(first);
    assert!(machine.snapshot_base.borrow().upgrade().is_some(), "one snapshot still holds it");
    drop(base);
    drop(second);
    assert!(machine.snapshot_base.borrow().upgrade().is_none(),
        "the last snapshot released the base");
    // Only the phone's own array is left.
    assert_eq!(Arc::strong_count(machine.bus.borrow().nor.array()), 1);
}

#[test]
fn a_phone_without_snapshots_never_copies_the_flash() {
    let Some(machine) = booted() else { return };
    let array = machine.bus.borrow().nor.array().clone();
    // A snapshot comes and goes entirely.
    {
        let snapshot = machine.snapshot();
        drop(snapshot);
    }
    assert!(machine.snapshot_base.borrow().upgrade().is_none());
    // The phone's array is shared only with this test, so the write path keeps it in
    // place instead of copying the whole image once per write.
    assert!(Arc::ptr_eq(&array, machine.bus.borrow().nor.array()));
    assert_eq!(Arc::strong_count(&array), 2, "the phone's own flash alone");
}
