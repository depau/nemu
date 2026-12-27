//! The code cache: which functions are compiled, when, and what makes them stale.

use std::hash::{DefaultHasher, Hasher};
use std::ops::Range;

use nemu_cpu_arm926::fxhash::{FxHashMap, FxHasher};
use nemu_cpu_arm926::jit::{target_slot, Change, Code, CodePage, Frame, Place, Target, Window, FLASH, NO_TARGET, RAM, TARGETS};
use nemu_cpu_arm926::{Cpu, Jit, Ran};

use crate::backend::{Compiler, Finished, Instant, No, Slot, AT_ONCE, SAVED, SAVED_ASIDE, SPREAD, URGENT};
use crate::function::{shape, Hints, COST_FUNCTION};
use crate::lift::{lift, Access, Context, Kind, Trust};
use crate::profile::{Block, Jump, Profile};
use crate::saved::{self, width, Saved};
use crate::stored::{self, Origin, Store};

/// What it costs to leave compiled code for good, and for one instruction.
const COST_EXIT: u64 = 1_000;
const COST_ONE: u64 = 30;
/// Blocks that ran less often are exits.
const FEW: u64 = 8;
/// A function is compiled again at most that many times for each entry.
const REPEATS: u32 = 6;
/// How far ahead of the last function that was used for the first time, in the order of the
/// earlier session, functions are compiled before their first use.
const AHEAD: usize = 200;

/// A place in compiled code that calls back into Rust.
#[derive(Clone, Copy)]
pub struct Site {
    pub place: Place,
    pub function: u32,
    /// The entry of the unit it is in.
    pub unit: u32,
    pub kind: Kind,
}

/// Compiled code for one entry.
#[derive(Default)]
struct Unit {
    /// Its code, or None if the first is still being generated.
    code: Option<Code>,
    /// Keeps the code in place.
    _slot: Option<Slot>,
    /// Bytes of code.
    size: usize,
    /// Physical words it was made from.
    words: Vec<u32>,
    origin: Origin,
    /// Estimated time lost to exits since it was compiled.
    lost: u64,
    /// It is time for a better version. This one runs until that is there.
    outdated: bool,
    /// The guest was here since it was compiled. Until then its cell leads to the
    /// interpreter, so that the first use is noticed.
    used: bool,
    next: Option<Next>,
}

/// A version that is being generated.
struct Next {
    number: u64,
    words: Vec<u32>,
    origin: Origin,
}

impl Unit {
    /// Was a version of it made from any of these bytes? `from` is the first word.
    fn contains(&self, from: u32, end: u32) -> bool {
        let hit = |words: &[u32]| words.get(words.partition_point(|&w| w < from)).is_some_and(|&w| w < end);
        hit(&self.words) || self.next.as_ref().is_some_and(|n| hit(&n.words))
    }

    fn all_words(&self) -> impl Iterator<Item = &u32> {
        self.words.iter().chain(self.next.iter().flat_map(|n| &n.words))
    }
}

/// What an instruction accessed that compiled code could not.
#[derive(Clone, Copy, Default)]
struct Missed {
    ram: bool,
    flash: bool,
    other: bool,
    /// What of this the last compilation went by, as bits. What came later was too rare for
    /// another one, so the next session should not go by it either.
    settled: u8,
}

impl Missed {
    fn bits(self) -> u8 {
        self.ram as u8 | (self.flash as u8) << 1 | (self.other as u8) << 2
    }
}

/// Reads the guest's code through its page table.
struct Reader<'a, 'm> {
    cpu: &'a mut Cpu<'m>,
    /// By virtual page.
    pages: FxHashMap<u32, Option<CodePage>>,
}

impl<'a, 'm> Reader<'a, 'm> {
    fn new(cpu: &'a mut Cpu<'m>) -> Self {
        Reader { cpu, pages: FxHashMap::default() }
    }

    fn page(&mut self, at: u32) -> Option<CodePage> {
        *self.pages.entry(at >> 12).or_insert_with(|| self.cpu.code_page(at))
    }

    fn is_rom(&mut self, at: u32) -> bool {
        self.page(at).is_some_and(|p| !p.writable)
    }

    /// None if it cannot be compiled.
    fn read(&mut self, pc: u32) -> Option<u32> {
        let at = pc & !1;
        // address 0 ends a run
        if at == 0 || pc & 3 == 2 || self.cpu.is_hooked(at) {
            return None;
        }
        let host = self.page(at)?.host;
        // SAFETY: a readable page of 4 KB, and aligned addresses in it
        unsafe {
            let p = host.add(at as usize & 0xFFF);
            Some(if pc & 1 != 0 { u16::from_le_bytes(p.cast::<[u8; 2]>().read()).into() } else { u32::from_le_bytes(p.cast::<[u8; 4]>().read()) })
        }
    }

    /// None if a part of it is not there.
    fn hash(&mut self, ranges: &[(u32, u32)]) -> Option<u64> {
        let mut hasher = FxHasher::default();
        for &(start, len) in ranges {
            for n in 0..len {
                hasher.write_u32(self.read(start + n * width(start))?);
            }
        }
        Some(hasher.finish())
    }

