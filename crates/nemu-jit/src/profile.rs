//! Follows the guest's calls and returns by their effect, whatever instruction makes them,
//! and notes for each function which code ran and where its jumps went.

use nemu_cpu_arm926::{fxhash::FxHashMap, jit::Frame, Exit, Jit, Ran};

#[cfg(any(feature = "cranelift", feature = "wasm", test))]
use crate::saved::Saved;

/// Calls remembered per task, and tasks remembered. The oldest are forgotten: returns to
/// them then look like the start of a new function.
const DEPTH: usize = 64;

/// How far behind the return address a `switch` helper jumps at most.
const SWITCH_TABLE: u32 = 0x400;

/// How often a jump from an earlier session counts, so that it stays ahead of new ones.
#[cfg(any(feature = "cranelift", feature = "wasm", test))]
const RECALLED: u64 = 1 << 16;

/// Straight code in a function. The same code can belong to several.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Block {
    /// The function's first instruction. Like all addresses here, with bit 0 set for Thumb.
    pub function: u32,
    pub start: u32,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Seen {
    /// The most instructions that ran in one go.
    pub len: u32,
    pub runs: u64,
    pub instructions: u64,
    /// Times it was reached by a jump backwards in the same function.
    pub rounds: u64,
    /// Times it was reached by a jump through a register in the same function.
    pub jumped_to: u64,
}

/// A jump through a register that stays in its function. Also the way back from a callee
/// that returned to another place than the one behind the call.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Jump {
    /// The instruction, or where the callee should have returned to.
    pub at: u32,
    pub to: u32,
}

/// What is known of a function.
#[derive(Default)]
pub struct Function {
    nodes: Vec<u32>,
    pub jumps: FxHashMap<Jump, u64>,
    /// Instructions the interpreter ran in it, less what [`Profile::pay`] took.
    pub work: u64,
}

#[derive(Clone, Copy, Debug)]
struct Call {
    /// Where it goes on after the call.
    returns_to: u32,
    function: u32,
}

/// A block with what was seen of it.
struct Node {
    block: Block,
    seen: Seen,
    /// The node that followed last time, to look at before the index.
    follower: u32,
}

#[derive(Default)]
pub struct Profile {
    nodes: Vec<Node>,
    index: FxHashMap<Block, u32>,
    functions: Vec<Function>,
    function_index: FxHashMap<u32, u32>,
    /// The node that ran last.
    current: u32,
    /// Instructions that ran in `worked` and are not yet noted there.
    work: u64,
    worked: u32,
    worked_index: u32,
    /// Times that a stack was set aside or taken up.
    switches: u64,
    /// The function that runs, and its callers.
    function: u32,
    stack: Vec<Call>,
    /// Stacks of tasks that do not run now, and of code that was interrupted.
    parked: Vec<Vec<Call>>,
    /// Where the CPU should go on. None before the first instruction.
    next: Option<u32>,
}

impl Jit for Profile {
    fn ran(&mut self, ran: Ran) {
        self.runs(ran.start);
        self.next = Some(ran.next);

        let from = Block { function: self.function, start: ran.start };
        if self.function != self.worked {
            self.note_work();
        }
        self.work += u64::from(ran.len);
        let node = match self.nodes.get(self.current as usize).map(|n| n.follower) {
            Some(n) if self.nodes[n as usize].block == from => n,
            _ => self.node(from),
        };
        if let Some(last) = self.nodes.get_mut(self.current as usize) {
            last.follower = node;
        }
        self.current = node;
        let seen = &mut self.nodes[node as usize].seen;
        seen.len = seen.len.max(ran.len);
        seen.runs += 1;
        seen.instructions += u64::from(ran.len);

        if ran.exit == Exit::Jump {
            self.jump(from, &ran);
        }
        if ran.exit != Exit::Fall && ran.next <= ran.start && self.function == from.function {
            let head = self.node(Block { start: ran.next, ..from });
            self.nodes[head as usize].seen.rounds += 1;
            self.nodes[node as usize].follower = head;
        }
    }
}

