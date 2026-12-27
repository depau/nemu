//! Which memory accesses need no check of their own, because an earlier one says enough.
//!
//! A fact belongs to a value and not to a register: values have names, and a register holds a
//! name plus a constant. So facts survive moves, pointers that advance, and other writes to
//! the register. A fact holds where every path has made it true, also around loops. Where
//! paths bring different values, the register gets a new name with what is true of all.
//!
//! A check also covers what the same straight code accesses after it. If such a check fails,
//! compiled code ends behind the instruction, which the interpreter does. So nothing runs that
//! relies on a check that failed.

use nemu_cpu_arm926::fxhash::{FxHashMap, FxHashSet};
use nemu_cpu_arm926::jit::Window;

use crate::function::{Flow, Hints, Op, Shape};
use crate::lift::{Access, Trust};

/// Farthest apart that accesses share a check. A window is far larger.
const REACH: i32 = 4096;

/// An address made of a register and a constant, and how much is accessed there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reach {
    pub base: usize,
    pub offset: i32,
    pub bytes: u32,
    /// 1, 2 or 4: also the alignment.
    pub size: u32,
    pub store: bool,
}

/// What the check of an instruction must say. Offsets count from the instruction's address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Check {
    /// This address is a multiple of `1 << shift`, at or before all that is covered.
    pub first: i32,
    /// Bytes from there on.
    pub bytes: u32,
    pub shift: u32,
}

/// The test for code of a store. It covers later stores too.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bits {
    /// Where the first word is, from the instruction's address.
    pub first: i32,
    /// The words from there on.
    pub mask: u32,
}

/// How to do an access through a window.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub window: usize,
    /// None: it is known to be inside.
    pub check: Option<Check>,
    /// None: no code is there, or it is no store.
    pub bits: Option<Bits>,
    /// Others rely on the check, or on the test: end here if it fails.
    pub check_leaves: bool,
    pub bits_leave: bool,
    /// It runs whenever the block gets here, and others may rely on it.
    pub always: bool,
    /// The value that the address is made of, and the constant.
    pub value: (Name, i32),
}

/// A value, by where it came from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Name {
    kind: Kind,
    /// The instruction or the block.
    at: u32,
    slot: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Entry,
    /// Paths meet at the start of a block.
    Meet,
    /// The result of an instruction or a call.
    Result,
}

type Value = (Name, i32);
type Values = [Value; 15];


/// The bytes from `lo` to before `hi`, counted from a value, are in a window. The value plus
/// `aligned` is a multiple of `1 << shift`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Fact {
    window: usize,
    /// Only a guess, of an access that never failed. Another about the same value is better.
    guess: bool,
    lo: i32,
    hi: i32,
    shift: u32,
    aligned: i32,
}

impl Fact {
    fn is_aligned(&self, at: i32, shift: u32) -> bool {
        self.shift >= shift && at.wrapping_sub(self.aligned) & ((1 << shift) - 1) == 0
    }

    fn covers(&self, other: &Fact) -> bool {
        self.window == other.window && self.lo <= other.lo && other.hi <= self.hi
            && self.is_aligned(other.aligned, other.shift)
    }

    /// One check that says both, if there is one.
    fn with(&self, other: &Fact) -> Option<Fact> {
        let (strict, loose) = if self.shift >= other.shift { (self, other) } else { (other, self) };
        let (lo, hi) = (self.lo.min(other.lo), self.hi.max(other.hi));
        let sure = if self.guess { other } else { self };
        let agree = self.window == other.window || self.guess != other.guess;
        (agree && strict.is_aligned(loose.aligned, loose.shift) && hi - lo <= REACH)
            .then_some(Fact { lo, hi, window: sure.window, guess: sure.guess, ..*strict })
    }

    /// What is true if either is.
    fn meet(&self, other: &Fact) -> Option<Fact> {
        let (lo, hi) = (self.lo.max(other.lo), self.hi.min(other.hi));
        let loose = if self.shift <= other.shift { self } else { other };
        let strict = if self.shift <= other.shift { other } else { self };
        let shift = if strict.is_aligned(loose.aligned, loose.shift) { loose.shift } else { 0 };
        (self.window == other.window && lo < hi).then_some(Fact { window: self.window, guess: false, lo, hi, shift, aligned: loose.aligned })
    }

