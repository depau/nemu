//! Execution engine: decoded-block cache and the run loop.
//!
//! Lifted from androettop/c3emu (`crates/c3emu/src/cpu/block.rs`, commit
//! 9b0d3ae2da326e109428f64d8760ea823ee1b648); GPL-3.0-or-later, same project.
//!
//! A block is the straight-line code from an address up to the first instruction
//! that changes the flow (branch, write to pc, SWI, coprocessor access), the end of
//! the 4 KB page, the end of the bus-backed memory window, or the next address with
//! a code hook. It is decoded once into a list of operations (handler + instruction
//! word) and cached by virtual address, checked against the current translation
//! (physical address) and a per-page generation.
//!
//! Self-modifying code: every block marks the physical words it covers; a store
//! into a marked word bumps that page's generation (its blocks are stale) and ends
//! the current block after the storing instruction. So executing a block gives
//! exactly what executing its instructions one by one from memory would.

use std::cell::Cell;

use super::{uc_error, Cpu, Ex, Exit, Ran, Variant, R, BRANCH, JUMPED, LEAVE, POLL, PAGE_BITS, TLB_N, MemType, UNWIND};

/// An operation: the handler for one instruction and its encoding.
pub(super) type OpFn<V> = for<'a, 'c> fn(&'c mut Cpu<'a, V>, u32) -> R<()>;

#[derive(Clone, Copy)]
pub(super) struct Op<V: Variant> {
    f: OpFn<V>,
    raw: u32,
}

pub(super) struct Block<V: Variant> {
    va: u32,
    pa: u32,
    thumb: bool,
    generation: u32,
    epoch: u32,
    /// The first address has code hooks.
    hooked: bool,
    ops: Box<[Op<V>]>,
    /// The block that followed last time: (its address, Cpu::world then, block).
    succ: Cell<(u32, u64, *const Block<V>)>,
}

pub(super) const BLOCKS: usize = 1 << 16;
/// Decoded blocks kept before the whole cache is dropped and rebuilt.
const ARENA_MAX: usize = 1 << 18;
const MAX_OPS: usize = 64;
/// Block starts kept for [`Cpu::recent_blocks`].
pub(super) const RECENT: usize = 256;

/// The state at an earlier poll point. If a later one is the same, with nothing
/// changed in between, the guest is waiting for a device: it repeats the
/// instructions in between until the next poll ([`Cpu::idle_skip`]).
#[derive(Default)]
pub(super) struct Probe {
    regs: [u32; 16],
    pc: u32,
    cpsr: u32,
    thumb: bool,
    icount: u64,
    world: u64,
    slow: u64,
    /// Memory changed since, or an exception was raised.
    pub(super) changed: bool,
    /// Block starts until the state is taken again. The distance doubles each time,
    /// so that a loop of any length fits.
    left: u32,
    distance: u32,
    /// Instructions in the round that was last skipped.
    round: u64,
}

impl Probe {
    /// Something outside the CPU may have changed.
    pub(super) fn restart(&mut self) {
        self.changed = true;
        self.left = 0;
        self.distance = 8;
    }
}

#[inline(always)]
fn slot(va: u32) -> usize {
    ((va >> 1) ^ (va >> 15)) as usize & (BLOCKS - 1)
}

impl<'a, V: Variant> Cpu<'a, V> {
    /// A store through the bus wrote `size` bytes at physical address `pa`: blocks
    /// decoded from there are stale.
    pub(super) fn after_store(&mut self, pa: u32, size: usize) {
        self.stored |= self.bus.mapped(pa);
        // a misaligned store can touch two words
        for word in pa >> 2..=(pa + size as u32 - 1) >> 2 {
            let page = word >> (PAGE_BITS - 2);
            let bit = word & 0x3FF;
            if self.code_words.get(&page).is_some_and(|w| w[(bit >> 5) as usize] >> (bit & 31) & 1 != 0) {
                self.drop_code(page);
            }
        }
        self.memory_changed(pa..pa.saturating_add(size as u32));
        self.bus_changes();
    }