    /// The hash of what code was made from, and the physical words that is in.
    fn origin(&mut self, origin: &Origin) -> Option<(u64, Vec<u32>)> {
        // code that is wrongly taken for right would do anything, so this hash is a better one
        let mut hasher = DefaultHasher::new();
        let mut words: Vec<u32> = Vec::new();
        for &(start, len) in &origin.ranges {
            for n in 0..len {
                let pc = start.checked_add(n * width(start))?;
                hasher.write_u32(self.read(pc)?);
                words.push((self.page(pc)?.pa | pc & 0xFFC) & !3);
            }
        }
        for &va in &origin.constants {
            let page = self.page(va).filter(|p| va & 3 == 0 && !p.writable)?;
            // SAFETY: a readable page of 4 KB, and an aligned address in it
            hasher.write_u32(u32::from_le_bytes(unsafe { page.host.add(va as usize & 0xFFC).cast::<[u8; 4]>().read() }));
            words.push(page.pa | va & 0xFFC);
        }
        words.sort_unstable();
        words.dedup();
        Some((hasher.finish(), words))
    }
}

/// What became of a function that an earlier session knew.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Recall {
    NotYet,
    /// Its code is the same.
    Right,
    Wrong,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub compiled: u64,
    pub again: u64,
    /// Functions whose code came from an earlier session.
    pub loaded: u64,
    /// Functions that the host did not take.
    pub refused: u64,
    pub guest_instructions: u64,
    pub host_bytes: u64,
    /// Time to translate, on the thread of the guest, and to generate code, on any.
    pub translate_ns: u64,
    pub compile_ns: u64,
    /// What was expected.
    pub estimated_ns: u64,
    /// Times code was dropped, by event.
    pub dropped: u64,
    pub dropped_all: u64,
    /// Exits to code that is not compiled.
    pub exits: u64,
    /// Instructions the interpreter did for compiled code because they are not translated,
    /// and because of their address.
    pub untranslated: u64,
    pub slow: u64,
}

pub struct Translator {
    pub profile: Profile,
    pub stats: Stats,
    /// Only missing while it compiles.
    compiler: Option<Compiler>,
    windows: [Window; 2],
    sites: Vec<Site>,
    units: FxHashMap<u32, Unit>,
    /// The entries of the numbers that code is being generated for.
    started: FxHashMap<u64, u32>,
    /// Compilations for each entry.
    repeats: FxHashMap<u32, u32>,
    /// Instructions to interpret in the function of an entry before it is worth compiling.
    wait: FxHashMap<u32, u64>,
    cells: Vec<usize>,
    cell_of: FxHashMap<u32, u32>,
    /// What an empty cell holds.
    interpreter: usize,
    targets: Box<[Target]>,
    accesses: FxHashMap<u32, Missed>,
    /// Entries of units where an access failed that others relied on.
    left: FxHashMap<u32, ()>,
    /// Page table words that say where code and windows are.
    tables: FxHashMap<u32, ()>,
    /// Entries that were looked at in vain: the function, and its work until the next look.
    vain: Box<[(u32, u32, u64)]>,
    /// Where the guest idles, with the instructions of a round. Never compiled.
    idle: FxHashMap<u32, u64>,
    /// The place that called last.
    at: Option<(u32, u32)>,
    /// What earlier sessions learned, and where each function is in it.
    saved: Vec<(Saved, Recall)>,
    saved_index: FxHashMap<u32, u32>,
    /// Up to here in `saved`, functions were compiled or passed over, and may be.
    ahead: Range<usize>,
    /// Calls of [`Translator::choose`] until the next of these.
    rest: u64,
    /// Entries that are worth compiling without waiting, with their functions: an earlier
    /// session did, and their code is the same.
    worthy: FxHashMap<u32, u32>,
    /// Those of them that the guest has come to while the other thread was busy.
    wanted: FxHashMap<u32, u32>,
    /// Functions that ran compiled, in the order of their first use, and where compiled code
    /// for them began.
    used: Vec<u32>,
    used_index: FxHashMap<u32, ()>,
    entries: FxHashMap<u32, Vec<(u32, bool)>>,
    /// Host code of earlier sessions.
    store: Store,
    /// Open calls when the interpreter took over in compiled code, innermost last.
    levels: Vec<(usize, u64)>,
    /// The arena is full: drop everything as soon as no code runs.
    full: bool,
    /// Generate code on another thread, while the interpreter goes on.
    pub aside: bool,
    /// Compile as if it took that many times less, for tests. 1 is right.
    pub haste: u64,
    /// Use what an earlier session learned even if the code is not the same, for tests.
    pub trusting: bool,
    /// Only compile entries in this range, to find a wrong one.
    pub only: Range<u32>,
}