    /// The same about the value plus `by`.
    fn moved(&self, by: i32) -> Fact {
        Fact { lo: self.lo - by, hi: self.hi - by, aligned: self.aligned.wrapping_sub(by), ..*self }
    }
}

/// Few enough to search.
type Facts = Vec<(Name, Fact)>;

fn find(facts: &Facts, name: Name) -> Option<Fact> {
    facts.iter().find(|f| f.0 == name).map(|f| f.1)
}

fn learn(facts: &mut Facts, name: Name, fact: Fact) {
    match facts.iter_mut().find(|f| f.0 == name) {
        Some((_, old)) => *old = old.with(&fact).unwrap_or(fact),
        None => facts.push((name, fact)),
    }
}

impl Op {
    /// The access of a load or store that the lifter translates, if its address is a register
    /// and a constant.
    pub fn reach(self) -> Option<Reach> {
        let i = self.raw;
        let r = |shift: u32| (i >> shift & 15) as usize;
        if self.thumb() {
            let low = |shift: u32| (i >> shift & 7) as usize;
            let load = i & 0x800 != 0;
            let list = i & 0xFF;
            return Some(match i >> 11 {
                kind @ 0x0C..=0x11 => {
                    let size = [4, 1, 2][(kind as usize - 0x0C) / 2];
                    Reach { base: low(3), offset: ((i >> 6 & 31) * size) as i32, bytes: size, size, store: !load }
                }
                0x12 | 0x13 => Reach { base: 13, offset: (list << 2) as i32, bytes: 4, size: 4, store: !load },
                0x16 | 0x17 if i & 0x600 == 0x400 && i & 0x1FF != 0 => {
                    let bytes = 4 * (i & 0x1FF).count_ones();
                    Reach { base: 13, offset: if load { 0 } else { -(bytes as i32) }, bytes, size: 4, store: !load }
                }
                0x18 | 0x19 if list != 0 => Reach { base: low(8), offset: 0, bytes: 4 * list.count_ones(), size: 4, store: !load },
                _ => return None,
            });
        }
        if i >> 28 == 15 || r(16) == 15 {
            return None;
        }
        let (before, up, load) = (i & 1 << 24 != 0, i & 1 << 23 != 0, i & 1 << 20 != 0);
        let back = i & 1 << 21 != 0;
        let signed = |n: u32| if up { n as i32 } else { -(n as i32) };
        let at = |n: u32| if before { signed(n) } else { 0 };
        let base = r(16);
        match i >> 25 & 7 {
            // halfwords and pairs; the lifter leaves pc as data to the interpreter
            0 if i & 0x90 == 0x90 && i & 0x60 != 0 && i & 1 << 22 != 0 => {
                let offset = at(i >> 4 & 0xF0 | i & 15);
                let (bytes, size, store) = match (load, i >> 5 & 3) {
                    (true, 2) => (1, 1, false),
                    (true, _) => (2, 2, false),
                    (false, 1) => (2, 2, true),
                    (false, kind) => (8, 4, kind == 3),
                };
                (r(12) < if bytes == 8 { 14 } else { 15 }).then_some(Reach { base, offset, bytes, size, store })
            }
            2 if before || !back => {
                let size = if i & 1 << 22 != 0 { 1 } else { 4 };
                // a byte into pc is left to the interpreter
                (!(load && r(12) == 15 && size == 1)).then_some(Reach { base, offset: at(i & 0xFFF), bytes: size, size, store: !load })
            }
            4 if i & 1 << 22 == 0 && i & 0xFFFF != 0 => {
                let bytes = 4 * (i & 0xFFFF).count_ones();
                let low = if up { 0 } else { -(bytes as i32) };
                Some(Reach { base, offset: if up == before { low + 4 } else { low }, bytes, size: 4, store: !load })
            }
            _ => None,
        }
    }

