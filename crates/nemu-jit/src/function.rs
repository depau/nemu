//! Which guest code a compiled function is made of, and where its blocks begin.

use nemu_cpu_arm926::fxhash::FxHashMap;

/// Slots of the guest state: registers 0 to 14, then the flags.
pub const N: usize = 16;
pub const Z: usize = 17;
pub const C: usize = 18;
pub const V: usize = 19;
pub const SLOTS: usize = 20;
pub const NZ: u32 = 1 << N | 1 << Z;
pub const NZC: u32 = NZ | 1 << C;
pub const NZCV: u32 = NZC | 1 << V;
/// Every slot; there is none for pc.
pub const ALL: u32 = NZCV | 0x7FFF;

#[derive(Clone, Copy, Debug)]
pub struct Op {
    /// With bit 0 set in Thumb state, like all addresses here.
    pub pc: u32,
    pub raw: u32,
}

/// Is this ARM instruction BX, BXJ or BLX with a register? There is no Jazelle here, so BXJ
/// is BX.
pub fn is_bx(i: u32) -> bool {
    matches!(i & 0x0FFF_FFF0, 0x012F_FF10 | 0x012F_FF20 | 0x012F_FF30)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    Next,
    Branch { to: u32, conditional: bool },
    /// A jump that leaves the address behind it in lr. No target: through a register.
    Call { to: Option<u32>, conditional: bool },
    /// Another jump through a register, often a return.
    Jump { conditional: bool },
    /// Always an exception.
    Leave,
}

impl Op {
    pub fn thumb(self) -> bool {
        self.pc & 1 != 0
    }

    pub fn next(self) -> u32 {
        self.pc.wrapping_add(if self.thumb() { 2 } else { 4 })
    }

    /// The address without the Thumb bit.
    pub fn at(self) -> u32 {
        self.pc & !1
    }

    /// The condition, 14 for always.
    pub fn condition(self) -> u32 {
        match self.thumb() {
            true if self.raw >> 12 == 0xD && self.raw >> 8 & 15 < 14 => self.raw >> 8 & 15,
            false if self.raw >> 28 < 14 => self.raw >> 28,
            _ => 14,
        }
    }

    /// What it does to the flow, if lr is known to hold `lr` before.
    pub fn flow(self, lr: Option<u32>) -> Flow {
        let (i, at) = (self.raw, self.at());
        let conditional = self.condition() != 14;
        let calls = lr.is_some_and(|lr| lr & !1 == self.next() & !1);
        let jump = if calls { Flow::Call { to: None, conditional } } else { Flow::Jump { conditional } };
        if self.thumb() {
            return match i >> 11 {
                0x1A | 0x1B => match i >> 8 & 15 {
                    14 | 15 => Flow::Leave,
                    _ => Flow::Branch { to: at.wrapping_add(4).wrapping_add((i as u8 as i8 as u32) << 1) | 1, conditional },
                },
                0x1C => Flow::Branch { to: at.wrapping_add(4).wrapping_add(((i << 21) as i32 >> 20) as u32) | 1, conditional },
                0x1D if i & 1 != 0 => Flow::Leave,
                0x1D | 0x1F => match lr {
                    Some(lr) if i >> 11 == 0x1F => Flow::Call { to: Some(lr.wrapping_add((i & 0x7FF) << 1) | 1), conditional },
                    Some(lr) => Flow::Call { to: Some(lr.wrapping_add((i & 0x7FF) << 1) & !3), conditional },
                    None => Flow::Call { to: None, conditional },
                },
                8 if i & 0xFF80 == 0x4780 => Flow::Call { to: None, conditional },
                8 if i & 0xFF00 == 0x4700 || i & 0xFF87 == 0x4487 || i & 0xFF87 == 0x4687 => jump,
                0x17 if i & 0xFF00 == 0xBD00 => jump,
                0x17 if i & 0xFF00 == 0xBE00 => Flow::Leave,
                0x16 | 0x17 if !matches!(i >> 8 & 15, 0 | 4 | 5 | 12) => Flow::Leave,
                _ => Flow::Next,
            };
        }
        let op = i >> 25 & 7;
        let offset = ((i << 8) as i32 >> 6) as u32;
        let to = at.wrapping_add(8).wrapping_add(offset);
        if i >> 28 == 15 {
            return match () {
                _ if op == 5 => Flow::Call { to: Some(to.wrapping_add(i >> 23 & 2) | 1), conditional },
                _ if i & 0x0D70_F000 == 0x0550_F000 => Flow::Next, // PLD
                _ => Flow::Leave,
            };
        }
        let to_pc = i >> 12 & 15 == 15;
        let load = i & 1 << 20 != 0;
        match op {
            5 if i & 1 << 24 != 0 => Flow::Call { to: Some(to), conditional },
            5 => Flow::Branch { to, conditional },
            0 if i & 0x0FFF_FFF0 == 0x012F_FF30 => Flow::Call { to: None, conditional },
            0 if is_bx(i) => jump,
            0 if i & 0x90 == 0x90 || i & 0x0190_0000 == 0x0100_0000 => Flow::Next,
            1 if i & 0x0190_0000 == 0x0100_0000 => Flow::Next,
            0 | 1 if to_pc && i >> 21 & 0xC != 8 => jump,
            2 | 3 if to_pc && load && (op == 2 || i & 0x10 == 0) => jump,
            4 if load && i & 0x8000 != 0 => jump,
            6 | 7 if !conditional && (op == 6 || i & 1 << 24 != 0 || i & 0x10 == 0 || i >> 8 & 15 != 15) => Flow::Leave,
            _ => Flow::Next,
        }
    }

