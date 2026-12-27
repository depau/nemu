//! Follows the guest's calls and returns by their effect, whatever instruction makes them,
//! and notes for each function which code ran and where its jumps went.

use nemu_cpu_arm926::{fxhash::FxHashMap, Exit, Jit, Ran};

/// Calls remembered per task, and tasks remembered. The oldest are forgotten: returns to
/// them then look like the start of a new function.
const DEPTH: usize = 64;

/// How far behind the return address a `switch` helper jumps at most.
const SWITCH_TABLE: u32 = 0x400;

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
}

/// A jump through a register that stays in its function.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Jump {
    /// The block it ends.
    pub from: Block,
    pub to: u32,
}

#[derive(Clone, Copy, Debug)]
struct Frame {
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
    pub jumps: FxHashMap<Jump, u64>,
    /// The node that ran last.
    current: u32,
    /// The function that runs, and its callers.
    function: u32,
    stack: Vec<Frame>,
    /// Stacks of tasks that do not run now, and of code that was interrupted.
    parked: Vec<Vec<Frame>>,
    /// Where the CPU should go on. None before the first instruction.
    next: Option<u32>,
}

impl Jit for Profile {
    fn ran(&mut self, ran: Ran) {
        match self.next {
            Some(next) if next == ran.start => {}
            Some(next) => {
                // an interrupt or exception: its return looks like that of a call
                self.push(next);
                self.park();
                self.function = ran.start;
            }
            None => self.function = ran.start,
        }
        self.next = Some(ran.next);

        let from = Block { function: self.function, start: ran.start };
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

    fn node(&mut self, block: Block) -> u32 {
        *self.index.entry(block).or_insert_with(|| {
            let n = self.nodes.len() as u32;
            self.nodes.push(Node { block, seen: Seen::default(), follower: n });
            n
        })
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
            match self.parked.iter().rposition(|s| position(s, ran.next).is_some()) {
                Some(task) => self.switch(task, ran.next),
                None => {
                    // a new task, or a caller that was forgotten
                    self.park();
                    self.function = ran.next;
                }
            }
        } else if self.stack.last().is_some_and(|f| (1..SWITCH_TABLE).contains(&ran.next.wrapping_sub(f.returns_to)))
            && !self.index.contains_key(&Block { function: self.stack[self.stack.len() - 1].function, start: from.start })
        {
            // a switch helper goes on in its caller, behind the table that follows the call
            let caller = self.stack.pop().expect("just looked at").function;
            self.function = caller;
        } else {
            *self.jumps.entry(Jump { from, to: ran.next }).or_default() += 1;
        }
    }

    fn push(&mut self, returns_to: u32) {
        if self.stack.len() == DEPTH {
            self.stack.remove(0);
        }
        self.stack.push(Frame { returns_to, function: self.function });
    }

    fn park(&mut self) {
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

fn position(stack: &[Frame], returns_to: u32) -> Option<usize> {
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
        assert_eq!(profile.jumps.len(), 0);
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
        assert_eq!(profile.jumps.len(), 0);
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
        let from = Block { function: 0x1000, start: 0x1000 };
        let counts = [0x1010, 0x1020].map(|to| profile.jumps[&Jump { from, to }]);
        assert!(counts.iter().all(|&n| n >= 9), "{counts:?}");
    }
}