    /// Registers that become another one plus a constant, whatever else it does.
    fn moves(self) -> [Option<(usize, usize, i32)>; 1] {
        let i = self.raw;
        let r = |shift: u32| (i >> shift & 15) as usize;
        if self.condition() != 14 {
            return [None];
        }
        if self.thumb() {
            let low = |shift: u32| (i >> shift & 7) as usize;
            let small = (i & 0xFF) as i32;
            return [match i >> 11 {
                0 if i >> 6 & 31 == 0 => Some((low(0), low(3), 0)),
                3 if i & 1 << 10 != 0 => {
                    let n = (i >> 6 & 7) as i32;
                    Some((low(0), low(3), if i & 1 << 9 != 0 { -n } else { n }))
                }
                6 => Some((low(8), low(8), small)),
                7 => Some((low(8), low(8), -small)),
                8 if i & 0x700 == 0x600 => {
                    let (rd, rm) = ((i & 7 | i >> 4 & 8) as usize, r(3));
                    (rd != 15 && rm != 15).then_some((rd, rm, 0))
                }
                0x15 => Some((low(8), 13, small << 2)),
                0x16 if i & 0xF00 == 0 => {
                    let n = ((i & 0x7F) << 2) as i32;
                    Some((13, 13, if i & 0x80 != 0 { -n } else { n }))
                }
                0x16 | 0x17 => self.reach().map(|a| (13, 13, if a.store { -(a.bytes as i32) } else { a.bytes as i32 })),
                0x18 | 0x19 => self.reach().filter(|a| a.store || i >> a.base & 1 == 0).map(|a| (a.base, a.base, a.bytes as i32)),
                _ => None,
            }];
        }
        if i >> 28 == 15 {
            return [None];
        }
        let up = i & 1 << 23 != 0;
        [match i >> 25 & 7 {
            0 if i & 0x0FEF_0FF0 == 0x01A0_0000 => (r(12) != 15 && r(0) != 15).then_some((r(12), r(0), 0)),
            1 if matches!(i >> 21 & 15, 2 | 4) && r(12) != 15 && r(16) != 15 => {
                let n = (i & 0xFF).rotate_right((i >> 8 & 15) * 2) as i32;
                Some((r(12), r(16), if i >> 21 & 15 == 2 { n.wrapping_neg() } else { n }))
            }
            kind @ (0 | 2) if i >> 25 & 7 == 2 || i & 0x90 == 0x90 && i & 1 << 22 != 0 => self.reach().and_then(|a| {
                let n = if kind == 2 { i & 0xFFF } else { i >> 4 & 0xF0 | i & 15 } as i32;
                let back = i & 1 << 24 == 0 || i & 1 << 21 != 0;
                // what is loaded into the base wins
                let loaded = !a.store && (r(12) == a.base || a.bytes == 8 && r(12) | 1 == a.base | 1);
                (back && !loaded).then_some((a.base, a.base, if up { n } else { -n }))
            }),
            4 => self.reach().filter(|a| i & 1 << 21 != 0 && (a.store || i >> a.base & 1 == 0))
                .map(|a| (a.base, a.base, if up { a.bytes as i32 } else { -(a.bytes as i32) })),
            _ => None,
        }]
    }
}

fn step(op: Op, values: &mut Values) {
    let moved = op.moves().into_iter().flatten().next().map(|(to, from, by)| {
        let (name, offset) = values[from];
        (to, (name, offset.wrapping_add(by)))
    });
    let writes = op.writes();
    for (slot, value) in values.iter_mut().enumerate().filter(|(s, _)| writes >> s & 1 != 0) {
        *value = (Name { kind: Kind::Result, at: op.pc, slot: slot as u8 }, 0);
    }
    if let Some((to, value)) = moved.filter(|(_, v)| v.1.abs_diff(0) < 1 << 20) {
        values[to] = value;
    }
}

fn all_new(kind: Kind, at: u32) -> Values {
    std::array::from_fn(|slot| (Name { kind, at, slot: slot as u8 }, 0))
}

