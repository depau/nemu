//! What a JIT gets from the CPU and what compiled code gets from it, see docs/jit.md.
//!
//! Compiled code is a host function that takes the CPU state and the guest address it stands
//! for, and returns the guest address that runs next (bit 0 set for Thumb) or [`UNWIND`].
//! It is only ever entered at a poll point, after a due poll was made.

use std::mem::offset_of;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};

use super::fxhash::{FxHashMap, FxHasher};
use super::{block, Arm926, Cpu, Tlb, Variant, JUMPED, LEAVE, PAGE_BITS, POLL, P_PR, P_PW, TLB_INVALID};

/// A piece of straight guest code that the interpreter ran.
///
/// Addresses of instructions have bit 0 set in Thumb state.
#[derive(Clone, Copy, Debug)]
pub struct Ran {
    /// Its first instruction.
    pub start: u32,
    /// How many instructions ran, with the last one.
    pub len: u32,
    /// The last instruction, as encoded.
    pub last: u32,
    /// What runs next.
    pub next: u32,
    pub exit: Exit,
    /// The link register afterwards.
    pub lr: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    /// No jump: `next` is the following instruction, or an exception went elsewhere.
    Fall,
    /// A direct branch without link was taken.
    Branch,
    /// A call, a return, or another jump through a register.
    Jump,
}

/// Compiled code returns this if all its callers must return too. The CPU then knows
/// where to go on. It is no address: bit 1 is only used with bit 0.
pub const UNWIND: u32 = 2;

/// Compiled code. The first argument is the CPU.
pub type Code = unsafe extern "C" fn(*mut u8, u32) -> u32;

/// A guest call that compiled code made and that has not returned.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Frame {
    pub returns_to: u32,
    /// The function that called.
    pub function: u32,
}

/// Guest calls of compiled code that can be open. Host frames nest that deep.
pub const DEPTH: usize = 64;

/// The place in the guest that a call from compiled code back into Rust belongs to.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub pc: u32,
    /// The instruction there, if it is to be interpreted.
    pub raw: u32,
    /// Is `pc` a poll point? Of an instruction to interpret: does compiled code end behind it?
    pub poll: bool,
}

/// What a JIT must hear about, see "What can change under running code" in docs/jit.md.
/// It must never again hand out code that relied on it.
#[derive(Clone, Debug)]
pub enum Change {
    /// These physical bytes were written.
    Written(Range<u32>),
    /// The address space, the privilege rules or the hooks. The CPU has forgotten all marks
    /// and windows.
    Everything,
}

/// A JIT for one variant of the CPU: it can not be given to another.
pub trait Jit<V: Variant = Arm926> {
    /// The interpreter ran something. If its start is not the `next` of the time before,
    /// the machine moved the CPU in between, to an interrupt handler for example.
    fn ran(&mut self, ran: Ran);

    /// Compiled code for the poll point `pc`, compiled now if it is worth it.
    fn code(&mut self, _cpu: &mut Cpu<'_, V>, _pc: u32) -> Option<Code> {
        None
    }

    /// The run loop enters compiled code for `pc`.
    fn enters(&mut self, _pc: u32) {}

    /// Compiled code calls back from place number `id`. `va` is where it goes on, or, if there
    /// is an instruction to interpret, the address that it could not access itself, or 0.
    fn place(&mut self, _id: u32, _va: u32) -> Place {
        unreachable!("no compiled code")
    }

    /// The interpreter takes over at `pc`: for a callee of compiled code, or behind a jump
    /// in the function of the place `from`. `calls` are new since the last time.
    fn interpret(&mut self, _calls: &[Frame], _pc: u32, _from: Option<u32>) {}

    /// Has the function that [`Jit::interpret`] started been left, other than by its return?
    fn left(&self) -> bool {
        false
    }

    /// The function that [`Jit::interpret`] started has returned to compiled code.
    fn returned(&mut self) {}

    /// Compiled code that the run loop entered jumped to `next`; if `inside`, in the function
    /// of the last place.
    fn came_back(&mut self, _next: u32, _inside: bool) {}

    /// All compiled code was left. `calls` are new since the last time.
    fn unwound(&mut self, _calls: &[Frame], _pc: u32) {}

