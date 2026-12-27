//! The Cranelift backend and the memory its code lies in.

use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::{condcodes::IntCC, types::*, *};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa, TargetIsa};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use nemu_cpu_arm926::jit::{layout, Code, Frame, Target, Window, DEPTH, TARGETS};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::offset_of;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::Duration;
pub use std::time::Instant;

use crate::lift::{Bin, Cc, Emit, VARIABLES};

/// What the interpreter needs for an instruction more than compiled code, in ns, with
/// following the functions and the short runs between compiled code. Chosen by measuring.
/// If another thread generates the code, that time is only partly lost.
pub const SAVED: u64 = 8;
pub const SAVED_ASIDE: u64 = 32;
/// Functions that the other thread has at most while more are chosen for it. A new choice
/// takes the most urgent one, so this is what an urgent one has to wait for.
pub const AT_ONCE: u32 = 2;
/// There is no need to spread the work: the guest does not wait.
pub const SPREAD: u64 = u64::MAX;
pub const URGENT: u64 = u64::MAX;

pub struct Compiler {
    isa: OwnedTargetIsa,
    context: Context,
    builder: FunctionBuilderContext,
    arena: Arena,
    helper: Option<Helper>,
    /// Functions given to [`Compiler::start`] so far.
    started: u64,
    /// Those that [`Compiler::finished`] has not returned yet.
    pub waiting: u32,
}

/// Machine code of the function that [`Compiler::start`] numbered.
pub struct Finished {
    pub number: u64,
    pub code: Vec<u8>,
    pub time: Duration,
}

impl Finished {
    pub fn install(&mut self, compiler: &mut Compiler) -> Result<(Code, Slot), No> {
        compiler.install(&self.code)
    }
}

/// What must be kept as long as a function: nothing, since the arena is only emptied as a whole.
pub type Slot = ();

/// Why there is no code.
pub enum No {
    /// The arena is full.
    Room,
    /// This function cannot be compiled.
    #[allow(dead_code)] // only for the other backend
    Way,
}

/// Another thread that generates code. It sees neither the guest nor the arena, and ends
/// when this is dropped.
struct Helper {
    work: Sender<(u64, Function)>,
    done: Receiver<Finished>,
}

impl Helper {
    /// None if this host has no threads to give.
    fn new(isa: OwnedTargetIsa) -> Option<Self> {
        let (work, functions) = channel::<(u64, Function)>();
        let (results, done) = channel();
        let generate = move || {
            let mut context = Context::new();
            for (number, function) in functions {
                let begin = Instant::now();
                let code = generate(&*isa, &mut context, function);
                if results.send(Finished { number, code, time: begin.elapsed() }).is_err() {
                    break;
                }
            }
        };
        std::thread::Builder::new().name("nemu-jit".into()).spawn(generate).ok()?;
        Some(Helper { work, done })
    }
}

fn generate(isa: &dyn TargetIsa, context: &mut Context, function: Function) -> Vec<u8> {
    context.clear();
    context.func = function;
    let compiled = match context.compile(isa, &mut ControlPlane::default()) {
        Ok(c) => c,
        Err(e) => panic!("generated code is invalid: {:?}", e.inner),
    };
    assert!(compiled.buffer.relocs().is_empty(), "host addresses in generated code");
    compiled.code_buffer().to_vec()
}

impl Compiler {
    /// None if this host cannot run generated code.
    pub fn new() -> Option<Self> {
        let mut flags = settings::builder();
        let checks = if cfg!(debug_assertions) { "true" } else { "false" };
        // tail calls need the frame pointer
        for (name, value) in [("opt_level", "speed"), ("preserve_frame_pointers", "true"), ("enable_verifier", checks)] {
            flags.set(name, value).ok()?;
        }
        let isa = cranelift_native::builder().ok()?.finish(settings::Flags::new(flags)).ok()?;
        let mut compiler = Compiler {
            isa,
            context: Context::new(),
            builder: FunctionBuilderContext::new(),
            arena: Arena::new()?,
            helper: None,
            started: 0,
            waiting: 0,
        };
        let function = compiler.build(|mut e| {
            let v = e.imm(40);
            let v = e.bin(Bin::Add, v, v);
            e.ret(v);
            e
        });
        let code = generate(&*compiler.isa, &mut compiler.context, function);
        let (code, ()) = compiler.install(&code).ok()?;
        // SAFETY: the function above touches nothing
        (unsafe { code(std::ptr::null_mut(), 0) } == 80).then_some(compiler)
    }

