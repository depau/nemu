//! How a call to the phone ends, with the firmware of all phones of the family. Without the images the tests pass
//! and do nothing.

use nemu_family_dct3::{Board, Dct3Machine, Network};
use nemu_gsm::{cause, CallEvent};

/// Instructions in 1 ms.
const MS: u64 = 4815;

/// With the settings of a new phone, and these keys to answer, end and reject a call.
fn a_call_is_missed_only_if_nobody_answers(board: Board, image: &str, [answer, end, reject]: [&str; 3]) {
    let path = format!("{}/../../firmware/{image}", env!("CARGO_MANIFEST_DIR"));
    let Ok(mut flash) = std::fs::read(&path) else { return eprintln!("skipped: no {path}") };
    flash.truncate(board.firmware_size());
    let mut phone = Dct3Machine::new(board, &flash);
    phone.insert_fake_sim(None);
    phone.start_network(Network::default());
    phone.with_cell(|cell| cell.take_calls());
    phone.run(25_000 * MS).unwrap();
    let standby = phone.lcd().to_string();

    let tap = |phone: &mut Dct3Machine, key: &str| {
        for (down, ms) in [(true, 150), (false, 4000)] {
            assert!(phone.set_key(key, down), "{key}");
            phone.run(ms * MS).unwrap();
        }
    };
    let comes = |phone: &mut Dct3Machine| {
        phone.with_cell(|cell| cell.call("6368"));
        phone.run(6000 * MS).unwrap();
    };
    let hangs_up = |phone: &mut Dct3Machine| {
        phone.with_cell(|cell| cell.hang_up(cause::NORMAL));
        phone.run(6000 * MS).unwrap();
    };
    let events = |phone: &mut Dct3Machine| phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();

    comes(&mut phone);
    tap(&mut phone, answer);
    assert_eq!(events(&mut phone), [CallEvent::Rings, CallEvent::Answers]);
    hangs_up(&mut phone);
    assert_eq!(phone.lcd().to_string(), standby, "answered, and the other side ends it");

    comes(&mut phone);
    tap(&mut phone, answer);
    tap(&mut phone, end);
    assert_eq!(events(&mut phone), [CallEvent::Rings, CallEvent::Answers, CallEvent::Ends(cause::NORMAL)]);
    assert_eq!(phone.lcd().to_string(), standby, "answered, and the phone ends it");

    comes(&mut phone);
    tap(&mut phone, reject);
    assert_eq!(events(&mut phone), [CallEvent::Rings, CallEvent::Ends(cause::BUSY)]);
    assert_eq!(phone.lcd().to_string(), standby, "rejected");

    comes(&mut phone);
    hangs_up(&mut phone);
    assert_eq!(events(&mut phone), [CallEvent::Rings]);
    assert_ne!(phone.lcd().to_string(), standby, "\"1 missed call\"");
    assert_eq!(phone.reboots(), 0);
}

#[test]
fn nokia_3310() {
    for image in ["noki3310/3310 nr1 v5.79.fls", "3310 v6.39 Converted MCU+PPM B.fls"] {
        a_call_is_missed_only_if_nobody_answers(Board::nhm5(), &format!("nhm5/files/{image}"), ["menu", "menu", "clear"]);
    }
}

#[test]
fn nokia_3330() {
    a_call_is_missed_only_if_nobody_answers(Board::nhm6(), "nhm6/files/3330.fls", ["menu", "menu", "clear"]);
}

#[test]
fn nokia_3410() {
    for image in ["3410_5-06c.fls", "3410_5-46.fls"] {
        a_call_is_missed_only_if_nobody_answers(Board::nhm2(), &format!("nhm2/files/{image}"), ["call", "end", "end"]);
    }
}

#[test]
fn nokia_8210() {
    a_call_is_missed_only_if_nobody_answers(Board::nsm3(), "nsm3/files/8210_5.31ppm_c.fls", ["call", "end", "end"]);
}
