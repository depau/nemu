//! Emits WebAssembly: first a list of simple operations in blocks, and at the end the bytes.
//!
//! What is computed is a value with a number. A value used once is computed where it is used,
//! others get a local. Everything has 32 bits, so there is one kind of local.

use std::mem::offset_of;

use nemu_cpu_arm926::jit::{layout, Frame, Target, Window, TARGETS};

use super::structure::{single_entries, structure, Blocks, Next, Structure, Token, NONE};
use crate::lift::{Bin, Cc, Emit, VARIABLES};

/// More variables than the lifter has: pointers that stay the same while a function runs,
/// since all code is left when memory moves. The first of two windows each, less the
/// address where the window begins, and its bitmap.
const HOST: usize = VARIABLES;
const BITS: usize = HOST + 2;
const TLB: usize = BITS + 2;
const LOOKUP: usize = TLB + 1;
/// The entry of a loop that has several.
const ENTRY: usize = LOOKUP + 1;
const ALL: usize = ENTRY + 1;
const _: () = assert!(ALL <= 32);

/// Numbers of the types that a module begins with, see [`super::module`].
const CODE: u8 = 0;
const HELPER: u8 = 1;

/// Instructions of wasm.
mod op {
    pub const UNREACHABLE: u8 = 0x00;
    pub const BLOCK: u8 = 0x02;
    pub const LOOP: u8 = 0x03;
    pub const IF: u8 = 0x04;
    pub const END: u8 = 0x0B;
    pub const BR: u8 = 0x0C;
    pub const BR_IF: u8 = 0x0D;
    pub const RETURN: u8 = 0x0F;
    pub const CALL_INDIRECT: u8 = 0x11;
    pub const RETURN_CALL_INDIRECT: u8 = 0x13;
    pub const DROP: u8 = 0x1A;
    pub const SELECT: u8 = 0x1B;
    pub const GET: u8 = 0x20;
    pub const SET: u8 = 0x21;
    pub const TEE: u8 = 0x22;
    pub const LOAD: u8 = 0x28;
    pub const LOAD8_S: u8 = 0x2C;
    pub const LOAD8_U: u8 = 0x2D;
    pub const LOAD16_S: u8 = 0x2E;
    pub const LOAD16_U: u8 = 0x2F;
    pub const STORE: u8 = 0x36;
    pub const STORE8: u8 = 0x3A;
    pub const STORE16: u8 = 0x3B;
    pub const CONST: u8 = 0x41;
    pub const EQZ: u8 = 0x45;
    pub const EQ: u8 = 0x46;
    pub const NE: u8 = 0x47;
    pub const CLZ: u8 = 0x67;
    pub const ADD: u8 = 0x6A;
    pub const SUB: u8 = 0x6B;
    pub const AND: u8 = 0x71;
    pub const SHL: u8 = 0x74;
    pub const SHR: u8 = 0x76;
    pub const MUL64: u8 = 0x7E;
    pub const SHR64: u8 = 0x88;
    pub const CONST64: u8 = 0x42;
    pub const WRAP: u8 = 0xA7;
    pub const EXTEND_S: u8 = 0xAC;
    pub const EXTEND_U: u8 = 0xAD;
    /// A block without a result.
    pub const EMPTY: u8 = 0x40;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// The number `a`.
    Const,
    /// The pointer to the CPU state.
    State,
    /// Variable `a`.
    Get,
    /// An instruction with one or two operands.
    Unary(u8),
    Binary(u8),
    /// The upper half of a product.
    High { signed: bool },
    /// `c` ? `a` : `b`.
    Select,
    /// From `a` plus the constant `b`. The guest's memory and the emulator's are apart.
    Load { op: u8, guest: bool },
    // the others are not only values
    /// Variable `a` becomes `b`.
    Set,
    /// `c` at `a` plus the constant `b`.
    Store { op: u8, guest: bool },
    /// The function `a`, with `b`.
    Call,
    /// The function `a`, with `b` and `c`.
    Helper,
}

#[derive(Clone, Copy, Debug)]
struct Inst {
    kind: Kind,
    a: u32,
    b: u32,
    c: u32,
}