    fn changed(&mut self, _cpu: &mut Cpu<'_, V>, _change: Change) {}

    /// The guest idles in a loop through `pc`, at the physical address `pa`, and the run loop
    /// can skip its rounds of that many instructions. Code that contains `pc` would run them.
    fn idle(&mut self, _cpu: &mut Cpu<'_, V>, _pc: u32, _pa: u32, _round: u64) {}

    /// See [`Cpu::learned`].
    fn learned(&mut self, _cpu: &mut Cpu<'_, V>) -> Vec<u8> {
        Vec::new()
    }

    /// See [`Cpu::compiled_code`].
    fn compiled_code(&mut self, _cpu: &mut Cpu<'_, V>) -> Vec<u8> {
        Vec::new()
    }
}

/// An entry of the table that finds code by address.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Target {
    pub pc: u32,
    pub code: usize,
}

pub const TARGETS: usize = 1 << 12;

pub const NO_TARGET: Target = Target { pc: UNWIND, code: 0 };

/// Where `pc` is in the table.
#[inline(always)]
pub fn target_slot(pc: u32) -> usize {
    (pc >> 1) as usize & (TARGETS - 1)
}

/// Guest sections that lie in one piece in physical and in host memory.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub host: *mut u8,
    /// A bit for each word that code was decoded or translated from. Null if the window is
    /// read-only.
    pub bits: *mut u8,
    pub va: u32,
    pub pa: u32,
    pub size: u32,
    pub domain: u32,
}

const NO_WINDOW: Window =
    Window { host: std::ptr::null_mut(), bits: std::ptr::null_mut(), va: 0, pa: 0, size: 0, domain: 0 };

/// The window of main memory, and that of the flash that code runs from.
pub const RAM: usize = 0;
pub const FLASH: usize = 1;

/// What only compiled code uses of the CPU. The layout is fixed.
#[repr(C)]
pub struct CodeState {
    /// The flags while compiled code runs. N and V are bit 31 of their words, Z is set if its
    /// word is 0, and C is 0 or 1.
    pub flags: [u32; 4],
    /// Instructions left until something must be done at a poll point.
    pub left: i32,
    /// Open calls in `frames`.
    pub depth: u32,
    /// The calls back into Rust.
    interpret_one: usize,
    poll: usize,
    leave: usize,
    interpret: usize,
    jump: usize,
    /// The code of each callee.
    pub cells: *const usize,
    pub targets: *const Target,
    tlb: *const Tlb,
    pub windows: [Window; 2],
    frames: [Frame; DEPTH],
    /// icount when `left` reaches 0.
    deadline: u64,
    /// The calls below this one are known to the JIT.
    known: u32,
    /// Run loops inside compiled code.
    nested: u32,
    /// All compiled code must be left.
    unwind: bool,
    /// The bus moved memory: look again where the windows are.
    moved: bool,
    /// A window or translated code can not be read directly now, so nothing compiled may run.
    unreadable: bool,
    /// States at past polls of compiled code, hashed, to find idle loops in it.
    past: [u64; 64],
    /// Compiled code seems to idle at this address: only interpret until the next poll, so
    /// that the run loop can look.
    suspect: Option<u32>,
    /// Only interpret until then, for the same reason.
    interpret_until: u64,
    /// Suspects that did not idle.
    cleared: FxHashMap<u32, ()>,
    /// Drop all code and unwind each time that many instructions ran. For tests.
    pub trouble: Option<u64>,
    next_trouble: u64,
    /// The last thing compiled code did was a jump inside its function.
    jumped: bool,
    /// What a call from compiled code panicked with. It goes on when all of that code has
    /// returned, since a panic must not pass through it.
    pub(super) panic: Option<Box<dyn std::any::Any + Send>>,
    /// Instructions that the interpreter ran by itself, and at the request of compiled code.
    pub interpreted: u64,
    pub interpreted_one: u64,
    /// Times compiled code was entered from the run loop, and left with [`UNWIND`].
    pub entered: u64,
    pub unwound: u64,
    pub polls: u64,
}

