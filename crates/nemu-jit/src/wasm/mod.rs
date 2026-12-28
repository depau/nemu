//! The WebAssembly backend: functions become modules, and those the engine's code.
//!
//! Compiling a module costs time and memory of its own, so functions wait until there are some
//! for one. There is no other thread that could do it: the engine checks a module and
//! compiles it with its simplest compiler when it gets it, and what is hot better later, on
//! threads of its own.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use nemu_cpu_arm926::jit::Code;

use crate::lift::Emit;

mod emit;
mod host;
mod structure;

pub use emit::Builder;
use emit::number;
pub use host::Instant;

/// What the interpreter needs for an instruction more than compiled code, in ns.
pub const SAVED: u64 = 12;
pub const SAVED_ASIDE: u64 = 12;
/// Functions that wait for others while more are chosen.
pub const AT_ONCE: u32 = BATCH as u32;
/// Functions that an earlier session knew are compiled for that many ns each time the interpreter
/// looks for code, which it does after a few instructions: ahead of their use, and when they are
/// needed.
pub const SPREAD: u64 = 10;
pub const URGENT: u64 = 800;

/// A module is made of that many functions, or bytes of them.
const BATCH: usize = 16;
const BATCH_BYTES: usize = 32 << 10;
/// Or of what there is after that many calls of [`Compiler::finished`]. There is one for each
/// piece of code that the interpreter runs.
const PATIENCE: u32 = 2_000;
/// Bytes of modules, from where on all are dropped. An engine needs several times as much.
const MOST_BYTES: usize = 16 << 20;
/// Slots that the function table grows by.
const GROWTH: u32 = 256;

/// The type of 32-bit numbers.
const I32: u8 = 0x7F;

thread_local! {
    /// Slots of the function table that were made here and are empty. Tables cannot shrink, so the
    /// next translator goes on with them.
    static FREE: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// It stays until its last function is gone.
struct Module {
    bytes: usize,
    /// Bytes of all modules of a [`Compiler`].
    all: Rc<Cell<usize>>,
}

impl Drop for Module {
    fn drop(&mut self) {
        self.all.set(self.all.get() - self.bytes);
    }
}

/// The place of a function in the function table. Code that runs outlasts it.
pub struct Slot {
    index: u32,
    _module: Rc<Module>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        // SAFETY: who drops it has taken it out of all tables that lead there
        unsafe { host::clear(self.index) };
        FREE.with_borrow_mut(|free| free.push(self.index));
    }
}

/// Why there is no code.
pub enum No {
    /// There is too much already.
    Room,
    /// The engine refuses this function.
    Way,
}

pub struct Finished {
    pub number: u64,
    pub code: Vec<u8>,
    pub time: Duration,
    /// If it was compiled together with others.
    slot: Option<Result<Slot, No>>,
}

impl Finished {
    pub fn install(&mut self, compiler: &mut Compiler) -> Result<(Code, Slot), No> {
        match self.slot.take() {
            Some(slot) => compiler.enter(slot?),
            None => compiler.install(&self.code),
        }
    }
}

pub struct Compiler {
    loaded: Rc<Cell<usize>>,
    tails: bool,
    batch: Vec<(u64, Vec<u8>)>,
    /// How often somebody asked for it.
    asked: u32,
    done: VecDeque<Finished>,
    started: u64,
    /// Functions given to [`Compiler::start`] that [`Compiler::finished`] has not returned.
    pub waiting: u32,
}

impl Compiler {
    /// None if this page cannot run generated code.
    pub fn new() -> Option<Self> {
        // without tail calls if the engine does not know them
        [true, false].into_iter().find_map(|tails| {
            let mut compiler = Compiler {
                loaded: Rc::default(),
                tails,
                batch: Vec::new(),
                asked: 0,
                done: VecDeque::new(),
                started: 0,
                waiting: 0,
            };
            let function = compiler.build(|mut e| {
                let (go, answer) = (e.block(), e.block());
                // the pointers that all functions read come from address 0, and are not used
                let v = e.imm(80);
                e.set(0, v);
                let v = e.get(0);
                e.branch(v, answer, go);
                e.start(go, true);
                if tails {
                    e.tail_call(v, v);
                } else {
                    e.ret(v);
                }
                e.start(answer, true);
                e.ret(v);
                e
            });
            let (code, _slot) = compiler.install(&function).ok()?;
            // SAFETY: the function above touches nothing
            (unsafe { code(std::ptr::null_mut(), 0) } == 80).then_some(compiler)
        })
    }

    /// Code cannot be saved: no engine gives it away.
    pub fn key(&self) -> Option<u64> {
        None
    }

    /// Forget all code. Each function already goes with its slot.
    pub fn clear(&mut self) {}