impl Inst {
    fn operands(&self) -> impl Iterator<Item = u32> {
        let (a, b, c) = (Some(self.a), Some(self.b), Some(self.c));
        match self.kind {
            Kind::Const | Kind::State | Kind::Get => [None; 3],
            Kind::Unary(_) | Kind::Load { .. } => [a, None, None],
            Kind::Binary(_) | Kind::High { .. } | Kind::Call => [a, b, None],
            Kind::Select | Kind::Helper => [a, b, c],
            Kind::Set => [None, b, None],
            Kind::Store { .. } => [a, None, c],
        }
        .into_iter()
        .flatten()
    }

    fn only_value(&self) -> bool {
        !matches!(self.kind, Kind::Set | Kind::Store { .. } | Kind::Call | Kind::Helper)
    }
}

/// How a block ends. Where it goes on to is noted apart.
#[derive(Clone, Copy)]
enum End {
    Go,
    /// By a condition.
    If(u32),
    Return(u32),
    /// The function, and its argument.
    Tail(u32, u32),
}

struct Block {
    /// Its instructions.
    from: u32,
    to: u32,
    end: End,
}

/// The function being emitted.
pub struct Builder {
    insts: Vec<Inst>,
    blocks: Vec<Block>,
    next: Vec<Next>,
    cold: Vec<bool>,
    current: usize,
    /// Can the engine call without coming back?
    tails: bool,
}

const STATE: u32 = 0;

impl Builder {
    pub fn new(tails: bool) -> Self {
        let mut e = Builder { insts: Vec::with_capacity(1 << 10), blocks: Vec::new(), next: Vec::new(), cold: Vec::new(), current: 0, tails };
        let entry = e.block();
        e.start(entry, true);
        e.push(Kind::State, 0, 0, 0);
        for window in 0..2 {
            let at = layout::WINDOWS + window * size_of::<Window>();
            let (host, va) = (e.field(at + offset_of!(Window, host)), e.field(at + offset_of!(Window, va)));
            let host = e.push(Kind::Binary(op::SUB), host, va, 0);
            e.set(HOST + window, host);
            let bits = e.field(at + offset_of!(Window, bits));
            e.set(BITS + window, bits);
        }
        for (variable, field) in [(TLB, layout::TLB), (LOOKUP, layout::TARGETS)] {
            let v = e.field(field);
            e.set(variable, v);
        }
        e
    }

    fn push(&mut self, kind: Kind, a: u32, b: u32, c: u32) -> u32 {
        self.insts.push(Inst { kind, a, b, c });
        self.insts.len() as u32 - 1
    }

    fn constant(&self, v: u32) -> Option<u32> {
        let i = &self.insts[v as usize];
        (i.kind == Kind::Const).then_some(i.a)
    }

    fn end(&mut self, end: End, next: Next) {
        let block = &mut self.blocks[self.current];
        (block.to, block.end) = (self.insts.len() as u32, end);
        self.next[self.current] = next;
    }

    /// base + index * size
    fn element(&mut self, base: u32, index: u32, size: usize) -> u32 {
        let size = self.imm(size as u32);
        let index = self.bin(Bin::Mul, index, size);
        self.bin(Bin::Add, base, index)
    }

    fn load_state(&mut self, at: u32, offset: usize) -> u32 {
        self.push(Kind::Load { op: op::LOAD, guest: false }, at, offset as u32, 0)
    }

    /// Go on by the value `v`, by halves. `targets` are sorted.
    fn search(&mut self, v: u32, targets: &[(u32, u32)], otherwise: u32) {
        // ponytail: no `br_table`. Addresses are far apart, and functions with very many targets
        // end at their jumps.
        if targets.len() > 4 {
            let (low, high) = targets.split_at(targets.len() / 2);
            let (below, above, middle) = (self.block(), self.block(), self.imm(high[0].0));
            let c = self.cmp(Cc::Ltu, v, middle);
            self.branch(c, below, above);
            self.start(below, true);
            self.search(v, low, otherwise);
            self.start(above, true);
            return self.search(v, high, otherwise);
        }
        for (n, &(value, block)) in targets.iter().enumerate() {
            let last = n + 1 == targets.len();
            let next = if last { otherwise } else { self.block() };
            let value = self.imm(value);
            let same = self.cmp(Cc::Eq, v, value);
            self.branch(same, block, next);
            if !last {
                self.start(next, true);
            }
        }
        if targets.is_empty() {
            self.goto(otherwise);
        }
    }