/// Offsets from the start of the CPU, for code generators.
pub mod layout {
    use super::*;
    const CODE: usize = offset_of!(Cpu, code);
    /// Registers 0 to 14, 4 bytes each.
    pub const REGS: usize = offset_of!(Cpu, regs);
    pub const FLAGS: usize = CODE + offset_of!(CodeState, flags);
    pub const LEFT: usize = CODE + offset_of!(CodeState, left);
    pub const DEPTH: usize = CODE + offset_of!(CodeState, depth);
    /// `fn(cpu, place, address) -> next`: interpret the instruction there.
    pub const INTERPRET_ONE: usize = CODE + offset_of!(CodeState, interpret_one);
    /// `fn(cpu, place, pc) -> next`: make the poll that is due at `pc`. Changes no register.
    pub const POLL: usize = CODE + offset_of!(CodeState, poll);
    /// `fn(cpu, place, pc) -> UNWIND`: go on in the interpreter at `pc`.
    pub const LEAVE: usize = CODE + offset_of!(CodeState, leave);
    /// `fn(cpu, place, pc) -> next`: a jump to an address that has no compiled code.
    pub const JUMP: usize = CODE + offset_of!(CodeState, jump);
    /// `fn(cpu, pc) -> next`: the interpreter as a compiled function.
    pub const INTERPRET: usize = CODE + offset_of!(CodeState, interpret);
    pub const CELLS: usize = CODE + offset_of!(CodeState, cells);
    pub const TARGETS: usize = CODE + offset_of!(CodeState, targets);
    pub const FRAMES: usize = CODE + offset_of!(CodeState, frames);
    pub const WINDOWS: usize = CODE + offset_of!(CodeState, windows);
    pub const TLB: usize = CODE + offset_of!(CodeState, tlb);
    /// Without the T bit, and while compiled code runs, with old values of N, Z, C and V.
    pub const CPSR: usize = offset_of!(Cpu, cpsr);
    /// Coprocessor registers 1, 2 and 3.
    pub const CP15: [usize; 3] = [offset_of!(Cpu, sctlr), offset_of!(Cpu, ttbr), offset_of!(Cpu, dacr)];
    pub const TLB_TAG: usize = offset_of!(Cpu, tlb_tag_base);
    pub const TLB_SIZE: usize = size_of::<Tlb>();
    pub const TLB_ENTRIES: usize = crate::TLB_N;
    pub const TLB_VPN: usize = offset_of!(Tlb, vpn);
    pub const TLB_PERM: usize = offset_of!(Tlb, perm);
    pub const TLB_READ: usize = offset_of!(Tlb, read);
    pub const TLB_WRITE: usize = offset_of!(Tlb, write);
    /// Bits of the entry's rights that a privileged access needs.
    pub const TLB_MAY_READ: u8 = P_PR;
    pub const TLB_MAY_WRITE: u8 = P_PW;
}

impl CodeState {
    pub(super) fn new<V: Variant>(tlb: *const Tlb) -> Self {
        CodeState {
            flags: [0; 4],
            left: 0,
            depth: 0,
            interpret_one: interpret_one::<V> as *const () as usize,
            poll: poll::<V> as *const () as usize,
            leave: leave::<V> as *const () as usize,
            interpret: interpret::<V> as *const () as usize,
            jump: jump::<V> as *const () as usize,
            cells: std::ptr::null(),
            targets: std::ptr::null(),
            tlb,
            windows: [NO_WINDOW; 2],
            frames: [Frame::default(); DEPTH],
            deadline: 0,
            known: 0,
            nested: 0,
            unwind: false,
            moved: false,
            unreadable: false,
            past: [0; 64],
            suspect: None,
            interpret_until: 0,
            cleared: FxHashMap::default(),
            trouble: None,
            next_trouble: 0,
            jumped: false,
            panic: None,
            interpreted: 0,
            interpreted_one: 0,
            entered: 0,
            unwound: 0,
            polls: 0,
        }
    }

    /// What a cell holds while its function is not compiled.
    pub fn interpreter(&self) -> usize {
        self.interpret
    }
}

/// Memory that compiled code was made from, or that says where it is.
#[derive(Default)]
pub(super) struct Marks {
    /// By physical page, a bit for each word.
    words: FxHashMap<u32, Box<[u32; 32]>>,
    /// The domains that compiled code relies on, two bits each.
    domains: u32,
    bits: Vec<u8>,
}

/// A guest page that code can be translated from.
#[derive(Clone, Copy, Debug)]
pub struct CodePage {
    pub pa: u32,
    pub host: *const u8,
    /// Can the guest write it like memory?
    pub writable: bool,
}

/// One megabyte of a window.
#[derive(Clone, Copy, PartialEq)]
struct Section {
    offset: u32,
    domain: u32,
    writable: bool,
    /// Address in the host less the guest's.
    host: usize,
}

impl Cpu<'_> {
    /// No memory known to be in one piece.
    pub const NO_WINDOWS: [Window; 2] = [NO_WINDOW; 2];
}

