//! What the JIT learned about a guest's functions, as bytes that outlast the session.
//!
//! They hold addresses and hashes, nothing of the guest's code. Everything in them is a hint:
//! a wrong one costs time.

use std::hash::Hasher;

use nemu_cpu_arm926::fxhash::FxHasher;

use crate::profile::Jump;

/// Changes when the form of the bytes or the meaning of what they say does.
const VERSION: &[u8; 8] = b"nemuJIT1";
/// Larger files are neither written nor read.
pub const LARGEST: usize = 256 << 10;
/// Instructions of one function. The longest known has 6,500.
pub const MOST_CODE: u32 = 16 << 10;
/// Instructions in a round of an idle loop. While the CPU looks for one, it interprets some
/// rounds. The longest known has 18.
pub const LONGEST_ROUND: u32 = 1 << 10;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Saved {
    pub function: u32,
    /// Of the code in `ranges`.
    pub hash: u64,
    /// Code that is worth compiling, by address: where it begins, and its instructions.
    pub ranges: Vec<(u32, u32)>,
    /// Where compiled code begins: at the function, and at loops. And did an access fail there
    /// that others relied on?
    pub entries: Vec<(u32, bool)>,
    /// The most frequent first.
    pub jumps: Vec<Jump>,
    /// What memory accesses met, see `cache::Missed`.
    pub accesses: Vec<(u32, u8)>,
    /// Where the guest idles, with the instructions of a round.
    pub idle: Vec<(u32, u32)>,
}

pub fn width(pc: u32) -> u32 {
    if pc & 1 != 0 { 2 } else { 4 }
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn number(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
    }

    /// An address near `last`, and a number below 1 << `bits`.
    pub fn near(&mut self, last: &mut u32, at: u32, bits: u32, n: u32) {
        let d = at.wrapping_sub(*last) as i32;
        self.number(u64::from((d << 1 ^ d >> 31) as u32) << bits | u64::from(n));
        *last = at;
    }

    fn function(&mut self, last: &mut u32, f: &Saved) {
        self.near(last, f.function, 0, 0);
        self.0.extend(f.hash.to_le_bytes());
        let mut at = f.function;
        self.number(f.ranges.len() as u64);
        for &(start, len) in &f.ranges {
            self.near(&mut at, start, 0, 0);
            self.number(len.into());
        }
        at = f.function;
        self.number(f.entries.len() as u64);
        for &(entry, left) in &f.entries {
            self.near(&mut at, entry, 1, left.into());
        }
        self.number(f.jumps.len() as u64);
        for &Jump { at: from, to } in &f.jumps {
            self.near(&mut at, from, 0, 0);
            self.near(&mut from.clone(), to, 0, 0);
        }
        at = f.function;
        self.number(f.accesses.len() as u64);
        for &(pc, met) in &f.accesses {
            self.near(&mut at, pc, 3, met.into());
        }
        self.number(f.idle.len() as u64);
        for &(pc, round) in &f.idle {
            self.near(&mut at, pc, 0, 0);
            self.number(round.into());
        }
    }
}

fn checksum(bytes: &[u8]) -> [u8; 8] {
    let mut h = FxHasher::default();
    h.write_usize(bytes.len());
    h.write(bytes);
    h.finish().to_le_bytes()
}

/// The first of the functions, as many as fit.
pub fn write(functions: &[Saved]) -> Vec<u8> {
    let mut w = Writer::default();
    w.0.extend(VERSION);
    w.0.extend([0; 8]);
    let mut last = 0;
    for f in functions {
        let end = w.0.len();
        w.function(&mut last, f);
        if w.0.len() > LARGEST {
            w.0.truncate(end);
            break;
        }
    }
    let sum = checksum(&w.0[16..]);
    w.0[8..16].copy_from_slice(&sum);
    w.0
}

pub struct Reader<'a>(pub &'a [u8]);