    /// The function as it stands in the code section of a module.
    pub fn finish(mut self) -> Vec<u8> {
        let cold = std::mem::take(&mut self.cold);
        self.cold = cold.clone();
        single_entries(&mut self, &cold);
        let structure = structure(&self.next, &self.cold);
        Writer::new(&mut self, &structure).write(&structure)
    }
}

impl Blocks for Builder {
    fn next(&self) -> &[Next] {
        &self.next
    }

    fn note(&mut self, n: u32, to: u32) -> u32 {
        let new = self.block();
        self.start(new, false);
        let n = self.imm(n);
        self.set(ENTRY, n);
        self.goto(to);
        new
    }

    fn select(&mut self, targets: &[u32]) -> u32 {
        let new = self.block();
        self.start(new, false);
        let n = self.get(ENTRY);
        let targets: Vec<(u32, u32)> = (0..).zip(targets.iter().copied()).collect();
        self.search(n, &targets[1..], targets[0].1);
        new
    }

    fn redirect(&mut self, from: u32, old: u32, new: u32) {
        self.next[from as usize].iter_mut().filter(|n| **n == Some(old)).for_each(|n| *n = Some(new));
    }
}

impl Emit for Builder {
    type V = u32;
    type P = u32;
    type B = u32;

    fn imm(&mut self, v: u32) -> u32 {
        self.push(Kind::Const, v, 0, 0)
    }

    fn get(&mut self, slot: usize) -> u32 {
        self.push(Kind::Get, slot as u32, 0, 0)
    }

    fn set(&mut self, slot: usize, v: u32) {
        self.push(Kind::Set, slot as u32, v, 0);
    }

    fn bin(&mut self, op: Bin, a: u32, b: u32) -> u32 {
        let commutes = matches!(op, Bin::Add | Bin::And | Bin::Or | Bin::Xor | Bin::Mul);
        let (a, b) = if commutes && self.constant(a).is_some() { (b, a) } else { (a, b) };
        if let Some(y) = self.constant(b) {
            if let Some(x) = self.constant(a) {
                let v = match op {
                    Bin::Add => x.wrapping_add(y),
                    Bin::Sub => x.wrapping_sub(y),
                    Bin::And => x & y,
                    Bin::Or => x | y,
                    Bin::Xor => x ^ y,
                    Bin::Shl => x << (y & 31),
                    Bin::Shr => x >> (y & 31),
                    Bin::Sar => (x as i32 >> (y & 31)) as u32,
                    Bin::Ror => x.rotate_right(y & 31),
                    Bin::Mul => x.wrapping_mul(y),
                    Bin::MulHiU => ((u64::from(x) * u64::from(y)) >> 32) as u32,
                    Bin::MulHiS => ((i64::from(x as i32) * i64::from(y as i32)) >> 32) as u32,
                };
                return self.imm(v);
            }
            match (op, y) {
                (Bin::Sub, _) => {
                    let y = self.imm(y.wrapping_neg());
                    return self.bin(Bin::Add, a, y);
                }
                (Bin::Add | Bin::Or | Bin::Xor | Bin::Shl | Bin::Shr | Bin::Sar | Bin::Ror, 0) | (Bin::And, u32::MAX) => return a,
                (Bin::Mul, y) if y.is_power_of_two() => {
                    let by = self.imm(y.trailing_zeros());
                    return self.bin(Bin::Shl, a, by);
                }
                (Bin::Add, y) => {
                    let Inst { kind, a: x, b: z, .. } = self.insts[a as usize];
                    if kind == Kind::Binary(op::ADD) {
                        if let Some(z) = self.constant(z) {
                            let sum = self.imm(y.wrapping_add(z));
                            return self.bin(Bin::Add, x, sum);
                        }
                    }
                }
                _ => {}
            }
        }
        let kind = match op {
            Bin::Add => Kind::Binary(op::ADD),
            Bin::Sub => Kind::Binary(op::SUB),
            Bin::And => Kind::Binary(op::AND),
            Bin::Or => Kind::Binary(0x72),
            Bin::Xor => Kind::Binary(0x73),
            Bin::Shl => Kind::Binary(op::SHL),
            Bin::Shr => Kind::Binary(op::SHR),
            Bin::Sar => Kind::Binary(0x75),
            Bin::Ror => Kind::Binary(0x78),
            Bin::Mul => Kind::Binary(0x6C),
            Bin::MulHiU => Kind::High { signed: false },
            Bin::MulHiS => Kind::High { signed: true },
        };
        self.push(kind, a, b, 0)
    }

