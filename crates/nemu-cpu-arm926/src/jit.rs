//! What a JIT gets from the CPU, see docs/jit.md.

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

pub trait Jit {
    /// The interpreter ran something. If its start is not the `next` of the time before,
    /// the machine moved the CPU in between, to an interrupt handler for example.
    fn ran(&mut self, ran: Ran);
}
