//! Translates guest functions into the operations of a code generator.
//!
//! Registers and flags are variables of the host function. What they hold in the CPU state
//! is out of date where they are `dirty`: every way out writes those back.

use nemu_cpu_arm926::fxhash::FxHashMap;
use nemu_cpu_arm926::jit::{layout, Place, Window, DEPTH};

use crate::facts::{Analysis, Bits, Check, Name, Plan};
use crate::function::{is_bx, Block, Flow, Hints, Op, Shape, ALL, C, N, NZCV, SLOTS, V, Z};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bin {
    Add,
    Sub,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Sar,
    Ror,
    Mul,
    /// The upper half of the product, unsigned and signed.
    MulHiU,
    MulHiS,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cc {
    Eq,
    Ne,
    Ltu,
    Geu,
    Gtu,
    Leu,
    Lts,
    Ges,
    Gts,
    Les,
}

/// A code generator. Values have 32 bits; shifts take the amount modulo 32.
pub trait Emit {
    type V: Copy;
    /// A host pointer.
    type P: Copy;
    type B: Copy;

    fn imm(&mut self, v: u32) -> Self::V;
    /// One of the [`VARIABLES`]. The slots of the guest state come first.
    fn get(&mut self, slot: usize) -> Self::V;
    fn set(&mut self, slot: usize, v: Self::V);
    fn bin(&mut self, op: Bin, a: Self::V, b: Self::V) -> Self::V;
    fn clz(&mut self, a: Self::V) -> Self::V;
    /// 1 or 0.
    fn cmp(&mut self, cc: Cc, a: Self::V, b: Self::V) -> Self::V;
    fn select(&mut self, c: Self::V, yes: Self::V, no: Self::V) -> Self::V;
    /// A word of the CPU state, by its offset.
    fn field(&mut self, offset: usize) -> Self::V;
    fn set_field(&mut self, offset: usize, v: Self::V);

    fn block(&mut self) -> Self::B;
    /// The code that follows belongs to `b`. If `complete`, nothing later goes there.
    fn start(&mut self, b: Self::B, complete: bool);
    /// The block just begun runs rarely.
    fn cold(&mut self);
    fn goto(&mut self, b: Self::B);
    fn branch(&mut self, c: Self::V, yes: Self::B, no: Self::B);
    fn switch(&mut self, v: Self::V, targets: &[(u32, Self::B)], otherwise: Self::B);
    fn ret(&mut self, v: Self::V);

    /// Where the byte at `va` is, in a window that begins at `base`.
    fn in_window(&mut self, window: usize, base: u32, va: Self::V) -> Self::P;
    /// Not 0 if code lies in one of the words that `mask` selects, up to 25 from `word` on.
    fn code_bits(&mut self, window: usize, word: Self::V, mask: u32) -> Self::V;
    /// Look up a TLB entry: is it there with the rights, and where is the address?
    fn tlb(&mut self, va: Self::V, write: bool) -> (Self::V, Self::P);
    fn load(&mut self, p: Self::P, offset: i32, size: u32, signed: bool) -> Self::V;
    fn store(&mut self, p: Self::P, offset: i32, size: u32, v: Self::V);

    /// Call the function at `offset` in the state.
    fn helper(&mut self, offset: usize, a: Self::V, b: Self::V) -> Self::V;
    fn open_call(&mut self, depth: Self::V, function: u32, returns_to: u32);
    /// The code in a cell.
    fn cell(&mut self, cell: u32) -> Self::P;
    /// The table of compiled code: does it have `pc`, and what?
    fn target(&mut self, pc: Self::V) -> (Self::V, Self::P);
    /// The code of the interpreter as a function.
    fn interpreter(&mut self) -> Self::P;
    fn call(&mut self, code: Self::P, pc: Self::V) -> Self::V;
    /// Without them, jumps to other functions go through the run loop.
    fn has_tail_calls(&self) -> bool;
    fn tail_call(&mut self, code: Self::P, pc: Self::V);
}

/// How a memory instruction gets at its data.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Window(usize),
    Tlb,
}

/// Why a place calls back into Rust.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// To interpret an instruction, with the way it tried itself.
    One(Access),
    /// To poll, or for a jump.
    Inside,
    /// At a call. The place is where it returns to.
    Call,
    /// The code there is not compiled.
    Exit,
}

/// What is known of how a memory instruction gets at its data.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trust {
    /// It never failed, or never ran.
    Guess,
    /// It failed, and this is what it met.
    Known,
    /// It failed although its address was right: near code, misaligned, or because of what it
    /// did for others. None should rely on it again.
    Alone,
}

/// What the lifter needs from the code cache.
pub trait Context {
    /// A number for a place that calls back into Rust.
    fn place(&mut self, place: Place, kind: Kind) -> u32;
    fn cell(&mut self, callee: u32) -> u32;
    fn access(&self, pc: u32) -> Access;
    /// What is behind it.
    fn trust(&self, pc: u32) -> Trust;
    /// The word at a constant address, if it can only change like code does.
    fn constant(&mut self, va: u32) -> Option<u32>;
}

#[derive(Clone, Copy)]
enum Carry<T> {
    /// In its variable.
    Slot,
    Add(T, T),
    Sub(T, T),
    Bit(T, u32),
    Is(T),
}

#[derive(Clone, Copy)]
enum Overflow<T> {
    Slot,
    /// Of a + b = r.
    Add(T, T, T),
    /// Of a - b = r.
    Sub(T, T, T),
}

/// Flags that were set but not yet computed.
#[derive(Clone, Copy)]
struct Flags<T> {
    c: Carry<T>,
    v: Overflow<T>,
    /// All flags are those of comparing these.
    of: Option<(T, T)>,
}

impl<T> Flags<T> {
    const KNOWN: Self = Flags { c: Carry::Slot, v: Overflow::Slot, of: None };
}

pub struct Lifter<'a, E: Emit, X> {
    e: E,
    x: &'a mut X,
    shape: &'a Shape,
    hints: &'a Hints,
    windows: &'a [Window; 2],
    function: u32,
    blocks: Vec<E::B>,
    /// Returns [`RESULT`], which is not for this function.
    pass_on: E::B,
    dirty_at: Vec<u32>,
    plans: FxHashMap<u32, Plan>,
    /// Host addresses of values plus a constant, known to be in their window, in this block.
    pointers: Vec<(Name, E::P, i32)>,
    flags: Flags<E::V>,
    /// Slots that differ from the state.
    dirty: u32,
    /// Instructions of the block that are not yet subtracted from the time left.
    done: u32,
}

const LEFT: usize = SLOTS;
/// What a call or helper returned.
const RESULT: usize = SLOTS + 1;
/// Variables that a code generator must have.
pub const VARIABLES: usize = SLOTS + 2;

/// Is it a plain `ldr pc,[..]`?
fn loads_pc(op: Op) -> bool {
    let i = op.raw;
    let (before, back) = (i & 1 << 24 != 0, i & 1 << 21 != 0);
    !op.thumb() && matches!(i >> 25 & 7, 2 | 3) && i & 1 << 22 == 0 && (before || !back)
        && (before && !back || i >> 16 & 15 != 15)
}

fn slot_offset(slot: usize) -> usize {
    match slot {
        0..=14 => layout::REGS + 4 * slot,
        _ => layout::FLAGS + 4 * (slot - N),
    }
}

/// The slots that may differ from the state at the start of each block.
fn dirty_at_start(shape: &Shape, hints: &Hints) -> Vec<u32> {
    let mut at = vec![0u32; shape.blocks.len()];
    let mut work: Vec<usize> = (0..at.len()).collect();
    while let Some(i) = work.pop() {
        let Block { ops, .. } = &shape.blocks[i];
        let mut dirty = at[i];
        let mut lr = None;
        let mut flows = |pc: u32, dirty: u32| {
            if let Some(&to) = shape.index.get(&pc) {
                if at[to] | dirty != at[to] {
                    at[to] |= dirty;
                    work.push(to);
                }
            }
        };
        let mut falls = true;
        for op in ops {
            let flow = op.flow(lr);
            lr = op.lr(lr);
            dirty |= op.writes();
            falls = match flow {
                Flow::Next => true,
                Flow::Branch { to, conditional } => {
                    flows(to, dirty);
                    conditional
                }
                Flow::Call { conditional, .. } => {
                    hints.targets.get(&op.next()).into_iter().flatten().for_each(|&to| flows(to, 0));
                    flows(op.next(), if conditional { dirty } else { 0 });
                    false
                }
                Flow::Jump { conditional } => {
                    hints.targets.get(&op.pc).into_iter().flatten().for_each(|&to| flows(to, dirty));
                    conditional
                }
                Flow::Leave => false,
            };
        }
        if let (true, Some(last)) = (falls, ops.last()) {
            flows(last.next(), dirty);
        }
    }
    at
}