    /// A number that differs if other code would be generated from the same function, or if
    /// that code would not run here.
    pub fn key(&self) -> Option<u64> {
        let mut h = DefaultHasher::new();
        (env!("NEMU_JIT_BUILD"), cfg!(debug_assertions), cranelift_codegen::VERSION).hash(&mut h);
        (self.isa.triple().to_string(), self.isa.flags().to_string()).hash(&mut h);
        self.isa.isa_flags().iter().for_each(|f| f.to_string().hash(&mut h));
        // where the compiler of this program put the parts of the CPU state
        [layout::REGS, layout::FLAGS, layout::CPSR, layout::TLB_TAG, layout::TLB_SIZE, layout::TLB_VPN].hash(&mut h);
        [layout::TLB_PERM, layout::TLB_READ, layout::TLB_WRITE].hash(&mut h);
        layout::CP15.hash(&mut h);
        Some(h.finish())
    }

    /// Forget all code. None of it may be running.
    pub fn clear(&mut self) {
        self.arena.used = 0;
    }

    /// Generate code for a function, on another thread if `aside` and there is one. Returns
    /// its number.
    pub fn start(&mut self, function: Function, aside: bool) -> (u64, Option<Finished>) {
        self.started += 1;
        let number = self.started;
        if aside && self.helper.is_none() {
            self.helper = Helper::new(self.isa.clone());
        }
        let function = match &self.helper {
            Some(helper) if aside => match helper.work.send((number, function)) {
                Ok(()) => {
                    self.waiting += 1;
                    return (number, None);
                }
                Err(e) => e.0 .1,
            },
            _ => function,
        };
        let begin = Instant::now();
        let code = generate(&*self.isa, &mut self.context, function);
        (number, Some(Finished { number, code, time: begin.elapsed() }))
    }

    /// The next function that the other thread has finished.
    pub fn finished(&mut self) -> Option<Finished> {
        let result = self.helper.as_ref()?.done.try_recv();
        match result {
            Ok(finished) => {
                self.waiting -= 1;
                Some(finished)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => panic!("the thread that generates code has ended"),
        }
    }

    /// The function that `build` emits.
    pub fn build(&mut self, build: impl FnOnce(Clif) -> Clif) -> Function {
        let mut signature = Signature::new(CallConv::SystemV);
        signature.params = vec![AbiParam::new(I64), AbiParam::new(I32)];
        signature.returns = vec![AbiParam::new(I32)];
        let mut function = Function::new();
        function.signature = signature.clone();
        let mut b = FunctionBuilder::new(&mut function, &mut self.builder);
        let code = b.import_signature(signature.clone());
        signature.params.push(AbiParam::new(I32));
        let helper = b.import_signature(signature);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        b.seal_block(entry);
        let guest = b.func.dfg.alias_regions.insert(AliasRegionData { user_id: 0, description: "guest".into() });
        let e = Clif {
            state: b.block_params(entry)[0],
            vars: std::array::from_fn(|_| b.declare_var(I32)),
            guest: MemFlagsData::trusted().with_alias_region(Some(guest)),
            code,
            helper,
            b,
        };
        let mut b = build(e).b;
        b.seal_all_blocks();
        b.finalize(self.isa.frontend_config());
        function
    }

    /// Make generated code executable.
    pub fn install(&mut self, code: &[u8]) -> Result<(Code, Slot), No> {
        let at = self.arena.add(code).ok_or(No::Room)?;
        // SAFETY: `build` gives all functions this signature
        Ok((unsafe { std::mem::transmute::<*const u8, Code>(at) }, ()))
    }
}

/// Emits Cranelift's intermediate form.
pub struct Clif<'a> {
    b: FunctionBuilder<'a>,
    state: Value,
    vars: [Variable; VARIABLES],
    guest: MemFlagsData,
    code: SigRef,
    helper: SigRef,
}

const STATE: MemFlagsData = MemFlagsData::trusted();

