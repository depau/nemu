//! The settings of a new phone. Nokia's firmware keeps them in the flash, in place of an EEPROM.
//! If the area is erased the firmware formats it, but then says "contact service", because the
//! factory's part is missing. This is that part, with values of our own; where erased memory stays,
//! the firmware makes its defaults from it.
//!
//! The flash has a journal: a header, one record with all of the EEPROM, then later changes
//! \[M, bitplane's nse5_pmm_journal.py\]. The meaning of the values was found with firmware 5.79,
//! by trying and in its program \[M\]; 5.13, 6.07, 6.39 and RetroHack 1.00 take them, too. 6.39
//! keeps the profiles and more 0x4C0 bytes further on, Mod 8.1 a few bytes before; see [`place`].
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

/// The operator's logo that a phone shows in Nemu's network instead of its number, 72 x 14 dots.
const LOGO: [&[u8; 35]; 10] = [
    b"##...##............................",
    b"###..##............................",
    b"###..##............................",
    b"####.##...####...#####.###...##..##",
    b"##.#.##..##..##..##.###.###..##..##",
    b"##.####..##..##..##..##..##..##..##",
    b"##..###..######..##..##..##..##..##",
    b"##..###..##......##..##..##..##..##",
    b"##...##..##..##..##..##..##..##.###",
    b"##...##...####...##..##..##...###.#",
];

/// As the firmware saves it when it comes in a message: the network 001 01, 5 bytes of unknown meaning, and
/// the picture, 9 bytes for a line \[H, 5.79\].
pub(crate) fn logo() -> [u8; 0x88] {
    let mut saved = [0; 0x88];
    saved[..3].copy_from_slice(&[0x00, 0xF1, 0x10]);
    for (y, line) in LOGO.iter().enumerate() {
        for x in (0..line.len()).filter(|&x| line[x] == b'#') {
            let dot = (y + 2) * 72 + x + 18;
            saved[8 + dot / 8] |= 0x80 >> (dot % 8);
        }
    }
    saved
}

/// Where in the EEPROM the firmware keeps something. It has a directory of 18 things: number, place,
/// size and 0, each 16 bits \[H, all images but 5.13\]. `usual` is the place in 5.79.
fn place(firmware: &[u8], number: u16, size: u16, usual: usize) -> usize {
    let [number, next, size] = [number, number + 1, size].map(u16::to_be_bytes);
    let entry = firmware.chunks_exact(2).enumerate().filter(|&(_, half)| half == number).map(|(i, _)| &firmware[2 * i..]);
    let found = entry.filter_map(|entry| entry.first_chunk::<10>()).find(|e| e[4..6] == size && e[6..8] == [0, 0] && e[8..] == next);
    found.map_or(usual, |e| u16::from_be_bytes([e[2], e[3]]).into())
}

/// Two values that the firmware needs to charge, neither 0 nor erased.
const CHARGING: usize = 0x264;

/// Do these settings, all of the flash after the firmware, know how to charge? Phones that Nemu made
/// before 2026-12-28 do not, and say "Not charging" 4 s after "Charging".
pub(crate) fn can_charge(settings: &[u8]) -> bool {
    // the firmware begins a new journal elsewhere when one is full
    let journals = (0..settings.len()).step_by(0x100).filter(|&at| settings[at..].get(6..12) == Some(&HEADER[6..12]));
    let mut values = journals.filter_map(|at| settings.get(at + HEADER.len() + 6 + CHARGING..)?.first_chunk::<4>());
    values.any(|v| ![[0; 2], [0xFF; 2]].iter().any(|none| v[..2] == *none || v[2..] == *none))
}

