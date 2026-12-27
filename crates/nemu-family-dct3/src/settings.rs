//! The settings of a new phone. Nokia's firmware keeps them in the flash, in place of an EEPROM.
//! If the area is erased the firmware formats it, but then says "contact service", because the
//! factory's part is missing. This is that part, with values of our own; everything else stays
//! erased, and the firmware makes its defaults from it.
//!
//! The flash has a journal: a header, one record with all of the EEPROM, then later changes
//! \[M, bitplane's nse5_pmm_journal.py\]. The meaning of the values was found with firmware 5.79,
//! by trying and in its program \[M\]; 5.13, 6.07, 6.39 and RetroHack 1.00 take them, too.

use std::ops::Range;

/// As the firmware writes it, with version 3.
const HEADER: [u8; 0x20] = [
    0xF0, 0xF0, 0xFF, 0xF8, 0x00, 0x01, b'E', b'E', b'P', b'R', b'O', b'M', 0x00, 0x00, 0x00, 0x01, //
    0xFF, 0xFF, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// General, Silent, Discreet, Loud and two of the user's own: volume, alert, tune, keys, warnings,
/// vibration, message, and two that two used phones have like this \[M\].
const PROFILES: [[u8; 9]; 6] = [
    [9, 1, 0x3A, 1, 4, 0, 1, 0x19, 0],
    [6, 4, 0x3A, 0xFF, 0xFF, 0, 0, 0x19, 0],
    [6, 2, 0x3A, 0, 0xFF, 1, 3, 0x19, 0],
    [10, 1, 0x3A, 2, 4, 1, 2, 0x19, 0],
    [8, 1, 0x3A, 1, 4, 0, 1, 0x19, 0],
    [8, 1, 0x3A, 1, 4, 0, 1, 0x19, 0],
];

/// Start of the journal for an EEPROM of this size, which must have room for the values.
pub(crate) fn new_phone(size: usize) -> Vec<u8> {
    let mut eeprom = vec![0xFF; size];
    // Net Monitor, a display for technicians, is off.
    eeprom[0x57C] = 0;
    // Wrong security codes so far. The code itself is 12345 if there is none.
    eeprom[0x670] = 0;
    // The phone is not locked: 17 and the sum of the IMEI as text, which is this without one.
    let not_locked: u16 = 17 + b"??????????????4".iter().map(|&c| u16::from(c)).sum::<u16>();
    eeprom[0x672..0x674].copy_from_slice(&not_locked.to_be_bytes());
    // The user has given no name to the profiles from "Silent" on, 10 letters of UCS-2 each.
    (0..5).for_each(|profile| eeprom[0x1534 + 0x14 * profile..][..2].fill(0));
    // There are no picture messages: no number, no text, a width of 0. Otherwise it reads a length
    // from erased memory and goes on behind the end of the RAM.
    (0..8).for_each(|picture| eeprom[0x1670 + 0x190 * picture..][..8].fill(0));
    (0..6).for_each(|picture| eeprom[0x22F0 + 0x100 * picture..][..8].fill(0));
    // The service command that was sent last: none.
    eeprom[0x758] = 0;
    // At the start, no text of the user or the operator and no picture of one's own, but animation
    // 1: the hands. 2 is for Orange, 3 for Itineris; 0 is none.
    (eeprom[0x7A0], eeprom[0x7C5], eeprom[0x687]) = (0, 0, 1);
    eeprom[0x7EA..][..504].fill(0);
    // How each profile sounds. The volume is 6 to 10, the alert 1 = ringing, 2 = one beep, 4 = none; the
    // tones of the keys 0 to 2 for the levels, of warnings and games 4, both 0xFF for off; vibration
    // 0 or 1; the alert for messages 0 to 4. Tune 0x3A is Nokia's, 0x19 "Ring ring".
    for (i, sound) in PROFILES.into_iter().enumerate() {
        eeprom[0x3B4C + 12 * i..][..9].copy_from_slice(&sound);
    }
    // Two sums without which it says "contact service": identity, and tuning but for a word.
    let sum = |eeprom: &[u8], range: Range<usize>| eeprom[range].iter().fold(0u16, |sum, &b| sum.wrapping_add(b.into()));
    let identity = sum(&eeprom, 0..0x11C);
    eeprom[0x11C..0x120].copy_from_slice(&u32::from(identity).to_be_bytes());
    let tuning = sum(&eeprom, 0x120..0x154).wrapping_add(sum(&eeprom, 0x156..0x256));
    eeprom[0x256..0x258].copy_from_slice(&tuning.to_be_bytes());

    let check = sum(&eeprom, 0..size) as u8;
    let record = [&[0, check][..], &(size as u16).to_be_bytes(), &[0, 0]].concat();
    [&HEADER[..], &record, &eeprom].concat()
}