    fn clz(&mut self, a: u32) -> u32 {
        self.push(Kind::Unary(op::CLZ), a, 0, 0)
    }

    fn cmp(&mut self, cc: Cc, a: u32, b: u32) -> u32 {
        let op = match cc {
            Cc::Eq if self.constant(b) == Some(0) => return self.push(Kind::Unary(op::EQZ), a, 0, 0),
            Cc::Eq => op::EQ,
            Cc::Ne => op::NE,
            Cc::Lts => 0x48,
            Cc::Ltu => 0x49,
            Cc::Gts => 0x4A,
            Cc::Gtu => 0x4B,
            Cc::Les => 0x4C,
            Cc::Leu => 0x4D,
            Cc::Ges => 0x4E,
            Cc::Geu => 0x4F,
        };
        self.push(Kind::Binary(op), a, b, 0)
    }

    fn select(&mut self, c: u32, yes: u32, no: u32) -> u32 {
        self.push(Kind::Select, yes, no, c)
    }

    fn field(&mut self, offset: usize) -> u32 {
        self.load_state(STATE, offset)
    }

    fn set_field(&mut self, offset: usize, v: u32) {
        self.push(Kind::Store { op: op::STORE, guest: false }, STATE, offset as u32, v);
    }

    fn block(&mut self) -> u32 {
        self.blocks.push(Block { from: 0, to: 0, end: End::Go });
        self.next.push([None; 2]);
        self.cold.push(false);
        self.blocks.len() as u32 - 1
    }

    fn start(&mut self, b: u32, _complete: bool) {
        self.current = b as usize;
        self.blocks[self.current].from = self.insts.len() as u32;
    }

    fn cold(&mut self) {
        self.cold[self.current] = true;
    }

    fn goto(&mut self, b: u32) {
        self.end(End::Go, [Some(b), None]);
    }

    fn branch(&mut self, mut c: u32, mut yes: u32, mut no: u32) {
        if yes == no {
            return self.goto(yes);
        }
        loop {
            let i = self.insts[c as usize];
            match i.kind {
                Kind::Unary(op::EQZ) => (yes, no) = (no, yes),
                Kind::Binary(op::NE) if self.constant(i.b) == Some(0) => {}
                _ => break,
            }
            c = i.a;
        }
        self.end(End::If(c), [Some(yes), Some(no)]);
    }

    fn switch(&mut self, v: u32, targets: &[(u32, u32)], otherwise: u32) {
        if targets.len() <= 4 {
            return self.search(v, targets, otherwise); // the most frequent first
        }
        let mut targets = targets.to_vec();
        targets.sort_unstable();
        self.search(v, &targets, otherwise);
    }

    fn ret(&mut self, v: u32) {
        self.end(End::Return(v), [None; 2]);
    }

    fn in_window(&mut self, window: usize, _base: u32, va: u32) -> u32 {
        let host = self.get(HOST + window);
        self.bin(Bin::Add, va, host)
    }