impl Reader<'_> {
    pub fn number(&mut self) -> Option<u64> {
        let mut n = 0;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            n |= u64::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return Some(n);
            }
        }
        None
    }

    pub fn small(&mut self) -> Option<u32> {
        self.number()?.try_into().ok()
    }

    pub fn near(&mut self, last: &mut u32, bits: u32) -> Option<(u32, u32)> {
        let n = self.number()?;
        let d = u32::try_from(n >> bits).ok()?;
        *last = last.wrapping_add(d >> 1 ^ (d & 1).wrapping_neg());
        Some((*last, n as u32 & ((1 << bits) - 1)))
    }

    /// Each takes at least a byte, so there is never memory for more than the file could hold.
    pub fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.number()?;
        if n > self.0.len() as u64 {
            return None;
        }
        (0..n).map(|_| one(self)).collect()
    }

    fn function(&mut self, last: &mut u32) -> Option<Saved> {
        let (function, _) = self.near(last, 0)?;
        let (hash, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        let mut at = function;
        let mut code = 0u32;
        let ranges = self.list(|r| {
            let range = (r.near(&mut at, 0)?.0, r.small()?);
            code = code.checked_add(range.1).filter(|&n| n <= MOST_CODE)?;
            range.0.checked_add(range.1 * width(range.0))?;
            Some(range)
        })?;
        at = function;
        let entries = self.list(|r| r.near(&mut at, 1).map(|(pc, left)| (pc, left != 0)))?;
        let jumps = self.list(|r| {
            let (at, _) = r.near(&mut at, 0)?;
            Some(Jump { at, to: r.near(&mut at.clone(), 0)?.0 })
        })?;
        at = function;
        let accesses = self.list(|r| r.near(&mut at, 3).map(|(pc, met)| (pc, met as u8)))?;
        let idle = self.list(|r| Some((r.near(&mut at, 0)?.0, r.small().filter(|&n| n <= LONGEST_ROUND)?)))?;
        Some(Saved { function, hash: u64::from_le_bytes(*hash), ranges, entries, jumps, accesses, idle })
    }
}

/// None if [`write`] did not write these bytes.
pub fn read(bytes: &[u8]) -> Option<Vec<Saved>> {
    let (version, rest) = bytes.split_first_chunk::<8>()?;
    let (sum, body) = rest.split_first_chunk::<8>()?;
    if bytes.len() > LARGEST || version != VERSION || *sum != checksum(body) {
        return None;
    }
    let (mut r, mut last, mut functions) = (Reader(body), 0, Vec::new());
    while !r.0.is_empty() {
        functions.push(r.function(&mut last)?);
    }
    Some(functions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Saved> {
        vec![
            Saved {
                function: 0xF010_0001,
                hash: 0x0123_4567_89AB_CDEF,
                ranges: vec![(0x1000, 3), (0xF010_0001, 200), (0xFFFF_FFF1, 7)],
                entries: vec![(0xF010_0001, false), (0xF010_0011, true)],
                jumps: vec![Jump { at: 0xF010_0021, to: 0x8 }, Jump { at: 0x8, to: 0xFFFF_FFFC }],
                accesses: vec![(0xF010_0003, 5), (0xF010_0001, 1)],
                idle: vec![(0xF010_0005, LONGEST_ROUND)],
            },
            Saved { function: 8, ..Saved::default() },
        ]
    }

    #[test]
    fn what_was_written_is_read() {
        assert_eq!(read(&write(&some())), Some(some()));
        assert_eq!(read(&write(&[])), Some(vec![]));
        let many = vec![some(); 10_000].concat();
        let bytes = write(&many);
        assert!(bytes.len() <= LARGEST);
        let back = read(&bytes).unwrap();
        assert!(back.len() > 1000 && many.starts_with(&back));
    }

    #[test]
    fn damaged_bytes_are_refused() {
        let good = write(&some());
        for n in 0..good.len() {
            assert_eq!(read(&good[..n]), None, "{n} bytes");
            for bit in 0..8 {
                let mut bad = good.clone();
                bad[n] ^= 1 << bit;
                assert_eq!(read(&bad), None, "byte {n}");
            }
        }
        assert_eq!(read(&[good.clone(), vec![0]].concat()), None);
        assert_eq!(read(&vec![0; LARGEST + 1]), None);
    }

    /// With a right checksum: anything may be in it, but it must be read without a panic, and
    /// must not ask for more memory than its size justifies.
    #[test]
    fn hostile_bytes_do_no_harm() {
        let good = write(&some());
        let mut n = 1u32;
        for _ in 0..200_000 {
            let mut bad = good.clone();
            for _ in 0..n % 3 + 1 {
                n = n.wrapping_mul(0x9E37_79B1).wrapping_add(0x7F4A_7C15);
                let at = 16 + (n >> 8) as usize % (bad.len() - 16);
                bad[at] = [n as u8, 0xFF, 0x80, 0][(n >> 28) as usize & 3];
            }
            bad.truncate(16 + (n >> 4) as usize % (2 * bad.len()));
            let sum = checksum(&bad[16..]);
            bad[8..16].copy_from_slice(&sum);
            for f in read(&bad).into_iter().flatten() {
                assert!(f.ranges.iter().map(|r| r.1).sum::<u32>() <= MOST_CODE);
            }
        }
    }
}
