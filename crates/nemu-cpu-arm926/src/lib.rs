//! ARM926EJ-S (ARMv5TE) interpreter core, and as a compile-time [`Variant`] of it the
//! big-endian ARM7TDMI (ARMv4T).
//!
//! Lifted from androettop/c3emu (`crates/c3emu/src/cpu/mod.rs`, commit
//! 9b0d3ae2da326e109428f64d8760ea823ee1b648) into nemu; GPL-3.0-or-later,
//! same project. Adaptations for nemu are marked `// nemu:` in the code:
//! * physical memory lives behind the `Bus` trait (owned by the Cpu as
//!   `Box<dyn Bus>`) instead of owned RAM pages — nemu-core plugs its own
//!   bus later; the in-crate `RamBus` provides the c3emu behaviour for
//!   tests and simple machines;
//! * the TLB fast host-pointer paths are gone (the bus owns the memory),
//!   replaced by the O(1) generation-tag flush from the lori47 fork
//!   (`tlb_tag_base`, folded into the entry tags);
//! * an UNDEF with no invalid-instruction hook skips the instruction
//!   (pc advances past it) instead of failing the run — the lori47 fork
//!   found S40 firmware configuring CP14 trace registers in a loop that
//!   only terminates if pc advances;
//! * unaligned LDR/LDRH rotate the loaded value per the ARMv5 contract
//!   (see `ld32` / `ld16`).
//!
//! Execution contract (deterministic "icount clock"): every retired
//! instruction increments `icount` by exactly one, in decode order,
//! regardless of the memory behind the bus; there is no wall-clock model.
//! Timers are therefore paused/advanced exactly by icount deltas: a machine
//! layer runs `Ns` instructions, then services its devices for those `Ns`
//! ticks. `run()` returns at the first poll point (see `Cpu::poll_at`) after
//! `count` instructions when given, when pc reaches `until`, on WFI (pc at the next instruction), on `emu_stop`, or
//! when an interrupt is pending and IRQs unmask.
//!
//! Where the code depends on Unicorn/QEMU behaviour, the same is done here:
//! * the code hook of the instruction a run begins at does not run; a code
//!   hook that moves pc or calls emu_stop prevents its instruction from
//!   running;
//! * SWI / BKPT / aborts go to the interrupt hooks *without* the
//!   architectural exception entry (pc = next instruction for SWI, the
//!   faulting one otherwise); execution continues at whatever pc the hook
//!   left;
//! * WFI (mcr p15,0,rd,c7,c0,4) ends the run with pc at the next instruction;
//! * mem_read / mem_write take physical addresses; a write to pc selects
//!   Thumb by bit 0.

use std::cell::RefCell;
use std::marker::PhantomData;
use crate::fxhash::FxHashMap as HashMap;
use std::rc::Rc;

mod arm;
mod block;
pub mod fxhash;
pub mod jit;
mod thumb;
mod variant;
mod snapshot;

pub use snapshot::Arm7Snapshot;
#[cfg(feature = "snapshot-schema")]
pub use snapshot::snapshot_schema;
mod snapshot_arm926;
pub use snapshot_arm926::Arm926Snapshot;

#[cfg(test)]
mod tests;

pub mod bus;
pub use bus::{Bus, RamBus};
pub use jit::{Exit, Jit, Ran, UNWIND};
use variant::lane;
pub use variant::{Arm7tdmiBe, Arm926, Variant};

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum uc_error {
    OK,
    NOMEM,
    ARG,
    READ_UNMAPPED,
    WRITE_UNMAPPED,
    FETCH_UNMAPPED,
    INSN_INVALID,
    EXCEPTION,
}

impl std::fmt::Display for uc_error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for uc_error {}

/// Register ids (same numbers as Unicorn's ARM ids).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reg(pub i32);

impl From<Reg> for i32 {
    fn from(r: Reg) -> i32 {
        r.0
    }
}

pub struct RegisterARM;

impl RegisterARM {
    pub const CPSR: Reg = Reg(3);
    pub const LR: Reg = Reg(10);
    pub const PC: Reg = Reg(11);
    pub const SP: Reg = Reg(12);
    pub const SPSR: Reg = Reg(13);
    pub const R0: Reg = Reg(66);
    pub const R1: Reg = Reg(67);
    pub const R2: Reg = Reg(68);
    pub const R3: Reg = Reg(69);
    pub const R4: Reg = Reg(70);
    pub const R5: Reg = Reg(71);
    pub const R6: Reg = Reg(72);
    pub const R7: Reg = Reg(73);
    pub const R8: Reg = Reg(74);
    pub const R9: Reg = Reg(75);
    pub const R10: Reg = Reg(76);
    pub const R11: Reg = Reg(77);
    pub const R12: Reg = Reg(78);
    pub const R13: Reg = Reg(12);
    pub const R14: Reg = Reg(10);
    pub const R15: Reg = Reg(11);
}

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemType {
    READ,
    WRITE,
    FETCH,
    READ_UNMAPPED,
    WRITE_UNMAPPED,
    FETCH_UNMAPPED,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookType(pub i32);

impl HookType {
    pub const MEM_READ_UNMAPPED: HookType = HookType(16);
    pub const MEM_WRITE_UNMAPPED: HookType = HookType(32);
    pub const MEM_FETCH_UNMAPPED: HookType = HookType(64);
    pub const MEM_UNMAPPED: HookType = HookType(16 | 32 | 64);
    pub const MEM_READ: HookType = HookType(1 << 10);
    pub const MEM_WRITE: HookType = HookType(1 << 11);
}

impl std::ops::BitOr for HookType {
    type Output = HookType;
    fn bitor(self, o: HookType) -> HookType {
        HookType(self.0 | o.0)
    }
}

pub struct Prot;

impl Prot {
    pub const ALL: u32 = 7;
}

pub type UcHookId = usize;

type CodeCb<'a, V> = Rc<RefCell<dyn FnMut(&mut Cpu<'a, V>, u64, u32) + 'a>>;
type IntrCb<'a, V> = Rc<RefCell<dyn FnMut(&mut Cpu<'a, V>, u32) + 'a>>;
type InvalidCb<'a, V> = Rc<RefCell<dyn FnMut(&mut Cpu<'a, V>) -> bool + 'a>>;
type MemCb<'a, V> = Rc<RefCell<dyn FnMut(&mut Cpu<'a, V>, MemType, u64, usize, i64) -> bool + 'a>>;