impl Profile {
    /// Everything that ran, or was jumped to.
    pub fn blocks(&self) -> impl Iterator<Item = (Block, Seen)> + '_ {
        self.nodes.iter().map(|n| (n.block, n.seen))
    }

    pub fn jumps(&self) -> impl Iterator<Item = Jump> + '_ {
        self.functions.iter().flat_map(|f| f.jumps.keys().copied())
    }

    /// The function that runs now.
    pub fn function(&self) -> u32 {
        self.function
    }

    pub fn seen(&self, block: Block) -> Option<Seen> {
        self.index.get(&block).map(|&n| self.nodes[n as usize].seen)
    }

    pub fn known(&self, function: u32) -> Option<&Function> {
        self.function_index.get(&function).map(|&i| &self.functions[i as usize])
    }

    /// The blocks of a function, by address.
    pub fn blocks_of(&self, function: u32) -> impl Iterator<Item = (u32, Seen)> + '_ {
        let nodes = self.known(function).map_or(&[][..], |f| &f.nodes);
        nodes.iter().map(|&n| &self.nodes[n as usize]).map(|n| (n.block.start, n.seen))
    }

    fn function_entry(&mut self, function: u32) -> u32 {
        *self.function_index.entry(function).or_insert_with(|| {
            self.functions.push(Function::default());
            self.functions.len() as u32 - 1
        })
    }

    /// Bring the work of the current function up to date.
    pub fn note_work(&mut self) {
        let work = std::mem::take(&mut self.work);
        if let Some(f) = self.functions.get_mut(self.worked_index as usize) {
            f.work += work;
        }
        if self.worked != self.function || self.functions.is_empty() {
            self.worked = self.function;
            self.worked_index = self.function_entry(self.function);
        }
    }

    /// Instructions the interpreter ran in the current function that nothing was paid with.
    pub fn work(&mut self) -> u64 {
        self.note_work();
        self.functions[self.worked_index as usize].work
    }

    /// The same, in any function, up to the last [`Profile::note_work`].
    pub fn work_in(&self, function: u32) -> u64 {
        self.known(function).map_or(0, |f| f.work)
    }

    /// Take in what an earlier session learned, as if each block had run `runs` times.
    #[cfg(any(feature = "cranelift", feature = "wasm", test))]
    pub fn recall(&mut self, saved: &Saved, runs: u64) {
        let function = saved.function;
        for &(start, len) in &saved.ranges {
            let n = self.node(Block { function, start });
            let seen = &mut self.nodes[n as usize].seen;
            seen.len = seen.len.max(len);
            seen.runs += runs;
        }
        for &(start, _) in saved.entries.iter().filter(|e| e.0 != function) {
            let n = self.node(Block { function, start });
            self.nodes[n as usize].seen.rounds += 1;
        }
        let i = self.function_entry(function) as usize;
        for (&jump, n) in saved.jumps.iter().rev().zip(RECALLED..) {
            *self.functions[i].jumps.entry(jump).or_default() += n;
        }
    }

    /// Some of the work in `function` has paid for compiling a part of it.
    pub fn pay(&mut self, function: u32, work: u64) {
        self.note_work();
        let i = self.function_entry(function);
        let f = &mut self.functions[i as usize];
        f.work = f.work.saturating_sub(work);
    }

    // ----- what compiled code did ---------------------------------------------------

    /// The CPU is at `pc`. If that is not where it should go on, the machine moved it.
    pub fn runs(&mut self, pc: u32) {
        match self.next {
            Some(next) if next == pc => return,
            Some(next) => {
                // an interrupt or exception: its return looks like that of a call
                self.push(next);
                self.park();
            }
            None => {}
        }
        self.function = pc;
        self.next = Some(pc);
    }

    /// The CPU goes on at `pc` in `function`, after calls that nobody reported.
    pub fn go_on(&mut self, calls: &[Frame], function: u32, pc: u32) {
        for call in calls {
            self.function = call.function;
            self.push(call.returns_to);
        }
        self.function = function;
        self.next = Some(pc);
    }

    /// Compiled code that began at the current function jumped to `next`, which looks like a
    /// return.
    pub fn arrive(&mut self, next: u32) {
        self.next = Some(next);
        if let Some(i) = position(&self.stack, next) {
            self.function = self.stack[i].function;
            self.stack.truncate(i);
        } else {
            self.resume(next);
        }
    }

    /// Note that code in `function` jumped.
    pub fn jumped(&mut self, function: u32, jump: Jump) {
        let i = self.function_entry(function);
        *self.functions[i as usize].jumps.entry(jump).or_default() += 1;
        let to = self.node(Block { function, start: jump.to });
        self.nodes[to as usize].seen.jumped_to += 1;
    }

    /// How many calls are open, and a number that changes with the task.
    pub fn level(&self) -> (usize, u64) {
        (self.stack.len(), self.switches)
    }

    /// Forget the calls above a level.
    pub fn back_to(&mut self, level: usize) {
        self.stack.truncate(level);
    }

    // ----- following the interpreter ------------------------------------------------

    fn node(&mut self, block: Block) -> u32 {
        if let Some(&n) = self.index.get(&block) {
            return n;
        }
        let n = self.nodes.len() as u32;
        let i = self.function_entry(block.function);
        self.functions[i as usize].nodes.push(n);
        self.nodes.push(Node { block, seen: Seen::default(), follower: n });
        self.index.insert(block, n);
        n
    }

    fn jump(&mut self, from: Block, ran: &Ran) {
        let thumb = ran.start & 1;
        let behind = (ran.start & !1) + ran.len * if thumb != 0 { 2 } else { 4 };
        if ran.lr & !1 == behind {
            self.push(behind | thumb);
            self.function = ran.next;
        } else if let Some(i) = position(&self.stack, ran.next) {
            // a return, or a longjmp if frames above are skipped
            self.function = self.stack[i].function;
            self.stack.truncate(i);
        } else if let Some(task) = self.parked.iter().rposition(|s| s.last().is_some_and(|f| f.returns_to == ran.next)) {
            self.switch(task, ran.next);
        } else if is_return(ran.last, thumb != 0) {
            self.resume(ran.next);
        } else if self.stack.last().is_some_and(|f| (1..SWITCH_TABLE).contains(&ran.next.wrapping_sub(f.returns_to)))
            && !self.index.contains_key(&Block { function: self.stack[self.stack.len() - 1].function, start: from.start })
        {
            // a switch helper goes on in its caller, behind the table that follows the call
            let call = self.stack.pop().expect("just looked at");
            self.function = call.function;
            self.jumped(call.function, Jump { at: call.returns_to, to: ran.next });
        } else {
            let at = ran.start + (ran.len - 1) * if thumb != 0 { 2 } else { 4 };
            self.jumped(self.function, Jump { at, to: ran.next });
        }
    }

    /// Go on in another task, at `next`.
    fn resume(&mut self, next: u32) {
        match self.parked.iter().rposition(|s| position(s, next).is_some()) {
            Some(task) => self.switch(task, next),
            None => {
                // a new task, or a caller that was forgotten
                self.park();
                self.function = next;
            }
        }
    }

    fn push(&mut self, returns_to: u32) {
        if self.stack.len() == DEPTH {
            self.stack.remove(0);
        }
        self.stack.push(Call { returns_to, function: self.function });
    }

    fn park(&mut self) {
        self.switches += 1;
        let stack = std::mem::take(&mut self.stack);
        if !stack.is_empty() {
            if self.parked.len() == DEPTH {
                self.parked.remove(0);
            }
            self.parked.push(stack);
        }
    }

    /// Go on in the parked stack `task` with the frame that waits for `next`.
    fn switch(&mut self, task: usize, next: u32) {
        let mut stack = self.parked.remove(task);
        let i = position(&stack, next).expect("the caller found it");
        self.function = stack[i].function;
        stack.truncate(i);
        self.park();
        self.stack = stack;
    }
}