    fn code_bits(&mut self, window: usize, word: u32, mask: u32) -> u32 {
        // at most 25 bits from any of the 8 in a byte
        let (three, seven, mask) = (self.imm(3), self.imm(7), self.imm(mask));
        let bits = self.get(BITS + window);
        let byte = self.bin(Bin::Shr, word, three);
        let at = self.bin(Bin::Add, bits, byte);
        let near = self.load_state(at, 0);
        let first = self.bin(Bin::And, word, seven);
        let near = self.bin(Bin::Shr, near, first);
        self.bin(Bin::And, near, mask)
    }

    fn tlb(&mut self, va: u32, write: bool) -> (u32, u32) {
        let (need, field) = if write {
            (layout::TLB_MAY_WRITE, layout::TLB_WRITE)
        } else {
            (layout::TLB_MAY_READ, layout::TLB_READ)
        };
        let (bits, slots) = (self.imm(12), self.imm(layout::TLB_ENTRIES as u32 - 1));
        let vpn = self.bin(Bin::Shr, va, bits);
        let slot = self.bin(Bin::And, vpn, slots);
        let tlb = self.get(TLB);
        let entry = self.element(tlb, slot, layout::TLB_SIZE);
        let tag = self.field(layout::TLB_TAG);
        let tag = self.bin(Bin::Or, tag, vpn);
        let found = self.load_state(entry, layout::TLB_VPN);
        let same = self.cmp(Cc::Eq, tag, found);
        let perm = self.push(Kind::Load { op: op::LOAD8_U, guest: false }, entry, layout::TLB_PERM as u32, 0);
        let (need, zero, low) = (self.imm(need.into()), self.imm(0), self.imm(0xFFF));
        let may = self.bin(Bin::And, perm, need);
        let may = self.cmp(Cc::Ne, may, zero);
        let page = self.load_state(entry, field);
        let there = self.cmp(Cc::Ne, page, zero);
        let ok = self.bin(Bin::And, same, may);
        let ok = self.bin(Bin::And, ok, there);
        let offset = self.bin(Bin::And, va, low);
        (ok, self.bin(Bin::Add, page, offset))
    }

    fn load(&mut self, p: u32, offset: i32, size: u32, signed: bool) -> u32 {
        let op = match (size, signed) {
            (1, false) => op::LOAD8_U,
            (1, true) => op::LOAD8_S,
            (2, false) => op::LOAD16_U,
            (2, true) => op::LOAD16_S,
            _ => op::LOAD,
        };
        let (p, offset) = self.near(p, offset);
        self.push(Kind::Load { op, guest: true }, p, offset, 0)
    }

    fn store(&mut self, p: u32, offset: i32, size: u32, v: u32) {
        let op = [op::STORE8, op::STORE16, op::STORE][size.trailing_zeros() as usize];
        let (p, offset) = self.near(p, offset);
        self.push(Kind::Store { op, guest: true }, p, offset, v);
    }

    fn helper(&mut self, offset: usize, a: u32, b: u32) -> u32 {
        let f = self.field(offset);
        self.push(Kind::Helper, f, a, b)
    }

    fn open_call(&mut self, depth: u32, function: u32, returns_to: u32) {
        let at = self.element(STATE, depth, size_of::<Frame>());
        for (field, v) in [(offset_of!(Frame, returns_to), returns_to), (offset_of!(Frame, function), function)] {
            let v = self.imm(v);
            self.push(Kind::Store { op: op::STORE, guest: false }, at, (layout::FRAMES + field) as u32, v);
        }
    }

    fn cell(&mut self, cell: u32) -> u32 {
        let cells = self.field(layout::CELLS);
        self.load_state(cells, cell as usize * size_of::<usize>())
    }

    fn target(&mut self, pc: u32) -> (u32, u32) {
        let (one, slots) = (self.imm(1), self.imm(TARGETS as u32 - 1));
        let slot = self.bin(Bin::Shr, pc, one);
        let slot = self.bin(Bin::And, slot, slots);
        let targets = self.get(LOOKUP);
        let entry = self.element(targets, slot, size_of::<Target>());
        let found = self.load_state(entry, offset_of!(Target, pc));
        let hit = self.cmp(Cc::Eq, found, pc);
        (hit, self.load_state(entry, offset_of!(Target, code)))
    }

