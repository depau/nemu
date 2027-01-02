//! [`Phone::shut_down`]: the phone's own firmware switches it off.

use super::snapshot::tests::{columns, initial, open, open_new, rm561_firmware};
use super::*;
use crate::storage::testing::Temp;

fn until(phone: &Phone, what: &str, is: impl Fn(&Status) -> bool) {
    let (most, mut seen) = (Instant::now() + Duration::from_secs(300), 0);
    while !phone.with_status(&is) {
        assert!(Instant::now() < most, "{what}: {:?}", phone.status());
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
}

/// Restart it from its first screen, and turn it off while it is paused.
fn goes_off_by_itself(code: &str, firmware: PathBuf) {
    if !firmware.exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new(&format!("host-shut-down-{code}"));
    let (phone, _) = open_new(code, firmware, &temp.0);
    until(&phone, "it starts", |s| s.state.awake());
    phone.shut_down(true);
    until(&phone, "it says so", |s| s.shuts_down == Some(true));
    until(&phone, "it starts again", |s| s.state == State::Starting);
    until(&phone, "it has started again", |s| s.state.awake());
    assert!(phone.with_status(|s| s.shuts_down.is_none() && s.saved_at != 0 && s.notice.is_none() && s.crash.is_none()));
    phone.pause(true);
    until(&phone, "it is paused", |s| s.state == State::Paused);
    phone.shut_down(false);
    until(&phone, "it goes off", |s| s.state == State::Off);
    assert!(phone.with_status(|s| s.shuts_down.is_none() && !s.off_by_itself));
}

#[test]
fn a_2700_goes_off_by_itself() {
    goes_off_by_itself("RM-561", rm561_firmware());
}

#[test]
fn a_3310_goes_off_by_itself() {
    goes_off_by_itself("NHM-5", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/nhm5/6.39-B"));
}

/// Its firmware is an endless loop. The last wish counts, and force works meanwhile.
#[test]
fn a_phone_that_does_not_react_can_be_forced() {
    let temp = Temp::new("host-shut-down-stuck");
    initial(&temp.0);
    let (phone, _) = open(&temp.0);
    phone.shut_down(false);
    until(&phone, "it goes on", |s| s.state.awake() && s.shuts_down == Some(false));
    phone.shut_down(true);
    until(&phone, "it is to restart", |s| s.shuts_down == Some(true));
    phone.turn_off();
    until(&phone, "it is off", |s| s.state == State::Off && s.shuts_down.is_none());
}

/// A snapshot from the middle of it goes on as a phone that nobody wants to switch off.
#[test]
fn a_snapshot_does_not_hold_the_power_key() {
    let temp = Temp::new("host-shut-down-snapshot");
    initial(&temp.0);
    let (phone, _) = open(&temp.0);
    // At first the key is down, because it switched the phone on.
    let held = columns(&phone);
    let waits_for = |what: &str, is: &dyn Fn(u8) -> bool| {
        let most = Instant::now() + Duration::from_secs(60);
        while !is(columns(&phone)) { assert!(Instant::now() < most, "{what}"); }
    };
    phone.pause(false);
    waits_for("it is let go", &|now| now != held);
    phone.shut_down(false);
    waits_for("the key goes down", &|now| now == held);
    let snapshot = phone.take_snapshot().unwrap();
    phone.restore_snapshot(&snapshot).unwrap();
    assert!(phone.with_status(|s| s.shuts_down.is_none()));
    waits_for("the key goes up", &|now| now != held);
    thread::sleep(Duration::from_secs(2));
    assert_ne!(columns(&phone), held);
}

/// Whatever its user switches meanwhile, it goes off, without a banner, and starts with what was switched last.
fn goes_off_while_its_user_switches(code: &str, firmware: PathBuf) {
    if !firmware.exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new(&format!("host-shut-down-switches-{code}"));
    let (phone, owner) = open_new(code, firmware, &temp.0);
    until(&phone, "it starts", |s| s.state.awake());
    let model = crate::model::known(code).unwrap();
    let switch = |on: bool, sim: bool| {
        let wanted = owner.switch(|s| (s.fake_network, s.internet, s.fake_sim) = (on, on, sim));
        phone.compare(&wanted, Some(&model));
    };
    switch(true, true);
    phone.shut_down(true);
    until(&phone, "it says so", |s| s.shuts_down == Some(true));
    for i in 0.. {
        if phone.with_status(|s| s.shuts_down.is_none()) { break; }
        assert!(i < 3000, "it goes off: {:?}", phone.status());
        switch(i % 2 == 1, i % 4 < 2);
        phone.send_settings();
        assert!(phone.with_status(|s| !s.needs_restart || s.shuts_down.is_none()), "no banner");
        thread::sleep(Duration::from_millis(100));
    }
    switch(true, true);
    until(&phone, "it has started again", |s| s.state.awake());
    assert!(phone.with_status(|s| !s.off_by_itself && s.notice.is_none() && s.crash.is_none()));
    let (has, online) = super::snapshot::tests::inspect(&phone, |p| (p.machine.has_network(), p.internet().is_on()));
    assert!(online, "what was switched last");
    // if it started just when the card was out, that waits for the next start
    assert_ne!(has, phone.with_status(|s| s.needs_restart));
}

#[test]
fn a_2700_goes_off_while_its_user_switches() {
    goes_off_while_its_user_switches("RM-561", rm561_firmware());
}

#[test]
fn a_3410_goes_off_while_its_user_switches() {
    goes_off_while_its_user_switches("NHM-2", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/nhm2/files"));
}