/// Translate `shape`, a part of `function`, from its first block on. The current block of `e`
/// is the entry of the host function.
pub fn lift<E: Emit, X: Context>(
    e: E,
    x: &mut X,
    shape: &Shape,
    hints: &Hints,
    windows: &[Window; 2],
    function: u32,
) -> E {
    let plans = Analysis::plan(shape, hints, windows, &|pc| x.access(pc), &|pc| x.trust(pc));
    let mut e = e;
    let pass_on = e.block();
    let mut l =
        Lifter { pass_on, e, x, shape, hints, windows, function, blocks: Vec::new(), dirty_at: dirty_at_start(shape, hints), plans, pointers: Vec::new(), flags: Flags::KNOWN, dirty: 0, done: 0 };
    l.reload(ALL);
    let left = l.e.field(layout::LEFT);
    l.e.set(LEFT, left);
    l.blocks = shape.blocks.iter().map(|_| l.e.block()).collect();
    l.e.goto(l.blocks[0]);
    for (i, block) in shape.blocks.iter().enumerate() {
        l.e.start(l.blocks[i], false);
        l.flags = Flags::KNOWN;
        l.dirty = l.dirty_at[i];
        l.done = 0;
        l.pointers.clear();
        l.lift_block(block);
    }
    l.e.start(pass_on, true);
    l.e.cold();
    let r = l.e.get(RESULT);
    l.e.ret(r);
    l.e
}