    /// Compile a function, together with others if `aside`. Returns its number.
    pub fn start(&mut self, function: Vec<u8>, aside: bool) -> (u64, Option<Finished>) {
        self.started += 1;
        let number = self.started;
        if !aside {
            return (number, Some(Finished { number, code: function, time: Duration::ZERO, slot: None }));
        }
        self.batch.push((number, function));
        self.waiting += 1;
        (number, None)
    }

    /// The next function that is ready. Compiles those that wait, if it is time.
    pub fn finished(&mut self) -> Option<Finished> {
        if self.done.is_empty() && !self.batch.is_empty() {
            self.asked += 1;
            let bytes: usize = self.batch.iter().map(|f| f.1.len()).sum();
            if self.asked < PATIENCE && self.batch.len() < BATCH && bytes < BATCH_BYTES {
                return None;
            }
            self.asked = 0;
            let batch = std::mem::take(&mut self.batch);
            let begin = Instant::now();
            let functions: Vec<&[u8]> = batch.iter().map(|f| &f.1[..]).collect();
            let slots = self.load(&functions);
            let mut time = begin.elapsed();
            self.done.extend(batch.into_iter().zip(slots).map(|((number, code), slot)| {
                Finished { number, code, time: std::mem::take(&mut time), slot: Some(slot) }
            }));
        }
        self.waiting -= u32::from(!self.done.is_empty());
        self.done.pop_front()
    }

    /// The function that `build` emits.
    pub fn build(&mut self, build: impl FnOnce(Builder) -> Builder) -> Vec<u8> {
        build(Builder::new(self.tails)).finish()
    }

    /// Compile a function by itself.
    pub fn install(&mut self, function: &[u8]) -> Result<(Code, Slot), No> {
        let slot = self.load(&[function]).pop().expect("one for each");
        self.enter(slot?)
    }

    fn enter(&self, slot: Slot) -> Result<(Code, Slot), No> {
        // SAFETY: `build` gives all functions this signature, and a function pointer is an index
        // of the table
        Ok((unsafe { std::mem::transmute::<usize, Code>(slot.index as usize) }, slot))
    }

    fn load(&mut self, functions: &[&[u8]]) -> Vec<Result<Slot, No>> {
        let all = |no: fn() -> No| functions.iter().map(|_| Err(no())).collect();
        if self.loaded.get() > MOST_BYTES {
            return all(|| No::Room);
        }
        let slots = FREE.with_borrow_mut(|free| {
            while free.len() < functions.len() {
                let first = host::grow(GROWTH)?;
                free.extend((first..first + GROWTH).rev());
            }
            Some(free.split_off(free.len() - functions.len()))
        });
        let Some(slots) = slots else { return all(|| No::Way) };
        let module = module(functions, &slots);
        // SAFETY: `Emit` is only used for what the guest's code says
        if !unsafe { host::load(&module) } {
            FREE.with_borrow_mut(|free| free.extend(slots));
            return match functions {
                [_] => all(|| No::Way),
                // one of them is the reason
                _ => functions.iter().flat_map(|f| self.load(&[f])).collect(),
            };
        }
        self.loaded.set(self.loaded.get() + module.len());
        let module = Rc::new(Module { bytes: module.len(), all: self.loaded.clone() });
        slots.into_iter().map(|index| Ok(Slot { index, _module: module.clone() })).collect()
    }
}

/// A module that puts these functions into the slots of the table when it is instantiated.
fn module(functions: &[&[u8]], slots: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(functions.iter().map(|f| f.len() + 16).sum::<usize>() + 64);
    bytes.extend(b"\0asm\x01\0\0\0");
    let mut section = |id: u8, contents: &dyn Fn(&mut Vec<u8>)| {
        let mut inside = Vec::new();
        contents(&mut inside);
        bytes.push(id);
        number(&mut bytes, inside.len() as u32);
        bytes.append(&mut inside);
    };
    let count = functions.len() as u32;
    // types: compiled code, and the calls back into Rust that it makes
    section(1, &|s| s.extend([2, 0x60, 2, I32, I32, 1, I32, 0x60, 3, I32, I32, I32, 1, I32]));
    // imports: the memory e.m and the table e.t of the emulator. One that threads share says so, and how large
    // any can become.
    let memory: &[u8] = if cfg!(target_os = "wasi") { b"\x03\0\x80\x80\x04" } else { b"\0\0" };
    section(2, &|s| {
        s.extend(b"\x02\x01e\x01m\x02");
        s.extend(memory);
        s.extend(b"\x01e\x01t\x01\x70\0\0");
    });
    section(3, &|s| {
        number(s, count);
        s.extend(functions.iter().map(|_| 0));
    });
    section(9, &|s| {
        number(s, count);
        for (n, &slot) in (0..).zip(slots) {
            s.extend([0, 0x41]);
            emit::signed_number(s, slot as i32);
            s.extend([0x0B, 1]);
            number(s, n);
        }
    });
    section(10, &|s| {
        number(s, count);
        for f in functions {
            number(s, f.len() as u32);
            s.extend(*f);
        }
    });
    bytes
}