enum Hook<'a, V: Variant> {
    /// Code hook on [begin, end] (begin > end: every instruction).
    Code(u64, u64, CodeCb<'a, V>),
    Block(CodeCb<'a, V>),
    Intr(IntrCb<'a, V>),
    Invalid(InvalidCb<'a, V>),
    /// Memory hook: (HookType bits, begin, end) — on virtual addresses.
    Mem(i32, u64, u64, MemCb<'a, V>),
}

/// Why an instruction did not complete normally.
pub(crate) enum Ex {
    Undef,
    Swi,
    Bkpt,
    DataAbort,
    PrefetchAbort,
    Wfi,
    Err(uc_error),
}

pub(crate) type R<T> = Result<T, Ex>;

const PAGE_BITS: u32 = 12;
pub(crate) const PAGES: usize = 1 << (32 - PAGE_BITS);
const TLB_N: usize = 4096;
/// TLB permission bits.
pub(crate) const P_PR: u8 = 1;
pub(crate) const P_PW: u8 = 2;
pub(crate) const P_UR: u8 = 4;
pub(crate) const P_UW: u8 = 8;

#[derive(Clone, Copy)]
#[repr(C)]
struct Tlb {
    /// Virtual page number of the entry, or-ed with the flush generation tag.
    vpn: u32,
    /// Physical page base.
    pa: u32,
    perm: u8,
    domain: u8,
    /// The page in host memory, or null: loads take the bus.
    read: *const u8,
    /// The same for stores. Also null if code was decoded from the page.
    write: *mut u8,
}

const NO_TAG: u32 = u32::MAX;
const TLB_INVALID: Tlb =
    Tlb { vpn: NO_TAG, pa: 0, perm: 0, domain: 0, read: std::ptr::null(), write: std::ptr::null_mut() };

/// Where one TLB entry's translation came from.
#[derive(Clone, Copy, Default)]
struct Source {
    domain: u8,
    /// A section or large page: more than one TLB entry can come from it.
    big: bool,
}

/// What the TLB may hold since the last flush, so that a change of one address or
/// domain drops only what it affects. May name more than is there, never less.
#[derive(Default)]
struct Cached {
    /// By domain: the slots filled. [`MANY_SLOTS`] long means there may be others.
    slots: [Vec<u16>; 16],
    /// By domain, a bit: code was fetched through it.
    code_domains: u16,
    /// By virtual megabyte, a bit: entries from sections or large pages.
    big: Megabytes,
    /// By virtual megabyte, a bit: code was fetched from it.
    code: Megabytes,
}

const MANY_SLOTS: usize = 64;

/// A set of virtual megabytes.
struct Megabytes([u64; 64]);

impl Default for Megabytes {
    fn default() -> Self {
        Self([0; 64])
    }
}

impl Megabytes {
    fn insert(&mut self, va: u32) {
        self.0[(va >> 26) as usize] |= 1 << (va >> 20 & 63);
    }

    fn contains(&self, va: u32) -> bool {
        self.0[(va >> 26) as usize] >> (va >> 20 & 63) & 1 != 0
    }

    fn remove(&mut self, va: u32) {
        self.0[(va >> 26) as usize] &= !(1 << (va >> 20 & 63));
    }
}

/// Bits of [`Cpu::flow`]: the current instruction changed the flow (a new block starts).
const JUMPED: u8 = 1;
/// Leave the current block after this instruction (stop request, interrupt, code
/// overwritten), continuing at the next instruction.
const LEAVE: u8 = 2;
/// With [`JUMPED`]: devices may be polled at the target, see [`Cpu::poll_at`].
const POLL: u8 = 4;
/// With [`JUMPED`]: by a direct branch without link.
const BRANCH: u8 = 8;

/// Condition-code table: bit `nzcv` of COND[cond] is set when `cond` passes.
const COND: [u16; 16] = {
    let mut t = [0u16; 16];
    let mut f = 0;
    while f < 16 {
        let (n, z, c, v) = (f & 8 != 0, f & 4 != 0, f & 2 != 0, f & 1 != 0);
        let pass = [z, !z, c, !c, n, !n, v, !v, c && !z, !c || z, n == v, n != v, !z && n == v, z || n != v, true, true];
        let mut cc = 0;
        while cc < 16 {
            if pass[cc] {
                t[cc] |= 1 << f;
            }
            cc += 1;
        }
        f += 1;
    }
    t
};

/// Compiled code uses some fields by their offsets, see [`jit::layout`].
#[repr(C)]
pub struct Cpu<'a, V: Variant = Arm926> {
    /// r0-r14 of the current mode (index 15 unused: see `pc`).
    pub(crate) regs: [u32; 16],
    /// Address of the instruction being executed (or the next one, between runs).
    pc: u32,
    /// Where execution continues after the current instruction.
    next: u32,
    /// [`JUMPED`] and [`LEAVE`].
    flow: u8,
    thumb: bool,
    /// CPSR without the T bit.
    cpsr: u32,
    spsr: [u32; 6],
    bank13: [u32; 6],
    bank14: [u32; 6],
    usr8: [u32; 5],
    fiq8: [u32; 5],
    // CP15
    sctlr: u32,
    ttbr: u32,
    dacr: u32,
    dfsr: u32,
    ifsr: u32,
    far: u32,
    fcse: u32,
    ctxid: u32,
    c9: [u32; 2],
    c10: u32,
    // memory
    bus: Box<dyn Bus>,
    /// Board wiring, not architectural state. Cached once; used only on translation misses.
    address_mask: u32,
    // TLB
    tlb: Vec<Tlb>,
    /// nemu: flush generation folded into the entry tags (bits 20..32) so a
    /// flush is O(1) instead of filling 2x4096 entries (lori47 fork: measured
    /// ~41k flushes per 1B firmware insns).
    tlb_tag_base: u32,
    tlb_gen: u32,
    cached: Cached,
    /// Permission bit checked for loads / stores in the current mode.
    rd_perm: u8,
    wr_perm: u8,
    // hooks
    hooks: Vec<Option<Hook<'a, V>>>,
    addr_hooks: HashMap<u32, Rc<[CodeCb<'a, V>]>>,
    /// Hooked instruction addresses: per page an index into `hook_bits` (0 = none).
    hook_l1: Vec<u32>,
    hook_bits: Vec<[u64; 32]>,
    all_code_hooks: Vec<(u64, u64, CodeCb<'a, V>)>,
    block_hooks: Vec<CodeCb<'a, V>>,
    pub(crate) intr_hooks: Vec<IntrCb<'a, V>>,
    pub(crate) invalid_hooks: Vec<InvalidCb<'a, V>>,
    pub(crate) unmapped_hooks: Vec<MemCb<'a, V>>,
    rw_hooks: Vec<(i32, u64, u64, MemCb<'a, V>)>,
    // decoded blocks (block.rs)
    blocks: Vec<*const block::Block<V>>,
    // clippy::vec_box: boxes are deliberate — raw successor pointers into blocks
    // must stay valid even if the Vec reallocates, and blocks are arena-style
    // (no per-item drop; the cache is cleared wholesale).
    #[allow(clippy::vec_box)]
    arena: Vec<Box<block::Block<V>>>,
    /// Bumped when the translation of code may have changed, on code overwrite and hook
    /// change: validates the blocks' successor links.
    world: u64,
    pub stat_smc: u64,
    pub stat_chained: u64,
    /// By physical page: a bit per 32-bit word some block was decoded from.
    code_words: HashMap<u32, Box<[u32; 32]>>,
    /// Per physical page: bumped when code in it is overwritten.
    page_gen: Vec<u32>,
    /// Bumped to drop every block (hooks changed).
    epoch: u32,
    // run control
    /// Instructions retired (exact; the exact mode's clock — see the module doc).
    pub icount: u64,
    /// Statistics: blocks entered, blocks decoded.
    pub stat_blocks: u64,
    pub stat_decodes: u64,
    /// Loads and stores that did not go straight to host memory.
    pub stat_slow: u64,
    /// Block hooks run at the first poll point at or after this icount. They move it; at
    /// 0, they run at every one. A poll point is where a call, a return, another jump
    /// through a register, a backward branch or an exception leads. It depends only on
    /// the guest's path, not on how the code was cut into blocks.
    pub poll_at: u64,
    /// The next instruction is at a poll point.
    at_poll_point: bool,
    /// The poll that was due there has been made.
    polled: bool,
    /// Run one instruction only, see [`Cpu::step`].
    single: bool,
    /// Set by every store to memory; for the caller to clear.
    pub stored: bool,
    pub jit: Option<Box<dyn Jit<V> + 'a>>,
    pub code: jit::CodeState,
    marks: jit::Marks,
    /// Go straight to `poll_at` when the guest loops without changing anything (block.rs).
    /// Guest state and icount are the same with and without it.
    pub idle_skip: bool,
    /// Instructions counted in icount but skipped that way.
    pub skipped: u64,
    probe: block::Probe,
    /// The latest block starts, a ring.
    recent: [u32; block::RECENT],
    recent_at: usize,
    /// The last run ended on WFI.
    pub wfi: bool,
    /// A run returns at the first poll point at or after this icount.
    pub insn_limit: u64,
    /// The same for the current run, with its count.
    limit: u64,
    /// The current run ends at this address.
    until: u32,
    /// An interrupt is pending: stop as soon as the CPU unmasks IRQs.
    irq_line: bool,
    // run control
    stop: bool,
    err: Option<uc_error>,
    variant: PhantomData<V>,
}

fn mode_index(mode: u32) -> usize {
    match mode & 0x1F {
        0x11 => 1,
        0x12 => 2,
        0x13 => 3,
        0x17 => 4,
        0x1B => 5,
        _ => 0,
    }
}

impl Cpu<'_> {
    pub fn new(bus: Box<dyn Bus>) -> Self {
        Self::with_variant(bus)
    }
}

impl<'a, V: Variant> Cpu<'a, V> {
    pub fn with_variant(bus: Box<dyn Bus>) -> Self {
        let address_mask = bus.address_mask();
        let tlb = vec![TLB_INVALID; TLB_N];
        Cpu {
            regs: [0; 16],
            pc: 0,
            next: 0,
            flow: 0,
            thumb: false,
            cpsr: 0x1D3, // svc, I+F masked (QEMU reset state)
            spsr: [0; 6],
            bank13: [0; 6],
            bank14: [0; 6],
            usr8: [0; 5],
            fiq8: [0; 5],
            sctlr: 0x0009_0078,
            ttbr: 0,
            dacr: 0,
            dfsr: 0,
            ifsr: 0,
            far: 0,
            fcse: 0,
            ctxid: 0,
            c9: [0; 2],
            c10: 0,
            bus,
            address_mask,
            code: jit::CodeState::new::<V>(tlb.as_ptr()),
            marks: jit::Marks::default(),
            tlb,
            tlb_tag_base: 0,
            tlb_gen: 0,
            cached: Cached::default(),
            rd_perm: P_PR,
            wr_perm: P_PW,
            hooks: Vec::new(),
            addr_hooks: HashMap::default(),
            hook_l1: vec![0; PAGES],
            hook_bits: vec![[0; 32]],
            all_code_hooks: Vec::new(),
            block_hooks: Vec::new(),
            intr_hooks: Vec::new(),
            invalid_hooks: Vec::new(),
            unmapped_hooks: Vec::new(),
            rw_hooks: Vec::new(),
            blocks: vec![std::ptr::null(); block::BLOCKS],
            arena: Vec::new(),
            world: 0,
            stat_smc: 0,
            stat_chained: 0,
            code_words: HashMap::default(),
            page_gen: vec![0; PAGES],
            epoch: 0,
            icount: 0,
            stat_blocks: 0,
            stat_decodes: 0,
            stat_slow: 0,
            poll_at: 0,
            at_poll_point: true,
            polled: false,
            jit: None,
            single: false,
            stored: false,
            idle_skip: false,
            skipped: 0,
            probe: block::Probe::default(),
            recent: [0; block::RECENT],
            recent_at: 0,
            insn_limit: u64::MAX,
            limit: u64::MAX,
            until: 0,
            wfi: false,
            irq_line: false,
            stop: false,
            err: None,
            variant: PhantomData,
        }
    }

    /// nemu: the physical bus the CPU talks to (replaced wholesale by
    /// nemu-core once the machine layer exists).
    pub fn bus_mut(&mut self) -> &mut dyn Bus {
        self.bus.as_mut()
    }

    // ----- registers -------------------------------------------------------------

    pub(crate) fn cpsr_full(&self) -> u32 {
        self.cpsr | (self.thumb as u32) << 5
    }

    /// Write CPSR (mode switch with register banking; T bit included).
    pub(crate) fn set_cpsr(&mut self, v: u32) {
        let (old, new) = (self.cpsr & 0x1F, v & 0x1F);
        if old != new {
            self.switch_bank(old, new);
        }
        self.cpsr = v & !0x20;
        self.thumb = v & 0x20 != 0;
        let user = new == 0x10;
        if (old == 0x10) != user {
            self.rd_perm = if user { P_UR } else { P_PR };
            self.wr_perm = if user { P_UW } else { P_PW };
            self.flush_tlb(); // the permissions are per privilege
            self.privilege_changed();
        }
        if self.irq_line && v & 0x80 == 0 {
            self.stop = true; // IRQs unmasked with one pending: take it now
            self.flow |= LEAVE;
        }
    }

    fn switch_bank(&mut self, old: u32, new: u32) {
        let (oi, ni) = (mode_index(old), mode_index(new));
        self.bank13[oi] = self.regs[13];
        self.bank14[oi] = self.regs[14];
        if oi == 1 && ni != 1 {
            self.fiq8.copy_from_slice(&self.regs[8..13]);
            self.regs[8..13].copy_from_slice(&self.usr8);
        } else if oi != 1 && ni == 1 {
            self.usr8.copy_from_slice(&self.regs[8..13]);
            self.regs[8..13].copy_from_slice(&self.fiq8);
        }
        self.regs[13] = self.bank13[ni];
        self.regs[14] = self.bank14[ni];
    }

    pub(crate) fn spsr(&self) -> u32 {
        self.spsr[mode_index(self.cpsr)]
    }

    pub(crate) fn set_spsr(&mut self, v: u32) {
        let i = mode_index(self.cpsr);
        if i != 0 {
            self.spsr[i] = v;
        }
    }

    /// User-mode view of register n (LDM/STM with ^).
    pub(crate) fn user_reg(&self, n: usize) -> u32 {
        let mi = mode_index(self.cpsr);
        match n {
            8..=12 if mi == 1 => self.usr8[n - 8],
            13 if mi != 0 => self.bank13[0],
            14 if mi != 0 => self.bank14[0],
            _ => self.regs[n],
        }
    }

    pub(crate) fn set_user_reg(&mut self, n: usize, v: u32) {
        let mi = mode_index(self.cpsr);
        match n {
            8..=12 if mi == 1 => self.usr8[n - 8] = v,
            13 if mi != 0 => self.bank13[0] = v,
            14 if mi != 0 => self.bank14[0] = v,
            _ => self.regs[n] = v,
        }
    }

    /// Register as an operand: r15 reads as the current instruction + 8 (ARM) / + 4.
    #[inline(always)]
    pub(crate) fn r(&self, n: usize) -> u32 {
        if n == 15 { self.pc.wrapping_add(if self.thumb { 4 } else { 8 }) } else { self.regs[n] }
    }

    /// Write a register; r15 is a branch (no interworking).
    #[inline(always)]
    pub(crate) fn w(&mut self, n: usize, v: u32) {
        if n == 15 {
            self.jump(v);
        } else {
            self.regs[n] = v;
        }
    }

    #[inline(always)]
    pub(crate) fn jump(&mut self, v: u32) {
        self.next = v & if self.thumb { !1 } else { !3 };
        self.flow |= JUMPED | POLL;
    }

    /// Direct branch without link. Only a backward one is a poll point: that is enough
    /// for every loop to have one.
    #[inline(always)]
    pub(crate) fn branch(&mut self, to: u32) {
        self.next = to & if self.thumb { !1 } else { !3 };
        self.flow |= if self.next <= self.pc { JUMPED | BRANCH | POLL } else { JUMPED | BRANCH };
    }

    /// Branch with interworking (BX, and loads into pc on ARMv5).
    #[inline(always)]
    pub(crate) fn bx(&mut self, v: u32) {
        self.thumb = v & 1 != 0;
        self.jump(v);
    }

    /// A load into pc: interworking on ARMv5 only.
    #[inline(always)]
    pub(crate) fn load_pc(&mut self, v: u32) {
        if V::ARMV5 { self.bx(v) } else { self.jump(v) }
    }

    #[inline(always)]
    pub(crate) fn cond(&self, c: u32) -> bool {
        COND[c as usize] & (1 << (self.cpsr >> 28)) != 0
    }

    #[inline(always)]
    pub(crate) fn flag_c(&self) -> bool {
        self.cpsr & (1 << 29) != 0
    }

    #[inline(always)]
    pub(crate) fn set_nz(&mut self, v: u32) {
        self.cpsr = (self.cpsr & 0x3FFF_FFFF) | (v & 0x8000_0000) | ((v == 0) as u32) << 30;
    }

    #[inline(always)]
    pub(crate) fn set_nzc(&mut self, v: u32, c: bool) {
        self.cpsr = (self.cpsr & 0x1FFF_FFFF) | (v & 0x8000_0000) | ((v == 0) as u32) << 30 | (c as u32) << 29;
    }

    #[inline(always)]
    pub(crate) fn set_nzcv(&mut self, v: u32, c: bool, ov: bool) {
        self.cpsr = (self.cpsr & 0x0FFF_FFFF) | (v & 0x8000_0000) | ((v == 0) as u32) << 30
            | (c as u32) << 29 | (ov as u32) << 28;
    }

    pub(crate) fn set_q(&mut self) {
        self.cpsr |= 1 << 27;
    }

    pub(crate) fn is_user(&self) -> bool {
        self.cpsr & 0x1F == 0x10
    }

    fn reg_index(id: i32) -> Option<usize> {
        match id {
            66..=78 => Some((id - 66) as usize),
            12 => Some(13),
            10 => Some(14),
            _ => None,
        }
    }

    pub fn reg_read<T: Into<i32>>(&self, regid: T) -> Result<u64, uc_error> {
        let id = regid.into();
        Ok(match id {
            11 => self.pc as u64,
            3 => self.cpsr_full() as u64,
            13 => self.spsr() as u64,
            _ => self.regs[Self::reg_index(id).ok_or(uc_error::ARG)?] as u64,
        })
    }

    pub fn reg_write<T: Into<i32>>(&mut self, regid: T, value: u64) -> Result<(), uc_error> {
        let id = regid.into();
        let v = value as u32;
        match id {
            11 => {
                self.thumb = v & 1 != 0;
                self.pc = v & !1;
                self.next = self.pc;
                self.flow |= JUMPED | POLL;
                self.at_poll_point = true;
            }
            3 => self.set_cpsr(v),
            13 => self.set_spsr(v),
            _ => self.regs[Self::reg_index(id).ok_or(uc_error::ARG)?] = v,
        }
        Ok(())
    }

    pub fn set_pc(&mut self, value: u64) -> Result<(), uc_error> {
        self.reg_write(RegisterARM::PC, value)
    }

    // ----- CP15 ------------------------------------------------------------------

    pub(crate) fn cp15_read(&self, opc1: u32, crn: u32, crm: u32, opc2: u32) -> Option<u32> {
        if crn == 15 {
            return Some(0); // implementation-defined test/debug registers
        }
        if opc1 != 0 {
            return None;
        }
        Some(match (crn, crm, opc2) {
            (0, 0, 0) | (0, 0, 3..=7) => 0x4106_9265,
            (0, 0, 1) => 0x01dd_20d2,
            (0, 0, 2) => 0,
            (1, 0, 0) => self.sctlr,
            (2, 0, 0) => self.ttbr,
            (3, 0, 0) => self.dacr,
            (5, 0, 0) => self.dfsr,
            (5, 0, 1) => self.ifsr,
            (6, 0, 0) => self.far,
            (7, 10 | 14, 3) => 1 << 30, // test (and clean): cache is clean
            (9, 0, n @ 0..=1) => self.c9[n as usize],
            (10, 0, 0) => self.c10,
            (13, 0, 0) => self.fcse,
            (13, 0, 1) => self.ctxid,
            _ => return None,
        })
    }

    /// MCR p15. Err(()) = UNDEF; Ok(true) = WFI.
    pub(crate) fn cp15_write(&mut self, opc1: u32, crn: u32, crm: u32, opc2: u32, v: u32) -> Result<bool, ()> {
        if crn == 15 {
            return Ok(false);
        }
        if opc1 != 0 {
            return Err(());
        }
        match (crn, crm, opc2) {
            (1, 0, 0) => {
                // MMU, alignment checks and protection
                let changed = (self.sctlr ^ v) & 0x303 != 0;
                self.sctlr = v;
                self.flush_tlb();
                if changed {
                    self.everything_changed();
                }
            }
            (2, 0, 0) => {
                let changed = self.ttbr != v;
                self.ttbr = v;
                self.flush_tlb();
                if changed {
                    self.everything_changed();
                }
            }
            (3, 0, 0) => {
                let changed = self.dacr ^ v;
                self.dacr = v;
                self.domains_changed(changed);
                self.rights_changed(changed);
            }
            (5, 0, 0) => self.dfsr = v,
            (5, 0, 1) => self.ifsr = v,
            (6, 0, 0) => self.far = v,
            (7, 0, 4) => return Ok(true),
            (7, _, _) => {} // cache maintenance
            (8, 5..=7, 1) => self.invalidate_address(v),
            (8, _, _) => self.flush_tlb(),
            (9, 0, n @ 0..=1) => self.c9[n as usize] = v,
            (10, 0, 0) => self.c10 = v,
            (13, 0, 0) => {
                let changed = self.fcse != v & 0xFE00_0000;
                self.fcse = v & 0xFE00_0000;
                self.flush_tlb();
                if changed {
                    self.everything_changed();
                }
            }
            (13, 0, 1) => self.ctxid = v,
            _ => return Err(()),
        }
        Ok(false)
    }

    /// A CP15 register value, by (crn, opc2 [, crm]) — for tests and
    /// diagnostics. None = the ARM926 modelled here has no such register.
    pub fn cp15(&self, crn: u32, crm: u32, opc2: u32) -> Option<u32> {
        self.cp15_read(0, crn, crm, opc2)
    }

    /// Read CP15 state; writes go through MCR (use `run` of an `mcr`).
    pub fn cp15_write_reg(&mut self, opc1: u32, crn: u32, crm: u32, opc2: u32, v: u32) -> Result<bool, uc_error> {
        self.cp15_write(opc1, crn, crm, opc2, v)
            .map_err(|_| uc_error::ARG)
    }

    // ----- MMU -------------------------------------------------------------------

    fn flush_tlb(&mut self) {
        // nemu: O(1) flush (lori47 fork): fold a generation counter into the
        // tag bits so a flush needs no fill pass. The full fill happens only
        // when the 12-bit generation wraps (~every 4095 flushes).
        self.tlb_gen += 1;
        if self.tlb_gen >= 0xFFF {
            self.tlb.fill(TLB_INVALID);
            self.tlb_gen = 0;
        }
        self.tlb_tag_base = self.tlb_gen << 20;
        self.cached.slots.iter_mut().for_each(Vec::clear);
        self.cached.big = Megabytes::default();
        self.break_links();
    }

    /// The translation of code may have changed: look blocks up again.
    fn break_links(&mut self) {
        self.world += 1;
        self.cached.code_domains = 0;
        self.cached.code = Megabytes::default();
    }

    /// The access rights of some domains changed; `changed` has two bits for each.
    fn domains_changed(&mut self, changed: u32) {
        for d in (0..16).filter(|d| changed >> (2 * d) & 3 != 0) {
            if self.cached.slots[d].len() == MANY_SLOTS {
                return self.flush_tlb();
            }
            for slot in self.cached.slots[d].drain(..) {
                self.tlb[slot as usize] = TLB_INVALID;
            }
            if self.cached.code_domains >> d & 1 != 0 {
                self.break_links();
            }
        }
    }

    /// The translation of `va` changed, and that of its whole section or large page.
    fn invalidate_address(&mut self, va: u32) {
        if self.fcse != 0 {
            return self.flush_tlb(); // `va` is a modified address, the TLB holds plain ones
        }
        if self.cached.big.contains(va) {
            let first = (va >> 20 << 8) as usize & (TLB_N - 1);
            let megabyte = self.tag(va) >> 8;
            for e in self.tlb[first..first + 256].iter_mut().filter(|e| e.vpn >> 8 == megabyte) {
                *e = TLB_INVALID;
            }
            self.cached.big.remove(va);
        } else {
            let tag = self.tag(va);
            let e = &mut self.tlb[(va >> PAGE_BITS) as usize & (TLB_N - 1)];
            if e.vpn == tag {
                *e = TLB_INVALID;
            }
        }
        if self.cached.code.contains(va) {
            self.break_links();
        }
    }

    #[inline(always)]
    fn tag(&self, va: u32) -> u32 {
        (va >> PAGE_BITS) | self.tlb_tag_base
    }

    /// Translate `va`. Ok((pa, perms, page, source)) or Err(FSR). The source is None if
    /// the page's rights differ inside 4 KB, so that no TLB entry can hold them.
    fn walk(&mut self, va: u32) -> Result<(u32, u8, bool, Option<Source>), u32> {
        if self.sctlr & 1 == 0 {
            return Ok((va & self.address_mask, P_PR | P_PW | P_UR | P_UW, false, Some(Source::default())));
        }
        let mva = if va < 0x0200_0000 { va | self.fcse } else { va };
        let l1 = self.phys_word((self.ttbr & 0xFFFF_C000) | ((mva >> 20) << 2));
        let domain = (l1 >> 5) & 0xF;
        let (pa, ap, page, big, tlbable) = match l1 & 3 {
            0 => return Err(0x5),
            2 => ((l1 & 0xFFF0_0000) | (mva & 0x000F_FFFF), (l1 >> 10) & 3, false, true, true),
            t => {
                let l2a = if t == 1 {
                    (l1 & 0xFFFF_FC00) | (((mva >> 12) & 0xFF) << 2)
                } else {
                    (l1 & 0xFFFF_F000) | (((mva >> 10) & 0x3FF) << 2)
                };
                let l2 = self.phys_word(l2a);
                match l2 & 3 {
                    0 => return Err(0x7 | domain << 4),
                    1 => ((l2 & 0xFFFF_0000) | (mva & 0xFFFF), (l2 >> (4 + 2 * ((mva >> 14) & 3))) & 3, true, true, true),
                    2 => {
                        let aps = (l2 >> 4) & 0xFF;
                        let same = aps == (aps & 3) * 0x55;
                        ((l2 & 0xFFFF_F000) | (mva & 0xFFF), (l2 >> (4 + 2 * ((mva >> 10) & 3))) & 3, true, false, same)
                    }
                    _ => ((l2 & 0xFFFF_FC00) | (mva & 0x3FF), (l2 >> 4) & 3, true, false, false),
                }
            }
        };
        let perm = match (self.dacr >> (2 * domain)) & 3 {
            0 | 2 => return Err(if page { 0xB } else { 0x9 } | domain << 4),
            3 => P_PR | P_PW | P_UR | P_UW,
            _ => match ap {
                0 => match (self.sctlr >> 8) & 3 {
                    0 => 0,
                    2 => P_PR | P_UR,
                    _ => P_PR,
                },
                1 => P_PR | P_PW,
                2 => P_PR | P_PW | P_UR,
                _ => P_PR | P_PW | P_UR | P_UW,
            },
        };
        Ok((pa & self.address_mask, perm, page, tlbable.then_some(Source { domain: domain as u8, big })))
    }

    /// The physical address of `va` in the current translation, if it is mapped.
    pub fn physical(&mut self, va: u32) -> Option<u32> {
        self.walk(va).ok().map(|w| w.0)
    }

    /// Slow path of a guest access: translate (filling the TLB), check permissions.
    /// Err: the access faulted (abort recorded) or failed.
    fn translate(&mut self, va: u32, need: u8, fetch: bool) -> R<u32> {
        match self.walk(va) {
            Ok((pa, perm, page, source)) => {
                if perm & need == 0 {
                    let domain = source.map_or(0, |s| u32::from(s.domain)); // unknown for tiny pages
                    return Err(self.fault(va, if page { 0xF } else { 0xD } | domain << 4, fetch));
                }
                if let Some(Source { domain, big }) = source {
                    let tag = self.tag(va);
                    let pa = pa & !0xFFF;
                    let (mut read, mut write) = (std::ptr::null(), std::ptr::null_mut());
                    if self.rw_hooks.is_empty() {
                        read = self.bus.host_page(pa, false).cast_const();
                        let page = pa >> PAGE_BITS;
                        if !self.code_words.contains_key(&page) && !self.is_marked_page(page) {
                            write = self.bus.host_page(pa, true);
                        }
                    }
                    let slot = (va >> PAGE_BITS) as usize & (TLB_N - 1);
                    self.tlb[slot] = Tlb { vpn: tag, pa, perm, domain, read, write };
                    let slots = &mut self.cached.slots[domain as usize];
                    if slots.len() < MANY_SLOTS {
                        slots.push(slot as u16);
                    }
                    if big {
                        self.cached.big.insert(va);
                    }
                    if fetch {
                        self.note_fetch(va, domain);
                    }
                } else if fetch {
                    self.cached.code_domains = u16::MAX; // not worth telling apart
                    self.cached.code.insert(va);
                }
                Ok(pa)
            }
            Err(fsr) => Err(self.fault(va, fsr, fetch)),
        }
    }

    /// Blocks may be linked through the translation of `va` from now on.
    fn note_fetch(&mut self, va: u32, domain: u8) {
        self.cached.code_domains |= 1 << domain;
        self.cached.code.insert(va);
    }

    fn fault(&mut self, va: u32, fsr: u32, fetch: bool) -> Ex {
        if fetch {
            self.ifsr = fsr;
            Ex::PrefetchAbort
        } else {
            self.dfsr = fsr;
            self.far = va;
            Ex::DataAbort
        }
    }

    /// The word at `va`, as the guest would read it now. `None` if nothing is mapped there.
    pub fn peek(&mut self, va: u32) -> Option<u32> {
        let (pa, ..) = self.walk(va).ok()?;
        self.bus.read32(pa).ok()
    }

    fn phys_word(&mut self, pa: u32) -> u32 {
        // translation-table read from unmapped: 0 (upstream behaviour)
        self.bus.read32(pa & self.address_mask).unwrap_or_default()
    }

    fn check_align(&mut self, va: u32, size: u32) -> R<()> {
        if self.sctlr & 2 != 0 && va & (size - 1) != 0 {
            return Err(self.fault(va, 0x1, false));
        }
        Ok(())
    }

    /// The TLB entry of `va` if it allows an aligned access of `size` bytes.
    #[inline(always)]
    fn tlb_hit(&self, va: u32, size: usize, perm: u8) -> Option<Tlb> {
        let e = self.tlb[(va >> PAGE_BITS) as usize & (TLB_N - 1)];
        (e.vpn == self.tag(va) && e.perm & perm != 0 && va & (size as u32 - 1) == 0).then_some(e)
    }

    #[inline(always)]
    fn load(&mut self, va: u32, size: usize, perm: u8) -> R<u32> {
        if let Some(e) = self.tlb_hit(va, size, perm).filter(|e| !e.read.is_null()) {
            // SAFETY: `read` is a page the bus keeps alive and in place until it reports a
            // remap, which flushes the TLB; an aligned access stays inside the page.
            return Ok(unsafe {
                let p = e.read.add(lane::<V>(va & 0xFFF, size) as usize);
                match size {
                    1 => p.read().into(),
                    2 => u16::from_le(p.cast::<u16>().read_unaligned()).into(),
                    _ => u32::from_le(p.cast::<u32>().read_unaligned()),
                }
            });
        }
        self.load_slow(va, size, perm)
    }

    #[inline(always)]
    fn store(&mut self, va: u32, size: usize, v: u32, perm: u8) -> R<()> {
        if let Some(e) = self.tlb_hit(va, size, perm).filter(|e| !e.write.is_null()) {
            self.stored = true;
            // SAFETY: as in `load`; the bus gave `write` for stores.
            unsafe {
                let p = e.write.add(lane::<V>(va & 0xFFF, size) as usize);
                match size {
                    1 => self.probe.changed |= p.replace(v as u8) != v as u8,
                    2 => {
                        let (p, v) = (p.cast::<u16>(), (v as u16).to_le());
                        self.probe.changed |= p.read_unaligned() != v;
                        p.write_unaligned(v);
                    }
                    _ => {
                        let (p, v) = (p.cast::<u32>(), v.to_le());
                        self.probe.changed |= p.read_unaligned() != v;
                        p.write_unaligned(v);
                    }
                }
            }
            return Ok(());
        }
        self.store_slow(va, size, v, perm)
    }

    /// A load through the bus: registers, a TLB miss, a misaligned address, or hooks.
    #[cold]
    #[inline(never)]
    fn load_slow(&mut self, va: u32, size: usize, perm: u8) -> R<u32> {
        self.stat_slow += 1;
        self.bus.set_time(self.icount);
        // translated before (a TLB hit needs no table walk)
        let e = self.tlb[(va >> PAGE_BITS) as usize & (TLB_N - 1)];
        if e.vpn == self.tag(va) && e.perm & perm != 0 && (self.sctlr & 2 == 0 || va & (size as u32 - 1) == 0)
            && (va & 0xFFF) as usize + size <= 4096 && self.rw_hooks.is_empty()
        {
            let pa = lane::<V>(e.pa | (va & 0xFFF), size);
            let v = match size {
                1 => self.bus.read8(pa).map_err(|_| Ex::Err(uc_error::READ_UNMAPPED))? as u32,
                2 => self.bus.read16(pa).map_err(|_| Ex::Err(uc_error::READ_UNMAPPED))? as u32,
                _ => self.bus.read32(pa).map_err(|_| Ex::Err(uc_error::READ_UNMAPPED))?,
            };
            return Ok(v);
        }
        self.check_align(va, size as u32)?;
        if (va & 0xFFF) as usize + size > 4096 {
            let mut v = 0;
            for i in 0..size as u32 {
                v |= self.load_slow(va.wrapping_add(i), 1, perm)? << (8 * i);
            }
            return Ok(v);
        }
        let pa = lane::<V>(self.translate(va, perm, false)?, size);
        let v = match size {
            1 => self.bus.read8(pa).map_err(|_| Ex::Err(uc_error::READ_UNMAPPED))? as u32,
            2 => self.bus.read16(pa).map_err(|_| Ex::Err(uc_error::READ_UNMAPPED))? as u32,
            _ => self.bus.read32(pa).map_err(|_| Ex::Err(uc_error::READ_UNMAPPED))?,
        };
        if !self.rw_hooks.is_empty() {
            self.rw_hook(MemType::READ, va, size, v);
        }
        Ok(v)
    }

    #[cold]
    #[inline(never)]
    fn store_slow(&mut self, va: u32, size: usize, v: u32, perm: u8) -> R<()> {
        self.stat_slow += 1;
        self.bus.set_time(self.icount);
        // TLB hit: no walk (see load_slow)
        let e = self.tlb[(va >> PAGE_BITS) as usize & (TLB_N - 1)];
        if e.vpn == self.tag(va) && e.perm & perm != 0 && (self.sctlr & 2 == 0 || va & (size as u32 - 1) == 0)
            && (va & 0xFFF) as usize + size <= 4096 && self.rw_hooks.is_empty()
        {
            let pa = lane::<V>(e.pa | (va & 0xFFF), size);
            match size {
                1 => self.bus.write8(pa, v as u8).map_err(|_| Ex::Err(uc_error::WRITE_UNMAPPED))?,
                2 => self.bus.write16(pa, v as u16).map_err(|_| Ex::Err(uc_error::WRITE_UNMAPPED))?,
                _ => self.bus.write32(pa, v).map_err(|_| Ex::Err(uc_error::WRITE_UNMAPPED))?,
            }
            self.after_store(pa, size);
            return Ok(());
        }
        self.check_align(va, size as u32)?;
        if (va & 0xFFF) as usize + size > 4096 {
            for i in 0..size as u32 {
                self.store_slow(va.wrapping_add(i), 1, v >> (8 * i), perm)?;
            }
            return Ok(());
        }
        let pa = lane::<V>(self.translate(va, perm, false)?, size);
        if !self.rw_hooks.is_empty() {
            self.rw_hook(MemType::WRITE, va, size, v);
        }
        match size {
            1 => self.bus.write8(pa, v as u8).map_err(|_| Ex::Err(uc_error::WRITE_UNMAPPED))?,
            2 => self.bus.write16(pa, v as u16).map_err(|_| Ex::Err(uc_error::WRITE_UNMAPPED))?,
            _ => self.bus.write32(pa, v).map_err(|_| Ex::Err(uc_error::WRITE_UNMAPPED))?,
        }
        self.after_store(pa, size);
        Ok(())
    }

    /// nemu: unaligned LDR rotates the word right by 8*(addr&3) — the ARMv5TE
    /// contract (c3emu kept QEMU's no-rotate model; on real ARM926 silicon the
    /// rotated load is architecturally defined, so it is implemented here).
    /// The bus returns the ALIGNED word (Mem[addr AND NOT 3, 4] per the ARM
    /// ARM); the CPU applies the rotation — the previous code rotated the
    /// byte-composed unaligned word a second time.
    #[inline(always)]
    pub(crate) fn ld32(&mut self, va: u32) -> R<u32> {
        let v = self.load(va & !3, 4, self.rd_perm)?;
        Ok(v.rotate_right(8 * (va & 3)))
    }

    /// nemu: unaligned LDRH (bit 0 set) rotates the halfword right by 8 — the
    /// ARMv5TE contract. The bus returns the aligned halfword.
    #[inline(always)]
    pub(crate) fn ld16(&mut self, va: u32) -> R<u32> {
        let v = self.load(va & !1, 2, self.rd_perm)?;
        Ok(v.rotate_right(8 * (va & 1)))
    }

    /// LDRSH. ARMv4T loads a signed byte if the address is odd.
    #[inline(always)]
    pub(crate) fn ld16_signed(&mut self, va: u32) -> R<u32> {
        let v = self.ld16(va)?;
        Ok(if !V::ARMV5 && va & 1 != 0 { v as u8 as i8 as u32 } else { v as u16 as i16 as u32 })
    }

    /// A word of LDM or POP. ARMv4T ignores the low address bits, without a rotation.
    #[inline(always)]
    pub(crate) fn ld32_multiple(&mut self, va: u32) -> R<u32> {
        if V::ARMV5 { self.ld32(va) } else { self.load(va & !3, 4, self.rd_perm) }
    }

    /// The address that a store of `size` bytes uses: ARMv4T ignores the low bits.
    #[inline(always)]
    fn store_address(va: u32, size: u32) -> u32 {
        if V::ARMV5 { va } else { va & !(size - 1) }
    }

    #[inline(always)]
    pub(crate) fn ld8(&mut self, va: u32) -> R<u32> {
        self.load(va, 1, self.rd_perm)
    }

    #[inline(always)]
    pub(crate) fn st32(&mut self, va: u32, v: u32) -> R<()> {
        self.store(Self::store_address(va, 4), 4, v, self.wr_perm)
    }

    #[inline(always)]
    pub(crate) fn st16(&mut self, va: u32, v: u32) -> R<()> {
        self.store(Self::store_address(va, 2), 2, v, self.wr_perm)
    }

    #[inline(always)]
    pub(crate) fn st8(&mut self, va: u32, v: u32) -> R<()> {
        self.store(va, 1, v, self.wr_perm)
    }

    /// Loads / stores with user permissions (LDRT / STRT).
    pub(crate) fn ld_user(&mut self, va: u32, size: usize) -> R<u32> {
        if !V::ARMV5 && size == 4 {
            return Ok(self.load(va & !3, 4, P_UR)?.rotate_right(8 * (va & 3)));
        }
        self.load(va, size, P_UR)
    }

    pub(crate) fn st_user(&mut self, va: u32, size: usize, v: u32) -> R<()> {
        self.store(Self::store_address(va, size as u32), size, v, P_UW)
    }


    // ----- hooks -----------------------------------------------------------------

    fn add_hook(&mut self, h: Hook<'a, V>) -> UcHookId {
        self.hooks.push(Some(h));
        self.rebuild_hooks();
        self.hooks.len() - 1
    }

    pub fn remove_hook(&mut self, id: UcHookId) -> Result<(), uc_error> {
        match self.hooks.get_mut(id) {
            Some(h) => {
                *h = None;
                self.rebuild_hooks();
                Ok(())
            }
            None => Err(uc_error::ARG),
        }
    }

    fn rebuild_hooks(&mut self) {
        let mut addr: HashMap<u32, Vec<CodeCb<'a, V>>> = HashMap::default();
        self.all_code_hooks.clear();
        self.block_hooks.clear();
        self.intr_hooks.clear();
        self.invalid_hooks.clear();
        self.unmapped_hooks.clear();
        self.rw_hooks.clear();
        for h in self.hooks.iter().flatten() {
            match h {
                Hook::Code(b, e, cb) if b == e => addr.entry(*b as u32).or_default().push(cb.clone()),
                Hook::Code(b, e, cb) => self.all_code_hooks.push((*b, *e, cb.clone())),
                Hook::Block(cb) => self.block_hooks.push(cb.clone()),
                Hook::Intr(cb) => self.intr_hooks.push(cb.clone()),
                Hook::Invalid(cb) => self.invalid_hooks.push(cb.clone()),
                Hook::Mem(t, b, e, cb) => {
                    if t & HookType::MEM_UNMAPPED.0 != 0 {
                        self.unmapped_hooks.push(cb.clone());
                    }
                    if t & (HookType::MEM_READ.0 | HookType::MEM_WRITE.0) != 0 {
                        self.rw_hooks.push((*t, *b, *e, cb.clone()));
                    }
                }
            }
        }
        self.hook_l1.fill(0);
        self.hook_bits.truncate(1);
        for &a in addr.keys() {
            let p = (a >> PAGE_BITS) as usize;
            if self.hook_l1[p] == 0 {
                self.hook_bits.push([0; 32]);
                self.hook_l1[p] = self.hook_bits.len() as u32 - 1;
            }
            let i = ((a & 0xFFF) >> 1) as usize;
            self.hook_bits[self.hook_l1[p] as usize][i >> 6] |= 1 << (i & 63);
        }
        self.addr_hooks = addr.into_iter().map(|(k, v)| (k, Rc::from(v))).collect();
        self.flush_tlb();
        self.flush_blocks(); // hooked addresses start blocks
    }

    pub fn add_code_hook<F>(&mut self, begin: u64, end: u64, callback: F) -> Result<UcHookId, uc_error>
    where
        F: FnMut(&mut Cpu<'a, V>, u64, u32) + 'a,
    {
        Ok(self.add_hook(Hook::Code(begin, end, Rc::new(RefCell::new(callback)))))
    }

    /// Call `callback` at poll points, see [`Cpu::poll_at`].
    pub fn add_block_hook<F>(&mut self, _begin: u64, _end: u64, callback: F) -> Result<UcHookId, uc_error>
    where
        F: FnMut(&mut Cpu<'a, V>, u64, u32) + 'a,
    {
        Ok(self.add_hook(Hook::Block(Rc::new(RefCell::new(callback)))))
    }

    pub fn add_intr_hook<F>(&mut self, callback: F) -> Result<UcHookId, uc_error>
    where
        F: FnMut(&mut Cpu<'a, V>, u32) + 'a,
    {
        Ok(self.add_hook(Hook::Intr(Rc::new(RefCell::new(callback)))))
    }

    pub fn add_insn_invalid_hook<F>(&mut self, callback: F) -> Result<UcHookId, uc_error>
    where
        F: FnMut(&mut Cpu<'a, V>) -> bool + 'a,
    {
        Ok(self.add_hook(Hook::Invalid(Rc::new(RefCell::new(callback)))))
    }

    pub fn add_mem_hook<F>(&mut self, t: HookType, begin: u64, end: u64, callback: F) -> Result<UcHookId, uc_error>
    where
        F: FnMut(&mut Cpu<'a, V>, MemType, u64, usize, i64) -> bool + 'a,
    {
        let (b, e) = if begin > end { (0, u64::MAX) } else { (begin, end) };
        Ok(self.add_hook(Hook::Mem(t.0, b, e, Rc::new(RefCell::new(callback)))))
    }

    pub fn ctl_flush_tlb(&mut self) -> Result<(), uc_error> {
        self.flush_tlb();
        self.everything_changed();
        Ok(())
    }

    pub fn ctl_remove_cache(&mut self, _begin: u64, _end: u64) -> Result<(), uc_error> {
        Ok(())
    }

    /// Exact mode: an interrupt is (or is no longer) pending. If the CPU accepts IRQs the
    /// run stops after the current instruction; else when it unmasks them.
    pub fn irq_request(&mut self, pending: bool) {
        self.irq_line = pending;
        if pending && self.cpsr & 0x80 == 0 {
            self.stop = true;
            self.flow |= LEAVE;
        }
    }

    /// nemu: assert a (single) interrupt line; alias of `irq_request(true)`.
    pub fn interrupt_assert(&mut self, _line: u32) {
        self.irq_request(true);
    }

    /// nemu: clear the interrupt line; alias of `irq_request(false)`.
    pub fn interrupt_clear(&mut self, _line: u32) {
        self.irq_request(false);
    }

    /// nemu: is an interrupt pending?
    pub fn interrupt_pending(&self) -> bool {
        self.irq_line
    }

    pub fn emu_stop(&mut self) -> Result<(), uc_error> {
        self.stop = true;
        self.flow |= LEAVE; // ends the current block
        Ok(())
    }

    /// nemu: execute exactly one instruction at `pc` (bit 0 of begin selects
    /// Thumb). Returns the new pc. Deterministic: icount advances by one.
    pub fn step(&mut self, begin: u64) -> Result<u32, uc_error> {
        self.single = true;
        let r = self.run(begin, 0, 0, 1);
        self.single = false;
        r.map(|()| self.pc)
    }

    #[inline(always)]
    fn has_addr_hook(&self, pc: u32) -> bool {
        let l1 = self.hook_l1[(pc >> PAGE_BITS) as usize];
        if l1 == 0 {
            return false;
        }
        let i = ((pc & 0xFFF) >> 1) as usize;
        self.hook_bits[l1 as usize][i >> 6] & (1 << (i & 63)) != 0
    }

    /// Run the code hooks of `pc`. True if the instruction must not run (pc moved or
    /// stop requested).
    fn code_hooks(&mut self, pc: u32, size: u32) -> bool {
        if let Some(hs) = self.addr_hooks.get(&pc).cloned() {
            for h in hs.iter() {
                self.flow &= !JUMPED;
                (h.borrow_mut())(self, pc as u64, size);
                if self.stop || self.pc != pc || self.flow & JUMPED != 0 {
                    return true;
                }
            }
        }
        if !self.all_code_hooks.is_empty() {
            let hs: Vec<CodeCb<'a, V>> = self.all_code_hooks.iter()
                .filter(|(b, e, _)| b > e || (*b..=*e).contains(&(pc as u64)))
                .map(|h| h.2.clone()).collect();
            for h in hs {
                self.flow &= !JUMPED;
                (h.borrow_mut())(self, pc as u64, size);
                if self.stop || self.pc != pc || self.flow & JUMPED != 0 {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn intr(&mut self, n: u32) {
        let hs = self.intr_hooks.clone();
        if hs.is_empty() {
            self.err = Some(uc_error::EXCEPTION);
            self.stop = true;
        }
        for h in hs {
            (h.borrow_mut())(self, n);
        }
    }

    /// nemu: is the physical page of `pa` backed (mapped or an MMIO window)?
    #[inline(always)]
    pub(crate) fn bus_mapped(&self, pa: u32) -> bool {
        self.bus.mapped(pa)
    }

    /// Raise the unmapped-memory hooks for an access at `addr` (physical).
    /// True if a hook mapped the page and the access should be retried.
    pub(crate) fn unmapped(&mut self, t: MemType, addr: u64, size: usize, v: i64) -> bool {
        let hooks = self.unmapped_hooks.clone();
        for h in hooks {
            if (h.borrow_mut())(self, t, addr, size, v) {
                self.flush_tlb();
                self.memory_moved();
                return self.bus.mapped(addr as u32);
            }
        }
        false
    }

    fn rw_hook(&mut self, t: MemType, va: u32, size: usize, v: u32) {
        let bit = if t == MemType::WRITE { HookType::MEM_WRITE.0 } else { HookType::MEM_READ.0 };
        let hs: Vec<MemCb<'a, V>> = self.rw_hooks.iter()
            .filter(|(ty, b, e, _)| ty & bit != 0 && (*b..=*e).contains(&(va as u64)))
            .map(|h| h.3.clone()).collect();
        for h in hs {
            (h.borrow_mut())(self, t, va as u64, size, v as i64);
        }
    }
}