impl Translator {
    /// None if this host cannot run generated code.
    pub fn new() -> Option<Self> {
        Some(Translator {
            profile: Profile::default(),
            stats: Stats::default(),
            compiler: Some(Compiler::new()?),
            windows: Cpu::NO_WINDOWS,
            sites: Vec::new(),
            units: FxHashMap::default(),
            started: FxHashMap::default(),
            repeats: FxHashMap::default(),
            wait: FxHashMap::default(),
            cells: Vec::new(),
            cell_of: FxHashMap::default(),
            interpreter: 0,
            targets: vec![NO_TARGET; TARGETS].into(),
            accesses: FxHashMap::default(),
            left: FxHashMap::default(),
            tables: FxHashMap::default(),
            vain: vec![(0, 0, 0); TARGETS].into(),
            idle: FxHashMap::default(),
            at: None,
            saved: Vec::new(),
            saved_index: FxHashMap::default(),
            ahead: 0..0,
            rest: 0,
            worthy: FxHashMap::default(),
            wanted: FxHashMap::default(),
            used: Vec::new(),
            used_index: FxHashMap::default(),
            entries: FxHashMap::default(),
            store: Store::default(),
            levels: Vec::new(),
            full: false,
            aside: true,
            haste: 1,
            trusting: false,
            only: 0..u32::MAX,
        })
    }

    /// The time that compiled code saves for each instruction.
    fn saved(&self) -> u64 {
        self.haste * if self.aside { SAVED_ASIDE } else { SAVED }
    }

    fn drop_unit(&mut self, entry: u32) {
        self.units.remove(&entry);
        if let Some(&cell) = self.cell_of.get(&entry) {
            self.cells[cell as usize] = self.interpreter;
        }
        let target = &mut self.targets[target_slot(entry)];
        if target.pc == entry {
            *target = NO_TARGET;
        }
    }

    /// Drop the units made from any of these physical bytes.
    fn drop_written(&mut self, written: &Range<u32>) {
        let from = written.start & !3;
        let stale: Vec<u32> = self.units.iter()
            .filter(|(_, u)| u.contains(from, written.end))
            .map(|(&entry, _)| entry).collect();
        self.stats.dropped += stale.len() as u64;
        for entry in stale {
            self.drop_unit(entry);
            self.worthy.remove(&entry); // it is other code now
        }
    }

    fn drop_all(&mut self) {
        self.units.clear();
        self.cells.fill(self.interpreter);
        self.targets.fill(NO_TARGET);
        self.tables.clear();
    }

    /// Time was lost in a unit. Compile it again if that would have paid by now.
    fn lose(&mut self, entry: u32, time: u64) {
        let repeats = self.repeats.get(&entry).copied().unwrap_or(0);
        let Some(unit) = self.units.get_mut(&entry).filter(|u| !u.outdated && u.next.is_none()) else { return };
        unit.lost += time * self.haste;
        if unit.lost > unit.origin.cost << repeats && repeats < REPEATS {
            self.repeats.insert(entry, repeats + 1);
            self.vain[target_slot(entry)] = (0, 0, 0);
            self.stats.again += 1;
            unit.outdated = true;
            // so that the run loop asks for it
            let target = &mut self.targets[target_slot(entry)];
            if target.pc == entry {
                *target = NO_TARGET;
            }
        }
    }

    /// Is it time to compile the current function from `pc` on?
    fn is_worth_it(&mut self, pc: u32) -> bool {
        let function = self.profile.function();
        let block = Block { function, start: pc };
        let enters = pc == function
            || self.profile.seen(block).is_some_and(|s| s.rounds > 0 || s.jumped_to > 0);
        if !enters || !self.only.contains(&pc) || self.idle.contains_key(&pc) {
            return false;
        }
        let least = COST_FUNCTION / self.saved();
        self.repeats.contains_key(&pc) || self.profile.work() >= self.wait.get(&pc).copied().unwrap_or(least)
    }

    /// How an instruction should access memory, by what it met so far.
    fn access(&self, pc: u32) -> Access {
        let missed = self.accesses.get(&pc).copied().unwrap_or_default();
        let window = if missed.flash { FLASH } else { RAM };
        if missed.other || missed.flash && missed.ram || self.windows[window].size == 0 {
            Access::Tlb
        } else {
            Access::Window(window)
        }
    }

    fn hints(&self, function: u32) -> Hints {
        let mut hints = Hints::default();
        for (start, seen) in self.worthwhile(function) {
            hints.ran.extend((0..seen).map(|n| (start + n * width(start), ())));
        }
        for jump in self.jumps(function) {
            hints.targets.entry(jump.at).or_default().push(jump.to);
        }
        hints
    }

    /// The blocks of a function that ran often enough, with their instructions.
    fn worthwhile(&self, function: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let few = if self.haste > 1 { 1 } else { FEW };
        self.profile.blocks_of(function).filter(move |(_, s)| s.runs >= few).map(|(start, s)| (start, s.len))
    }

    /// The jumps through registers in a function, the most frequent first.
    fn jumps(&self, function: u32) -> impl Iterator<Item = Jump> {
        let mut jumps: Vec<_> = self.profile.known(function).into_iter().flat_map(|k| &k.jumps).map(|(j, n)| (*j, *n)).collect();
        jumps.sort_unstable_by_key(|(j, n)| (std::cmp::Reverse(*n), j.at, j.to));
        jumps.into_iter().map(|(j, _)| j)
    }