    /// Apply what the bus reports: memory that changed other than by a CPU store, and
    /// host pages that moved.
    fn bus_changes(&mut self) {
        if self.bus.take_remap() {
            self.flush_tlb();
            self.memory_moved();
        }
        for r in self.bus.take_code_changes() {
            self.memory_changed(r.clone());
            for page in r.start >> PAGE_BITS..=(r.end - 1) >> PAGE_BITS {
                if self.code_words.contains_key(&page) {
                    self.drop_code(page);
                }
            }
        }
    }

    #[cold]
    fn drop_code(&mut self, page: u32) {
        self.page_gen[page as usize] = self.page_gen[page as usize].wrapping_add(1);
        self.code_words.remove(&page);
        self.decoded_changed(page);
        self.flow |= LEAVE; // leave the (possibly stale) current block
        self.world += 1;
        self.stat_smc += 1;
    }

    /// The latest distinct block starts, oldest first, at most `n`. Looks back
    /// [`RECENT`] blocks.
    pub fn recent_blocks(&self, n: usize) -> Vec<u32> {
        let mut found = Vec::new();
        for back in 1..=self.recent_at.min(RECENT) {
            let pc = self.recent[(self.recent_at - back) % RECENT];
            if found.len() < n && !found.contains(&pc) {
                found.push(pc);
            }
        }
        found.reverse();
        found
    }

    pub fn clear_recent_blocks(&mut self) {
        self.recent_at = 0;
    }

    /// Forget every decoded block (hooks changed).
    pub(super) fn flush_blocks(&mut self) {
        self.everything_changed();
        self.epoch = self.epoch.wrapping_add(1);
        self.world += 1;
    }

    #[inline(always)]
    fn valid(&self, b: &Block<V>) -> bool {
        b.thumb == self.thumb && b.epoch == self.epoch && b.generation == self.page_gen[(b.pa >> PAGE_BITS) as usize]
    }

    /// nemu: read one instruction word at `pa`, Err when its physical page is
    /// unmapped at the bus (replaces the c3emu page_ptr fetch).
    fn fetch_word(&mut self, pa: u32, thumb: bool) -> Result<u32, uc_error> {
        if thumb {
            let pa = super::lane::<V>(pa, 2);
            Ok(self.bus_read8(pa)? as u32 | (self.bus_read8(pa.wrapping_add(1))? as u32) << 8)
        } else {
            self.bus_read32(pa)
        }
    }

    fn bus_read8(&mut self, pa: u32) -> Result<u8, uc_error> {
        self.bus_mut().read8(pa)
    }

    fn bus_read32(&mut self, pa: u32) -> Result<u32, uc_error> {
        self.bus_mut().read32(pa)
    }

    /// The block at pc (decoding it if needed), `prev` the block that ran before (its
    /// successor link is tried first and updated). Err: prefetch abort / unmapped.
    /// Blocks live in the arena until it is dropped as a whole (here, and only when
    /// no block is running), so the pointers stay valid meanwhile.
    fn block(&mut self, prev: &mut *const Block<V>) -> R<*const Block<V>> {
        let va = self.pc;
        if !prev.is_null() {
            // nothing that could invalidate the link happened since (TLB flush, code
            // overwritten, hooks changed): the address alone identifies the block
            let (sva, world, sb) = unsafe { (**prev).succ.get() };
            if sva == va && world == self.world && unsafe { (*sb).thumb } == self.thumb {
                self.stat_chained += 1;
                return Ok(sb);
            }
        }
        let pa = self.translate_fetch(va)?;
        let s = slot(va);
        let mut b = self.blocks[s];
        if b.is_null() || unsafe { (*b).va != va || (*b).pa != pa } || !self.valid(unsafe { &*b }) {
            self.stat_decodes += 1;
            if self.arena.len() >= ARENA_MAX {
                self.blocks.fill(std::ptr::null());
                self.arena.clear();
                *prev = std::ptr::null();
            }
            let nb = Box::new(self.decode_block(va, pa));
            b = &*nb as *const Block<V>;
            self.arena.push(nb);
            self.blocks[s] = b;
        }
        if !prev.is_null() {
            unsafe { (**prev).succ.set((va, self.world, b)) };
        }
        Ok(b)
    }

