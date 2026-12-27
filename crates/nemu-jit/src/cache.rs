//! The code cache: which functions are compiled, when, and what makes them stale.

use std::ops::Range;
use std::time::Instant;

use nemu_cpu_arm926::fxhash::FxHashMap;
use nemu_cpu_arm926::jit::{target_slot, Change, Code, Frame, Place, Target, Window, FLASH, NO_TARGET, RAM, TARGETS};
use nemu_cpu_arm926::{Cpu, Jit, Ran};

use crate::cranelift::{Compiler, Finished};
use crate::function::{shape, Hints, Op, COST_FUNCTION};
use crate::lift::{lift, Access, Context, Kind, Trust};
use crate::profile::{Block, Jump, Profile};

/// What the interpreter needs for an instruction more than compiled code, in ns, with
/// following the functions and the short runs between compiled code. Chosen by measuring.
/// If another thread generates the code, that time is only partly lost.
const SAVED: u64 = 8;
const SAVED_ASIDE: u64 = 32;
/// What it costs to leave compiled code for good, and for one instruction.
const COST_EXIT: u64 = 1_000;
const COST_ONE: u64 = 30;
/// Blocks that ran less often are exits.
const FEW: u64 = 8;
/// A function is compiled again at most that many times for each entry.
const REPEATS: u32 = 6;

/// A place in compiled code that calls back into Rust.
#[derive(Clone, Copy)]
struct Site {
    place: Place,
    function: u32,
    /// The entry of the unit it is in.
    unit: u32,
    kind: Kind,
}

/// Compiled code for one entry.
#[derive(Default)]
struct Unit {
    /// Its code, or None if the first is still being generated.
    code: Option<Code>,
    /// Physical words it was made from.
    words: Vec<u32>,
    cost: u64,
    /// Estimated time lost to exits since it was compiled.
    lost: u64,
    /// It is time for a better version. This one runs until that is there.
    outdated: bool,
    next: Option<Next>,
}

/// A version that is being generated.
struct Next {
    number: u64,
    words: Vec<u32>,
    cost: u64,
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
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub compiled: u64,
    pub again: u64,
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
    /// Open calls when the interpreter took over in compiled code, innermost last.
    levels: Vec<(usize, u64)>,
    /// The arena is full: drop everything as soon as no code runs.
    full: bool,
    /// Generate code on another thread, while the interpreter goes on.
    pub aside: bool,
    /// Compile as if it took that many times less, for tests. 1 is right.
    pub haste: u64,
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
            levels: Vec::new(),
            full: false,
            aside: true,
            haste: 1,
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
        stale.into_iter().for_each(|entry| self.drop_unit(entry));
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
        if unit.lost > unit.cost << repeats && repeats < REPEATS {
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
        let few = if self.haste > 1 { 1 } else { FEW };
        for (start, seen) in self.profile.blocks_of(function).filter(|(_, s)| s.runs >= few) {
            let width = if start & 1 != 0 { 2 } else { 4 };
            hints.ran.extend((0..seen.len).map(|n| (start + n * width, ())));
        }
        if let Some(known) = self.profile.known(function) {
            let mut jumps: Vec<_> = known.jumps.iter().map(|(j, n)| (*j, *n)).collect();
            jumps.sort_unstable_by_key(|(j, n)| (std::cmp::Reverse(*n), j.to));
            for (jump, _) in jumps {
                hints.targets.entry(jump.at).or_default().push(jump.to);
            }
        }
        hints
    }

