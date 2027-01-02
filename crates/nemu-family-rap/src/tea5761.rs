//! The FM radio TEA5761, device 3 of CBUS.
//!
//! The registers are those of the chip's data on I2C (Linux's tea5761.c; facts only) \[H\], with the numbers that the data
//! sheet of the TEA5766 gives for its other bus. The driver of the 5300's 07.20 uses them so (0xF09855A4, 0xF09855F4) \[M\]:
//!
//! | Register | Meaning |
//! |---|---|
//! | 0, 1 | maker and chip; 07.20 takes 0x5760 and 0x5761 and switches anything else off (0xF0985464) |
//! | 2 | bit 9 = tuned, or a search has ended, bit 8 = at the end of the band, both until it is read; the low byte is the mask of an interrupt, which 07.20 does not need |
//! | 3 | bit 15 = search upwards, bit 14 = search, the rest = [`divider`] |
//! | 4 | bit 14 = on, bit 13 = the Japanese band, bit 7 = mute, bit 4 = [`divider`] is above the station |
//! | 5 | the divider after a search |
//! | 6 | bits 9 to 15 = the counter for the middle frequency, 0x37 is right (0xF098533E); bits 4 to 7 = how strong the station is; bit 3 = locked; bit 2 = stereo |
//!
//! The TEA5760 of the 6300 is the same on I2C, without numbers: 16 bytes to read, registers 2 to 7, 0 and 1, and 7 to
//! write, the mask, 3, 4 and 7 (Linux's tea5761.c, and 07.30 in a run) \[H\].
//!
//! The phone tunes in steps of 100 kHz, so a station can be 50 kHz beside it. Stations and sound are as with the other radio, see [`crate::tuner`].

use std::collections::BTreeMap;

use crate::{tuner::{Station, BAND, JAPAN, SEARCH, STEP, TUNE}, Hz};

pub(crate) const DEVICE: u32 = 3;
const CHIP: u32 = 1;
const FLAGS: u32 = 2;
const SET: u32 = 3;
const CONTROL: u32 = 4;
const TUNED: u32 = 5;
const QUALITY: u32 = 6;
/// Not registers of the chip: the divider and the flags at [`Tea5761::due`], there until then.
const NEXT: u32 = 0x20;
const NEXT_FLAGS: u32 = 0x21;

const DONE: u16 = 1 << 9;
const LIMIT: u16 = 1 << 8;
const UP: u16 = 1 << 15;
const SEARCHES: u16 = 1 << 14;
const ON: u16 = 1 << 14;
const JAPANESE: u16 = 1 << 13;
const MUTE: u16 = 1 << 7;
const ABOVE: u16 = 1 << 4;
const MASK: u16 = 0x3FFF;
/// The middle frequency.
const MIDDLE: i32 = 225;

type Registers = BTreeMap<(u32, u32), u16>;

/// The registers are with those of the other chips of the bus.
#[derive(Clone, Default)]
pub(crate) struct Tea5761 {
    pub(crate) stations: Vec<Station>,
    /// When it is tuned. At once in a phone that was saved before that.
    due: u64,
}

fn get(regs: &Registers, register: u32) -> u16 {
    regs.get(&(DEVICE, register)).copied().unwrap_or(0)
}

/// The oscillator in steps of 8.192 kHz; it is [`MIDDLE`] above the station, or below it (0xF09851C2) \[M\].
fn divider(khz: u32, above: bool) -> u16 {
    ((khz as i32 + if above { MIDDLE } else { -MIDDLE }) * 1000 / 8192) as u16 & MASK
}

/// The frequency of a divider, in kHz. Stations are on multiples of 50.
fn khz(divider: u16, above: bool) -> u32 {
    let khz = i32::from(divider & MASK) * 8192 / 1000 - if above { MIDDLE } else { -MIDDLE };
    (khz.max(0) as u32 + STEP / 2) / STEP * STEP
}

impl Tea5761 {
    pub(crate) fn install(regs: &mut Registers, chip: u16) {
        regs.extend([((DEVICE, 0), 0x102B), ((DEVICE, CHIP), chip)]);
    }

    pub(crate) fn is_in(regs: &Registers) -> bool {
        regs.contains_key(&(DEVICE, CHIP))
    }

    fn khz(regs: &Registers) -> u32 {
        khz(get(regs, TUNED), get(regs, CONTROL) & ABOVE != 0)
    }

    fn station(&self, regs: &Registers) -> Option<u32> {
        let khz = Self::khz(regs);
        self.stations.iter().map(|s| s.khz).filter(|s| s.abs_diff(khz) <= STEP).min_by_key(|s| s.abs_diff(khz))
    }

    fn tuned(regs: &Registers) -> bool {
        get(regs, CONTROL) & ON != 0 && !regs.contains_key(&(DEVICE, NEXT))
    }