    /// Translate the fetch of the instruction at `va` (MMU permissions for
    /// execution follow the read permission), with unmapped hooks.
    // nemu: lifted structure kept close to upstream c3emu for review fidelity;
    // question_mark/collapsible lints are noise against that goal.
    #[allow(clippy::question_mark)]
    fn translate_fetch(&mut self, va: u32) -> R<u32> {
        let e = self.tlb[(va >> PAGE_BITS) as usize & (TLB_N - 1)];
        if e.vpn == self.tag(va) && e.perm & self.rd_perm != 0 && !e.read.is_null() {
            self.note_fetch(va, e.domain);
            return Ok(e.pa | (va & 0xFFF));
        }
        loop {
            match self.translate(va, self.rd_perm, true) {
                Ok(pa) => {
                    if self.bus_mapped(pa) {
                        return Ok(pa);
                    }
                    // try the unmapped hooks (they may map the page)
                    if !self.unmapped(MemType::FETCH_UNMAPPED, pa as u64, 4, 0) {
                        return Err(Ex::Err(uc_error::FETCH_UNMAPPED));
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn decode_block(&mut self, va: u32, pa: u32) -> Block<V> {
        let thumb = self.thumb;
        let w = if thumb { 2 } else { 4 };
        let mut ops = Vec::with_capacity(16);
        let mut off = 0u32;
        let first_va = va;
        // the next virtual page may be anywhere in memory
        while (pa & 0xFFF) + off + w <= 4096 && ops.len() < MAX_OPS {
            let a = first_va.wrapping_add(off);
            if !ops.is_empty() && self.has_addr_hook(a) {
                break; // hooked addresses start their own block
            }
            let raw = match self.fetch_word(pa.wrapping_add(off), thumb) {
                Ok(r) => r,
                Err(_) => break, // unmapped mid-page: the block ends here
            };
            let (f, ends): (OpFn<V>, bool) = if thumb {
                (super::thumb::decode(raw as u16), super::thumb::ends_block(raw as u16))
            } else {
                (super::arm::decode(raw), super::arm::ends_block(raw))
            };
            ops.push(Op { f, raw });
            off += w;
            if ends {
                break;
            }
        }
        for word in pa >> 2..=(pa + off).wrapping_sub(1) >> 2 {
            let page = word >> (PAGE_BITS - 2);
            let tlb = &mut self.tlb;
            let words = self.code_words.entry(page).or_insert_with(|| {
                // from now on stores to this page take the slow path, which checks for code
                for e in tlb.iter_mut().filter(|e| e.pa == page << PAGE_BITS) {
                    e.write = std::ptr::null_mut();
                }
                Box::new([0; 32])
            });
            words[(word >> 5 & 31) as usize] |= 1 << (word & 31);
        }
        self.decoded_changed(pa >> PAGE_BITS);
        Block {
            va,
            pa,
            thumb,
            generation: self.page_gen[(pa >> PAGE_BITS) as usize],
            epoch: self.epoch,
            hooked: self.has_addr_hook(va),
            ops: ops.into_boxed_slice(),
            succ: Cell::new((0, u64::MAX, std::ptr::null())),
        }
    }

    /// Run from `begin` (bit 0 = Thumb) until `until` (0 = forever), `timeout`
    /// microseconds (c3emu-compat: ignored — nemu is icount-driven, see the
    /// module doc), `count` instructions (0 = no limit), WFI, or emu_stop.
    ///
    /// nemu: `until` tolerates a 0x1 bit (the Thumb selector of `begin`) —
    /// the comparison masks it, keeping c3emu behaviour (a Thumb `until` was
    /// already masked).
    #[allow(clippy::collapsible_if)] // lifted structure, kept for upstream fidelity
    pub fn run(&mut self, begin: u64, until: u64, timeout: u64, count: usize) -> Result<(), uc_error> {
        self.stop = false;
        self.err = None;
        self.wfi = false;
        self.at_poll_point |= begin as u32 != self.pc | self.thumb as u32;
        self.thumb = begin & 1 != 0;
        self.pc = begin as u32 & !1;
        // the caller may have changed devices and memory
        self.bus_changes();
        self.probe.restart();
        let _ = timeout; // nemu: wall-clock timeouts are the driver's job
        self.limit = if count > 0 { self.insn_limit.min(self.icount + count as u64) } else { self.insn_limit };
        self.until = until as u32 & !1;
        self.polled = false;
        self.run_loop(None);
        if let Some(panic) = self.code.panic.take() {
            std::panic::resume_unwind(panic);
        }
        match self.err.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// The loop of [`Cpu::run`]. Inside compiled code, `callee` is where the function that
    /// starts at pc returns to: the loop also ends there. It returns what a compiled function
    /// would, see jit.rs.
    #[inline(never)] // inside `run` it takes 6 % more host instructions
    pub(super) fn run_loop(&mut self, callee: Option<u32>) -> u32 {
        let mut first = callee.is_none();
        let mut starts = callee.is_some();
        let trace_all = !self.all_code_hooks.is_empty();
        let mut prev: *const Block<V> = std::ptr::null();
        'run: loop {
            if self.stop || self.pc == self.until || self.icount >= self.limit && (self.at_poll_point || self.single) {
                break;
            }
            if let Some(end) = callee.filter(|_| !starts).and_then(|ret| self.callee_ended(ret)) {
                return end;
            }
            starts = false;
            let blk = match self.block(&mut prev) {
                // SAFETY: the arena is only dropped by self.block(), not while a block runs
                Ok(b) => {
                    prev = b;
                    unsafe { &*b }
                }
                Err(e) => {
                    if self.exception(e) {
                        self.stop = true;
                        break;
                    }
                    first = false;
                    continue;
                }
            };
            self.stat_blocks += 1;
            let pc0 = self.pc;
            let w = if blk.thumb { 2 } else { 4 };
            self.recent[self.recent_at % RECENT] = pc0;
            self.recent_at += 1;
            if self.at_poll_point && !self.polled && self.icount >= self.poll_at && !self.block_hooks.is_empty() {
                let world = self.world;
                self.run_block_hooks(blk.ops.len() as u32 * w);
                if self.stop {
                    break;
                }
                if self.pc != pc0 || self.flow != 0 {
                    self.flow = 0;
                    first = false;
                    continue;
                }
                if self.world != world {
                    continue; // the block may be stale
                }
            }
            if self.idle_skip && self.at_poll_point && self.skip_idle() {
                first = false;
                self.found_idle(blk.pa, self.probe.round);
                continue;
            }
            if self.jit.is_some() && self.at_poll_point && !self.single {
                if let Some(code) = self.compiled() {
                    first = false;
                    prev = std::ptr::null();
                    if !self.enter(code) {
                        if callee.is_some() {
                            break;
                        }
                        self.unwound();
                    }
                    continue;
                }
            }
            if !first && (blk.hooked || trace_all) && self.code_hooks(pc0, w) {
                if self.stop {
                    break;
                }
                self.flow &= !JUMPED;
                continue;
            }
            first = false;
            self.flow = 0;
            self.polled = false;
            let mut pc = pc0;
            let ops = if self.single { &blk.ops[..1] } else { &blk.ops[..] };
            for (n, op) in ops.iter().enumerate() {
                // before the hook dispatch: `code_hooks` compares `self.pc` with the
                // dispatched `pc` to notice a hook that moved it, so at n > 0 it must
                // already hold this instruction's address, not the previous one's
                self.pc = pc;
                if trace_all && n > 0 && self.code_hooks(pc, w) {
                    if self.stop {
                        break 'run;
                    }
                    self.flow &= !JUMPED;
                    continue 'run;
                }
                let r = (op.f)(self, op.raw);
                self.icount += 1;
                if let Err(e) = r {
                    self.flow = 0;
                    self.at_poll_point = true;
                    self.stop |= self.exception(e);
                    self.report(blk, pc0, n + 1, 0);
                    continue 'run;
                }
                if self.flow != 0 {
                    self.pc = if self.flow & JUMPED != 0 { self.next } else { pc.wrapping_add(w) };
                    self.at_poll_point = self.flow & POLL != 0;
                    let flow = std::mem::take(&mut self.flow);
                    self.report(blk, pc0, n + 1, flow);
                    continue 'run;
                }
                pc = pc.wrapping_add(w);
            }
            self.pc = pc;
            self.at_poll_point = false;
            self.report(blk, pc0, ops.len(), 0);
        }
        UNWIND
    }

    /// Make the poll that is due at pc.
    pub(super) fn run_block_hooks(&mut self, size: u32) {
        let hs = self.block_hooks.clone();
        let pc = self.pc;
        self.flow = 0;
        self.polled = true;
        self.clear_suspect();
        for h in hs {
            (h.borrow_mut())(self, pc as u64, size);
        }
        self.bus_changes();
        self.probe.restart();
        self.polled &= self.pc == pc;
    }

    /// Tell the JIT that the first `len` instructions of `blk` ran.
    #[inline(always)]
    fn report(&mut self, blk: &Block<V>, pc: u32, len: usize, flow: u8) {
        if let Some(jit) = &mut self.jit {
            self.code.interpreted += len as u64;
            jit.ran(Ran {
                start: pc | blk.thumb as u32,
                len: len as u32,
                last: blk.ops[len - 1].raw,
                next: self.pc | self.thumb as u32,
                exit: match flow & (JUMPED | BRANCH) {
                    0 => Exit::Fall,
                    JUMPED => Exit::Jump,
                    _ => Exit::Branch,
                },
                lr: self.regs[14],
            });
        }
    }

    /// At a poll point: if the guest is in a loop that changes nothing, count whole
    /// rounds of it up to the next poll without running them. True if it did.
    ///
    /// Device registers can only be read through the slow path, and devices only act at
    /// polls, so the rounds left out would all have been the same.
    #[inline(always)]
    fn skip_idle(&mut self) -> bool {
        let p = &mut self.probe;
        if self.pc == p.pc && !p.changed && self.regs == p.regs && self.cpsr == p.cpsr && self.thumb == p.thumb
            && self.world == p.world && self.stat_slow == p.slow && self.icount > p.icount
        {
            let round = self.icount - p.icount;
            p.round = round;
            // a poll is due at the first poll point at or after poll_at
            let rounds = self.poll_at.min(self.limit).saturating_sub(self.icount) / round;
            p.changed = true; // no second time before the next poll
            p.left = u32::MAX;
            self.icount += rounds * round;
            self.skipped += rounds * round;
            return rounds > 0;
        }
        if p.left == 0 {
            *p = Probe {
                regs: self.regs,
                pc: self.pc,
                cpsr: self.cpsr,
                thumb: self.thumb,
                icount: self.icount,
                world: self.world,
                slow: self.stat_slow,
                changed: false,
                left: p.distance,
                distance: p.distance.saturating_mul(2),
                round: p.round,
            };
        } else {
            p.left -= 1;
        }
        false
    }

    /// An instruction did not complete normally (pc = that instruction). Returns true
    /// if the run must end.
    pub(super) fn exception(&mut self, e: Ex) -> bool {
        self.probe.changed = true;
        match e {
            Ex::Wfi => {
                self.pc = self.pc.wrapping_add(4); // mcr: ARM
                self.wfi = true;
                true
            }
            Ex::Swi => {
                self.pc = self.pc.wrapping_add(if self.thumb { 2 } else { 4 });
                self.intr(2);
                false
            }
            Ex::Bkpt => {
                self.intr(7);
                false
            }
            Ex::DataAbort => {
                self.intr(4);
                false
            }
            Ex::PrefetchAbort => {
                self.intr(3);
                false
            }
            Ex::Undef => {
                let hs = self.invalid_hooks.clone();
                let n = hs.len();
                for h in hs {
                    if (h.borrow_mut())(self) {
                        return false;
                    }
                }
                if n > 0 {
                    self.err = Some(uc_error::INSN_INVALID);
                    true
                } else {
                    // nemu: fork lesson (rm561 uses CP14 trace config at
                    // 0xF0DAB144 in a loop): with no invalid-instruction
                    // hook, skip the undefined instruction instead of
                    // failing the run, advancing pc past it.
                    self.pc = self.pc.wrapping_add(if self.thumb { 2 } else { 4 });
                    self.wfi = false;
                    false
                }
            }
            Ex::Err(e) => {
                self.err = Some(e);
                true
            }
        }
    }
}