    /// Compile what is known of a function from `entry` on, if `at_once` or if that has paid
    /// already. True if it has begun.
    fn compile(&mut self, cpu: &mut Cpu, function: u32, entry: u32, at_once: bool) -> bool {
        let begin = Instant::now();
        self.tables.extend(cpu.find_windows(entry & !1).into_iter().map(|w| (w, ())));
        self.windows = cpu.code.windows;
        let mut hints = self.hints(function);
        // the CPU is about to run it
        hints.ran.insert(entry, ());
        let windows = self.windows;
        let mut reader = Reader::new(cpu);
        let idle = &self.idle;
        let shape = shape(entry, &hints, &mut |pc| if idle.contains_key(&pc) { None } else { reader.read(pc) });
        let Some(shape) = shape else {
            // not now: its page may come back
            self.wait.insert(entry, self.profile.work() * 2);
            return false;
        };
        let wait = shape.cost / self.saved();
        if !at_once && self.profile.work() < wait {
            self.wait.insert(entry, wait);
            return false;
        }
        let mut compiler = self.compiler.take().expect("it is only missing below");
        let first = self.sites.len() as u32;
        let mut context = Lift { cache: self, cpu, function, unit: entry, constants: Vec::new() };
        let translated = compiler.build(|e| lift(e, &mut context, &shape, &hints, &windows, function));
        let constants = context.constants;
        self.stats.translate_ns += begin.elapsed().as_nanos() as u64;
        let (number, finished) = compiler.start(translated, self.aside);
        self.compiler = Some(compiler);

        for op in shape.blocks.iter().flat_map(|b| &b.ops) {
            if let Some(missed) = self.accesses.get_mut(&op.pc) {
                missed.settled = missed.bits();
            }
        }
        let mut origin = Origin {
            function,
            ranges: shape.blocks.iter().map(|b| (b.start, b.ops.len() as u32)).collect(),
            constants,
            hash: 0,
            windows: places(&windows),
            sites: first..self.sites.len() as u32,
            cost: shape.cost,
        };
        let words = self.rely_on(cpu, &mut origin).expect("it was just read");
        let unit = self.units.entry(entry).or_default();
        unit.outdated = false;
        unit.next = Some(Next { number, words, origin });
        self.started.insert(number, entry);
        self.profile.pay(function, wait);
        self.cell(cpu, entry);
        self.note_entry(function, entry);

        self.stats.compiled += 1;
        self.stats.guest_instructions += shape.blocks.iter().map(|b| b.ops.len() as u64).sum::<u64>();
        self.stats.estimated_ns += shape.cost;
        if let Some(finished) = finished {
            self.install(finished);
        }
        self.units.contains_key(&entry)
    }

    /// From now on, hear of changes to what code is made from. Returns the physical words and
    /// sets the hash, or if there was another one, compares it.
    fn rely_on(&mut self, cpu: &mut Cpu, origin: &mut Origin) -> Option<Vec<u32>> {
        let mut reader = Reader::new(cpu);
        let (hash, words) = reader.origin(origin)?;
        if origin.hash != 0 && origin.hash != hash {
            return None;
        }
        origin.hash = hash;
        let pages = reader.pages;
        cpu.mark(words.iter().copied());
        for (&page, _) in pages.iter().filter(|p| p.1.is_some()) {
            self.tables.extend(cpu.mark_translation(page << 12).into_iter().map(|w| (w, ())));
        }
        Some(words)
    }

    /// Put generated code to use, unless what it was made from has changed since.
    fn install(&mut self, mut finished: Finished) {
        self.stats.compile_ns += finished.time.as_nanos() as u64;
        let Some(entry) = self.started.remove(&finished.number) else { return };
        let Some(unit) = self.units.get_mut(&entry) else { return };
        let Some(next) = unit.next.take_if(|n| n.number == finished.number) else { return };
        let (code, slot) = match finished.install(self.compiler.as_mut().expect("it is only missing in `compile`")) {
            Ok(installed) => installed,
            Err(No::Room) => {
                self.full = true;
                return;
            }
            Err(No::Way) => return self.refuse(entry),
        };
        (unit.code, unit._slot, unit.size, unit.lost) = (Some(code), Some(slot), finished.code.len(), 0);
        (unit.words, unit.origin) = (next.words, next.origin);
        if unit.used {
            self.cells[self.cell_of[&entry] as usize] = code as usize;
        }
        let target = &mut self.targets[target_slot(entry)];
        if target.pc == entry {
            target.code = code as usize;
        }
        self.stats.host_bytes += finished.code.len() as u64;
    }

    /// This function cannot be compiled: the interpreter keeps it, or the version there is.
    fn refuse(&mut self, entry: u32) {
        self.stats.refused += 1;
        if let Some(unit) = self.units.get_mut(&entry).filter(|u| u.code.is_some()) {
            unit.outdated = false;
            self.repeats.insert(entry, REPEATS);
            return;
        }
        self.drop_unit(entry);
        self.worthy.remove(&entry);
        self.repeats.remove(&entry);
        self.wait.insert(entry, u64::MAX);
    }

