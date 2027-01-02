//! The FM radio, the second half of the Bluetooth chip, a target of the I2C bus.
//!
//! The registers are those that Linux's driver for the same chip uses (radio-bcm2048.c; facts only) \[H\]:
//!
//! | Register | Meaning |
//! |---|---|
//! | 0x00 | bit 0 = on, bit 1 = RDS on |
//! | 0x01 | bit 0 = the Japanese band |
//! | 0x02 | bit 1 = empty the store for RDS |
//! | 0x05 | bits 0 and 1 = mute |
//! | 0x07 | search: bit 7 = upwards, the rest = how strong a station has to be |
//! | 0x09 | begin: 1 = tune, 2 = search, 0 = stop |
//! | 0x0A, 0x0B | frequency in kHz above 64 MHz, low byte first; after a search that of the station |
//! | 0x0F | how strong it is in dB, with a sign |
//! | 0x10, 0x11 | which bits of the next two raise the interrupt |
//! | 0x12 | bit 0 = done, bit 1 = but found nothing, both until it is read; bits 5 and 6 = stereo |
//! | 0x13 | bit 1 = so many bytes of RDS wait as register 0x14 says, until it is read |
//! | 0x29 | its own address on the bus |
//! | 0x80 | RDS: 3 bytes a block, first its place in the group, 0x7C when there are no more |
//!
//! Stations are what the host says, see [`crate::RapMachine::set_stations`]. The sound never passes the CPU, so the
//! host plays it, see [`crate::RapMachine::radio`].

use std::collections::VecDeque;

use crate::Hz;

/// The answer of a search, with the same bytes as a `Result`: the schema of the whole phone
/// gives that name to another part.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
enum Found {
    Ok(u32),
    Err(u32),
}

/// A station that can be received.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Station {
    pub khz: u32,
    /// For the display of the phone: 8 letters of ASCII, more are left out.
    pub name: String,
}

/// What a chip with nothing else set reads in register 0x29 \[M\]: 07.15 and 07.80 take any other value for
/// another chip and switch the radio off (0xF0140A8C in 07.80). 09.95 and later read it and go on.
const ADDRESS: u8 = 0x22;
const BASE: u32 = 64_000;
/// The bands, in kHz.
pub(crate) const BAND: [u32; 2] = [87_500, 108_000];
pub(crate) const JAPAN: [u32; 2] = [76_000, 90_000];
/// Stations are so far apart at least.
pub(crate) const STEP: u32 = 50;
/// The time for tuning, and for each step of a search, in milliseconds. Not measured.
pub(crate) const TUNE: u64 = 20;
pub(crate) const SEARCH: u64 = 5;
/// A group of 4 blocks takes 104 bits at 1187.5 Hz: 87.6 ms.
const GROUP: u64 = 87_579;
/// The store for RDS, in blocks.
const STORE: usize = 64;

const DONE: u8 = 1;
/// Never without [`DONE`] \[M\]: 07.80 and older take it alone for a search that still runs, and wait for ever (0xF013ECD4 in
/// 07.80).
const FAILED: u8 = 2;
const STEREO: u8 = 0x60;
const WAITS: u8 = 2;

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Found>().unwrap();
    tracer.trace_simple_type::<Station>().unwrap();
    tracer.trace_simple_type::<Tuner>().unwrap();
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Tuner {
    hz: Hz,
    #[serde(with = "nemu_core::serde_array")]
    regs: [u8; 256],
    pointer: u8,
    pub(crate) stations: Vec<Station>,
    /// When what register 9 has begun is done, and the frequency then, if there is one.
    due: Option<(u64, Found)>,
    now: u64,
    rds: VecDeque<[u8; 3]>,
    /// The part of the block that is read next.
    part: usize,
    group_at: u64,
    /// Which letters of the name come next.
    letters: u8,
}