fn position(stack: &[Call], returns_to: u32) -> Option<usize> {
    stack.iter().rposition(|f| f.returns_to == returns_to)
}

/// Is this an instruction that only returns, from a call or an exception?
fn is_return(instruction: u32, thumb: bool) -> bool {
    if thumb {
        // pop {.., pc} ; bx lr ; mov pc, lr
        instruction & 0xFF00 == 0xBD00 || matches!(instruction, 0x4770 | 0x46F7)
    } else {
        let instruction = instruction & 0x0FFF_FFFF;
        // ldm with pc ; bx lr ; an operation with S and pc as its result ; mov pc, lr
        instruction & 0x0E10_8000 == 0x0810_8000
            || instruction == 0x012F_FF1E
            || instruction & 0x0C10_F000 == 0x0010_F000 && instruction & 0x0180_0000 != 0x0100_0000
            || instruction == 0x01A0_F00E
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nemu_cpu_arm926::{Cpu, RamBus, Bus};
    use std::{cell::RefCell, rc::Rc};

    struct Shared(Rc<RefCell<Profile>>);

    impl Jit for Shared {
        fn ran(&mut self, ran: Ran) {
            self.0.borrow_mut().ran(ran);
        }
    }

    const BASE: u32 = 0x1000;

    /// Run ARM `code` at [`BASE`] for about `count` instructions.
    fn machine(code: &[(u32, u32)]) -> (Cpu<'static>, Rc<RefCell<Profile>>) {
        let mut bus = RamBus::new();
        bus.map(0, 0x1_0000).unwrap();
        for &(at, word) in code {
            bus.write32(at, word).unwrap();
        }
        let mut cpu = Cpu::new(Box::new(bus));
        cpu.reg_write(12, 0x8000).unwrap(); // sp
        let profile = Rc::new(RefCell::new(Profile::default()));
        cpu.jit = Some(Box::new(Shared(profile.clone())));
        (cpu, profile)
    }

    /// The blocks of each function, by address, with the times they ran.
    fn blocks(profile: &Profile, function: u32) -> Vec<(u32, u64)> {
        let mut found: Vec<_> =
            profile.blocks().filter(|(b, _)| b.function == function).map(|(b, s)| (b.start, s.runs)).collect();
        found.sort_unstable();
        found
    }

    #[test]
    fn calls_and_unusual_returns() {
        let (mut cpu, profile) = machine(&[
            (0x1000, 0xEB00_03FE), // bl 0x2000
            (0x1004, 0xE1A0_E00F), // mov lr,pc
            (0x1008, 0xE3A0_FA03), // mov pc,#0x3000 : a call too
            (0x100C, 0xEAFF_FFFB), // b 0x1000
            (0x2000, 0xE1A0_100E), // mov r1,lr
            (0x2004, 0xEB00_03FD), // bl 0x3000
            (0x2008, 0xE12F_FF11), // bx r1 : a return
            (0x3000, 0xE250_0001), // subs r0,r0,#1
            (0x3004, 0xE1A0_F00E), // mov pc,lr
        ]);
        cpu.run(BASE.into(), 0, 0, 1000).unwrap();
        let profile = profile.borrow();
        let functions: std::collections::BTreeSet<_> = profile.blocks().map(|(b, _)| b.function).collect();
        assert_eq!(functions, [0x1000, 0x2000, 0x3000].into());
        assert_eq!(profile.jumps().count(), 0);
        assert!(blocks(&profile, 0x1000).iter().all(|b| b.0 < 0x1010));
        let head = Block { function: 0x1000, start: 0x1000 };
        let rounds = profile.blocks().find(|(b, _)| *b == head).unwrap().1.rounds;
        assert!(rounds > 50, "the loop's head: {rounds}");
    }

    #[test]
    fn a_switch_helper_returns_into_its_caller() {
        let (mut cpu, profile) = machine(&[
            (0x1000, 0xEB00_03FE), // bl 0x2000
            (0x1010, 0xEAFF_FFFA), // b 0x1000
            (0x2000, 0xE28E_E00C), // add lr,lr,#12
            (0x2004, 0xE1A0_300E), // mov r3,lr
            (0x2008, 0xE12F_FF13), // bx r3
        ]);
        cpu.run(BASE.into(), 0, 0, 100).unwrap();
        let profile = profile.borrow();
        assert_eq!(blocks(&profile, 0x1000).iter().map(|b| b.0).collect::<Vec<_>>(), [0x1000, 0x1010]);
        assert_eq!(profile.jumps().collect::<Vec<_>>(), [Jump { at: 0x1004, to: 0x1010 }]);
    }

    #[test]
    fn an_interrupt_comes_back_to_the_interrupted_function() {
        let (mut cpu, profile) = machine(&[
            (0x1000, 0xEB00_03FE), // bl 0x2000
            (0x1004, 0xEAFF_FFFD), // b 0x1000
            (0x2000, 0xE280_0001), // add r0,r0,#1
            (0x2004, 0xEAFF_FFFF), // b 0x2008
            (0x2008, 0xE12F_FF1E), // bx lr
            (0x4000, 0xE12F_FF12), // the handler: bx r2
        ]);
        cpu.run(BASE.into(), 0, 0, 1).unwrap();
        for _ in 0..20 {
            // as a machine enters an interrupt
            let pc = cpu.reg_read(11).unwrap();
            cpu.reg_write(68, pc).unwrap();
            cpu.run(0x4000, 0, 0, 7).unwrap();
        }
        let profile = profile.borrow();
        let functions: std::collections::BTreeSet<_> = profile.blocks().map(|(b, _)| b.function).collect();
        assert_eq!(functions, [0x1000, 0x2000, 0x4000].into());
        assert_eq!(blocks(&profile, 0x4000), [(0x4000, 20)]);
        assert!(profile.parked.is_empty());
    }

    #[test]
    fn jumps_through_registers_are_noted() {
        let (mut cpu, profile) = machine(&[
            (0x1000, 0xE220_0010), // eor r0,r0,#0x10
            (0x1004, 0xE280_1A01), // add r1,r0,#0x1000
            (0x1008, 0xE281_1010), // add r1,r1,#0x10
            (0x100C, 0xE12F_FF11), // bx r1 : 0x1020 or 0x1010
            (0x1010, 0xEAFF_FFFA), // b 0x1000
            (0x1020, 0xEAFF_FFF6), // b 0x1000
        ]);
        cpu.run(BASE.into(), 0, 0, 100).unwrap();
        let profile = profile.borrow();
        let jumps = &profile.known(0x1000).unwrap().jumps;
        let counts = [0x1010, 0x1020].map(|to| jumps[&Jump { at: 0x100C, to }]);
        assert!(counts.iter().all(|&n| n >= 9), "{counts:?}");
    }
}