    fn interpreter(&mut self) -> u32 {
        self.field(layout::INTERPRET)
    }

    fn call(&mut self, code: u32, pc: u32) -> u32 {
        self.push(Kind::Call, code, pc, 0)
    }

    fn has_tail_calls(&self) -> bool {
        self.tails
    }

    fn tail_call(&mut self, code: u32, pc: u32) {
        self.end(End::Tail(code, pc), [None; 2]);
    }
}

impl Builder {
    /// Offsets in wasm have no sign.
    fn near(&mut self, p: u32, offset: i32) -> (u32, u32) {
        if offset >= 0 {
            return (p, offset as u32);
        }
        let offset = self.imm(offset as u32);
        (self.bin(Bin::Add, p, offset), 0)
    }
}

/// Chooses what lies in locals and writes the bytes.
struct Writer<'a> {
    e: &'a mut Builder,
    code: Vec<u8>,
    /// For each value: uses that are still to come, the last place in the order of blocks where
    /// it is needed, or 0 if only its own block does, and its local, or [`NONE`].
    uses: Vec<u32>,
    until: Vec<u32>,
    local: Vec<u32>,
    /// The local of each variable.
    variables: [u32; ALL],
    locals: u32,
    free: Vec<u32>,
    /// Locals that are free after a place.
    expires: Vec<Vec<u32>>,
    /// Values of this block that are not computed yet, and must be before something changes: a
    /// variable or memory.
    floating: Vec<u32>,
}

impl<'a> Writer<'a> {
    /// Find out what is used, and drop the rest.
    fn new(e: &'a mut Builder, structure: &Structure) -> Self {
        let count = structure.order.len();
        let bit = |variable: u32| 1u32 << variable;
        // variables that are needed at the start of each block, by place
        let mut needed = vec![0u32; count];
        let sums: Vec<(u32, u32)> = structure.order.iter().map(|&b| {
            let Block { from, to, .. } = e.blocks[b as usize];
            e.insts[from as usize..to as usize].iter().fold((0, 0), |(uses, sets), i| match i.kind {
                Kind::Get => (uses | bit(i.a) & !sets, sets),
                Kind::Set => (uses, sets | bit(i.a)),
                _ => (uses, sets),
            })
        }).collect();
        let after = |needed: &[u32], place: usize| {
            let next = e.next[structure.order[place] as usize];
            next.iter().flatten().fold(0, |all, &b| all | needed[structure.place[b as usize] as usize])
        };
        let mut changed = true;
        while changed {
            changed = false;
            for place in (0..count).rev() {
                let (uses, sets) = sums[place];
                let new = uses | after(&needed, place) & !sets;
                changed |= std::mem::replace(&mut needed[place], new) != new;
            }
        }

        let values = e.insts.len();
        let (mut uses, mut until, mut made) = (vec![0u32; values], vec![0u32; values], vec![0u32; values]);
        for (place, &b) in structure.order.iter().enumerate() {
            let Block { from, to, .. } = e.blocks[b as usize];
            made[from as usize..to as usize].fill(place as u32);
        }
        for place in (0..count).rev() {
            let mut live = after(&needed, place);
            let mut take = |uses: &mut [u32], v: u32| {
                uses[v as usize] += 1;
                if made[v as usize] != place as u32 {
                    let until = &mut until[v as usize];
                    *until = (*until).max(structure.needed_until(made[v as usize], place as u32));
                }
            };
            let Block { from, to, end } = e.blocks[structure.order[place] as usize];
            match end {
                End::Go => {}
                End::If(v) | End::Return(v) => take(&mut uses, v),
                End::Tail(a, b) => [a, b].into_iter().for_each(|v| take(&mut uses, v)),
            }
            for v in (from..to).rev() {
                let i = &e.insts[v as usize];
                match i.kind {
                    Kind::Set if live & bit(i.a) == 0 => continue,
                    Kind::Set => live &= !bit(i.a),
                    _ if i.only_value() && uses[v as usize] == 0 => continue,
                    Kind::Get => live |= bit(i.a),
                    _ => {}
                }
                i.operands().for_each(|v| take(&mut uses, v));
                // it says that this runs
                if i.kind == Kind::Set {
                    uses[v as usize] = 1;
                }
            }
        }
        Writer {
            e,
            code: Vec::with_capacity(4 * values),
            uses,
            until,
            local: vec![NONE; values],
            variables: [NONE; ALL],
            // the CPU state, and an address that the function knows already
            locals: 2,
            free: vec![1],
            expires: vec![Vec::new(); count],
            floating: Vec::new(),
        }
    }