    /// lr afterwards, if it is a constant.
    pub fn lr(self, before: Option<u32>) -> Option<u32> {
        let i = self.raw;
        match self.thumb() {
            true if i >> 11 == 0x1E => Some(self.at().wrapping_add(4).wrapping_add(((i << 21) as i32 >> 9) as u32)),
            true if i == 0x46FE => Some(self.at().wrapping_add(4)),
            false if i == 0xE1A0_E00F => Some(self.at().wrapping_add(8)),
            // add lr,pc,#n
            false if i & 0xFFFF_F000 == 0xE28F_E000 => {
                Some(self.at().wrapping_add(8).wrapping_add((i & 0xFF).rotate_right((i >> 8 & 15) * 2)))
            }
            _ if self.writes() & 1 << 14 != 0 => None,
            _ => before,
        }
    }

    /// The slots it may change if it completes. May name more.
    pub fn writes(self) -> u32 {
        let i = self.raw;
        let bit = |shift: u32| 1 << (i >> shift & 15);
        let mask = if self.thumb() {
            let (low, high) = (1 << (i & 7), 1 << (i >> 8 & 7));
            match i >> 11 {
                0..=2 => low | NZC,
                3 => low | NZCV,
                4 => high | NZ,
                5 => NZCV,
                6 | 7 => high | NZCV,
                8 if i & 0x400 == 0 => match i >> 6 & 15 {
                    8 => NZ,
                    10 | 11 => NZCV,
                    2 | 3 | 4 | 7 => low | NZC,
                    5 | 6 | 9 => low | NZCV,
                    _ => low | NZ,
                },
                8 => match i >> 8 & 3 {
                    1 => NZCV,
                    3 => 1 << 14,
                    _ => 1 << (i & 7 | i >> 4 & 8),
                },
                0x0A | 0x0B if i >> 9 & 7 < 3 => 0,
                0x0A | 0x0B => low,
                0x0C | 0x0E | 0x10 | 0x12 => 0,
                0x0D | 0x0F | 0x11 => low,
                0x09 | 0x13 | 0x14 | 0x15 => high,
                0x17 if i & 0xFE00 == 0xBC00 => i & 0xFF | 1 << 13,
                0x16 | 0x17 => 1 << 13,
                0x18 => high,
                0x19 => i & 0xFF | high,
                0x1D..=0x1F => 1 << 14,
                _ => 0,
            }
        } else if i >> 28 == 15 {
            1 << 14
        } else {
            let write_back = i & 1 << 24 == 0 || i & 1 << 21 != 0;
            let base = if write_back { bit(16) } else { 0 };
            let load = i & 1 << 20 != 0;
            match i >> 25 & 7 {
                0 if i & 0x90 == 0x90 => match i >> 5 & 3 {
                    0 => bit(16) | bit(12) | NZ,
                    1 if !load => base,
                    3 if !load => base,
                    2 if !load => base | 3 << (i >> 12 & 14),
                    _ => base | bit(12),
                },
                0 if i & 0x0190_0000 == 0x0100_0000 => match i >> 4 & 15 {
                    0 if i & 1 << 21 != 0 => ALL,
                    0 | 1 | 5 => bit(12),
                    2 => 0,
                    3 => 1 << 14,
                    _ => bit(16) | bit(12),
                },
                1 if i & 0x0190_0000 == 0x0100_0000 => ALL,
                0 | 1 => {
                    let op = i >> 21 & 15;
                    let result = if op & 12 == 8 { 0 } else { bit(12) };
                    match () {
                        _ if !load => result,
                        _ if result == 1 << 15 => ALL,
                        _ if matches!(op, 0 | 1 | 8 | 9 | 12..) => result | NZC,
                        _ => result | NZCV,
                    }
                }
                2 | 3 => base | if load { bit(12) } else { 0 },
                4 if i & 1 << 22 != 0 => ALL,
                4 => bit(16) | if load { i & 0xFFFF } else { 0 },
                5 => 1 << 14,
                _ if load && i >> 12 & 15 == 15 => NZCV,
                _ if load => bit(12),
                _ => 0,
            }
        };
        mask & ALL
    }