    // ----- what earlier sessions learned ----------------------------------------------

    /// Take what [`Cpu::learned`] returned in an earlier session. To be called before the
    /// guest runs. False if the bytes are damaged or from another version: then they are of
    /// no use. If they are wrong in any other way, that costs time and nothing else.
    pub fn learn(&mut self, bytes: &[u8]) -> bool {
        let Some(functions) = saved::read(bytes) else { return false };
        self.saved_index = functions.iter().zip(0..).map(|(f, i)| (f.function, i)).collect();
        self.saved = functions.into_iter().map(|f| (f, Recall::NotYet)).collect();
        true
    }

    /// If the function at `i` in `saved` has the same code as then, use what is known of it.
    fn recall(&mut self, cpu: &mut Cpu, i: usize) {
        let (saved, recall) = &mut self.saved[i];
        if *recall != Recall::NotYet {
            return;
        }
        match Reader::new(cpu).hash(&saved.ranges) {
            _ if self.trusting => *recall = Recall::Right,
            Some(hash) if hash == saved.hash => *recall = Recall::Right,
            Some(_) => {
                *recall = Recall::Wrong;
                return;
            }
            None => return,
        }
        self.profile.recall(saved, FEW);
        self.worthy.extend(saved.entries.iter().map(|e| (e.0, saved.function)));
        self.left.extend(saved.entries.iter().filter(|e| e.1).map(|e| (e.0, ())));
        self.idle.extend(saved.idle.iter().map(|&(pc, round)| (pc, round.into())));
        for &(pc, met) in &saved.accesses {
            let missed = self.accesses.entry(pc).or_default();
            missed.ram |= met & 1 != 0;
            missed.flash |= met & 2 != 0;
            missed.other |= met & 4 != 0;
            missed.settled |= met;
        }
    }

    /// Take the host code of an earlier session, with the same rules as for [`Translator::learn`].
    /// It is only used together with what was learned in that session or a later one.
    pub fn take_code(&mut self, bytes: Vec<u8>) -> bool {
        let key = self.compiler.as_ref().expect("it is only missing in `compile`").key();
        let Some((store, cells, sites)) = key.and_then(|key| Store::read(bytes, key)) else { return false };
        self.cells = vec![0; cells.len()]; // until the CPU is known
        self.cell_of = cells.into_iter().zip(0..).collect();
        (self.store, self.sites) = (store, sites);
        true
    }

    /// Use the host code of an earlier session for `entry`, if it is right.
    fn load(&mut self, cpu: &mut Cpu, function: u32, entry: u32) -> bool {
        let Some(unit) = self.store.units.get(&entry) else { return false };
        if unit.origin.function != function || self.worthy.get(&entry) != Some(&function) || !self.only.contains(&entry) {
            return false;
        }
        let mut origin = unit.origin.clone();
        self.tables.extend(cpu.find_windows(entry & !1).into_iter().map(|w| (w, ())));
        self.windows = cpu.code.windows;
        let right = origin.windows == places(&self.windows)
            && !origin.ranges.iter().any(|&(start, len)| (0..len).any(|n| self.idle.contains_key(&(start + n * width(start)))));
        let words = if right { self.rely_on(cpu, &mut origin) } else { None };
        let (Some(words), Some(bytes)) = (words, self.store.code(&self.store.units[&entry])) else {
            self.store.units.remove(&entry);
            return false;
        };
        let Some(Ok((code, slot))) = self.compiler.as_mut().map(|c| c.install(bytes)) else {
            self.full = true;
            return false;
        };
        let size = bytes.len();
        self.units.insert(entry, Unit { code: Some(code), _slot: Some(slot), size, words, origin, ..Unit::default() });
        self.cell(cpu, entry);
        self.note_entry(function, entry);
        self.stats.loaded += 1;
        true
    }

    /// Compiled code for `entry` is part of what is saved of `function`.
    fn note_entry(&mut self, function: u32, entry: u32) {
        let left = self.left.contains_key(&entry);
        let entries = self.entries.entry(function).or_default();
        match entries.iter_mut().find(|e| e.0 == entry) {
            Some(known) => known.1 = left,
            None => entries.push((entry, left)),
        }
    }

    /// Did an earlier session know this function? Then it is recalled.
    fn is_known(&mut self, cpu: &mut Cpu, function: u32) -> bool {
        let known = self.saved_index.get(&function).copied();
        known.inspect(|&i| self.recall(cpu, i as usize)).is_some()
    }

    /// Is `pc` in `function` worth compiling by what an earlier session knew?
    fn is_worthy(&self, function: u32, pc: u32) -> bool {
        // a loop is only entered if the function's own code came too late
        let loops = pc != function && self.worthy.contains_key(&function);
        !loops && self.worthy.get(&pc) == Some(&function) && self.only.contains(&pc) && !self.idle.contains_key(&pc)
    }