impl Clif<'_> {
    fn pointer(&mut self, offset: usize) -> Value {
        self.b.ins().load(I64, STATE, self.state, offset as i32)
    }

    /// base + index * size
    fn element(&mut self, base: Value, index: Value, size: usize) -> Value {
        let index = self.b.ins().uextend(I64, index);
        let index = self.b.ins().imul_imm_u(index, size as i64);
        self.b.ins().iadd(base, index)
    }

    /// A pointer of a window. It stays the same while the function runs: all code is left when
    /// memory moves.
    fn window_pointer(&mut self, window: usize, field: usize) -> Value {
        let flags = STATE.with_readonly(true).with_can_move(true);
        let offset = layout::WINDOWS + window * size_of::<Window>() + field;
        self.b.ins().load(I64, flags, self.state, offset as i32)
    }
}

fn condition(cc: Cc) -> IntCC {
    match cc {
        Cc::Eq => IntCC::Equal,
        Cc::Ne => IntCC::NotEqual,
        Cc::Ltu => IntCC::UnsignedLessThan,
        Cc::Geu => IntCC::UnsignedGreaterThanOrEqual,
        Cc::Gtu => IntCC::UnsignedGreaterThan,
        Cc::Leu => IntCC::UnsignedLessThanOrEqual,
        Cc::Lts => IntCC::SignedLessThan,
        Cc::Ges => IntCC::SignedGreaterThanOrEqual,
        Cc::Gts => IntCC::SignedGreaterThan,
        Cc::Les => IntCC::SignedLessThanOrEqual,
    }
}