    /// Is it a load or a store?
    pub fn accesses_memory(self) -> bool {
        let i = self.raw;
        if self.thumb() {
            matches!(i >> 11, 0x0A..=0x13 | 0x18 | 0x19) || matches!(i >> 8, 0xB4 | 0xB5 | 0xBC | 0xBD)
        } else {
            i >> 28 != 15 && (matches!(i >> 25 & 7, 2..=4) || i >> 25 & 7 == 0 && i & 0x90 == 0x90 && i & 0x60 != 0)
        }
    }
}

/// What the interpreter saw of the function.
#[derive(Default)]
pub struct Hints {
    /// Instructions that ran.
    pub ran: FxHashMap<u32, ()>,
    /// Where jumps through registers went, the most frequent first. Under the address behind
    /// a call: where the callee returned to instead.
    pub targets: FxHashMap<u32, Vec<u32>>,
}

/// Straight code. It ends before the next block, before an instruction that is not in the
/// function, or with a jump.
#[derive(Debug)]
pub struct Block {
    pub start: u32,
    pub ops: Vec<Op>,
}

#[derive(Debug)]
pub struct Shape {
    /// The first is the entry.
    pub blocks: Vec<Block>,
    pub index: FxHashMap<u32, usize>,
    /// Estimated time to compile, in ns.
    pub cost: u64,
}

/// Estimated time to compile, in ns, see "Compile time" in docs/jit.md: with Cranelift, and to
/// wasm with an engine's simplest compiler.
pub const COST_FUNCTION: u64 = if cfg!(target_arch = "wasm32") { 100_000 } else { 110_000 };
const COST_BLOCK: u64 = if cfg!(target_arch = "wasm32") { 12_000 } else { 46_000 };
const COST_ACCESS: u64 = if cfg!(target_arch = "wasm32") { 10_000 } else { 38_000 };
const COST_OP: u64 = if cfg!(target_arch = "wasm32") { 1_500 } else { 6_000 };
/// A function that would cost more ends at its jumps through registers.
const COST_MOST: u64 = if cfg!(target_arch = "wasm32") { 1_250_000 } else { 5_000_000 };

fn cost(op: Op) -> u64 {
    let ends = !matches!(op.flow(None), Flow::Next);
    (if ends { COST_BLOCK } else { 0 }) + if op.accesses_memory() { COST_ACCESS } else { COST_OP }
}