    /// See [`crate::RapMachine::radio`].
    pub(crate) fn plays(&self, regs: &Registers) -> Option<(u32, bool)> {
        (get(regs, CONTROL) & ON != 0).then(|| (self.station(regs).unwrap_or_else(|| Self::khz(regs)), Self::tuned(regs) && get(regs, CONTROL) & MUTE == 0))
    }

    pub(crate) fn read(&self, regs: &mut Registers, register: u32) -> u16 {
        match register {
            FLAGS => {
                let value = get(regs, FLAGS);
                regs.insert((DEVICE, FLAGS), value & 0xFF);
                value
            }
            QUALITY if Self::tuned(regs) => {
                if self.station(regs).is_some() { 0x37 << 9 | 0xCC } else { 0x18 }
            }
            QUALITY => 0,
            _ => get(regs, register),
        }
    }

    pub(crate) fn write(&mut self, regs: &mut Registers, register: u32, value: u16, now: u64, hz: Hz) {
        match register {
            FLAGS => _ = regs.insert((DEVICE, FLAGS), get(regs, FLAGS) & 0xFF00 | value & 0xFF),
            SET => {
                regs.insert((DEVICE, SET), value);
                self.begin(regs, value, now, hz);
            }
            CONTROL | 7 => _ = regs.insert((DEVICE, register), value),
            _ => {}
        }
    }

    fn begin(&mut self, regs: &mut Registers, set: u16, now: u64, hz: Hz) {
        let control = get(regs, CONTROL);
        let above = control & ABOVE != 0;
        let (mut next, mut flags, mut time) = (set & MASK, DONE, TUNE);
        if set & SEARCHES != 0 {
            let (from, up) = (khz(set, above), set & UP != 0);
            let [low, high] = if control & JAPANESE != 0 { JAPAN } else { BAND };
            let ahead = self.stations.iter().map(|s| s.khz).filter(|s| (low..=high).contains(s));
            let found = if up { ahead.filter(|&s| s >= from + STEP).min() } else { ahead.filter(|&s| s + STEP <= from).max() };
            let end = found.unwrap_or(if up { high } else { low });
            next = divider(end, above);
            flags |= if found.is_none() { LIMIT } else { 0 };
            time += SEARCH * u64::from(end.abs_diff(from) / STEP);
        }
        self.due = now + hz.millis(time);
        regs.insert((DEVICE, FLAGS), get(regs, FLAGS) & 0xFF);
        regs.extend([((DEVICE, NEXT), next), ((DEVICE, NEXT_FLAGS), flags)]);
    }

    pub(crate) fn poll(&mut self, regs: &mut Registers, now: u64) {
        if now < self.due {
            return;
        }
        if let (Some(next), Some(flags)) = (regs.remove(&(DEVICE, NEXT)), regs.remove(&(DEVICE, NEXT_FLAGS))) {
            regs.insert((DEVICE, TUNED), next);
            *regs.entry((DEVICE, FLAGS)).or_default() |= flags;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: Hz = Hz(235_000_000);

    /// As 07.20 does it: tune to the lowest frequency, then search upwards from each station.
    #[test]
    fn a_search_finds_every_station_and_ends() {
        for control in [ON, ON | ABOVE] {
            let above = control & ABOVE != 0;
            let (mut regs, mut radio, mut now) = (Registers::new(), Tea5761::default(), 0);
            Tea5761::install(&mut regs, 0x5761);
            radio.stations = [89_300, 101_250, 60_000].map(|khz| Station { khz, name: String::new() }).into();
            assert_eq!((radio.read(&mut regs, 1), radio.plays(&regs)), (0x5761, None));
            radio.write(&mut regs, CONTROL, control, now, HZ);
            let mut from = divider(87_500, above);
            for (search, khz, flags) in [(0, 87_500, DONE), (UP | SEARCHES, 89_300, DONE), (UP | SEARCHES, 101_250, DONE), (UP | SEARCHES, 108_000, DONE | LIMIT)] {
                radio.write(&mut regs, SET, search | from, now, HZ);
                radio.poll(&mut regs, now);
                assert_eq!((radio.read(&mut regs, FLAGS), radio.read(&mut regs, QUALITY)), (0, 0));
                now += HZ.seconds(3);
                radio.poll(&mut regs, now);
                assert_eq!((radio.read(&mut regs, FLAGS), radio.read(&mut regs, FLAGS)), (flags, 0));
                assert_eq!(radio.plays(&regs), Some((khz, true)));
                from = radio.read(&mut regs, TUNED);
            }
            radio.write(&mut regs, CONTROL, control | MUTE, now, HZ);
            assert_eq!(radio.plays(&regs), Some((108_000, false)));
        }
    }
}