impl<E: Emit, X: Context> Lifter<'_, E, X> {
    // ----- small steps ----------------------------------------------------------------

    fn bin_imm(&mut self, op: Bin, a: E::V, b: u32) -> E::V {
        let b = self.e.imm(b);
        self.e.bin(op, a, b)
    }

    fn cmp_imm(&mut self, cc: Cc, a: E::V, b: u32) -> E::V {
        let b = self.e.imm(b);
        self.e.cmp(cc, a, b)
    }

    fn not(&mut self, a: E::V) -> E::V {
        self.bin_imm(Bin::Xor, a, !0)
    }

    fn write(&mut self, slot: usize, v: E::V) {
        self.e.set(slot, v);
        self.dirty |= 1 << slot;
    }

    /// Take the slots from the state.
    fn reload(&mut self, slots: u32) {
        for slot in (0..SLOTS).filter(|s| slots >> s & 1 != 0) {
            let v = self.e.field(slot_offset(slot));
            self.e.set(slot, v);
        }
    }

    // ----- flags ------------------------------------------------------------------------

    fn carry(&mut self) -> E::V {
        match self.flags.c {
            Carry::Slot => self.e.get(C),
            Carry::Add(a, r) => self.e.cmp(Cc::Ltu, r, a),
            Carry::Sub(a, b) => self.e.cmp(Cc::Geu, a, b),
            Carry::Bit(v, 31) => self.bin_imm(Bin::Shr, v, 31),
            Carry::Bit(v, n) => {
                let v = if n == 0 { v } else { self.bin_imm(Bin::Shr, v, n) };
                self.bin_imm(Bin::And, v, 1)
            }
            Carry::Is(v) => v,
        }
    }

    /// In bit 31.
    fn overflow(&mut self) -> E::V {
        let (a, b, r, sub) = match self.flags.v {
            Overflow::Slot => return self.e.get(V),
            Overflow::Add(a, b, r) => (a, b, r, false),
            Overflow::Sub(a, b, r) => (a, b, r, true),
        };
        let x = self.e.bin(Bin::Xor, a, r);
        let y = self.e.bin(Bin::Xor, if sub { a } else { r }, b);
        self.e.bin(Bin::And, x, y)
    }

    /// Put the flags into their variables.
    fn settle(&mut self) {
        if !matches!(self.flags.c, Carry::Slot) {
            let c = self.carry();
            self.e.set(C, c);
        }
        if !matches!(self.flags.v, Overflow::Slot) {
            let v = self.overflow();
            self.e.set(V, v);
        }
        self.flags = Flags::KNOWN;
    }

    fn set_nz(&mut self, r: E::V) {
        // C and V stay as they were, so comparing the old operands no longer says all
        self.flags.of = None;
        self.write(N, r);
        self.write(Z, r);
    }

    fn set_carry(&mut self, c: Carry<E::V>) {
        if !matches!(c, Carry::Slot) {
            self.flags.c = c;
            self.dirty |= 1 << C;
        }
    }

    fn add_flags(&mut self, a: E::V, b: E::V, r: E::V) {
        self.set_nz(r);
        self.flags = Flags { c: Carry::Add(a, r), v: Overflow::Add(a, b, r), of: None };
        self.dirty |= NZCV;
    }

    fn sub_flags(&mut self, a: E::V, b: E::V, r: E::V) {
        self.set_nz(r);
        self.flags = Flags { c: Carry::Sub(a, b), v: Overflow::Sub(a, b, r), of: Some((a, b)) };
        self.dirty |= NZCV;
    }

    /// Does condition `cond` hold? 1 or 0, or any other number for some.
    fn holds(&mut self, cond: u32) -> E::V {
        if let Some((a, b)) = self.flags.of {
            let cc = match cond {
                0 => Some(Cc::Eq),
                1 => Some(Cc::Ne),
                2 => Some(Cc::Geu),
                3 => Some(Cc::Ltu),
                8 => Some(Cc::Gtu),
                9 => Some(Cc::Leu),
                10 => Some(Cc::Ges),
                11 => Some(Cc::Lts),
                12 => Some(Cc::Gts),
                13 => Some(Cc::Les),
                _ => None,
            };
            if let Some(cc) = cc {
                return self.e.cmp(cc, a, b);
            }
        }
        // the odd ones are the opposites
        let no = cond & 1 != 0;
        match cond & 14 {
            0 => {
                let z = self.e.get(Z);
                self.cmp_imm(if no { Cc::Ne } else { Cc::Eq }, z, 0)
            }
            2 => {
                let c = self.carry();
                if no { self.cmp_imm(Cc::Eq, c, 0) } else { c }
            }
            4 => {
                let n = self.e.get(N);
                self.cmp_imm(if no { Cc::Ges } else { Cc::Lts }, n, 0)
            }
            6 => {
                let v = self.overflow();
                self.cmp_imm(if no { Cc::Ges } else { Cc::Lts }, v, 0)
            }
            8 => {
                let (c, z) = (self.carry(), self.e.get(Z));
                let z = self.cmp_imm(Cc::Ne, z, 0);
                let hi = self.e.bin(Bin::And, c, z);
                if no { self.cmp_imm(Cc::Eq, hi, 0) } else { hi }
            }
            10 => {
                let (n, v) = (self.e.get(N), self.overflow());
                let x = self.e.bin(Bin::Xor, n, v);
                self.cmp_imm(if no { Cc::Lts } else { Cc::Ges }, x, 0)
            }
            _ => {
                let (n, v, z) = (self.e.get(N), self.overflow(), self.e.get(Z));
                let x = self.e.bin(Bin::Xor, n, v);
                let ge = self.cmp_imm(Cc::Ges, x, 0);
                let nz = self.cmp_imm(Cc::Ne, z, 0);
                let gt = self.e.bin(Bin::And, ge, nz);
                if no { self.cmp_imm(Cc::Eq, gt, 0) } else { gt }
            }
        }
    }

    // ----- ways out -----------------------------------------------------------------------

    /// Write everything back. The code goes on as if it had not, so this can be on a side path.
    fn save(&mut self) {
        let dirty = self.dirty;
        for slot in (0..SLOTS).filter(|s| dirty >> s & 1 != 0) {
            let v = match slot {
                C => self.carry(),
                V => self.overflow(),
                _ => self.e.get(slot),
            };
            self.e.set_field(slot_offset(slot), v);
        }
        let left = self.left();
        self.e.set_field(layout::LEFT, left);
    }

    fn left(&mut self) -> E::V {
        let left = self.e.get(LEFT);
        if self.done == 0 { left } else { self.bin_imm(Bin::Sub, left, self.done) }
    }

    /// Subtract the instructions done.
    fn count(&mut self) -> E::V {
        let left = self.left();
        self.e.set(LEFT, left);
        self.done = 0;
        left
    }

    fn place(&mut self, pc: u32, raw: u32, poll: bool, kind: Kind) -> E::V {
        let id = self.x.place(Place { pc, raw, poll }, kind);
        self.e.imm(id)
    }

    /// A place to interpret `op`, and to leave compiled code behind it if `leaves`.
    fn one(&mut self, op: Op, leaves: bool) -> E::V {
        let kind = Kind::One(self.tries(op));
        self.place(op.pc, op.raw, leaves, kind)
    }

    /// The place of a call that returns to `ret`.
    fn call_place(&mut self, ret: u32) -> E::V {
        self.place(ret, 0, true, Kind::Call)
    }

    /// End here, the interpreter goes on at `pc`.
    fn leave(&mut self, pc: u32, poll: bool) {
        self.save();
        let id = self.place(pc, 0, poll, Kind::Exit);
        let pc = self.e.imm(pc);
        let r = self.e.helper(layout::LEAVE, id, pc);
        self.e.ret(r);
    }

    /// Return `r` if it is not `next`, and go on otherwise.
    fn expect(&mut self, r: E::V, next: E::V) {
        let same = self.e.block();
        let differs = self.e.cmp(Cc::Ne, r, next);
        self.e.set(RESULT, r);
        self.e.branch(differs, self.pass_on, same);
        self.e.start(same, true);
    }

    /// At the poll point `pc`, after [`Lifter::count`]: poll if it is due. If `saved`, the
    /// state is up to date.
    fn poll(&mut self, left: E::V, place: impl FnOnce(&mut Self) -> E::V, pc: E::V, saved: bool) {
        let c = self.cmp_imm(Cc::Les, left, 0);
        self.poll_if(c, place, pc, saved);
    }

    fn poll_if(&mut self, c: E::V, place: impl FnOnce(&mut Self) -> E::V, pc: E::V, saved: bool) {
        let (due, go) = (self.e.block(), self.e.block());
        self.e.branch(c, due, go);
        self.e.start(due, true);
        self.e.cold();
        if !saved {
            self.save();
        }
        let id = place(self);
        let r = self.e.helper(layout::POLL, id, pc);
        self.expect(r, pc);
        let left = self.e.field(layout::LEFT);
        self.e.set(LEFT, left);
        self.e.goto(go);
        self.e.start(go, true);
    }

    /// Go on at `pc`, with the flags settled.
    fn follow(&mut self, pc: u32, poll: bool) {
        let left = self.count();
        match self.shape.index.get(&pc) {
            Some(&block) => {
                debug_assert_eq!(self.dirty & !self.dirty_at[block], 0, "{pc:#x}");
                if poll {
                    let to = self.e.imm(pc);
                    self.poll(left, |l| l.place(pc, 0, true, Kind::Inside), to, false);
                }
                self.e.goto(self.blocks[block]);
            }
            None => self.leave(pc, poll),
        }
    }

    /// Follow a side path, and go on as if it had not been there.
    fn aside(&mut self, f: impl FnOnce(&mut Self)) {
        let before = (self.flags, self.dirty, self.done);
        f(self);
        (self.flags, self.dirty, self.done) = before;
    }

    /// Let the interpreter do `op`. The state must be saved. Goes on if it runs through.
    fn interpret(&mut self, op: Op, va: E::V) {
        let id = self.one(op, false);
        let r = self.e.helper(layout::INTERPRET_ONE, id, va);
        let next = self.e.imm(op.next());
        self.expect(r, next);
        self.reload(op.writes());
    }

    /// Let the interpreter do an instruction that is not translated.
    fn interpret_all(&mut self, op: Op) {
        self.save();
        self.settle();
        let none = self.e.imm(0);
        self.interpret(op, none);
        // the state is up to date now, but for `left`
        self.dirty = 0;
    }

    // ----- calls and jumps ----------------------------------------------------------------

    /// Where execution goes when `v` is loaded into pc or given to `bx`: bit 0 selects Thumb.
    fn interworking(&mut self, v: E::V) -> E::V {
        let arm = self.not(v);
        let arm = self.bin_imm(Bin::And, arm, 1);
        let bit = self.bin_imm(Bin::Shl, arm, 1);
        let mask = self.not(bit);
        self.e.bin(Bin::And, v, mask)
    }

    /// Call `to`, which begins at `pc`. lr is set.
    fn call(&mut self, op: Op, to: Option<u32>, pc: E::V) {
        let left = self.count();
        self.save();
        let ret = op.next();
        // a poll also unwinds if the call would be too deep
        let depth = self.e.field(layout::DEPTH);
        let deep = self.cmp_imm(Cc::Geu, depth, DEPTH as u32);
        let due = self.cmp_imm(Cc::Les, left, 0);
        let due = self.e.bin(Bin::Or, deep, due);
        self.poll_if(due, |l| l.call_place(ret), pc, true);

        self.e.open_call(depth, self.function, ret);
        let deeper = self.bin_imm(Bin::Add, depth, 1);
        self.e.set_field(layout::DEPTH, deeper);
        let r = match to {
            Some(to) => {
                let cell = self.x.cell(to);
                let code = self.e.cell(cell);
                self.e.call(code, pc)
            }
            None => {
                let (known, unknown, after) = (self.e.block(), self.e.block(), self.e.block());
                let (hit, code) = self.e.target(pc);
                self.e.branch(hit, known, unknown);
                self.e.start(known, true);
                let r = self.e.call(code, pc);
                self.e.set(RESULT, r);
                self.e.goto(after);
                self.e.start(unknown, true);
                self.e.cold();
                let code = self.e.interpreter();
                let r = self.e.call(code, pc);
                self.e.set(RESULT, r);
                self.e.goto(after);
                self.e.start(after, true);
                self.e.get(RESULT)
            }
        };
        self.dirty = 0;
        self.flags = Flags::KNOWN;

        // where it can come back to
        let back = self.e.block();
        let mut places = vec![(ret, back)];
        let others = self.hints.targets.get(&ret).map_or(&[][..], |t| &t[..]);
        for &to in others.iter().filter(|&&to| to != ret && self.shape.index.contains_key(&to)) {
            places.push((to, self.e.block()));
        }
        self.e.set(RESULT, r);
        self.e.switch(r, &places, self.pass_on);
        for (pc, block) in places {
            self.e.start(block, true);
            self.e.set_field(layout::DEPTH, depth);
            self.reload(ALL);
            let left = self.e.field(layout::LEFT);
            self.e.set(LEFT, left);
            self.done = 0;
            self.dirty = 0;
            self.follow(pc, true);
        }
    }

    /// Jump to `next`, which is known only at run time.
    fn jump(&mut self, op: Op, next: E::V) {
        self.settle();
        let left = self.count();
        let targets = self.hints.targets.get(&op.pc).map_or(&[][..], |t| &t[..]);
        if targets.is_empty() {
            // a return
            self.save();
            self.e.ret(next);
            return;
        }
        let mut inside = Vec::new();
        for &to in targets.iter().filter(|to| self.shape.index.contains_key(to)) {
            inside.push((to, self.e.block()));
        }
        let elsewhere = self.e.block();
        self.e.switch(next, &inside, elsewhere);
        for (pc, block) in inside {
            self.e.start(block, true);
            self.aside(|l| l.follow(pc, true));
        }
        self.e.start(elsewhere, true);
        self.save();
        self.poll(left, |l| l.place(op.pc, 0, true, Kind::Inside), next, true);
        if self.e.has_tail_calls() {
            let (known, unknown) = (self.e.block(), self.e.block());
            let (hit, code) = self.e.target(next);
            self.e.branch(hit, known, unknown);
            self.e.start(known, true);
            self.e.tail_call(code, next);
            self.e.start(unknown, true);
            self.e.cold();
        }
        let id = self.place(op.pc, 0, true, Kind::Inside);
        let r = self.e.helper(layout::JUMP, id, next);
        self.e.ret(r);
    }

    // ----- memory -------------------------------------------------------------------------

    /// Make sure that the access is inside window `w` and writes no code. Goes on where it is, and
    /// returns the host address. Where it is not, `op` is left to the interpreter: on a side path
    /// that ends if `ends` or others rely on this, else in the block returned.
    #[allow(clippy::too_many_arguments)]
    fn enter_window(&mut self, op: Op, w: usize, va: E::V, bytes: u32, size: u32, write: bool, ends: bool) -> (E::P, i32, Option<E::B>) {
        let base = self.windows[w].va;
        let known = self.plans.get(&op.pc).copied();
        let (check, bits, leaves) = match known {
            Some(plan) => (plan.check, plan.bits, [plan.check_leaves, plan.bits_leave]),
            None => {
                let check = Check { first: 0, bytes, shift: size.trailing_zeros() };
                let bits = Bits { first: 0, mask: (1 << bytes.div_ceil(4)) - 1 };
                (Some(check), write.then_some(bits), [false; 2])
            }
        };
        let shared = known.and_then(|p| Some((*self.pointers.iter().find(|q| q.0 == p.value.0)?, p.value.1)));
        let (p, o) = match shared {
            Some(((_, p, at), offset)) if check.is_none() => (p, offset - at),
            _ => (self.e.in_window(w, base, va), 0),
        };
        // the side path that comes back, and the one that does not
        let mut slow = [None, None];
        let same = check.is_some() && bits.is_some() && leaves[0] == leaves[1];
        let mut step = |l: &mut Self, c: E::V, leaves: bool, slow_if: bool, last: bool| {
            let side = *slow[usize::from(leaves)].get_or_insert_with(|| l.e.block());
            let go = l.e.block();
            l.e.branch(c, if slow_if { side } else { go }, if slow_if { go } else { side });
            if last && (leaves || ends) {
                let slow = side;
                l.e.start(slow, true);
                l.e.cold();
                l.save();
                let id = l.one(op, leaves);
                let r = l.e.helper(layout::INTERPRET_ONE, id, va);
                l.e.ret(r);
            }
            l.e.start(go, true);
        };
        if let Some(Check { first, bytes, shift }) = check {
            let offset = self.bin_imm(Bin::Sub, va, base.wrapping_sub(first as u32));
            // bits that say it is misaligned become the highest
            let at = if shift == 0 { offset } else { self.bin_imm(Bin::Ror, offset, shift) };
            let ok = self.cmp_imm(Cc::Leu, at, (self.windows[w].size - bytes) >> shift);
            step(self, ok, leaves[0], false, !same);
        }
        if let Some(Bits { first, mask }) = bits {
            let offset = self.bin_imm(Bin::Sub, va, base.wrapping_sub(first as u32));
            let word = self.bin_imm(Bin::Shr, offset, 2);
            let code = self.e.code_bits(w, word, mask);
            step(self, code, leaves[1], true, true);
        }
        if let Some(plan) = known.filter(|p| p.always && (p.check.is_none() || p.check_leaves)) {
            if shared.is_none() {
                self.pointers.push((plan.value.0, p, plan.value.1));
            }
        }
        (p, o, slow[0].filter(|_| !ends))
    }

    fn tries(&self, op: Op) -> Access {
        match self.plans.get(&op.pc) {
            Some(plan) => Access::Window(plan.window),
            None => self.x.access(op.pc),
        }
    }

    /// Can `op` go through a window?
    fn window(&self, op: Op, bytes: u32, write: bool) -> Option<usize> {
        if let Some(plan) = self.plans.get(&op.pc) {
            return Some(plan.window);
        }
        let Access::Window(w) = self.x.access(op.pc) else { return None };
        (self.windows[w].size >= bytes && (!write || !self.windows[w].bits.is_null())).then_some(w)
    }

    /// Do the access `op` with `fast`, which gets the host address of `va` as a pointer and an
    /// offset. Where that cannot be done directly, the interpreter does the whole instruction.
    /// `va` must hold `words` of `size` bytes; `fast` may only do things that cannot fail.
    fn access(&mut self, op: Op, va: E::V, words: u32, size: u32, write: bool, fast: impl FnOnce(&mut Self, E::P, i32)) {
        let (p, o, slow) = if let Some(w) = self.window(op, words * size, write) {
            self.enter_window(op, w, va, words * size, size, write, false)
        } else if self.tries(op) == Access::Tlb {
            let low = self.bin_imm(Bin::And, va, size - 1);
            let in_page = self.bin_imm(Bin::And, va, 0xFFF);
            let last = self.cmp_imm(Cc::Gtu, in_page, 4096 - words * size);
            let bad = self.e.bin(Bin::Or, low, last);
            let (slow, fits, there) = (self.e.block(), self.e.block(), self.e.block());
            self.e.branch(bad, slow, fits);
            self.e.start(fits, true);
            let (hit, p) = self.e.tlb(va, write);
            self.e.branch(hit, there, slow);
            self.e.start(there, true);
            (p, 0, Some(slow))
        } else {
            self.save();
            self.interpret(op, va);
            self.dirty |= op.writes();
            return;
        };
        let Some(slow) = slow else { return fast(self, p, o) };
        let after = self.e.block();
        self.aside(|l| {
            fast(l, p, o);
            l.settle();
        });
        self.e.goto(after);
        self.e.start(slow, true);
        self.e.cold();
        self.save();
        self.interpret(op, va);
        self.e.goto(after);
        self.e.start(after, true);
        self.dirty |= op.writes();
    }

    /// Load `size` bytes at `va` into `rd`; `base` is written back before.
    fn load(&mut self, op: Op, va: E::V, size: u32, signed: bool, rd: usize, base: Option<(usize, E::V)>) {
        self.access(op, va, 1, size, false, |l, p, o| {
            let v = l.e.load(p, o, size, signed);
            if let Some((rn, v)) = base {
                l.write(rn, v);
            }
            l.write(rd, v);
        });
    }

    fn store(&mut self, op: Op, va: E::V, size: u32, v: E::V, base: Option<(usize, E::V)>) {
        self.access(op, va, 1, size, true, |l, p, o| {
            l.e.store(p, o, size, v);
            if let Some((rn, v)) = base {
                l.write(rn, v);
            }
        });
    }

    fn store_list(&mut self, op: Op, va: E::V, values: Vec<E::V>, base: Option<(usize, E::V)>) {
        self.access(op, va, values.len() as u32, 4, true, |l, p, o| {
            for (i, v) in values.into_iter().enumerate() {
                l.e.store(p, o + 4 * i as i32, 4, v);
            }
            if let Some((rn, v)) = base {
                l.write(rn, v);
            }
        });
    }

    /// Load the registers in `list` from `va` on; `base` is written back before.
    fn load_list(&mut self, op: Op, va: E::V, list: u32, base: Option<(usize, E::V)>) {
        self.access(op, va, list.count_ones(), 4, false, |l, p, o| {
            let regs: Vec<usize> = (0..15).filter(|r| list >> r & 1 != 0).collect();
            let values: Vec<E::V> = (0..regs.len()).map(|i| l.e.load(p, o + 4 * i as i32, 4, false)).collect();
            if let Some((rn, v)) = base {
                l.write(rn, v);
            }
            for (r, v) in regs.into_iter().zip(values) {
                l.write(r, v);
            }
        });
    }

    /// The same if pc is loaded too, which ends the block. pc is the last word. The slow path
    /// has its own end: where the interpreter jumped.
    fn load_list_and_jump(&mut self, op: Op, va: E::V, list: u32, base: Option<(usize, E::V)>, calls: bool) {
        let bytes = 4 * list.count_ones();
        let Some(w) = self.window(op, bytes, false) else {
            self.save();
            return self.finish(op, va);
        };
        let (p, o, _) = self.enter_window(op, w, va, bytes, 4, false, true);
        let regs: Vec<usize> = (0..15).filter(|r| list >> r & 1 != 0).collect();
        let values: Vec<E::V> = (0..=regs.len()).map(|i| self.e.load(p, o + 4 * i as i32, 4, false)).collect();
        if let Some((rn, v)) = base {
            self.write(rn, v);
        }
        for (&r, &v) in regs.iter().zip(&values) {
            self.write(r, v);
        }
        self.done += 1;
        let next = self.interworking(values[regs.len()]);
        if calls { self.call(op, None, next) } else { self.jump(op, next) }
    }

    /// Let the interpreter do `op`, which ends the block, and return where it went. The state
    /// must be saved.
    fn finish(&mut self, op: Op, va: E::V) {
        let id = self.one(op, false);
        let r = self.e.helper(layout::INTERPRET_ONE, id, va);
        self.e.ret(r);
    }

    // ----- instructions ---------------------------------------------------------------------

    fn lift_block(&mut self, block: &Block) {
        let mut lr = None;
        for &op in &block.ops {
            let flow = op.flow(lr);
            let lr_before = lr;
            lr = op.lr(lr);
            match flow {
                Flow::Next => {
                    self.guarded(op, |l| if op.thumb() { l.thumb(op) } else { l.arm(op) });
                    self.done += 1;
                }
                Flow::Branch { to, conditional } => {
                    self.done += 1;
                    let poll = to & !1 <= op.at();
                    if !conditional {
                        self.settle();
                        self.follow(to, poll);
                        return;
                    }
                    let c = self.holds(op.condition());
                    let not = self.e.block();
                    match self.shape.index.get(&to) {
                        Some(&block) if !poll => {
                            // both ways count here, so that the taken one needs no block of its own
                            self.count();
                            self.aside(Self::settle);
                            self.e.branch(c, self.blocks[block], not);
                        }
                        _ => {
                            let taken = self.e.block();
                            self.e.branch(c, taken, not);
                            self.e.start(taken, true);
                            self.aside(|l| {
                                l.settle();
                                l.follow(to, poll);
                            });
                        }
                    }
                    self.e.start(not, true);
                }
                Flow::Leave => {
                    self.save();
                    let none = self.e.imm(0);
                    self.finish(op, none);
                    return;
                }
                Flow::Call { to, conditional } => {
                    if conditional {
                        let c = self.holds(op.condition());
                        let (taken, not) = (self.e.block(), self.e.block());
                        self.settle();
                        self.e.branch(c, taken, not);
                        self.e.start(not, true);
                        self.aside(|l| {
                            l.done += 1;
                            l.follow(op.next(), false);
                        });
                        self.e.start(taken, true);
                    }
                    self.lift_call(op, to, lr_before);
                    return;
                }
                Flow::Jump { conditional } => {
                    if !conditional {
                        self.lift_jump(op);
                        return;
                    }
                    let c = self.holds(op.condition());
                    self.settle();
                    let (taken, not) = (self.e.block(), self.e.block());
                    self.e.branch(c, taken, not);
                    self.e.start(taken, true);
                    self.aside(|l| l.lift_jump(op));
                    self.e.start(not, true);
                    self.done += 1;
                }
            }
        }
        let next = block.ops.last().expect("blocks are not empty").next();
        self.settle();
        self.follow(next, false);
    }

    /// Do an instruction only if its condition holds.
    fn guarded(&mut self, op: Op, f: impl FnOnce(&mut Self)) {
        if op.condition() == 14 {
            return f(self);
        }
        let i = op.raw;
        let simple = i >> 26 & 3 == 0 && i & 1 << 20 == 0 && op.writes().count_ones() == 1
            && (i & 1 << 25 != 0 || i & 0x10 == 0) && i & 0x0190_0000 != 0x0100_0000;
        let c = self.holds(op.condition());
        if simple {
            // a move or an operation without flags
            let rd = op.writes().trailing_zeros() as usize;
            let old = self.e.get(rd);
            f(self);
            let new = self.e.get(rd);
            let v = self.e.select(c, new, old);
            return self.write(rd, v);
        }
        self.settle();
        let (yes, after) = (self.e.block(), self.e.block());
        self.e.branch(c, yes, after);
        self.e.start(yes, true);
        let dirty = self.dirty;
        f(self);
        self.settle();
        self.e.goto(after);
        self.e.start(after, true);
        self.dirty |= dirty | op.writes();
    }

    fn lift_call(&mut self, op: Op, to: Option<u32>, lr: Option<u32>) {
        let behind = op.next();
        let (i, thumb) = (op.raw, op.thumb());
        let pc = match to {
            Some(to) => self.e.imm(to),
            None if thumb && i >> 11 != 8 => {
                // the second half of a call without the first
                self.save();
                let none = self.e.imm(0);
                return self.finish(op, none);
            }
            None if thumb && i & 0xFF00 == 0x4700 || !thumb && is_bx(i) => {
                let rm = if thumb { i >> 3 & 15 } else { i & 15 };
                let v = self.operand(op, rm);
                self.interworking(v)
            }
            None if loads_pc(op) => {
                let (va, base) = self.address(op);
                return self.load_list_and_jump(op, va, 1 << 15, base, true);
            }
            None => {
                // `mov lr,pc` and then a jump of any kind
                debug_assert!(lr.is_some());
                match self.jump_target(op) {
                    Some(next) => next,
                    None => {
                        self.save();
                        let none = self.e.imm(0);
                        return self.finish(op, none);
                    }
                }
            }
        };
        let links = to.is_some() || thumb && i & 0xFF80 == 0x4780 || !thumb && i & 0x0FFF_FFF0 == 0x012F_FF30;
        if links {
            let v = self.e.imm(behind);
            self.write(14, v);
        }
        self.done += 1;
        self.call(op, to, pc);
    }

    /// Where a jump through a register or from RAM goes, if that is easy to say. A load does
    /// all of the instruction.
    fn jump_target(&mut self, op: Op) -> Option<E::V> {
        let i = op.raw;
        if op.thumb() {
            let rm = i >> 3 & 15;
            let v = self.operand(op, rm);
            return Some(match i >> 8 & 3 {
                0 => {
                    let pc = self.e.imm(op.at().wrapping_add(4));
                    let v = self.e.bin(Bin::Add, pc, v);
                    self.bin_imm(Bin::Or, v, 1)
                }
                2 => self.bin_imm(Bin::Or, v, 1),
                _ => self.interworking(v),
            });
        }
        if is_bx(i) {
            let v = self.operand(op, i & 15);
            return Some(self.interworking(v));
        }
        if i >> 26 & 3 == 0 && i & 1 << 20 == 0 && (i & 1 << 25 != 0 || i & 0x10 == 0) {
            let (b, _) = self.operand2(op);
            let v = self.arithmetic(op, b, Carry::Slot)?;
            return Some(self.bin_imm(Bin::And, v, !3));
        }
        None
    }

    fn lift_jump(&mut self, op: Op) {
        let i = op.raw;
        if op.thumb() && i & 0xFF00 == 0xBD00 {
            let sp = self.e.get(13);
            let list = i & 0xFF;
            let end = self.bin_imm(Bin::Add, sp, 4 * (list.count_ones() + 1));
            return self.load_list_and_jump(op, sp, list | 1 << 15, Some((13, end)), false);
        }
        if !op.thumb() && i >> 25 & 7 == 4 && i & 1 << 22 == 0 && i >> 16 & 15 != 15 {
            let (va, base) = self.block_address(op);
            return self.load_list_and_jump(op, va, i & 0xFFFF, base, false);
        }
        if loads_pc(op) {
            let (va, base) = self.address(op);
            return self.load_list_and_jump(op, va, 1 << 15, base, false);
        }
        match self.jump_target(op) {
            Some(next) => {
                self.done += 1;
                self.jump(op, next);
            }
            None => {
                self.save();
                let none = self.e.imm(0);
                self.finish(op, none);
            }
        }
    }

    /// A register as an operand.
    fn operand(&mut self, op: Op, r: u32) -> E::V {
        match r {
            15 => self.e.imm(op.at().wrapping_add(if op.thumb() { 4 } else { 8 })),
            _ => self.e.get(r as usize),
        }
    }

    fn shift(&mut self, v: E::V, kind: u32, by: u32) -> (E::V, Carry<E::V>) {
        match (kind, by) {
            (0, 0) => (v, Carry::Slot),
            (0, _) => (self.bin_imm(Bin::Shl, v, by), Carry::Bit(v, 32 - by)),
            (1, 0) => (self.e.imm(0), Carry::Bit(v, 31)),
            (1, _) => (self.bin_imm(Bin::Shr, v, by), Carry::Bit(v, by - 1)),
            (2, 0) => (self.bin_imm(Bin::Sar, v, 31), Carry::Bit(v, 31)),
            (2, _) => (self.bin_imm(Bin::Sar, v, by), Carry::Bit(v, by - 1)),
            (_, 0) => {
                let c = self.carry();
                let c = self.bin_imm(Bin::Shl, c, 31);
                let r = self.bin_imm(Bin::Shr, v, 1);
                (self.e.bin(Bin::Or, r, c), Carry::Bit(v, 0))
            }
            _ => (self.bin_imm(Bin::Ror, v, by), Carry::Bit(v, by - 1)),
        }
    }

    /// Shift by the bottom byte of a register.
    fn shift_by(&mut self, v: E::V, kind: u32, by: E::V) -> (E::V, Carry<E::V>) {
        let by = self.bin_imm(Bin::And, by, 0xFF);
        let zero = self.e.imm(0);
        let before = self.bin_imm(Bin::Sub, by, 1);
        let (r, c) = match kind {
            0 | 1 => {
                let r = self.e.bin(if kind == 0 { Bin::Shl } else { Bin::Shr }, v, by);
                let small = self.cmp_imm(Cc::Ltu, by, 32);
                let r = self.e.select(small, r, zero);
                let last = if kind == 0 { self.e.bin(Bin::Sub, zero, by) } else { before };
                let c = self.e.bin(Bin::Shr, v, last);
                let some = self.cmp_imm(Cc::Leu, by, 32);
                (r, self.e.select(some, c, zero))
            }
            2 => {
                let most = self.e.imm(31);
                let small = self.cmp_imm(Cc::Ltu, by, 32);
                let n = self.e.select(small, by, most);
                let last = self.e.select(small, before, most);
                (self.e.bin(Bin::Sar, v, n), self.e.bin(Bin::Shr, v, last))
            }
            _ => {
                let r = self.e.bin(Bin::Ror, v, by);
                (r, self.bin_imm(Bin::Shr, r, 31))
            }
        };
        let c = self.bin_imm(Bin::And, c, 1);
        let old = self.carry();
        let some = self.cmp_imm(Cc::Ne, by, 0);
        (r, Carry::Is(self.e.select(some, c, old)))
    }

    /// The second operand of an ARM operation, and the carry of its shift.
    fn operand2(&mut self, op: Op) -> (E::V, Carry<E::V>) {
        let i = op.raw;
        if i & 1 << 25 != 0 {
            let by = (i >> 8 & 15) * 2;
            let v = (i & 0xFF).rotate_right(by);
            let r = self.e.imm(v);
            return (r, if by == 0 { Carry::Slot } else { Carry::Is(self.e.imm(v >> 31)) });
        }
        if i & 0x10 == 0 {
            let v = self.operand(op, i & 15);
            return self.shift(v, i >> 5 & 3, i >> 7 & 31);
        }
        // pc is one instruction further here
        let v = if i & 15 == 15 { self.e.imm(op.at().wrapping_add(12)) } else { self.e.get((i & 15) as usize) };
        // r15 as the amount reads as 0 in the interpreter
        let by = if i >> 8 & 15 == 15 { self.e.imm(0) } else { self.e.get((i >> 8 & 15) as usize) };
        self.shift_by(v, i >> 5 & 3, by)
    }

    /// An ARM operation. Sets the flags if it says so. The result, unless it only compares.
    fn arithmetic(&mut self, op: Op, b: E::V, shifted: Carry<E::V>) -> Option<E::V> {
        let i = op.raw;
        let sets = i & 1 << 20 != 0;
        let a = match i >> 16 & 15 {
            15 if i & 1 << 25 == 0 && i & 0x10 != 0 => self.e.imm(op.at().wrapping_add(12)),
            rn => self.operand(op, rn),
        };
        let kind = i >> 21 & 15;
        let result = match kind {
            2 | 10 => {
                let r = self.e.bin(Bin::Sub, a, b);
                if sets {
                    self.sub_flags(a, b, r);
                }
                r
            }
            3 => {
                let r = self.e.bin(Bin::Sub, b, a);
                if sets {
                    self.sub_flags(b, a, r);
                }
                r
            }
            4 | 11 => {
                let r = self.e.bin(Bin::Add, a, b);
                if sets {
                    self.add_flags(a, b, r);
                }
                r
            }
            5 => self.add_carry(a, b, sets),
            6 => {
                let b = self.not(b);
                self.add_carry(a, b, sets)
            }
            7 => {
                let a = self.not(a);
                self.add_carry(b, a, sets)
            }
            _ => {
                let r = match kind {
                    0 | 8 => self.e.bin(Bin::And, a, b),
                    1 | 9 => self.e.bin(Bin::Xor, a, b),
                    12 => self.e.bin(Bin::Or, a, b),
                    13 => b,
                    14 => {
                        let b = self.not(b);
                        self.e.bin(Bin::And, a, b)
                    }
                    _ => self.not(b),
                };
                if sets {
                    self.set_nz(r);
                    self.set_carry(shifted);
                }
                r
            }
        };
        (kind & 12 != 8).then_some(result)
    }

    fn add_carry(&mut self, a: E::V, b: E::V, sets: bool) -> E::V {
        let c = self.carry();
        let t = self.e.bin(Bin::Add, a, b);
        let r = self.e.bin(Bin::Add, t, c);
        if sets {
            let first = self.e.cmp(Cc::Ltu, t, a);
            let second = self.e.cmp(Cc::Ltu, r, t);
            let c = self.e.bin(Bin::Or, first, second);
            self.set_nz(r);
            self.flags = Flags { c: Carry::Is(c), v: Overflow::Add(a, b, r), of: None };
            self.dirty |= NZCV;
        }
        r
    }

    /// The address of a single load or store, and what the base becomes.
    fn address(&mut self, op: Op) -> (E::V, Option<(usize, E::V)>) {
        let i = op.raw;
        let half = i >> 25 & 7 == 0;
        let offset = match () {
            _ if half && i & 1 << 22 != 0 => self.e.imm(i >> 4 & 0xF0 | i & 15),
            _ if half => self.operand(op, i & 15),
            _ if i & 1 << 25 == 0 => self.e.imm(i & 0xFFF),
            _ => {
                let v = self.operand(op, i & 15);
                self.shift(v, i >> 5 & 3, i >> 7 & 31).0
            }
        };
        let base = self.operand(op, i >> 16 & 15);
        let moved = self.e.bin(if i & 1 << 23 != 0 { Bin::Add } else { Bin::Sub }, base, offset);
        let before = i & 1 << 24 != 0;
        let back = !before || i & 1 << 21 != 0;
        (if before { moved } else { base }, back.then_some(((i >> 16 & 15) as usize, moved)))
    }

    /// The lowest address of a block transfer, and what the base becomes.
    fn block_address(&mut self, op: Op) -> (E::V, Option<(usize, E::V)>) {
        let i = op.raw;
        let rn = (i >> 16 & 15) as usize;
        let bytes = 4 * (i & 0xFFFF).count_ones();
        let base = self.e.get(rn);
        let up = i & 1 << 23 != 0;
        let end = self.bin_imm(if up { Bin::Add } else { Bin::Sub }, base, bytes);
        let low = if up { base } else { end };
        // before the first word when going up, after it when going down
        let va = if up == (i & 1 << 24 != 0) { self.bin_imm(Bin::Add, low, 4) } else { low };
        let loads_base = i & 1 << 20 != 0 && i >> rn & 1 != 0;
        (va, (i & 1 << 21 != 0 && !loads_base).then_some((rn, end)))
    }

    fn arm(&mut self, op: Op) {
        let i = op.raw;
        let r = |shift: u32| (i >> shift & 15) as usize;
        let uses_pc = |shifts: &[u32]| shifts.iter().any(|&s| r(s) == 15);
        let load = i & 1 << 20 != 0;
        if i >> 28 == 15 {
            return; // PLD
        }
        match i >> 25 & 7 {
            0 if i & 0x90 == 0x90 => match i >> 5 & 3 {
                0 if i & 1 << 24 != 0 || uses_pc(&[0, 8, 12, 16]) && !(i & 0x00E0_0000 == 0 && !uses_pc(&[0, 8, 16])) => {
                    self.interpret_all(op)
                }
                0 => self.multiply(op),
                kind => {
                    let double = !load && kind >= 2;
                    let (rn, rd) = (r(16), r(12));
                    let back = i & 1 << 24 == 0 || i & 1 << 21 != 0;
                    if rd >= if double { 14 } else { 15 } || back && rn == 15 {
                        return self.interpret_all(op);
                    }
                    let (va, base) = self.address(op);
                    match (load, kind) {
                        (true, 1) => self.load(op, va, 2, false, rd, base),
                        (true, 2) => self.load(op, va, 1, true, rd, base),
                        (true, _) => self.load(op, va, 2, true, rd, base),
                        (false, 1) => {
                            let v = self.e.get(rd);
                            self.store(op, va, 2, v, base);
                        }
                        (false, 2) => self.load_list(op, va, 3 << (rd & !1), base),
                        _ => {
                            let values = vec![self.e.get(rd & !1), self.e.get(rd | 1)];
                            self.store_list(op, va, values, base);
                        }
                    }
                }
            },
            0 if i & 0x0190_0000 == 0x0100_0000 => match i >> 4 & 15 {
                1 if i >> 21 & 3 == 3 && !uses_pc(&[0, 12]) => {
                    let v = self.e.get(r(0));
                    let v = self.e.clz(v);
                    self.write(r(12), v);
                }
                0 if i >> 21 & 3 == 0 && !uses_pc(&[12]) => {
                    // mrs rd,cpsr
                    let v = self.packed_flags();
                    self.write(r(12), v);
                }
                8 | 10 | 12 | 14 if matches!(i >> 21 & 3, 0 | 3) && !uses_pc(&[0, 8, 16]) && (i >> 21 & 3 == 3 || !uses_pc(&[12])) => {
                    let mut half = |r: usize, top: bool| {
                        let v = self.e.get(r);
                        let v = if top { v } else { self.bin_imm(Bin::Shl, v, 16) };
                        self.bin_imm(Bin::Sar, v, 16)
                    };
                    let (a, b) = (half(r(0), i & 1 << 5 != 0), half(r(8), i & 1 << 6 != 0));
                    let mut v = self.e.bin(Bin::Mul, a, b);
                    if i >> 21 & 3 == 0 {
                        let c = self.e.get(r(12));
                        let sum = self.e.bin(Bin::Add, v, c);
                        // Q says that it did not fit, and stays set
                        let (x, y) = (self.e.bin(Bin::Xor, v, sum), self.e.bin(Bin::Xor, c, sum));
                        let q = self.e.bin(Bin::And, x, y);
                        let q = self.bin_imm(Bin::Shr, q, 31);
                        let q = self.bin_imm(Bin::Shl, q, 27);
                        let cpsr = self.e.field(layout::CPSR);
                        let cpsr = self.e.bin(Bin::Or, cpsr, q);
                        self.e.set_field(layout::CPSR, cpsr);
                        v = sum;
                    }
                    self.write(r(16), v);
                }
                _ => self.interpret_all(op),
            },
            1 if i & 0x0190_0000 == 0x0100_0000 => self.interpret_all(op),
            0 | 1 => {
                let (b, shifted) = self.operand2(op);
                if let Some(v) = self.arithmetic(op, b, shifted) {
                    self.write(r(12), v);
                }
            }
            kind @ (2 | 3) => {
                let after = i & 1 << 24 == 0;
                let back = after || i & 1 << 21 != 0;
                if kind == 3 && i & 0x10 != 0 || after && i & 1 << 21 != 0 || back && r(16) == 15 {
                    return self.interpret_all(op);
                }
                let size = if i & 1 << 22 != 0 { 1 } else { 4 };
                if load && size == 4 && kind == 2 && r(16) == 15 {
                    let offset = i & 0xFFF;
                    let pc = op.at().wrapping_add(8);
                    let va = if i & 1 << 23 != 0 { pc.wrapping_add(offset) } else { pc.wrapping_sub(offset) };
                    if let Some(v) = self.x.constant(va) {
                        let v = self.e.imm(v);
                        return self.write(r(12), v);
                    }
                }
                let (va, base) = self.address(op);
                if load {
                    self.load(op, va, size, false, r(12), base);
                } else {
                    let v = self.operand(op, i >> 12 & 15);
                    self.store(op, va, size, v, base);
                }
            }
            4 if i & 1 << 22 != 0 || r(16) == 15 || i & 0xFFFF == 0 => self.interpret_all(op),
            4 => {
                let (va, base) = self.block_address(op);
                if load {
                    self.load_list(op, va, i & 0xFFFF, base);
                } else {
                    let values = (0..16).filter(|r| i >> r & 1 != 0).map(|r| self.operand(op, r)).collect();
                    self.store_list(op, va, values, base);
                }
            }
            // cache maintenance and write buffers do not exist; c7,c0,4 waits for an interrupt
            7 if i & 0x0FFF_0F10 == 0x0E07_0F10 && i & 0xEF != 0x80 => {}
            // control, translation table and domains
            7 if i & 0x0FFC_0FFF == 0x0E10_0F10 && r(16) >= 1 && r(12) != 15 => {
                let v = self.e.field(layout::CP15[r(16) - 1]);
                self.write(r(12), v);
            }
            _ => self.interpret_all(op),
        }
    }

    /// CPSR as `mrs` reads it in ARM state.
    fn packed_flags(&mut self) -> E::V {
        let cpsr = self.e.field(layout::CPSR);
        let mut v = self.bin_imm(Bin::And, cpsr, 0x0FFF_FFFF);
        let n = self.e.get(N);
        let n = self.bin_imm(Bin::And, n, 1 << 31);
        let z = self.e.get(Z);
        let z = self.cmp_imm(Cc::Eq, z, 0);
        let z = self.bin_imm(Bin::Shl, z, 30);
        let c = self.carry();
        let c = self.bin_imm(Bin::Shl, c, 29);
        let o = self.overflow();
        let o = self.bin_imm(Bin::Shr, o, 31);
        let o = self.bin_imm(Bin::Shl, o, 28);
        for bit in [n, z, c, o] {
            v = self.e.bin(Bin::Or, v, bit);
        }
        v
    }

    fn multiply(&mut self, op: Op) {
        let i = op.raw;
        let r = |shift: u32| (i >> shift & 15) as usize;
        let (a, b) = (self.e.get(r(0)), self.e.get(r(8)));
        let accumulates = i & 1 << 21 != 0;
        let mut lo = self.e.bin(Bin::Mul, a, b);
        if i & 1 << 23 == 0 {
            if accumulates {
                let c = self.e.get(r(12));
                lo = self.e.bin(Bin::Add, lo, c);
            }
            self.write(r(16), lo);
            if i & 1 << 20 != 0 {
                self.set_nz(lo);
            }
            return;
        }
        let mut hi = self.e.bin(if i & 1 << 22 != 0 { Bin::MulHiS } else { Bin::MulHiU }, a, b);
        if accumulates {
            let (c, d) = (self.e.get(r(12)), self.e.get(r(16)));
            lo = self.e.bin(Bin::Add, lo, c);
            let carry = self.e.cmp(Cc::Ltu, lo, c);
            hi = self.e.bin(Bin::Add, hi, d);
            hi = self.e.bin(Bin::Add, hi, carry);
        }
        self.write(r(12), lo);
        self.write(r(16), hi);
        if i & 1 << 20 != 0 {
            let any = self.e.bin(Bin::Or, lo, hi);
            self.set_nz(hi);
            self.write(Z, any);
        }
    }

    fn thumb(&mut self, op: Op) {
        let i = op.raw;
        let low = |shift: u32| (i >> shift & 7) as usize;
        let (rd, rs, r8) = (low(0), low(3), low(8));
        match i >> 11 {
            0..=2 => {
                let v = self.e.get(rs);
                let (r, c) = self.shift(v, i >> 11, i >> 6 & 31);
                self.write(rd, r);
                self.set_nz(r);
                self.set_carry(c);
            }
            3 => {
                let b = if i & 1 << 10 != 0 { self.e.imm(i >> 6 & 7) } else { self.e.get(low(6)) };
                let a = self.e.get(rs);
                self.thumb_add(rd, a, b, i & 1 << 9 != 0);
            }
            4 => {
                let v = self.e.imm(i & 0xFF);
                self.write(r8, v);
                self.set_nz(v);
            }
            5 => {
                let (a, b) = (self.e.get(r8), self.e.imm(i & 0xFF));
                let r = self.e.bin(Bin::Sub, a, b);
                self.sub_flags(a, b, r);
            }
            6 | 7 => {
                let (a, b) = (self.e.get(r8), self.e.imm(i & 0xFF));
                self.thumb_add(r8, a, b, i >> 11 == 7);
            }
            8 if i & 0x400 == 0 => self.thumb_operation(op),
            8 => {
                let rd = i & 7 | i >> 4 & 8;
                let (a, b) = (self.operand(op, rd), self.operand(op, i >> 3 & 15));
                match i >> 8 & 3 {
                    0 => {
                        let r = self.e.bin(Bin::Add, a, b);
                        self.write(rd as usize, r);
                    }
                    1 => {
                        let r = self.e.bin(Bin::Sub, a, b);
                        self.sub_flags(a, b, r);
                    }
                    _ => self.write(rd as usize, b),
                }
            }
            9 => {
                let va = (op.at().wrapping_add(4) & !3).wrapping_add((i & 0xFF) << 2);
                match self.x.constant(va) {
                    Some(v) => {
                        let v = self.e.imm(v);
                        self.write(r8, v);
                    }
                    None => {
                        let va = self.e.imm(va);
                        self.load(op, va, 4, false, r8, None);
                    }
                }
            }
            0x0A | 0x0B => {
                let (a, b) = (self.e.get(rs), self.e.get(low(6)));
                let va = self.e.bin(Bin::Add, a, b);
                match i >> 9 & 7 {
                    kind @ 0..=2 => {
                        let v = self.e.get(rd);
                        self.store(op, va, 4 >> kind, v, None);
                    }
                    3 => self.load(op, va, 1, true, rd, None),
                    4 => self.load(op, va, 4, false, rd, None),
                    5 => self.load(op, va, 2, false, rd, None),
                    6 => self.load(op, va, 1, false, rd, None),
                    _ => self.load(op, va, 2, true, rd, None),
                }
            }
            kind @ 0x0C..=0x13 => {
                let (base, offset, size, rd) = match kind {
                    0x12 | 0x13 => (13, (i & 0xFF) << 2, 4, r8),
                    _ => {
                        let size = [4, 1, 2][(kind as usize - 0x0C) / 2];
                        (rs, (i >> 6 & 31) * size, size, rd)
                    }
                };
                let base = self.e.get(base);
                let va = self.bin_imm(Bin::Add, base, offset);
                if kind & 1 != 0 {
                    self.load(op, va, size, false, rd, None);
                } else {
                    let v = self.e.get(rd);
                    self.store(op, va, size, v, None);
                }
            }
            0x14 => {
                let v = self.e.imm((op.at().wrapping_add(4) & !3).wrapping_add((i & 0xFF) << 2));
                self.write(r8, v);
            }
            0x15 => {
                let sp = self.e.get(13);
                let v = self.bin_imm(Bin::Add, sp, (i & 0xFF) << 2);
                self.write(r8, v);
            }
            0x16 | 0x17 => {
                let sp = self.e.get(13);
                let list = i & 0xFF | if i & 0x900 == 0x100 { 1 << 14 } else { 0 };
                match i >> 8 & 15 {
                    0 => {
                        let v = self.bin_imm(if i & 0x80 != 0 { Bin::Sub } else { Bin::Add }, sp, (i & 0x7F) << 2);
                        self.write(13, v);
                    }
                    _ if list == 0 => self.interpret_all(op),
                    4 | 5 => {
                        let start = self.bin_imm(Bin::Sub, sp, 4 * list.count_ones());
                        let values = (0..15).filter(|r| list >> r & 1 != 0).map(|r| self.e.get(r)).collect();
                        self.store_list(op, start, values, Some((13, start)));
                    }
                    _ => {
                        let end = self.bin_imm(Bin::Add, sp, 4 * list.count_ones());
                        self.load_list(op, sp, list, Some((13, end)));
                    }
                }
            }
            0x18 | 0x19 if i & 0xFF == 0 => {}
            0x18 | 0x19 => {
                let base = self.e.get(r8);
                let list = i & 0xFF;
                let end = self.bin_imm(Bin::Add, base, 4 * list.count_ones());
                if i >> 11 == 0x19 {
                    self.load_list(op, base, list, Some((r8, end)));
                } else {
                    let values = (0..8).filter(|r| list >> r & 1 != 0).map(|r| self.e.get(r)).collect();
                    self.store_list(op, base, values, Some((r8, end)));
                }
            }
            0x1E => {
                let v = self.e.imm(op.at().wrapping_add(4).wrapping_add(((i << 21) as i32 >> 9) as u32));
                self.write(14, v);
            }
            _ => self.interpret_all(op),
        }
    }

    fn thumb_add(&mut self, rd: usize, a: E::V, b: E::V, sub: bool) {
        let r = self.e.bin(if sub { Bin::Sub } else { Bin::Add }, a, b);
        self.write(rd, r);
        if sub {
            self.sub_flags(a, b, r);
        } else {
            self.add_flags(a, b, r);
        }
    }

    fn thumb_operation(&mut self, op: Op) {
        let i = op.raw;
        let rd = (i & 7) as usize;
        let (a, b) = (self.e.get(rd), self.e.get((i >> 3 & 7) as usize));
        let r = match i >> 6 & 15 {
            0 | 8 => self.e.bin(Bin::And, a, b),
            1 => self.e.bin(Bin::Xor, a, b),
            kind @ (2 | 3 | 4 | 7) => {
                let (r, c) = self.shift_by(a, if kind == 7 { 3 } else { kind - 2 }, b);
                self.write(rd, r);
                self.set_nz(r);
                return self.set_carry(c);
            }
            5 => {
                let r = self.add_carry(a, b, true);
                return self.write(rd, r);
            }
            6 => {
                let b = self.not(b);
                let r = self.add_carry(a, b, true);
                return self.write(rd, r);
            }
            9 => {
                let zero = self.e.imm(0);
                return self.thumb_add(rd, zero, b, true);
            }
            10 => {
                let r = self.e.bin(Bin::Sub, a, b);
                return self.sub_flags(a, b, r);
            }
            11 => {
                let r = self.e.bin(Bin::Add, a, b);
                return self.add_flags(a, b, r);
            }
            12 => self.e.bin(Bin::Or, a, b),
            13 => self.e.bin(Bin::Mul, a, b),
            14 => {
                let b = self.not(b);
                self.e.bin(Bin::And, a, b)
            }
            _ => self.not(b),
        };
        if i >> 6 & 15 != 8 {
            self.write(rd, r);
        }
        self.set_nz(r);
    }
}