/// What later instructions of the same straight code access, from the same value.
#[derive(Default)]
struct Later {
    check: FxHashMap<u32, Fact>,
    /// First byte and length, for stores. Counted from the instruction's address, as the fact.
    stores: FxHashMap<u32, Vec<(i32, u32)>>,
}

pub struct Analysis<'a> {
    shape: &'a Shape,
    hints: &'a Hints,
    windows: &'a [Window; 2],
    access: &'a dyn Fn(u32) -> Access,
    trust: &'a dyn Fn(u32) -> Trust,
}

impl Analysis<'_> {
    /// Can others rely on the check of `op`? Then it runs whenever its block gets there.
    fn vouches(&self, op: Op) -> bool {
        op.condition() == 14 && (self.trust)(op.pc) != Trust::Alone
    }

    fn fits(&self, window: usize, store: bool) -> bool {
        let w = &self.windows[window];
        w.size as i64 >= 2 * i64::from(REACH) && (!store || !w.bits.is_null())
    }

    /// The access of `op` through a window, as a fact about its address.
    fn need(&self, op: Op) -> Option<(Reach, Fact)> {
        let reach = op.reach()?;
        let Access::Window(window) = (self.access)(op.pc) else { return None };
        self.fits(window, reach.store).then_some((reach, Fact { window, guess: (self.trust)(op.pc) == Trust::Guess, lo: 0, hi: reach.bytes as i32, shift: reach.size.trailing_zeros(), aligned: 0 }))
    }

    fn look_ahead(&self) -> Later {
        let mut later = Later::default();
        for block in &self.shape.blocks {
            // forwards for the addresses, backwards for what follows
            let mut values = all_new(Kind::Entry, 0);
            let mut lr = None;
            let mut seen = Vec::new();
            for &op in &block.ops {
                let at = self.need(op).map(|(reach, need)| (reach, need, values[reach.base]));
                let straight = op.flow(lr) == Flow::Next;
                seen.push((op, at, straight));
                lr = op.lr(lr);
                step(op, &mut values);
            }
            let mut facts: Vec<(Name, Fact)> = Vec::new();
            let mut stores: Vec<(Name, i32, u32)> = Vec::new();
            for (op, at, straight) in seen.into_iter().rev() {
                if !straight {
                    facts.clear();
                    stores.clear();
                }
                let Some((reach, need, (name, offset))) = at.filter(|_| self.vouches(op)) else { continue };
                let offset = offset + reach.offset;
                let here = need.moved(-offset);
                let index = facts.iter().position(|f| f.0 == name);
                let all = index.and_then(|i| here.with(&facts[i].1)).unwrap_or(here);
                match index {
                    Some(i) => facts[i].1 = all,
                    None => facts.push((name, all)),
                }
                later.check.insert(op.pc, all.moved(offset));
                if reach.store {
                    stores.push((name, offset, reach.bytes));
                    let same = stores.iter().filter(|s| s.0 == name).map(|s| (s.1 - offset, s.2)).collect();
                    later.stores.insert(op.pc, same);
                }
            }
        }
        later
    }

    /// Go through a block. `visit` sees each access through a window with the facts before it,
    /// and a number that grows where code is not straight.
    fn pass(
        &self,
        block: usize,
        values: &mut Values,
        facts: &mut Facts,
        later: &Later,
        mut visit: impl FnMut(Op, Reach, Fact, Value, Option<Fact>, usize, Fact),
        mut flows: impl FnMut(u32, &Values, &Facts),
    ) {
        let mut lr = None;
        let (mut falls, mut segment) = (true, 0);
        for &op in &self.shape.blocks[block].ops {
            let flow = op.flow(lr);
            lr = op.lr(lr);
            if let Some((reach, mut need)) = self.need(op) {
                let (name, offset) = values[reach.base];
                let address = (name, offset.wrapping_add(reach.offset));
                let known = find(facts, name).map(|f| f.moved(address.1));
                if let Some(k) = known.filter(|k| need.guess && self.fits(k.window, reach.store)) {
                    need.window = k.window;
                }
                // with what follows, unless that is known to be elsewhere
                let wide = later.check.get(&op.pc).filter(|l| !l.guess || need.window == l.window || known.is_none()).copied();
                let wide = wide.filter(|l| self.fits(l.window, reach.store)).unwrap_or(need);
                visit(op, reach, need, address, known, segment, wide);
                if self.vouches(op) && !known.is_some_and(|k| k.covers(&need)) {
                    learn(facts, name, Fact { guess: false, ..wide }.moved(-address.1));
                }
            }
            segment += usize::from(flow != Flow::Next);
            let before = *values;
            step(op, values);
            let targets = |at: u32| self.hints.targets.get(&at).into_iter().flatten();
            falls = match flow {
                Flow::Next => true,
                Flow::Branch { to, conditional } => {
                    flows(to, values, facts);
                    conditional
                }
                Flow::Call { conditional, .. } => {
                    let after = all_new(Kind::Result, op.pc);
                    targets(op.next()).for_each(|&to| flows(to, &after, facts));
                    flows(op.next(), &after, facts);
                    if conditional {
                        flows(op.next(), &before, facts);
                    }
                    false
                }
                Flow::Jump { conditional } => {
                    targets(op.pc).for_each(|&to| flows(to, values, facts));
                    if conditional {
                        *values = before;
                    }
                    conditional
                }
                Flow::Leave => false,
            };
        }
        if let (true, Some(last)) = (falls, self.shape.blocks[block].ops.last()) {
            flows(last.next(), values, facts);
        }
    }

    pub fn plan(shape: &Shape, hints: &Hints, windows: &[Window; 2], access: &dyn Fn(u32) -> Access, trust: &dyn Fn(u32) -> Trust) -> FxHashMap<u32, Plan> {
        let analysis = Analysis { shape, hints, windows, access, trust };
        let later = analysis.look_ahead();
        let count = shape.blocks.len();
        // what each path into a block brings, by where it comes from
        type Path = ((usize, usize), Values, Facts);
        let mut paths: Vec<Vec<Path>> = vec![Vec::new(); count];
        paths[0].push(((usize::MAX, 0), all_new(Kind::Entry, 0), Vec::new()));
        // registers of a block that got a new name: they keep it, so that this ends
        let mut met = vec![0u16; count];
        let start = |block: usize, paths: &[Path], met: &mut u16| {
            let mut values = paths[0].1;
            for (slot, value) in values.iter_mut().enumerate() {
                if *met >> slot & 1 != 0 || paths.iter().any(|p| p.1[slot] != *value) {
                    *met |= 1 << slot;
                    *value = (Name { kind: Kind::Meet, at: block as u32, slot: slot as u8 }, 0);
                }
            }
            let old = |name: &Name| name.kind == Kind::Meet && name.at == block as u32;
            let mut facts: Facts = Vec::new();
            for &(name, fact) in paths[0].2.iter().filter(|f| !old(&f.0)) {
                let all = paths[1..].iter().try_fold(fact, |a, p| a.meet(&find(&p.2, name)?));
                facts.extend(all.map(|f| (name, f)));
            }
            for slot in (0..15).filter(|s| *met >> s & 1 != 0) {
                let brought = |p: &Path| find(&p.2, p.1[slot].0).map(|f| f.moved(p.1[slot].1));
                let all = brought(&paths[0]).and_then(|f| paths[1..].iter().try_fold(f, |a, p| a.meet(&brought(p)?)));
                facts.extend(all.map(|f| (values[slot].0, f)));
            }
            (values, facts)
        };
        let mut stable = false;
        let mut work = vec![true; count];
        for _round in 0..20 {
            stable = true;
            for block in 0..count {
                if paths[block].is_empty() || !std::mem::take(&mut work[block]) {
                    continue;
                }
                let (mut values, mut facts) = start(block, &paths[block], &mut met[block]);
                let mut number = 0;
                analysis.pass(block, &mut values, &mut facts, &later, |_, _, _, _, _, _, _| {}, |to, values, facts| {
                    number += 1;
                    let Some(&to) = shape.index.get(&to) else { return };
                    let from = (block, number);
                    match paths[to].iter_mut().find(|p| p.0 == from) {
                        Some(p) if p.1 == *values && p.2 == *facts => return,
                        Some(p) => (p.1, p.2) = (*values, facts.clone()),
                        None => paths[to].push((from, *values, facts.clone())),
                    }
                    work[to] = true;
                    stable = false;
                });
            }
            if stable {
                break;
            }
        }

        let mut plans = FxHashMap::default();
        let mut relied: Vec<Name> = Vec::new();
        for block in 0..count {
            // without a stable result, each block stands alone
            let (mut values, mut facts) = if stable && !paths[block].is_empty() {
                start(block, &paths[block], &mut met[block])
            } else {
                (all_new(Kind::Meet, block as u32), Vec::new())
            };
            // words tested for code since the last instruction that is not straight
            let mut tested: Vec<(Name, i32)> = Vec::new();
            let mut last = 0;
            analysis.pass(block, &mut values, &mut facts, &later, |op, reach, need, (name, offset), known, segment, wide| {
                if std::mem::replace(&mut last, segment) != segment {
                    tested.clear();
                }
                let covered = known.is_some_and(|k| k.covers(&need));
                let always = analysis.vouches(op);
                let now = if covered { known } else if always { Some(wide) } else { None }.unwrap_or(need);
                let check = (!covered).then(|| {
                    let below = now.lo.wrapping_sub(now.aligned) & ((1 << now.shift) - 1);
                    Check { first: now.lo - below, bytes: (now.hi - now.lo + below) as u32, shift: now.shift }
                });
                if covered {
                    relied.push(name);
                }
                let mut shares = false;
                let bits = reach.store.then(|| {
                    // the word that byte `at` from here is in, counted from the value
                    let word = |at: i32| at - (at.wrapping_sub(now.aligned) & 3);
                    if now.shift < 2 {
                        return Some(Bits { first: 0, mask: if reach.bytes < 4 { 1 } else { (1 << (reach.bytes / 4)) - 1 } });
                    }
                    let words = |(at, bytes): (i32, u32)| (word(at)..at + bytes as i32).step_by(4);
                    let own = (0, reach.bytes);
                    if words(own).all(|w| tested.contains(&(name, w + offset))) {
                        relied.push(name);
                        return None;
                    }
                    let mut all: Vec<(i32, u32)> = vec![own];
                    if always {
                        // only words known to be in the window have a bit
                        let inside = |s: &&(i32, u32)| now.lo <= s.0 && s.0 + s.1 as i32 <= now.hi;
                        for &store in later.stores[&op.pc].iter().filter(inside) {
                            let (lo, hi) = all.iter().chain([&store]).fold((i32::MAX, i32::MIN), |(lo, hi), s| (lo.min(word(s.0)), hi.max(s.0 + s.1 as i32)));
                            if hi - lo <= 4 * 24 {
                                all.push(store);
                            }
                        }
                    }
                    let first = all.iter().map(|s| word(s.0)).min().expect("its own");
                    let mask = all.iter().flat_map(|&s| words(s)).fold(0, |m, w| m | 1 << ((w - first) / 4));
                    if always {
                        tested.extend(all.iter().flat_map(|&s| words(s)).map(|w| (name, w + offset)));
                    }
                    shares = all.iter().flat_map(|&s| words(s)).any(|w| words(own).all(|o| o != w));
                    Some(Bits { first, mask })
                }).flatten();
                plans.insert(op.pc, Plan { window: now.window, check, bits, check_leaves: false, bits_leave: shares, always, value: (name, offset) });
            }, |_, _, _| {});
        }
        // a value that paths brought together stands for all of them
        let mut names: FxHashSet<Name> = FxHashSet::default();
        while let Some(name) = relied.pop() {
            if names.insert(name) && name.kind == Kind::Meet {
                relied.extend(paths[name.at as usize].iter().map(|p| p.1[name.slot as usize].0));
            }
        }
        for plan in plans.values_mut().filter(|p| p.check.is_some() && p.always) {
            plan.check_leaves = names.contains(&plan.value.0);
        }
        plans
    }
}