impl Tuner {
    pub(crate) fn new(hz: Hz) -> Self {
        Tuner { hz, regs: [0; 256], pointer: 0, stations: Vec::new(), due: None, now: 0, rds: VecDeque::new(), part: 0, group_at: 0, letters: 0 }
    }

    fn khz(&self) -> u32 {
        BASE + u32::from(u16::from_le_bytes([self.regs[0x0A], self.regs[0x0B]]))
    }

    fn station(&self) -> Option<(usize, &Station)> {
        self.stations.iter().enumerate().find(|(_, s)| s.khz.abs_diff(self.khz()) < STEP)
    }

    /// The frequency in kHz while the radio is on, and whether it is to be heard.
    pub(crate) fn plays(&self) -> Option<(u32, bool)> {
        (self.regs[0] & 1 != 0).then(|| (self.khz(), self.due.is_none() && self.regs[5] & 3 == 0))
    }

    /// Does it pull its pin low?
    pub(crate) fn interrupts(&self) -> bool {
        self.regs[0x10] & self.regs[0x12] != 0 || self.regs[0x11] & self.regs[0x13] != 0
    }

    pub(crate) fn read(&mut self) -> u8 {
        let register = usize::from(self.pointer);
        if register == 0x80 {
            let value = self.rds.front().map_or([0x7C, 0xFF, 0xFF][self.part], |block| block[self.part]);
            self.part = (self.part + 1) % 3;
            if self.part == 0 {
                self.rds.pop_front();
            }
            return value;
        }
        self.pointer = self.pointer.wrapping_add(1);
        let received = self.due.is_none() && self.station().is_some();
        match register {
            0x0F => if received { -45i8 as u8 } else { -105i8 as u8 },
            0x12 => std::mem::take(&mut self.regs[register]) | if received { STEREO } else { 0 },
            0x13 => std::mem::take(&mut self.regs[register]),
            0x29 => ADDRESS,
            _ => self.regs[register],
        }
    }

    pub(crate) fn select(&mut self, register: u8) {
        (self.pointer, self.part) = (register, 0);
    }

    pub(crate) fn write(&mut self, value: u8) {
        let register = usize::from(self.pointer);
        self.pointer = self.pointer.wrapping_add(1);
        match register {
            0x0E..=0x0F | 0x12..=0x13 | 0x28..=0x29 | 0x80 => return,
            0x02 if value & 2 != 0 => self.rds.clear(),
            0x09 => self.begin(value),
            _ => {}
        }
        self.regs[register] = value;
    }

    fn begin(&mut self, mode: u8) {
        let khz = self.khz();
        self.due = match mode & 3 {
            1 => Some((TUNE, Found::Ok(khz))),
            2 => {
                let [low, high] = if self.regs[1] & 1 != 0 { JAPAN } else { BAND };
                let up = self.regs[7] & 0x80 != 0;
                let ahead = self.stations.iter().map(|s| s.khz).filter(|s| (low..=high).contains(s));
                let next = if up { ahead.filter(|&s| s >= khz + STEP).min() } else { ahead.filter(|&s| s + STEP <= khz).max() };
                let end = next.unwrap_or(if up { high } else { low });
                Some((TUNE + SEARCH * u64::from(end.abs_diff(khz) / STEP), next.map_or(Found::Err(end), Found::Ok)))
            }
            _ => None,
        }.map(|(time, found)| (self.now + self.hz.millis(time), found));
        self.rds.clear();
    }