impl<'a, V: Variant> Cpu<'a, V> {
    fn with_jit<T>(&mut self, f: impl FnOnce(&mut (dyn Jit<V> + 'a), &mut Self) -> T) -> Option<T> {
        let mut jit = self.jit.take()?;
        let result = f(&mut *jit, self);
        self.jit = Some(jit);
        Some(result)
    }

    fn here(&self) -> u32 {
        self.pc | self.thumb as u32
    }

    fn go(&mut self, pc: u32) {
        self.thumb = pc & 1 != 0;
        self.pc = pc & !1;
    }

    /// What the JIT learned about the guest's code, for a later session. Only between two runs.
    /// It holds nothing of that code. Empty without a JIT.
    pub fn learned(&mut self) -> Vec<u8> {
        self.with_jit(|jit, cpu| jit.learned(cpu)).unwrap_or_default()
    }

    /// The JIT's host code, for a later session of the same program on the same computer. Only
    /// between two runs. Whoever can change these bytes can run code in the next session, so
    /// they belong in a private directory and never into a phone that is given away.
    pub fn compiled_code(&mut self) -> Vec<u8> {
        self.with_jit(|jit, cpu| jit.compiled_code(cpu)).unwrap_or_default()
    }

    // ----- the run loop's side ----------------------------------------------------

    /// Compiled code for the poll point at pc.
    pub(super) fn compiled(&mut self) -> Option<Code> {
        if self.is_user() || !self.rw_hooks.is_empty() || !self.all_code_hooks.is_empty() || (self.until != 0 && self.until != !1) {
            return None;
        }
        if self.code.moved {
            self.find_moved_windows();
        }
        if self.code.unreadable || self.code.suspect.is_some() || self.icount < self.code.interpret_until {
            return None;
        }
        let pc = self.here();
        if !self.code.targets.is_null() {
            // SAFETY: the JIT keeps the table in place, and its code valid
            let target = unsafe { *self.code.targets.add(target_slot(pc)) };
            if target.pc == pc {
                return Some(unsafe { std::mem::transmute::<usize, Code>(target.code) });
            }
        }
        self.with_jit(|jit, cpu| jit.code(cpu, pc)).flatten()
    }

    /// Run compiled code from pc. False if all compiled code must be left.
    pub(super) fn enter(&mut self, code: Code) -> bool {
        let (depth, pc) = (self.code.depth, self.here());
        let known = std::mem::replace(&mut self.code.known, depth);
        self.hand_over();
        self.code.unwind &= self.code.nested > 0; // else there was nothing to leave
        self.stored = true;
        self.code.entered += 1;
        self.code.jumped = false;
        if let Some(jit) = &mut self.jit {
            jit.enters(pc);
        }
        // SAFETY: the JIT made it from the code at pc, and told us of nothing that changed it
        let next = unsafe { code((self as *mut Self).cast(), pc) };
        // it does not say whether it stored anything
        self.probe.changed = true;
        if next != UNWIND {
            self.take_back();
            self.code.depth = depth;
            self.code.known = known;
            self.go(next);
            (self.at_poll_point, self.polled) = (true, false);
            if let Some(jit) = &mut self.jit {
                jit.came_back(next, self.code.jumped);
            }
        }
        next != UNWIND
    }

    /// All compiled code has returned to the outermost run loop.
    pub(super) fn unwound(&mut self) {
        let pc = self.here();
        let code = &mut self.code;
        if let Some(jit) = &mut self.jit {
            jit.unwound(&code.frames[code.known as usize..code.depth as usize], pc);
        }
        (code.depth, code.known, code.nested, code.unwind) = (0, 0, 0, false);
        code.unwound += 1;
    }

    /// Must the run loop inside compiled code end? `ret` is where its function returns to.
    pub(super) fn callee_ended(&self, ret: u32) -> Option<u32> {
        if self.code.unwind {
            Some(UNWIND) // the code that called may be gone
        } else if self.at_poll_point && self.here() == ret {
            Some(ret)
        } else {
            self.jit.as_ref().is_some_and(|j| j.left()).then_some(UNWIND)
        }
    }

    /// Hand the state over to compiled code.
    fn hand_over(&mut self) {
        let f = self.cpsr;
        self.code.flags = [f, !f & 1 << 30, f >> 29 & 1, f << 3];
        self.set_deadline();
    }

    fn set_deadline(&mut self) {
        let mut deadline = if self.block_hooks.is_empty() { self.limit } else { self.limit.min(self.poll_at) };
        if self.code.trouble.is_some() {
            deadline = deadline.min(self.code.next_trouble);
        }
        // far more than between two polls, and small enough to count in 32 bits
        const FAR: i64 = 1 << 30;
        self.code.left = (deadline.min(i64::MAX as u64) as i64 - self.icount as i64).clamp(-FAR, FAR) as i32;
        self.code.deadline = self.icount.wrapping_add_signed(self.code.left.into());
    }

    fn take_back(&mut self) {
        let [n, z, c, v] = self.code.flags;
        self.cpsr = self.cpsr & 0x0FFF_FFFF | n & 1 << 31 | ((z == 0) as u32) << 30 | c << 29 | v >> 3 & 1 << 28;
        self.icount = self.code.deadline.wrapping_add_signed(-i64::from(self.code.left));
    }

    // ----- what changes under compiled code ---------------------------------------

    fn changed(&mut self, change: Change) {
        self.with_jit(|jit, cpu| jit.changed(cpu, change));
        self.code.unwind = true;
    }

    /// The address space, rights or hooks changed in a way that is not worth telling apart.
    pub(super) fn everything_changed(&mut self) {
        self.forget_marks();
        self.changed(Change::Everything);
    }

    /// Memory was written: tell the JIT if it relies on it.
    pub(super) fn memory_changed(&mut self, range: Range<u32>) {
        if self.marks.words.is_empty() || range.is_empty() {
            return;
        }
        for page in range.start >> PAGE_BITS..=(range.end - 1) >> PAGE_BITS {
            let Some(words) = self.marks.words.get(&page) else { continue };
            let base = page << PAGE_BITS;
            let (from, to) = (range.start.max(base) - base, (range.end - 1).min(base | 0xFFF) - base);
            if (from >> 2..=to >> 2).any(|w| words[(w >> 5) as usize] >> (w & 31) & 1 != 0) {
                return self.changed(Change::Written(range));
            }
        }
    }

    /// The rights of some domains changed, two bits each.
    pub(super) fn rights_changed(&mut self, changed: u32) {
        if self.marks.domains & changed != 0 {
            self.everything_changed();
        }
    }

    /// Host pages moved, or can no longer be read directly.
    pub(super) fn memory_moved(&mut self) {
        (self.code.moved, self.code.unwind) = (true, true);
    }

    /// The privilege changed: compiled code is for the privileged modes.
    pub(super) fn privilege_changed(&mut self) {
        self.code.unwind = true;
    }

    /// Code that the interpreter decoded: compiled stores must notice when it is
    /// overwritten.
    pub(super) fn decoded_changed(&mut self, page: u32) {
        let window = self.code.windows[RAM];
        let offset = (page << PAGE_BITS).wrapping_sub(window.pa);
        if window.bits.is_null() || offset >= window.size {
            return;
        }
        for word in 0..32 {
            let bits = self.code_words.get(&page).map_or(0, |w| w[word])
                | self.marks.words.get(&page).map_or(0, |w| w[word]);
            // SAFETY: a bit for each word of the window, see `find_windows`
            unsafe { window.bits.add(offset as usize / 32).cast::<u32>().add(word).write_unaligned(bits.to_le()) };
        }
    }

    pub(super) fn is_marked_page(&self, page: u32) -> bool {
        self.marks.words.contains_key(&page)
    }

    // ----- for the JIT --------------------------------------------------------------

    /// The page that the instruction at `va` is on, if it can be translated: executable in
    /// privileged modes and readable directly.
    pub fn code_page(&mut self, va: u32) -> Option<CodePage> {
        let (pa, perm, _, _) = self.walk(va).ok()?;
        let pa = pa & !0xFFF;
        let host = self.bus.host_page(pa, false).cast_const();
        (perm & P_PR != 0 && !host.is_null()).then(|| CodePage {
            pa,
            host,
            writable: !self.bus.host_page(pa, true).is_null(),
        })
    }

    /// The guest may idle here in rounds of that many instructions. Interpret enough of them
    /// for the run loop to see that they change nothing: it cannot tell for compiled code.
    pub fn watch_rounds(&mut self, round: u64) {
        self.probe.restart();
        self.code.interpret_until = self.icount + 4 * round + 100;
    }

    pub fn is_hooked(&self, va: u32) -> bool {
        self.has_addr_hook(va)
    }

    /// From now on, tell the JIT if one of these physical words is written.
    pub fn mark(&mut self, words: impl IntoIterator<Item = u32>) {
        let mut pages: Vec<u32> = Vec::new();
        for pa in words {
            let page = pa >> PAGE_BITS;
            let tlb = &mut self.tlb;
            let marks = self.marks.words.entry(page).or_insert_with(|| {
                for e in tlb.iter_mut().filter(|e| e.pa == page << PAGE_BITS) {
                    e.write = std::ptr::null_mut();
                }
                Box::new([0; 32])
            });
            let word = pa >> 2 & 0x3FF;
            marks[(word >> 5) as usize] |= 1 << (word & 31);
            if pages.last() != Some(&page) {
                pages.push(page);
            }
        }
        for page in pages {
            self.decoded_changed(page);
        }
    }

    /// The words marked on a physical page are now these.
    pub fn mark_again(&mut self, page: u32, words: impl IntoIterator<Item = u32>) {
        self.marks.words.remove(&page);
        self.mark(words);
        self.decoded_changed(page);
    }

    /// Tell the JIT if the translation of `va` changes. Returns the table words that say it.
    pub fn mark_translation(&mut self, va: u32) -> Vec<u32> {
        if self.sctlr & 1 == 0 {
            return Vec::new(); // turning the MMU on changes everything
        }
        let mva = if va < 0x0200_0000 { va | self.fcse } else { va };
        let first = ((self.ttbr & 0xFFFF_C000) | ((mva >> 20) << 2)) & self.address_mask;
        let descriptor = self.phys_word(first);
        self.marks.domains |= 3 << (2 * (descriptor >> 5 & 15));
        let mut words = vec![first];
        match descriptor & 3 {
            1 => words.push(((descriptor & 0xFFFF_FC00) | ((mva >> 12 & 0xFF) << 2)) & self.address_mask),
            3 => words.push(((descriptor & 0xFFFF_F000) | ((mva >> 10 & 0x3FF) << 2)) & self.address_mask),
            _ => {}
        }
        self.mark(words.iter().copied());
        words
    }

    /// Forget all marks and windows. No compiled code may be left that relies on them.
    pub fn forget_marks(&mut self) {
        let pages: Vec<u32> = std::mem::take(&mut self.marks.words).into_keys().collect();
        for page in pages {
            self.decoded_changed(page);
            // let stores go straight to memory again
            self.tlb.iter_mut().filter(|e| e.pa == page << PAGE_BITS).for_each(|e| *e = TLB_INVALID);
        }
        self.marks.domains = 0;
        self.code.windows = [NO_WINDOW; 2];
        (self.code.moved, self.code.unreadable) = (false, false);
    }

    fn section(&mut self, megabyte: u32) -> Option<Section> {
        let va = megabyte << 20;
        if self.sctlr & 1 != 0 {
            let table = (self.ttbr & 0xFFFF_C000) | ((if va < 0x0200_0000 { va | self.fcse } else { va } >> 20) << 2);
            if self.phys_word(table) & 3 != 2 {
                return None;
            }
        }
        let (pa, perm, _, source) = self.walk(va).ok()?;
        let writable = perm & P_PW != 0 && !self.bus.host_page(pa, true).is_null();
        let host = self.bus.host_range(pa, 1 << 20, writable) as usize;
        (perm & P_PR != 0 && host != 0).then(|| Section {
            offset: pa.wrapping_sub(va),
            domain: source.map_or(0, |s| s.domain.into()),
            writable,
            host: host.wrapping_sub(va as usize),
        })
    }

    /// The largest window around the megabyte.
    fn window_around(&mut self, megabyte: u32) -> Option<Window> {
        let section = self.section(megabyte)?;
        let (mut from, mut to) = (megabyte, megabyte + 1);
        while from > 0 && self.section(from - 1) == Some(section) {
            from -= 1;
        }
        // less than 2 GB, so that offsets stay positive
        while to < 4096 && to - from < 2047 && self.section(to) == Some(section) {
            to += 1;
        }
        let va = from << 20;
        Some(Window {
            host: section.host.wrapping_add(va as usize) as *mut u8,
            bits: std::ptr::null_mut(),
            va,
            pa: va.wrapping_add(section.offset),
            size: (to - from) << 20,
            domain: section.domain,
        })
    }

    fn watch_window(&mut self, window: Window, words: &mut Vec<u32>) {
        for megabyte in window.va >> 20..=(window.va + (window.size - 1)) >> 20 {
            words.extend(self.mark_translation(megabyte << 20));
        }
    }

    /// Look for windows in the page table, for code at `pc`, unless they are known. Returns
    /// the table words that describe new ones.
    pub fn find_windows(&mut self, pc: u32) -> Vec<u32> {
        let mut words = Vec::new();
        if self.code.windows[RAM].size == 0 {
            let mut largest = NO_WINDOW;
            let mut megabyte = 0;
            while megabyte < 4096 {
                let Some(section) = self.section(megabyte) else {
                    megabyte += 1;
                    continue;
                };
                let Some(window) = self.window_around(megabyte) else { break };
                if section.writable && window.size > largest.size {
                    largest = window;
                }
                megabyte = (window.va >> 20) + (window.size >> 20);
            }
            if largest.size != 0 {
                // generated code reads 4 bytes from any byte of it
                self.marks.bits = vec![0; largest.size as usize / 32 + 4];
                largest.bits = self.marks.bits.as_mut_ptr();
                self.code.windows[RAM] = largest;
                self.watch_window(largest, &mut words);
                let mut pages: Vec<u32> = self.code_words.keys().copied().collect();
                pages.extend(self.marks.words.keys());
                pages.into_iter().for_each(|page| self.decoded_changed(page));
            }
        }
        if self.code.windows[FLASH].size == 0 && self.section(pc >> 20).is_some_and(|s| !s.writable) {
            if let Some(window) = self.window_around(pc >> 20) {
                self.code.windows[FLASH] = window;
                self.watch_window(window, &mut words);
            }
        }
        words
    }

    /// The bus moved memory. Go on as soon as all that compiled code reads is there.
    fn find_moved_windows(&mut self) {
        (self.code.moved, self.code.unreadable) = (false, true);
        for (i, writable) in [(RAM, true), (FLASH, false)] {
            let window = self.code.windows[i];
            if window.size == 0 {
                continue;
            }
            let host = self.bus.host_range(window.pa, window.size, writable);
            if host.is_null() {
                return;
            }
            self.code.windows[i].host = host;
        }
        let bus = &mut self.bus;
        self.code.unreadable = self.marks.words.keys().any(|&page| bus.host_page(page << PAGE_BITS, false).is_null());
    }
}

// ----- calls from compiled code -----------------------------------------------------
//
// SAFETY of all: compiled code passes on the pointer that `enter` gave it, and the CPU is
// not used by anyone else until it returns.

unsafe fn cpu<'c, V: Variant>(state: *mut u8) -> &'c mut Cpu<'static, V> {
    &mut *state.cast()
}

/// Do `f` for compiled code. If it panics, all compiled code is left first.
unsafe fn called<V: Variant>(state: *mut u8, f: impl FnOnce(&mut Cpu<'static, V>) -> u32) -> u32 {
    catch_unwind(AssertUnwindSafe(|| f(cpu(state)))).unwrap_or_else(|panic| {
        let c = cpu::<V>(state);
        c.code.panic = Some(panic);
        (c.stop, c.code.unwind) = (true, true);
        UNWIND
    })
}

/// Interpret the instruction at a place, with the exact count before it. Returns what runs
/// next as compiled code does.
unsafe extern "C" fn interpret_one<V: Variant>(state: *mut u8, id: u32, va: u32) -> u32 {
    called(state, |c: &mut Cpu<'static, V>| c.interpret_one(id, va))
}

impl<V: Variant> Cpu<'_, V> {
    fn interpret_one(&mut self, id: u32, va: u32) -> u32 {
        self.take_back();
        let Place { pc, raw, poll: ends } = self.jit.as_mut().expect("compiled code runs").place(id, va);
        self.go(pc);
        self.flow = 0;
        let (f, w): (block::OpFn<V>, u32) =
            if self.thumb { (crate::thumb::decode(raw as u16), 2) } else { (crate::arm::decode(raw), 4) };
        let result = f(self, raw);
        self.icount += 1;
        self.code.interpreted_one += 1;
        self.polled = false;
        if let Err(e) = result {
            self.at_poll_point = true;
            self.stop |= self.exception(e);
            self.flow = 0;
            return UNWIND;
        }
        let flow = std::mem::take(&mut self.flow);
        self.pc = if flow & JUMPED != 0 { self.next } else { self.pc.wrapping_add(w) };
        self.at_poll_point = flow & POLL != 0;
        let next = self.here();
        // compiled code takes an address behind the instruction for no jump
        let odd_jump = flow & JUMPED != 0 && (flow & POLL == 0 || next & !1 == (pc & !1).wrapping_add(w));
        let deadline = self.code.deadline;
        self.hand_over();
        if ends || flow & LEAVE != 0 || self.stop || self.code.unwind || odd_jump || self.code.deadline != deadline {
            return UNWIND;
        }
        next
    }
}

/// Something is due at the poll point `pc`. Returns `pc` with the time left, or [`UNWIND`].
unsafe extern "C" fn poll<V: Variant>(state: *mut u8, id: u32, pc: u32) -> u32 {
    called(state, |c: &mut Cpu<'static, V>| c.poll_inside(id, pc))
}

impl<V: Variant> Cpu<'_, V> {
    fn poll_inside(&mut self, id: u32, pc: u32) -> u32 {
        self.take_back();
        self.jit.as_mut().expect("compiled code runs").place(id, pc);
        self.go(pc);
        (self.at_poll_point, self.polled) = (true, false);
        self.code.polls += 1;
        // with no frame left for a call, the run loop goes on at the callee
        if self.trouble_is_due() || self.icount >= self.limit || self.code.depth as usize >= DEPTH {
            return UNWIND;
        }
        let (regs, cpsr) = (self.regs, self.cpsr);
        if self.icount >= self.poll_at && !self.block_hooks.is_empty() {
            self.run_block_hooks(0);
            let moved = self.here() != pc || self.flow != 0;
            self.flow = 0;
            if moved || self.stop || self.code.unwind || self.regs != regs || self.cpsr != cpsr || self.looks_idle() {
                return UNWIND;
            }
        }
        self.hand_over();
        pc
    }
}

impl<V: Variant> Cpu<'_, V> {
    /// Was compiled code in this very state at an earlier poll? Then it may be a loop that
    /// waits for a device, which the run loop can skip but compiled code can not.
    fn looks_idle(&mut self) -> bool {
        if !self.idle_skip || self.code.cleared.contains_key(&self.pc) {
            return false;
        }
        let mut hasher = FxHasher::default();
        (self.pc, self.regs, self.cpsr).hash(&mut hasher);
        let hash = hasher.finish();
        let idle = std::mem::replace(&mut self.code.past[(hash >> 58) as usize], hash) == hash;
        if idle {
            self.code.suspect = Some(self.pc);
        }
        idle
    }

    /// The time to find an idle loop is over.
    pub(super) fn clear_suspect(&mut self) {
        if let Some(pc) = self.code.suspect.take() {
            self.code.cleared.insert(pc, ());
        }
    }

    /// The run loop skipped rounds of a loop through pc.
    pub(super) fn found_idle(&mut self, pa: u32, round: u64) {
        self.code.suspect = None;
        self.code.interpret_until = 0;
        let pc = self.here();
        self.with_jit(|jit, cpu| jit.idle(cpu, pc, pa, round));
    }

    /// Drops all code if a test asked for it.
    pub(super) fn trouble_is_due(&mut self) -> bool {
        let due = self.code.trouble.is_some() && self.icount >= self.code.next_trouble;
        if due {
            self.code.next_trouble = self.icount + self.code.trouble.unwrap_or(0);
            self.everything_changed();
        }
        due
    }
}

/// Go on in the interpreter at `pc`, where compiled code ends.
unsafe extern "C" fn leave<V: Variant>(state: *mut u8, id: u32, pc: u32) -> u32 {
    called(state, |c: &mut Cpu<'static, V>| c.leave(id, pc))
}

impl<V: Variant> Cpu<'_, V> {
    fn leave(&mut self, id: u32, pc: u32) -> u32 {
        self.take_back();
        let place = self.jit.as_mut().expect("compiled code runs").place(id, pc);
        self.go(pc);
        (self.at_poll_point, self.polled) = (place.poll, false);
        UNWIND
    }
}

/// The interpreter as a compiled function: run the guest function at `pc`, which the last
/// frame called, until it returns.
unsafe extern "C" fn interpret<V: Variant>(state: *mut u8, pc: u32) -> u32 {
    called(state, |c: &mut Cpu<'static, V>| run_inside(c, pc, None))
}

/// A jump to `pc` in the function of a place, to an address without compiled code.
unsafe extern "C" fn jump<V: Variant>(state: *mut u8, id: u32, pc: u32) -> u32 {
    called(state, |c: &mut Cpu<'static, V>| c.jump_outside(id, pc))
}

impl<V: Variant> Cpu<'_, V> {
    fn jump_outside(&mut self, id: u32, pc: u32) -> u32 {
        if self.code.depth == self.code.known {
            // nobody called: the run loop is the next to see it
            self.jit.as_mut().expect("compiled code runs").place(id, pc);
            self.code.jumped = true;
            return pc;
        }
        run_inside(self, pc, Some(id))
    }
}

fn run_inside<V: Variant>(c: &mut Cpu<'_, V>, pc: u32, from: Option<u32>) -> u32 {
    c.take_back();
    c.probe.changed = true; // as in `enter`
    c.go(pc);
    (c.at_poll_point, c.polled) = (true, true);
    let (known, depth) = (c.code.known, c.code.depth);
    let calls = known as usize..depth as usize;
    let ret = c.code.frames[depth as usize - 1].returns_to;
    c.jit.as_mut().expect("compiled code runs").interpret(&c.code.frames[calls], pc, from);
    c.code.known = depth;
    if c.code.nested as usize >= DEPTH {
        return UNWIND;
    }
    c.code.nested += 1;
    let next = c.run_loop(Some(ret));
    if next != UNWIND {
        c.code.nested -= 1;
        c.code.known = known;
        c.jit.as_mut().expect("compiled code runs").returned();
        c.hand_over();
    }
    next
}