/// Write the date into what [`new_phone`] made, as the user does in "Date setting": the start of
/// the day on which the power chip counted 0 days, in seconds before the year 2050. After it are the
/// alarm (none), what the firmware expects in the power chip's registers 0xD and 0xF (its upper
/// half), and 0xAA \[H, 5.79 and 6.39\]. `local` is in seconds since 1970; `journal` is the flash from
/// there on, in little-endian words.
pub(crate) fn set_date(journal: &mut [u8], local: u64) {
    const YEAR_2050: u32 = 2_524_608_000;
    let date = ((local / 86_400 * 86_400) as u32).wrapping_sub(YEAR_2050);
    let mut sum = 0u8;
    let rest = [0x7F, 0xFF, 0xFF, 0xFF, 0xFF, 0x05, 0xAA];
    for (at, new) in (0x498..).zip(date.to_be_bytes().into_iter().chain(rest)) {
        let old = std::mem::replace(&mut journal[(HEADER.len() + 6 + at) ^ 3], new);
        sum = sum.wrapping_add(new).wrapping_sub(old);
    }
    let check = &mut journal[(HEADER.len() + 1) ^ 3];
    *check = check.wrapping_add(sum);
}

/// Start of the journal for an EEPROM of this size, which must have room for the values.
pub(crate) fn new_phone(size: usize, firmware: &[u8]) -> Vec<u8> {
    let profiles = place(firmware, 0x74E, 12, 0x3B4C).min(size - 72);
    let games = place(firmware, 0x751, 16, 0x1660).min(size - 16);
    let mut eeprom = vec![0xFF; size];
    // Net Monitor, a display for technicians, is off.
    eeprom[0x57C] = 0;
    // The factory's calibration for charging, as in four real phones \[M\]. For the values before it the
    // firmware has defaults, but without these it takes every charger for a wrong one \[H, 5.79: 0x22A054\].
    for (at, value) in [(CHARGING, 634u16), (CHARGING + 2, 649), (CHARGING + 4, 30)] {
        eeprom[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }
    // How much current each activity takes, from which the phone reckons what the battery has left.
    // The firmware has a table for service shops, and three real phones have the same \[H, 5.79:
    // 0x32E2A0\]. With erased memory here a phone believes after 31 s that it takes 45 A, and has all
    // bars after charging for a moment.
    const STARTS: [[u8; 5]; 2] = [[100, 75, 100, 100, 100], [100, 94, 86, 82, 78]];
    if let Some(table) = firmware.windows(0x52).step_by(4).find(|table| table.starts_with(&STARTS[0]) && table[8..].starts_with(&STARTS[1])) {
        eeprom[0x354..0x35B].copy_from_slice(&table[..7]);
        eeprom[0x35B..0x383].copy_from_slice(&table[8..0x30]);
        eeprom[0x384..0x3A6].copy_from_slice(&table[0x30..]);
        eeprom[0x3A6] = 100;
    }
    // The volume of calls, 0 to 9, that of accessories, and more that three real phones have alike
    // \[M\]. With erased memory here the keys cannot turn it down.
    eeprom[0x48C..0x495].copy_from_slice(&[9, 5, 5, 5, 0, 0, 0, 0, 1]);
    // Wrong security codes so far. The code itself is 12345 if there is none.
    eeprom[0x670] = 0;
    // The phone is not locked: 17 and the sum of the IMEI as text, which is this without one.
    let not_locked: u16 = 17 + b"??????????????4".iter().map(|&c| u16::from(c)).sum::<u16>();
    eeprom[0x672..0x674].copy_from_slice(&not_locked.to_be_bytes());
    // What the user has not filled yet is 0, as in two used phones and in empty settings for service
    // shops: names, lists, picture messages, levels and scores of the games, text and picture at the
    // start. Erased memory there is a level beyond 9 of Snake, or a length that goes past the RAM.
    eeprom[0x79C..size.min(profiles + 0x820)].fill(0);
    eeprom[0xC50..0xCB0].fill(0xFF);
    // With 0 here the keys are locked.
    eeprom[profiles - 0x66C] = 0xFF;
    let place_of_logo = place(firmware, 0x745, 0x88, 0xA10).min(size - 0x88);
    eeprom[place_of_logo..][..0x88].copy_from_slice(&logo());
    // Games: lights off, sounds and shakes on, as in a real phone that nobody had played on.
    (eeprom[games + 1], eeprom[games + 2]) = (1, 1);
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
    // The service command that was sent last: none.
    eeprom[0x758] = 0;
    // The start is animation 1, the hands. 2 is for Orange, 3 for Itineris; 0 is none.
    eeprom[0x687] = 1;
    eeprom[profiles..][..72].copy_from_slice(PROFILES.as_flattened());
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