struct Walk<'a> {
    fetch: &'a mut dyn FnMut(u32) -> Option<u32>,
    hints: &'a Hints,
    follow_jumps: bool,
    ops: FxHashMap<u32, Op>,
    /// Where blocks begin, in the order found.
    order: Vec<u32>,
    ordered: FxHashMap<u32, ()>,
    /// Never ran, but directly behind code that did.
    guesses: Vec<u32>,
    cost: u64,
}

impl Walk<'_> {
    fn begins(&mut self, pc: u32) {
        if self.ordered.insert(pc, ()).is_none() {
            self.order.push(pc);
        }
    }

    /// Take in all code that ran and that is reachable from `starts`, or with a limit on the
    /// cost, code that did not.
    fn from(&mut self, mut starts: Vec<u32>, limit: Option<u64>) {
        while let Some(start) = starts.pop() {
            self.begins(start);
            let (mut pc, mut lr) = (start, None);
            loop {
                if self.ops.contains_key(&pc) {
                    self.begins(pc);
                    break;
                }
                if limit.is_none() && !self.hints.ran.contains_key(&pc) {
                    self.guesses.push(pc);
                    break;
                }
                if limit.is_some_and(|l| self.cost > l) {
                    break;
                }
                let Some(raw) = (self.fetch)(pc) else { break };
                let op = Op { pc, raw };
                let flow = op.flow(lr);
                if limit.is_some() && matches!(flow, Flow::Call { .. } | Flow::Leave) {
                    break;
                }
                lr = op.lr(lr);
                self.ops.insert(pc, op);
                self.cost += cost(op);
                pc = op.next();
                match flow {
                    Flow::Next => {}
                    Flow::Branch { to, conditional } => {
                        starts.push(to);
                        if !conditional {
                            break;
                        }
                    }
                    Flow::Call { .. } => {
                        starts.extend(self.hints.targets.get(&pc).into_iter().flatten());
                        starts.push(pc);
                        break;
                    }
                    Flow::Jump { conditional } => {
                        if self.follow_jumps {
                            starts.extend(self.hints.targets.get(&op.pc).into_iter().flatten());
                        }
                        if !conditional {
                            break;
                        }
                    }
                    Flow::Leave => break,
                }
            }
        }
    }
}

/// The code to compile for `entry`. `fetch` reads an instruction, or says that it cannot be
/// compiled.
pub fn shape(entry: u32, hints: &Hints, fetch: &mut dyn FnMut(u32) -> Option<u32>) -> Option<Shape> {
    let mut walk = Walk {
        fetch,
        hints,
        follow_jumps: true,
        ops: FxHashMap::default(),
        order: Vec::new(),
        ordered: FxHashMap::default(),
        guesses: Vec::new(),
        cost: COST_FUNCTION,
    };
    walk.from(vec![entry], None);
    if walk.cost > COST_MOST {
        walk.follow_jumps = false;
        walk.ops.clear();
        walk.order.clear();
        walk.ordered.clear();
        walk.guesses.clear();
        walk.cost = COST_FUNCTION;
        walk.from(vec![entry], None);
    }
    if !walk.ops.contains_key(&entry) {
        return None;
    }
    let guesses = std::mem::take(&mut walk.guesses);
    walk.from(guesses, Some(walk.cost + walk.cost / 4));

    let mut index = FxHashMap::default();
    for &start in &walk.order {
        if walk.ops.contains_key(&start) && !index.contains_key(&start) {
            index.insert(start, index.len());
        }
    }
    let mut blocks: Vec<Block> = index.keys().map(|&start| Block { start, ops: Vec::new() }).collect();
    blocks.sort_unstable_by_key(|b| index[&b.start]);
    for block in &mut blocks {
        let (mut pc, mut lr) = (block.start, None);
        while let Some(&op) = walk.ops.get(&pc).filter(|_| pc == block.start || !index.contains_key(&pc)) {
            block.ops.push(op);
            pc = op.next();
            let flow = op.flow(lr);
            lr = op.lr(lr);
            if !matches!(flow, Flow::Next | Flow::Branch { conditional: true, .. } | Flow::Jump { conditional: true }) {
                break;
            }
        }
    }
    Some(Shape { blocks, index, cost: walk.cost })
}