    /// Give the other thread the next functions, the most urgent first.
    fn choose(&mut self, cpu: &mut Cpu) {
        if !self.wanted.is_empty() {
            self.profile.note_work();
        }
        // where compiling stops the guest, it runs in between
        if self.rest > 0 {
            self.rest -= 1;
            return;
        }
        while self.rest == 0 && !self.full && self.compiler.as_ref().is_some_and(|c| c.waiting < AT_ONCE) {
            // those that the interpreter has to run now
            let work = |w: &(&u32, &u32)| (self.profile.work_in(*w.1), *w.0);
            if let Some((&entry, &function)) = self.wanted.iter().max_by_key(work) {
                self.wanted.remove(&entry);
                if !self.units.contains_key(&entry) {
                    if self.compile(cpu, function, entry, true) {
                        self.first_use(function, entry);
                        self.spread(entry, URGENT);
                    } else {
                        self.worthy.remove(&entry);
                    }
                }
                continue;
            }
            // which needs to know where the windows are
            if !self.aside || self.units.is_empty() {
                return;
            }
            // then those that came next in the earlier session
            let Some(i) = self.ahead.next() else { return };
            self.recall(cpu, i);
            let (saved, recall) = &self.saved[i];
            let entry = saved.function;
            if *recall == Recall::Right && self.worthy.contains_key(&entry) && !self.units.contains_key(&entry) && self.only.contains(&entry)
                && !self.store.units.contains_key(&entry)
                && self.compile(cpu, entry, entry, true)
            {
                self.spread(entry, SPREAD);
            }
        }
    }

    /// Compile no more known functions until the guest had time to run too.
    fn spread(&mut self, entry: u32, share: u64) {
        let cost = self.units.get(&entry).and_then(|u| u.next.as_ref()).map_or(0, |n| n.origin.cost);
        self.rest = cost / share;
    }

    /// The guest comes to compiled code for `entry` for the first time.
    fn first_use(&mut self, function: u32, entry: u32) {
        let unit = self.units.get_mut(&entry).expect("the caller has it");
        unit.used = true;
        if let Some(code) = unit.code {
            self.cells[self.cell_of[&entry] as usize] = code as usize;
        }
        self.note_use(function);
    }

    fn note_use(&mut self, function: u32) {
        if self.used_index.insert(function, ()).is_none() {
            self.used.push(function);
            if let Some(&i) = self.saved_index.get(&function) {
                let from = i as usize + 1;
                self.ahead = from..(from + AHEAD).min(self.saved.len());
            }
        }
    }

    /// What is worth saving of a function. Not what lies in RAM: the guest may have generated
    /// it, and will put something else there the next time.
    fn save(&self, reader: &mut Reader, function: u32) -> Option<Saved> {
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        if !reader.is_rom(function) {
            return None;
        }
        let mut blocks: Vec<_> = self.worthwhile(function).filter(|b| reader.is_rom(b.0)).collect();
        // code in Thumb state apart from other
        blocks.sort_unstable_by_key(|b| (b.0 & 1, b.0));
        for (start, len) in blocks {
            match ranges.last_mut() {
                Some((from, n)) if (start ^ *from) & 1 == 0 && start <= *from + *n * width(start) => {
                    *n = (*n).max((start - *from) / width(start) + len);
                }
                _ => ranges.push((start, len)),
            }
        }
        if ranges.iter().map(|r| r.1).sum::<u32>() > saved::MOST_CODE {
            return None;
        }
        let code = || ranges.iter().flat_map(|&(start, len)| (0..len).map(move |n| start + n * width(start)));
        Some(Saved {
            function,
            hash: reader.hash(&ranges)?,
            entries: self.entries.get(&function)?.iter().filter(|e| reader.is_rom(e.0)).copied().collect(),
            jumps: self.jumps(function).collect(),
            accesses: code().filter_map(|pc| Some((pc, self.accesses.get(&pc)?.settled))).filter(|a| a.1 != 0).collect(),
            idle: code().filter_map(|pc| Some((pc, *self.idle.get(&pc)? as u32))).filter(|i| i.1 <= saved::LONGEST_ROUND).collect(),
            ranges,
        })
    }

    fn cell(&mut self, cpu: &mut Cpu, callee: u32) -> u32 {
        if let Some(&cell) = self.cell_of.get(&callee) {
            return cell;
        }
        let cell = self.cells.len() as u32;
        self.cells.push(self.interpreter);
        self.cell_of.insert(callee, cell);
        cpu.code.cells = self.cells.as_ptr();
        cell
    }
}

/// What of the windows is a constant in compiled code.
fn places(windows: &[Window; 2]) -> [[u32; 3]; 2] {
    windows.map(|w| [w.va, w.pa, w.size])
}

struct Lift<'a, 'c, 'm> {
    cache: &'a mut Translator,
    cpu: &'c mut Cpu<'m>,
    function: u32,
    unit: u32,
    /// Addresses of words that became constants.
    constants: Vec<u32>,
}