    pub(crate) fn poll(&mut self, now: u64) {
        self.now = now;
        if let Some((_, found)) = self.due.take_if(|due| due.0 <= now) {
            let (Found::Ok(khz) | Found::Err(khz)) = found;
            [self.regs[0x0A], self.regs[0x0B]] = (khz.saturating_sub(BASE) as u16).to_le_bytes();
            self.regs[0x09] = 0;
            self.regs[0x12] |= if matches!(found, Found::Ok(_)) { DONE } else { DONE | FAILED };
            (self.group_at, self.letters) = (now, 0);
        }
        if self.regs[0] & 3 != 3 || self.due.is_some() || now < self.group_at {
            return;
        }
        self.group_at = now + self.hz.micros(GROUP);
        if let Some((number, station)) = self.station() {
            // group 0A: who it is, and two letters of its name
            let letter = |i: u8| station.name.bytes().filter(|b| (0x20..0x7F).contains(b)).nth(i.into()).unwrap_or(b' ');
            let at = self.letters;
            let blocks = [[0x00, 0xFF, number as u8], [0x10, 0x00, 0x08 | at], [0x20, 0xE0, 0xCD], [0x30, letter(2 * at), letter(2 * at + 1)]];
            self.letters = (at + 1) % 4;
            self.rds.extend(blocks);
            self.rds.drain(..self.rds.len().saturating_sub(STORE));
            if 3 * self.rds.len() >= usize::from(self.regs[0x14]) {
                self.regs[0x13] |= WAITS;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 235_000;

    fn write(t: &mut Tuner, register: u8, values: &[u8]) {
        t.select(register);
        values.iter().for_each(|v| t.write(*v));
    }

    fn read(t: &mut Tuner, register: u8) -> u8 {
        t.select(register);
        t.read()
    }

    /// As 09.98 does it: tune to the lowest frequency, then search upwards from each station.
    #[test]
    fn a_search_finds_every_station_and_ends() {
        let mut t = Tuner::new(crate::Board::rm561().hz);
        t.stations = [89_300, 101_250, 60_000].map(|khz| Station { khz, name: String::new() }).into();
        write(&mut t, 0, &[1]);
        write(&mut t, 0x0A, &23_500u16.to_le_bytes());
        write(&mut t, 0x10, &[3]);
        write(&mut t, 9, &[1]);
        assert_eq!((t.plays(), t.interrupts()), (Some((87_500, false)), false));
        t.poll(TUNE * MS);
        assert!(t.interrupts());
        assert_eq!((read(&mut t, 0x12), t.interrupts(), t.plays()), (DONE, false, Some((87_500, true))));
        let mut now = TUNE * MS;
        for (khz, flags) in [(89_300, DONE | STEREO), (101_250, DONE | STEREO), (108_000, DONE | FAILED)] {
            write(&mut t, 7, &[0xE2]);
            write(&mut t, 9, &[2]);
            t.poll(now);
            assert!(!t.interrupts());
            now += 3000 * MS;
            t.poll(now);
            assert_eq!((read(&mut t, 0x12), t.plays()), (flags, Some((khz, true))));
        }
        write(&mut t, 5, &[0x1D]);
        assert_eq!(t.plays(), Some((108_000, false)));
    }

    /// As 07.15 and 07.80 do it before they use the radio.
    #[test]
    fn the_chip_says_which_one_it_is() {
        let mut t = Tuner::new(crate::Board::rm561().hz);
        write(&mut t, 0, &[1]);
        assert_eq!(read(&mut t, 0x29), 0x22);
    }

    #[test]
    fn the_name_comes_over_rds() {
        let mut t = Tuner::new(crate::Board::rm561().hz);
        t.stations = vec![Station { khz: 89_300, name: "Nemü One".into() }];
        write(&mut t, 0, &[3]);
        write(&mut t, 0x14, &[48]);
        write(&mut t, 0x0A, &25_300u16.to_le_bytes());
        write(&mut t, 0x11, &[WAITS]);
        (0..400).for_each(|ms| t.poll(ms * MS));
        assert!(t.interrupts() && read(&mut t, 0x13) == WAITS);
        t.select(0x80);
        let blocks: Vec<_> = (0..21).map(|_| [t.read(), t.read(), t.read()]).collect();
        let name: Vec<_> = blocks.iter().filter(|b| b[0] == 0x30).flat_map(|b| [b[1], b[2]]).collect();
        assert_eq!(name[..8], *b"Nem One ");
        assert_eq!(blocks[20], [0x7C, 0xFF, 0xFF]);
    }
}
