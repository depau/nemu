//! The settings of a new phone. Nokia's firmware keeps them in the flash, in place of an EEPROM.
//! If the area is erased the firmware formats it, but then says "contact service", because the
//! factory's part is missing. This is that part, with values of our own; where erased memory stays,
//! the firmware makes its defaults from it.
//!
//! The flash has a journal: a header, one record with all of the EEPROM, then later changes
//! \[M, bitplane's nse5_pmm_journal.py\]. The meaning of the values was found with firmware 5.79,
//! by trying and in its program \[M\]; 5.13, 6.07, 6.39 and RetroHack 1.00 take them, too.
//!
//! A new phone shows in all menus what it shows after "Restore factory settings", which are Nokia's
//! own defaults \[H\]. The reset leaves out some: the games are as in a phone that nobody had played
//! on \[M\]; the language follows the SIM card, and the contrast is what the firmware makes of erased
//! memory \[I\]. The picture messages that Nokia put in are missing.

use std::ops::Range;

/// As the firmware writes it, with version 3.
const HEADER: [u8; 0x20] = [
    0xF0, 0xF0, 0xFF, 0xF8, 0x00, 0x01, b'E', b'E', b'P', b'R', b'O', b'M', 0x00, 0x00, 0x00, 0x01, //
    0xFF, 0xFF, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// How General, Silent, Discreet, Loud and two of the user's own sound, as "Restore factory settings"
/// of 5.79 writes it \[H\]: volume (6 to 10), alert (1 = ringing, 2 = one beep, 4 = none), tune (0x3A is
/// Nokia's), tones of the keys (0 to 2, 0xFF = off), of warnings and games (4, 0xFF = off), vibration,
/// alert for messages (0 to 4), and five of unknown meaning.
const PROFILES: [[u8; 12]; 6] = [
    [9, 1, 0x3A, 1, 4, 1, 1, 0x19, 0, 0, 0x0E, 0],
    [6, 4, 0x3A, 0xFF, 0xFF, 0, 0, 0x19, 1, 0, 0x0F, 0],
    [6, 2, 0x3A, 0, 0xFF, 1, 3, 0x19, 1, 0, 0x10, 0],
    [10, 1, 0x3A, 2, 4, 1, 2, 0x19, 1, 0, 0x11, 0],
    [8, 1, 0x7C, 1, 4, 1, 1, 0x19, 1, 0, 0x12, 0],
    [8, 1, 0x3A, 1, 4, 1, 1, 0x19, 0, 0, 0x0E, 0],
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
    // What the user has not filled yet is 0, as in two used phones and in empty settings for service
    // shops: names, lists, picture messages, levels and scores of the games, text and picture at the
    // start. Erased memory there is a level beyond 9 of Snake, or a length that goes past the RAM.
    eeprom[0x79C..0x4358].fill(0);
    eeprom[0xC50..0xCB0].fill(0xFF);
    // With 0 here the keys are locked.
    eeprom[0x34E0] = 0xFF;
    // Games: lights off, sounds and shakes on, as in a real phone that nobody had played on.
    (eeprom[0x1661], eeprom[0x1662]) = (1, 1);
    // The rest is what "Restore factory settings" writes, but for pieces of its memory that end up there.
    for at in [0x67E, 0x67F, 0x685, 0x693, 0x699, 0x69B] {
        eeprom[at] = 0;
    }
    eeprom[0x69A] = 30;
    for set in 0..6 {
        eeprom[0x704 + 16 * set] = 0;
        eeprom[0x70E + 16 * set] = 0;
        eeprom[0x711 + 16 * set..][..4].copy_from_slice(&[u8::from(set == 2), 0, 0, 0]);
    }
    (0..7).for_each(|tone| eeprom[0xCDF + 0x130 * tone] = 11);
    eeprom[0x4358..0x436C].fill(0);
    // The service command that was sent last: none.
    eeprom[0x758] = 0;
    // The start is animation 1, the hands. 2 is for Orange, 3 for Itineris; 0 is none.
    eeprom[0x687] = 1;
    eeprom[0x3B4C..][..72].copy_from_slice(PROFILES.as_flattened());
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