impl Context for Lift<'_, '_, '_> {
    fn place(&mut self, place: Place, kind: Kind) -> u32 {
        self.cache.sites.push(Site { place, function: self.function, unit: self.unit, kind });
        self.cache.sites.len() as u32 - 1
    }

    fn cell(&mut self, callee: u32) -> u32 {
        self.cache.cell(self.cpu, callee)
    }

    fn access(&self, pc: u32) -> Access {
        self.cache.access(pc)
    }

    fn trust(&self, pc: u32) -> Trust {
        match self.cache.accesses.get(&pc) {
            None if self.cache.left.contains_key(&self.unit) => Trust::Alone,
            None => Trust::Guess,
            Some(missed) if missed.ram => Trust::Alone,
            Some(_) => Trust::Known,
        }
    }

    fn constant(&mut self, va: u32) -> Option<u32> {
        // a literal in RAM may be a variable
        let page = self.cpu.code_page(va).filter(|p| va & 3 == 0 && !p.writable)?;
        self.constants.push(va);
        // SAFETY: a readable page of 4 KB, and an aligned address in it
        Some(u32::from_le_bytes(unsafe { page.host.add(va as usize & 0xFFC).cast::<[u8; 4]>().read() }))
    }
}

impl Jit for Translator {
    fn ran(&mut self, ran: Ran) {
        self.profile.ran(ran);
    }

    fn enters(&mut self, pc: u32) {
        self.profile.runs(pc);
    }

    fn code(&mut self, cpu: &mut Cpu, pc: u32) -> Option<Code> {
        self.profile.runs(pc);
        while self.compiler.as_ref().is_some_and(|c| c.waiting > 0) {
            let Some(finished) = self.compiler.as_mut().and_then(Compiler::finished) else { break };
            self.install(finished);
        }
        self.choose(cpu);
        let (vain, function, until) = self.vain[target_slot(pc)];
        if vain == pc && function == self.profile.function() && self.profile.work() < until {
            return None;
        }
        if let Some(&round) = self.idle.get(&pc) {
            cpu.watch_rounds(round);
            return None;
        }
        if self.full {
            if !self.levels.is_empty() {
                return None;
            }
            self.full = false;
            self.stats.dropped_all += 1;
            self.drop_all();
            if self.sites.len() >= stored::MOST_SITES as usize {
                self.sites.clear();
                self.store = Store::default(); // it has the old numbers
            }
            self.compiler.as_mut()?.clear();
            cpu.forget_marks();
        }
        cpu.code.targets = self.targets.as_ptr();
        if self.interpreter == 0 {
            self.interpreter = cpu.code.interpreter();
            self.cells.fill(self.interpreter);
            cpu.code.cells = self.cells.as_ptr();
        }
        let function = self.profile.function();
        let compiling = match self.units.get(&pc).map(|u| (u.outdated, u.used)) {
            Some((false, used)) => {
                if !used {
                    self.first_use(function, pc);
                }
                true
            }
            None if self.is_known(cpu, function) && self.load(cpu, function, pc) => {
                self.first_use(function, pc);
                true
            }
            None if self.is_worthy(function, pc) => {
                self.note_use(function);
                self.wanted.insert(pc, function);
                self.choose(cpu);
                true
            }
            _ if self.is_worth_it(pc) && self.compile(cpu, function, pc, self.repeats.contains_key(&pc)) => {
                self.first_use(function, pc);
                true
            }
            _ => false,
        };
        let unit = self.units.get(&pc);
        let Some(code) = unit.and_then(|u| u.code) else {
            if compiling {
                return None; // soon
            }
            // blocks and jumps may be seen again, so look again after a while in any case
            let work = self.profile.work();
            let until = self.wait.get(&pc).copied().unwrap_or(0).max(work + 2_000 / self.haste);
            self.vain[target_slot(pc)] = (pc, self.profile.function(), until);
            return None;
        };
        self.targets[target_slot(pc)] = Target { pc, code: code as usize };
        Some(code)
    }

    fn place(&mut self, id: u32, va: u32) -> Place {
        let site = self.sites[id as usize];
        self.at = Some((id, va));
        match site.kind {
            Kind::One(_) if va == 0 => self.stats.untranslated += 1,
            Kind::One(tried) => {
                self.stats.slow += 1;
                let inside = |w: &Window| va.wrapping_sub(w.va) < w.size;
                let [ram, flash] = &self.windows;
                let missed = self.accesses.entry(site.place.pc).or_default();
                match () {
                    _ if inside(ram) => missed.ram = true,
                    _ if inside(flash) => missed.flash = true,
                    // before the guest has set up its memory, this says nothing
                    _ => missed.other |= ram.size != 0,
                }
                if site.place.poll {
                    self.left.insert(site.unit, ());
                    self.lose(site.unit, COST_EXIT); // it ends there, for the sake of others
                } else if self.access(site.place.pc) != tried {
                    self.lose(site.unit, COST_ONE);
                }
            }
            Kind::Exit => {
                self.stats.exits += 1;
                if !self.idle.contains_key(&va) {
                    self.lose(site.unit, COST_EXIT);
                }
            }
            Kind::Inside | Kind::Call => {}
        }
        site.place
    }

