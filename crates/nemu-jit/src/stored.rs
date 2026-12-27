//! Host code as bytes that outlast the session.
//!
//! Unlike what `saved` writes this is executable: whoever can change it can run code in this
//! process. So it must stay in a private directory of this host, see "Between sessions" in
//! docs/jit.md.
//!
//! The code holds the numbers of places and cells. They stay the same from session to session,
//! so the tables are stored too.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use nemu_cpu_arm926::fxhash::FxHashMap;
use nemu_cpu_arm926::jit::Place;

use crate::cache::Site;
use crate::lift::{Access, Kind};
use crate::saved::{Reader, Writer};

/// No more host code is written.
const LARGEST: usize = 24 << 20;
/// Numbers of places. Those of code that is gone are not used again, so from there on all
/// begins anew.
pub const MOST_SITES: u32 = 1 << 20;

/// What compiled code was made from. It is right as long as all of this is the same.
#[derive(Clone, Default, Debug)]
pub struct Origin {
    pub function: u32,
    /// Where the instructions begin, and how many there are.
    pub ranges: Vec<(u32, u32)>,
    /// The addresses of words that became constants.
    pub constants: Vec<u32>,
    /// Of all these instructions and words.
    pub hash: u64,
    /// Virtual and physical address and size of the windows.
    pub windows: [[u32; 3]; 2],
    /// Its places.
    pub sites: Range<u32>,
    /// Estimated time to compile it.
    pub cost: u64,
}

pub struct Unit {
    pub origin: Origin,
    /// Where its code is in the bytes, and the checksum of that.
    code: Range<usize>,
    sum: u64,
}

/// What an earlier session compiled.
#[derive(Default)]
pub struct Store {
    bytes: Vec<u8>,
    /// By entry.
    pub units: FxHashMap<u32, Unit>,
    /// The entries, in the order of their first use.
    pub order: Vec<u32>,
}

fn sum(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

const KINDS: [Kind; 6] =
    [Kind::One(Access::Window(0)), Kind::One(Access::Window(1)), Kind::One(Access::Tlb), Kind::Inside, Kind::Call, Kind::Exit];

impl Store {
    /// The code of a unit, unless it is damaged.
    pub fn code(&self, unit: &Unit) -> Option<&[u8]> {
        self.bytes.get(unit.code.clone()).filter(|code| sum(code) == unit.sum)
    }

    /// Read what [`write`] wrote with the same `key`, with the cells and places it needs.
    pub fn read(bytes: Vec<u8>, key: u64) -> Option<(Self, Vec<u32>, Vec<Site>)> {
        let word = |n: usize| Some(u64::from_le_bytes(bytes.get(8 * n..8 * n + 8)?.try_into().ok()?));
        let end = usize::try_from(word(2)?).ok()?.checked_add(24)?;
        let body = bytes.get(24..end)?;
        if word(0)? != key || word(1)? != sum(body) {
            return None;
        }
        let mut r = Reader(body);
        let mut last = 0;
        let cells = r.list(|r| Some(r.near(&mut last, 0)?.0))?;
        let mut units = FxHashMap::default();
        let mut sites = Vec::new();
        let mut at = end;
        let order = r.list(|r| {
            let entry = r.near(&mut last, 0)?.0;
            let function = r.near(&mut last, 0)?.0;
            let ranges = r.list(|r| Some((r.near(&mut last, 0)?.0, r.small()?)))?;
            let constants = r.list(|r| Some(r.near(&mut last, 0)?.0))?;
            let hash = r.number()?;
            let mut windows = [[0; 3]; 2];
            for n in windows.as_flattened_mut() {
                *n = r.small()?;
            }
            let from = r.small().filter(|&n| n < MOST_SITES)?;
            let mut n = from;
            r.list(|r| {
                let (pc, kind) = r.near(&mut last, 4)?;
                let place = Place { pc, raw: r.small()?, poll: kind & 1 != 0 };
                let site = Site { place, function, unit: entry, kind: *KINDS.get(kind as usize >> 1)? };
                if sites.len() <= n as usize {
                    // others were for code that is gone
                    sites.resize(n as usize + 1, site);
                }
                sites[n as usize] = site;
                n += 1;
                Some(())
            })?;
            let (cost, size, sum) = (r.number()?, r.small()? as usize, r.number()?);
            let code = at..at.checked_add(size).filter(|&end| end <= bytes.len())?;
            at = code.end;
            units.insert(entry, Unit { origin: Origin { function, ranges, constants, hash, windows, sites: from..n, cost }, code, sum });
            Some(entry)
        })?;
        Some((Store { bytes, units, order }, cells, sites))
    }
}

/// The first of the units, as many as fit. `cells` are the entries they are for.
pub fn write<'a>(key: u64, cells: &[u32], sites: &[Site], units: impl Iterator<Item = (u32, &'a Origin, &'a [u8])>) -> Vec<u8> {
    let (mut units, mut size) = (units.peekable(), 0);
    if sites.len() >= MOST_SITES as usize || units.peek().is_none() {
        return Vec::new();
    }
    let units: Vec<_> = units.take_while(|(_, _, code)| {
        size += code.len();
        size <= LARGEST
    }).collect();
    let mut w = Writer::default();
    let mut last = 0;
    w.number(cells.len() as u64);
    cells.iter().for_each(|&c| w.near(&mut last, c, 0, 0));
    w.number(units.len() as u64);
    for (entry, o, code) in &units {
        w.near(&mut last, *entry, 0, 0);
        w.near(&mut last, o.function, 0, 0);
        w.number(o.ranges.len() as u64);
        for &(start, len) in &o.ranges {
            w.near(&mut last, start, 0, 0);
            w.number(len.into());
        }
        w.number(o.constants.len() as u64);
        o.constants.iter().for_each(|&c| w.near(&mut last, c, 0, 0));
        w.number(o.hash);
        o.windows.as_flattened().iter().for_each(|&n| w.number(n.into()));
        w.number(o.sites.start.into());
        w.number(o.sites.len() as u64);
        for site in &sites[o.sites.start as usize..o.sites.end as usize] {
            let kind = KINDS.iter().position(|&k| k == site.kind).expect("all are there") as u32;
            w.near(&mut last, site.place.pc, 4, kind << 1 | site.place.poll as u32);
            w.number(site.place.raw.into());
        }
        w.number(o.cost);
        w.number(code.len() as u64);
        w.number(sum(code));
    }
    let mut bytes = Vec::with_capacity(24 + w.0.len() + size);
    for n in [key, sum(&w.0), w.0.len() as u64] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(&w.0);
    units.iter().for_each(|u| bytes.extend(u.2));
    bytes
}