    fn write(mut self, structure: &Structure) -> Vec<u8> {
        let mut place = 0;
        for &token in &structure.tokens {
            match token {
                Token::Block => self.code.extend([op::BLOCK, op::EMPTY]),
                Token::Loop => self.code.extend([op::LOOP, op::EMPTY]),
                Token::End => self.code.push(op::END),
                Token::Code(block) => {
                    self.block(block);
                    self.free.append(&mut self.expires[place]);
                    place += 1;
                }
                Token::If { not } => {
                    self.negate(not);
                    self.code.extend([op::IF, op::EMPTY]);
                }
                Token::Br(depth) => self.with(op::BR, depth),
                Token::BrIf { not, depth } => {
                    self.negate(not);
                    self.with(op::BR_IF, depth);
                }
            }
        }
        // the end is never reached, but an engine does not see that
        self.code.extend([op::UNREACHABLE, op::END]);
        let mut function = Vec::with_capacity(self.code.len() + 8);
        function.push(1);
        number(&mut function, self.locals - 2);
        function.push(super::I32);
        function.append(&mut self.code);
        function
    }

    fn negate(&mut self, not: bool) {
        if not {
            self.code.push(op::EQZ);
        }
    }

    fn with(&mut self, op: u8, n: u32) {
        self.code.push(op);
        number(&mut self.code, n);
    }

    fn block(&mut self, block: u32) {
        let Block { from, to, end } = self.e.blocks[block as usize];
        self.floating.clear();
        for v in from..to {
            let i = self.e.insts[v as usize];
            if self.uses[v as usize] == 0 && (i.only_value() || i.kind == Kind::Set) {
                continue;
            }
            match i.kind {
                Kind::Get | Kind::Load { .. } => self.floating.push(v),
                Kind::Set => self.set(i),
                Kind::Store { op, guest } => {
                    self.value(i.a);
                    self.value(i.c);
                    self.settle(|l| match l.kind {
                        Kind::Load { guest: g, .. } => g == guest && (guest || i.a != STATE || l.a != STATE || l.b == i.b),
                        _ => false,
                    });
                    self.access(op, i.b);
                }
                Kind::Call | Kind::Helper => {
                    self.with(op::GET, STATE);
                    self.value(i.b);
                    if i.kind == Kind::Helper {
                        self.value(i.c);
                    }
                    self.value(i.a);
                    self.settle(|l| matches!(l.kind, Kind::Load { .. }));
                    self.code.extend([op::CALL_INDIRECT, if i.kind == Kind::Helper { HELPER } else { CODE }, 0]);
                    if self.uses[v as usize] == 0 {
                        self.code.push(op::DROP);
                    } else {
                        let local = self.new_local(v);
                        self.with(op::SET, local);
                    }
                }
                _ => {}
            }
        }
        // what other blocks use
        for v in from..to {
            let i = v as usize;
            if self.until[i] != 0 && self.uses[i] != 0 && self.local[i] == NONE && !matches!(self.e.insts[i].kind, Kind::Const | Kind::State) {
                self.keep(v);
            }
        }
        match end {
            End::Go => {}
            End::If(v) => self.value(v),
            End::Return(v) => {
                self.value(v);
                self.code.push(op::RETURN);
            }
            End::Tail(code, pc) => {
                self.with(op::GET, STATE);
                self.value(pc);
                self.value(code);
                self.code.extend([op::RETURN_CALL_INDIRECT, CODE, 0]);
            }
        }
    }