    /// Compile what is known of the function from `entry` on. True if that has begun.
    fn compile(&mut self, cpu: &mut Cpu, entry: u32) -> bool {
        let begin = Instant::now();
        let function = self.profile.function();
        self.tables.extend(cpu.find_windows(entry & !1).into_iter().map(|w| (w, ())));
        self.windows = cpu.code.windows;
        let mut hints = self.hints(function);
        // the CPU is about to run it
        hints.ran.insert(entry, ());
        let windows = self.windows;
        let mut pages: FxHashMap<u32, Option<(u32, *const u8)>> = FxHashMap::default();
        let idle = &self.idle;
        let shape = {
            let mut fetch = |pc: u32| {
                let at = pc & !1;
                // address 0 ends a run
                if at == 0 || cpu.is_hooked(at) || idle.contains_key(&pc) || pc & 3 == 2 {
                    return None;
                }
                let page = *pages.entry(at >> 12).or_insert_with(|| cpu.code_page(at).map(|p| (p.pa, p.host)));
                let (_, host) = page?;
                // SAFETY: a readable page of 4 KB, and aligned addresses in it
                unsafe {
                    let p = host.add(at as usize & 0xFFF);
                    Some(if pc & 1 != 0 { u16::from_le_bytes(p.cast::<[u8; 2]>().read()).into() } else { u32::from_le_bytes(p.cast::<[u8; 4]>().read()) })
                }
            };
            shape(entry, &hints, &mut fetch)
        };
        let Some(shape) = shape else {
            // not now: its page may come back
            self.wait.insert(entry, self.profile.work() * 2);
            return false;
        };
        let wait = shape.cost / self.saved();
        if !self.repeats.contains_key(&entry) && self.profile.work() < wait {
            self.wait.insert(entry, wait);
            return false;
        }
        let mut compiler = self.compiler.take().expect("it is only missing below");
        let mut context = Lift { cache: self, cpu, function, unit: entry, constants: Vec::new() };
        let translated = compiler.build(|e| lift(e, &mut context, &shape, &hints, &windows, function));
        let constants = context.constants;
        self.stats.translate_ns += begin.elapsed().as_nanos() as u64;
        let (number, finished) = compiler.start(translated, self.aside);
        self.compiler = Some(compiler);

        let mut words: Vec<u32> = constants;
        for op in shape.blocks.iter().flat_map(|b| &b.ops) {
            let Op { pc, .. } = *op;
            let (pa, _) = pages[&((pc & !1) >> 12)].expect("it was read");
            words.push((pa | pc & 0xFFC) & !3);
        }
        words.sort_unstable();
        words.dedup();
        cpu.mark(words.iter().copied());
        for (&page, _) in pages.iter().filter(|p| p.1.is_some()) {
            self.tables.extend(cpu.mark_translation(page << 12).into_iter().map(|w| (w, ())));
        }
        let unit = self.units.entry(entry).or_default();
        unit.outdated = false;
        unit.next = Some(Next { number, words, cost: shape.cost });
        self.started.insert(number, entry);
        self.profile.pay(function, wait);
        self.cell(cpu, entry);

        self.stats.compiled += 1;
        self.stats.guest_instructions += shape.blocks.iter().map(|b| b.ops.len() as u64).sum::<u64>();
        self.stats.estimated_ns += shape.cost;
        if let Some(finished) = finished {
            self.install(finished);
        }
        true
    }

    /// Put generated code to use, unless what it was made from has changed since.
    fn install(&mut self, finished: Finished) {
        self.stats.compile_ns += finished.time.as_nanos() as u64;
        let Some(entry) = self.started.remove(&finished.number) else { return };
        let Some(unit) = self.units.get_mut(&entry) else { return };
        let Some(next) = unit.next.take_if(|n| n.number == finished.number) else { return };
        let Some(code) = self.compiler.as_mut().and_then(|c| c.install(&finished.code)) else {
            self.full = true;
            return;
        };
        (unit.code, unit.words, unit.cost, unit.lost) = (Some(code), next.words, next.cost, 0);
        self.cells[self.cell_of[&entry] as usize] = code as usize;
        let target = &mut self.targets[target_slot(entry)];
        if target.pc == entry {
            target.code = code as usize;
        }
        self.stats.host_bytes += finished.code.len() as u64;
    }

    fn cell(&mut self, cpu: &mut Cpu, callee: u32) -> u32 {
        if let Some(&cell) = self.cell_of.get(&callee) {
            return cell;
        }
        let cell = self.cells.len() as u32;
        self.interpreter = cpu.code.interpreter();
        self.cells.push(self.interpreter);
        self.cell_of.insert(callee, cell);
        cpu.code.cells = self.cells.as_ptr();
        cell
    }
}

struct Lift<'a, 'c, 'm> {
    cache: &'a mut Translator,
    cpu: &'c mut Cpu<'m>,
    function: u32,
    unit: u32,
    /// Physical addresses of words that became constants.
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
        self.constants.push(page.pa | va & 0xFFC);
        self.cache.tables.extend(self.cpu.mark_translation(va).into_iter().map(|w| (w, ())));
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
            self.sites.clear();
            self.compiler.as_mut()?.clear();
            cpu.forget_marks();
        }
        cpu.code.targets = self.targets.as_ptr();
        let known = self.units.get(&pc).is_some_and(|u| !u.outdated);
        let compiling = known || self.is_worth_it(pc) && self.compile(cpu, pc);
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
                    _ => missed.other = true,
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
        for page in written.start >> 12..=(written.end - 1) >> 12 {
            let words = self.units.values().flat_map(Unit::all_words).chain(self.tables.keys());
            let words: Vec<u32> = words.copied().filter(|w| w >> 12 == page).collect();
            cpu.mark_again(page, words);
        }
    }

    fn idle(&mut self, _cpu: &mut Cpu, pc: u32, pa: u32, round: u64) {
        if self.idle.insert(pc, round).is_none() {
            self.vain.fill((0, 0, 0));
            self.drop_written(&(pa..pa + 1));
        }
    }
}