impl Emit for Clif<'_> {
    type V = Value;
    type P = Value;
    type B = Block;

    fn imm(&mut self, v: u32) -> Value {
        self.b.ins().iconst(I32, i64::from(v))
    }

    fn get(&mut self, slot: usize) -> Value {
        self.b.use_var(self.vars[slot])
    }

    fn set(&mut self, slot: usize, v: Value) {
        self.b.def_var(self.vars[slot], v);
    }

    fn bin(&mut self, op: Bin, x: Value, y: Value) -> Value {
        let i = self.b.ins();
        match op {
            Bin::Add => i.iadd(x, y),
            Bin::Sub => i.isub(x, y),
            Bin::And => i.band(x, y),
            Bin::Or => i.bor(x, y),
            Bin::Xor => i.bxor(x, y),
            Bin::Shl => i.ishl(x, y),
            Bin::Shr => i.ushr(x, y),
            Bin::Sar => i.sshr(x, y),
            Bin::Ror => i.rotr(x, y),
            Bin::Mul => i.imul(x, y),
            Bin::MulHiU => i.umulhi(x, y),
            Bin::MulHiS => i.smulhi(x, y),
        }
    }

    fn clz(&mut self, a: Value) -> Value {
        self.b.ins().clz(a)
    }

    fn cmp(&mut self, cc: Cc, x: Value, y: Value) -> Value {
        let c = self.b.ins().icmp(condition(cc), x, y);
        self.b.ins().uextend(I32, c)
    }

    fn select(&mut self, c: Value, yes: Value, no: Value) -> Value {
        self.b.ins().select(c, yes, no)
    }

    fn field(&mut self, offset: usize) -> Value {
        self.b.ins().load(I32, STATE, self.state, offset as i32)
    }

    fn set_field(&mut self, offset: usize, v: Value) {
        self.b.ins().store(STATE, v, self.state, offset as i32);
    }

    fn block(&mut self) -> Block {
        self.b.create_block()
    }

    fn start(&mut self, b: Block, complete: bool) {
        self.b.switch_to_block(b);
        if complete {
            self.b.seal_block(b);
        }
    }

    fn cold(&mut self) {
        let b = self.b.current_block().expect("a block was begun");
        self.b.set_cold_block(b);
    }

    fn goto(&mut self, b: Block) {
        self.b.ins().jump(b, &[]);
    }

    fn branch(&mut self, c: Value, yes: Block, no: Block) {
        self.b.ins().brif(c, yes, &[], no, &[]);
    }

    fn switch(&mut self, v: Value, targets: &[(u32, Block)], otherwise: Block) {
        if targets.len() > 4 {
            let mut switch = Switch::new();
            for &(value, block) in targets {
                switch.set_entry(value.into(), block);
            }
            return switch.emit(&mut self.b, v, otherwise);
        }
        for &(value, block) in targets {
            let value = self.imm(value);
            let same = self.b.ins().icmp(IntCC::Equal, v, value);
            let next = self.b.create_block();
            self.b.ins().brif(same, block, &[], next, &[]);
            self.start(next, true);
        }
        self.goto(otherwise);
    }

    fn ret(&mut self, v: Value) {
        self.b.ins().return_(&[v]);
    }

    fn in_window(&mut self, window: usize, base: u32, va: Value) -> Value {
        let base = self.imm(base);
        let offset = self.b.ins().isub(va, base);
        let host = self.window_pointer(window, offset_of!(Window, host));
        self.element(host, offset, 1)
    }

    fn code_bits(&mut self, window: usize, word: Value, mask: u32) -> Value {
        let bits = self.window_pointer(window, offset_of!(Window, bits));
        // at most 25 bits from any of the 8 in a byte
        let byte = self.b.ins().ushr_imm_u(word, 3);
        let at = self.element(bits, byte, 1);
        let near = self.b.ins().load(I32, STATE.with_aligned(false), at, 0);
        let first = self.b.ins().band_imm_u(word, 7);
        let near = self.b.ins().ushr(near, first);
        self.b.ins().band_imm_u(near, i64::from(mask))
    }

    fn tlb(&mut self, va: Value, write: bool) -> (Value, Value) {
        let vpn = self.b.ins().ushr_imm_u(va, 12);
        let slot = self.b.ins().band_imm_u(vpn, layout::TLB_ENTRIES as i64 - 1);
        let tlb = self.pointer(layout::TLB);
        let entry = self.element(tlb, slot, layout::TLB_SIZE);
        let tag = self.field(layout::TLB_TAG);
        let tag = self.b.ins().bor(tag, vpn);
        let found = self.b.ins().load(I32, STATE, entry, layout::TLB_VPN as i32);
        let same = self.b.ins().icmp(IntCC::Equal, tag, found);
        let perm = self.b.ins().uload8(I32, STATE, entry, layout::TLB_PERM as i32);
        let (need, field) = if write {
            (layout::TLB_MAY_WRITE, layout::TLB_WRITE)
        } else {
            (layout::TLB_MAY_READ, layout::TLB_READ)
        };
        let may = self.b.ins().band_imm_u(perm, i64::from(need));
        let may = self.b.ins().icmp_imm_u(IntCC::NotEqual, may, 0);
        let page = self.b.ins().load(I64, STATE, entry, field as i32);
        let there = self.b.ins().icmp_imm_u(IntCC::NotEqual, page, 0);
        let ok = self.b.ins().band(same, may);
        let ok = self.b.ins().band(ok, there);
        let ok = self.b.ins().uextend(I32, ok);
        let offset = self.b.ins().band_imm_u(va, 0xFFF);
        (ok, self.element(page, offset, 1))
    }

    fn load(&mut self, p: Value, o: i32, size: u32, signed: bool) -> Value {
        let f = self.guest;
        let i = self.b.ins();
        match (size, signed) {
            (1, false) => i.uload8(I32, f, p, o),
            (1, true) => i.sload8(I32, f, p, o),
            (2, false) => i.uload16(I32, f, p, o),
            (2, true) => i.sload16(I32, f, p, o),
            _ => i.load(I32, f, p, o),
        }
    }

    fn store(&mut self, p: Value, o: i32, size: u32, v: Value) {
        let f = self.guest;
        let i = self.b.ins();
        match size {
            1 => i.istore8(f, v, p, o),
            2 => i.istore16(f, v, p, o),
            _ => i.store(f, v, p, o),
        };
    }

    fn helper(&mut self, offset: usize, x: Value, y: Value) -> Value {
        let f = self.pointer(offset);
        let call = self.b.ins().call_indirect(self.helper, f, &[self.state, x, y]);
        self.b.inst_results(call)[0]
    }

    fn open_call(&mut self, depth: Value, function: u32, returns_to: u32) {
        let at = self.element(self.state, depth, size_of::<Frame>());
        for (field, v) in [(offset_of!(Frame, returns_to), returns_to), (offset_of!(Frame, function), function)] {
            let v = self.imm(v);
            self.b.ins().store(STATE, v, at, (layout::FRAMES + field) as i32);
        }
        const { assert!(DEPTH > 0) }
    }

    fn cell(&mut self, cell: u32) -> Value {
        let cells = self.pointer(layout::CELLS);
        self.b.ins().load(I64, STATE, cells, cell as i32 * 8)
    }

    fn target(&mut self, pc: Value) -> (Value, Value) {
        let slot = self.b.ins().ushr_imm_u(pc, 1);
        let slot = self.b.ins().band_imm_u(slot, TARGETS as i64 - 1);
        let targets = self.pointer(layout::TARGETS);
        let entry = self.element(targets, slot, size_of::<Target>());
        let found = self.b.ins().load(I32, STATE, entry, offset_of!(Target, pc) as i32);
        let hit = self.cmp(Cc::Eq, found, pc);
        (hit, self.b.ins().load(I64, STATE, entry, offset_of!(Target, code) as i32))
    }

    fn interpreter(&mut self) -> Value {
        self.pointer(layout::INTERPRET)
    }

    fn call(&mut self, code: Value, pc: Value) -> Value {
        let call = self.b.ins().call_indirect(self.code, code, &[self.state, pc]);
        self.b.inst_results(call)[0]
    }

    fn has_tail_calls(&self) -> bool {
        true
    }

    fn tail_call(&mut self, code: Value, pc: Value) {
        self.b.ins().return_call_indirect(self.code, code, &[self.state, pc]);
    }
}