    fn set(&mut self, i: Inst) {
        let from = self.e.insts[i.b as usize];
        if from.kind == Kind::Get && from.a == i.a && self.local[i.b as usize] == NONE {
            self.uses[i.b as usize] -= 1; // it is there
            return;
        }
        self.value(i.b);
        self.settle(|l| l.kind == Kind::Get && l.a == i.a);
        let local = self.variable(i.a);
        self.with(op::SET, local);
    }

    /// Compute the floating values that `hit` selects, before that is too late.
    fn settle(&mut self, hit: impl Fn(&Inst) -> bool) {
        let mut floating = std::mem::take(&mut self.floating);
        floating.retain(|&v| {
            let waits = self.uses[v as usize] != 0 && self.local[v as usize] == NONE;
            if waits && hit(&self.e.insts[v as usize]) {
                self.keep(v);
                return false;
            }
            waits
        });
        self.floating = floating;
    }

    /// Compute a value into a local.
    fn keep(&mut self, v: u32) {
        self.compute(v);
        let local = self.new_local(v);
        self.with(op::SET, local);
    }

    fn new_local(&mut self, v: u32) -> u32 {
        let local = self.free.pop().unwrap_or_else(|| self.another());
        self.local[v as usize] = local;
        if self.until[v as usize] != 0 {
            self.expires[self.until[v as usize] as usize].push(local);
        }
        local
    }

    fn another(&mut self) -> u32 {
        self.locals += 1;
        self.locals - 1
    }

    fn variable(&mut self, variable: u32) -> u32 {
        if self.variables[variable as usize] == NONE {
            self.variables[variable as usize] = self.another();
        }
        self.variables[variable as usize]
    }

    /// Push a value for one of its uses.
    fn value(&mut self, v: u32) {
        let (n, kind) = (v as usize, self.e.insts[v as usize].kind);
        if matches!(kind, Kind::Const | Kind::State) {
            return self.compute(v);
        }
        self.uses[n] -= 1;
        let local = self.local[n];
        if local != NONE {
            self.with(op::GET, local);
            if self.uses[n] == 0 && self.until[n] == 0 {
                self.free.push(local);
            }
            return;
        }
        self.compute(v);
        if self.uses[n] != 0 && kind != Kind::Get {
            let local = self.new_local(v);
            self.with(op::TEE, local);
        }
    }

    fn compute(&mut self, v: u32) {
        let Inst { kind, a, b, c } = self.e.insts[v as usize];
        match kind {
            Kind::Const => {
                self.code.push(op::CONST);
                signed_number(&mut self.code, a as i32);
            }
            Kind::State => self.with(op::GET, STATE),
            Kind::Get => {
                let local = self.variable(a);
                self.with(op::GET, local);
            }
            Kind::Unary(op) => {
                self.value(a);
                self.code.push(op);
            }
            Kind::Binary(op) => {
                self.value(a);
                self.value(b);
                self.code.push(op);
            }
            Kind::High { signed } => {
                let extend = if signed { op::EXTEND_S } else { op::EXTEND_U };
                self.value(a);
                self.code.push(extend);
                self.value(b);
                self.code.extend([extend, op::MUL64, op::CONST64, 32, op::SHR64, op::WRAP]);
            }
            Kind::Select => {
                self.value(a);
                self.value(b);
                self.value(c);
                self.code.push(op::SELECT);
            }
            Kind::Load { op, .. } => {
                self.value(a);
                self.access(op, b);
            }
            Kind::Set | Kind::Store { .. } | Kind::Call | Kind::Helper => unreachable!("done in its place"),
        }
    }

    fn access(&mut self, op: u8, offset: u32) {
        // nothing is said about the alignment
        self.code.extend([op, 0]);
        number(&mut self.code, offset);
    }
}

/// LEB128, as wasm wants it.
pub fn number(to: &mut Vec<u8>, mut n: u32) {
    while n >= 0x80 {
        to.push(n as u8 | 0x80);
        n >>= 7;
    }
    to.push(n as u8);
}

pub fn signed_number(to: &mut Vec<u8>, mut n: i32) {
    while !(-0x40..0x40).contains(&n) {
        to.push(n as u8 | 0x80);
        n >>= 7;
    }
    to.push(n as u8 & 0x7F);
}