    fn interpret(&mut self, calls: &[Frame], pc: u32, from: Option<u32>) {
        let function = match from {
            Some(id) => {
                let Site { function, place, .. } = self.sites[id as usize];
                self.profile.jumped(function, Jump { at: place.pc, to: pc });
                function
            }
            None => pc,
        };
        self.profile.go_on(calls, function, pc);
        self.levels.push(self.profile.level());
        self.at = None;
    }

    fn left(&self) -> bool {
        self.levels.last().is_some_and(|&(calls, task)| {
            let now = self.profile.level();
            now.0 < calls || now.1 != task
        })
    }

    fn returned(&mut self) {
        if let Some((calls, _)) = self.levels.pop() {
            self.profile.back_to(calls);
        }
    }

    fn came_back(&mut self, next: u32, inside: bool) {
        match self.at.take() {
            Some((id, _)) if inside => {
                let Site { function, place, .. } = self.sites[id as usize];
                self.profile.jumped(function, Jump { at: place.pc, to: next });
                self.profile.go_on(&[], function, next);
            }
            _ => self.profile.arrive(next),
        }
    }

    fn unwound(&mut self, calls: &[Frame], pc: u32) {
        self.levels.clear();
        let Some((id, callee)) = self.at.take() else {
            return self.profile.go_on(calls, self.profile.function(), pc);
        };
        let site = self.sites[id as usize];
        self.profile.go_on(calls, site.function, pc);
        if site.kind == Kind::Call {
            let call = Frame { returns_to: site.place.pc, function: site.function };
            self.profile.go_on(&[call], callee, pc);
        }
    }

    fn changed(&mut self, cpu: &mut Cpu, change: Change) {
        let written = match change {
            Change::Written(range) => range.start & !3..range.end,
            Change::Everything => {
                self.stats.dropped_all += u64::from(!self.units.is_empty());
                return self.drop_all();
            }
        };
        if written.clone().step_by(4).any(|w| self.tables.contains_key(&w)) {
            self.stats.dropped_all += 1;
            self.drop_all();
            return cpu.forget_marks();
        }
        self.drop_written(&written);
        let pages = written.start >> 12..=(written.end - 1) >> 12;
        let words = self.units.values().flat_map(Unit::all_words).chain(self.tables.keys());
        let mut words: Vec<u32> = words.copied().filter(|w| pages.contains(&(w >> 12))).collect();
        words.sort_unstable();
        for page in pages {
            let from = words.partition_point(|w| w >> 12 < page);
            cpu.mark_again(page, words[from..].iter().copied().take_while(|w| w >> 12 == page));
        }
    }

    fn learned(&mut self, cpu: &mut Cpu) -> Vec<u8> {
        let reader = &mut Reader::new(cpu);
        let mut functions: Vec<Saved> = self.used.iter().filter_map(|&f| self.save(reader, f)).collect();
        // what was not used, or is not there now, comes last, and is forgotten first if there
        // is too much
        let new: FxHashMap<u32, ()> = functions.iter().map(|f| (f.function, ())).collect();
        let old = self.saved.iter().filter(|(f, recall)| *recall != Recall::Wrong && !new.contains_key(&f.function));
        functions.extend(old.map(|(f, _)| f.clone()));
        saved::write(&functions)
    }

    fn compiled_code(&mut self, cpu: &mut Cpu) -> Vec<u8> {
        let Some(key) = self.compiler.as_ref().expect("it is only missing in `compile`").key() else { return Vec::new() };
        let reader = &mut Reader::new(cpu);
        let mut entries: Vec<u32> = self.used.iter().filter_map(|f| self.entries.get(f)).flatten().map(|e| e.0).collect();
        entries.extend(&self.store.order);
        let mut seen = FxHashMap::default();
        entries.retain(|&e| seen.insert(e, ()).is_none());
        let units = entries.into_iter().filter_map(|entry| match self.units.get(&entry) {
            Some(unit) if unit.used => {
                let rom = unit.origin.ranges.iter().all(|r| reader.is_rom(r.0));
                // SAFETY: the arena keeps the code of all units, and is readable
                rom.then_some(unit.code).flatten().map(|c| (entry, &unit.origin, unsafe { std::slice::from_raw_parts(c as *const u8, unit.size) }))
            }
            _ => {
                let unit = self.store.units.get(&entry)?;
                Some((entry, &unit.origin, self.store.code(unit)?))
            }
        });
        let mut cells = vec![0; self.cells.len()];
        self.cell_of.iter().for_each(|(&entry, &cell)| cells[cell as usize] = entry);
        stored::write(key, &cells, &self.sites, units)
    }

    fn idle(&mut self, _cpu: &mut Cpu, pc: u32, pa: u32, round: u64) {
        if self.idle.insert(pc, round).is_none() {
            self.vain.fill((0, 0, 0));
            self.drop_written(&(pa..pa + 1));
        }
    }
}