/// Memory for code, used from the start on.
struct Arena {
    base: *mut u8,
    used: usize,
    page: usize,
}

const ARENA: usize = 64 << 20;

impl Arena {
    fn new() -> Option<Self> {
        let known = cfg!(any(target_arch = "x86_64", target_arch = "aarch64"))
            && cfg!(any(target_os = "linux", target_os = "android"));
        if !known {
            return None; // not tried there
        }
        let (rights, kind) = (libc::PROT_READ | libc::PROT_EXEC, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS);
        // SAFETY: a new mapping
        let base = unsafe { libc::mmap(std::ptr::null_mut(), ARENA, rights, kind, -1, 0) };
        // SAFETY: no memory is involved. Android has pages of 4 or 16 KB.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
        (base != libc::MAP_FAILED).then_some(Arena { base: base.cast(), used: 0, page })
    }

    /// Copy a function here. Compiled code may be on the stack, but it does not run now.
    fn add(&mut self, code: &[u8]) -> Option<*const u8> {
        let at = self.used.next_multiple_of(16);
        let end = at + code.len();
        if end > ARENA {
            return None;
        }
        let first = at & !(self.page - 1);
        let protect = |rights| {
            // SAFETY: pages of this arena
            unsafe { libc::mprotect(self.base.add(first).cast(), (end - first).next_multiple_of(self.page), rights) == 0 }
        };
        if !protect(libc::PROT_READ | libc::PROT_WRITE) {
            return None;
        }
        // SAFETY: inside the mapping, which is writable now
        unsafe { self.base.add(at).copy_from_nonoverlapping(code.as_ptr(), code.len()) };
        // SAFETY: the bytes just written
        unsafe { flush_instructions(self.base.add(at), code.len()) };
        assert!(protect(libc::PROT_READ | libc::PROT_EXEC), "code must become executable again");
        self.used = end;
        // SAFETY: inside the mapping
        Some(unsafe { self.base.add(at) })
    }
}

/// Make the instruction cache see new code. x86-64 does that by itself.
///
/// Only this thread runs the code. If the system moves it to another core, that core starts
/// with a clean pipeline.
///
/// # Safety
/// The memory must be mapped.
unsafe fn flush_instructions(_start: *const u8, _size: usize) {
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::asm;
        let (from, to) = (_start as usize, _start as usize + _size);
        let types: usize;
        asm!("mrs {}, ctr_el0", out(reg) types, options(nomem, nostack, preserves_flags));
        // log2 of the words in the smallest line of each cache
        let line = |shift: usize| 4usize << (types >> shift & 15);
        for at in (from & !(line(16) - 1)..to).step_by(line(16)) {
            asm!("dc cvau, {}", in(reg) at, options(nostack, preserves_flags));
        }
        asm!("dsb ish", options(nostack, preserves_flags));
        for at in (from & !(line(0) - 1)..to).step_by(line(0)) {
            asm!("ic ivau, {}", in(reg) at, options(nostack, preserves_flags));
        }
        asm!("dsb ish", "isb", options(nostack, preserves_flags));
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        // SAFETY: mapped in `new`; code is only used through its compiler's owner
        unsafe { libc::munmap(self.base.cast(), ARENA) };
    }
}
