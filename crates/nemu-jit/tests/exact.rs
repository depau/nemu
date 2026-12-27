//! Compiled code against the interpreter: single instructions, and random programs with
//! calls, loops, stores into code, a timer and interrupts.
//!
//! On wasm32 `js/test.mjs` runs them, which finds each test by its name.
#![cfg(any(feature = "cranelift", feature = "wasm"))]

use std::cell::RefCell;
use std::hash::Hasher;
use std::ops::Range;
use std::rc::Rc;

use nemu_cpu_arm926::{fxhash::FxHasher, uc_error, Bus, Cpu, RegisterARM as R};
use nemu_jit::Translator;

/// There is neither output nor an environment on wasm32, so `js/test.mjs` gives both.
#[cfg(target_arch = "wasm32")]
mod node {
    #[link(wasm_import_module = "test")]
    extern "C" {
        fn print(at: *const u8, bytes: usize);
        fn effort() -> u32;
        /// From now on the engine refuses every n-th module, or none if that is 0.
        pub fn refuse(every: u32);
    }

    pub fn say(text: &str) {
        // SAFETY: it reads the text
        unsafe { print(text.as_ptr(), text.len()) };
    }

    pub fn wanted() -> u32 {
        // SAFETY: it returns a number
        unsafe { effort() }
    }

    #[no_mangle]
    extern "C" fn begin() {
        std::panic::set_hook(Box::new(|panic| say(&panic.to_string())));
    }
}

#[cfg(target_arch = "wasm32")]
macro_rules! println {
    ($($text:tt)*) => { node::say(&format!($($text)*)) };
}

const RAM: u32 = 0x1000_0000;
const RAM_SIZE: u32 = 0x80_0000;
const FLASH: u32 = 0x2000_0000;
const FLASH_SIZE: u32 = 0x20_0000;
/// Reads as the time, writes add to what it holds.
const DEVICE: u32 = 0x3000_0000;
const DATA: u32 = RAM + 0x70_0000;
const DATA_SIZE: u32 = 0x2000;

/// Values of `Translator::haste`: compile what is reached, or what ran a few times.
const AT_ONCE: u64 = 1 << 40;
const SOON: u64 = 5_000;

/// The device, and the pages before and behind the RAM and the flash: an access that a check
/// takes for one inside would be missed there.
fn is_device(pa: u32) -> bool {
    [DEVICE, RAM - 1, RAM + RAM_SIZE, FLASH - 1, FLASH + FLASH_SIZE].iter().any(|&a| a >> 12 == pa >> 12)
}

struct Memory {
    ram: Vec<u8>,
    flash: Vec<u8>,
    time: u64,
    device: u32,
    /// It panics from then on.
    breaks_at: u64,
    /// Give the CPU no pointers into RAM: everything goes the slow way.
    changes: Vec<Range<u32>>,
    scattered: bool,
}

#[derive(Clone)]
struct Port(Rc<RefCell<Memory>>);

impl Port {
    fn read<const N: usize>(&self, pa: u32) -> Result<[u8; N], uc_error> {
        let m = &mut *self.0.borrow_mut();
        for (base, memory) in [(RAM, &m.ram), (FLASH, &m.flash)] {
            let at = pa.wrapping_sub(base) as usize;
            if at < memory.len() {
                return Ok(memory[at..at + N].try_into().unwrap());
            }
        }
        if is_device(pa) {
            if m.time >= m.breaks_at {
                panic!("the device broke");
            }
            m.device = m.device.rotate_left(1) ^ m.time as u32;
            return Ok(m.device.to_le_bytes()[..N].try_into().unwrap());
        }
        Err(uc_error::READ_UNMAPPED)
    }

    fn write(&self, pa: u32, v: &[u8]) -> Result<(), uc_error> {
        let m = &mut *self.0.borrow_mut();
        let at = pa.wrapping_sub(RAM) as usize;
        if at < m.ram.len() {
            m.ram[at..at + v.len()].copy_from_slice(v);
        } else if is_device(pa) {
            m.device = m.device.wrapping_mul(31).wrapping_add(v[0].into()) ^ m.time as u32;
        } else {
            return Err(uc_error::WRITE_UNMAPPED);
        }
        Ok(())
    }
}

impl Bus for Port {
    fn read8(&mut self, pa: u32) -> Result<u8, uc_error> {
        self.read(pa).map(u8::from_le_bytes)
    }
    fn read16(&mut self, pa: u32) -> Result<u16, uc_error> {
        self.read(pa).map(u16::from_le_bytes)
    }
    fn read32(&mut self, pa: u32) -> Result<u32, uc_error> {
        self.read(pa).map(u32::from_le_bytes)
    }
    fn write8(&mut self, pa: u32, v: u8) -> Result<(), uc_error> {
        self.write(pa, &[v])
    }
    fn write16(&mut self, pa: u32, v: u16) -> Result<(), uc_error> {
        self.write(pa, &v.to_le_bytes())
    }
    fn write32(&mut self, pa: u32, v: u32) -> Result<(), uc_error> {
        self.write(pa, &v.to_le_bytes())
    }
    fn mapped(&self, pa: u32) -> bool {
        pa.wrapping_sub(RAM) < RAM_SIZE || pa.wrapping_sub(FLASH) < FLASH_SIZE
    }
    fn set_time(&mut self, icount: u64) {
        self.0.borrow_mut().time = icount;
    }
    fn take_code_changes(&mut self) -> Vec<Range<u32>> {
        std::mem::take(&mut self.0.borrow_mut().changes)
    }
    fn host_page(&mut self, pa: u32, write: bool) -> *mut u8 {
        let m = &mut *self.0.borrow_mut();
        // one page in the middle keeps the megabytes from being one window
        if m.scattered && pa >> 12 & 0xFF == 0x80 {
            return std::ptr::null_mut();
        }
        let at = |base: u32, len: usize| {
            let at = pa.wrapping_sub(base) as usize;
            (at < len).then_some(at)
        };
        if let Some(at) = at(RAM, m.ram.len()) {
            m.ram[at..].as_mut_ptr()
        } else if let Some(at) = at(FLASH, m.flash.len()).filter(|_| !write) {
            m.flash[at..].as_mut_ptr()
        } else {
            std::ptr::null_mut()
        }
    }
}

/// A CPU with its memory. Both sides of a comparison have one.
struct Side {
    cpu: Cpu<'static>,
    memory: Port,
    /// What the timer did.
    polls: Rc<RefCell<Vec<(u32, u64)>>>,
}

impl Side {
    fn new(jit: bool, scattered: bool) -> Side {
        let memory = Port(Rc::new(RefCell::new(Memory {
            // `b .` in Thumb state, undefined in ARM state
            ram: [0xFE, 0xE7].repeat(RAM_SIZE as usize / 2),
            flash: [0xFE, 0xE7].repeat(FLASH_SIZE as usize / 2),
            time: 0,
            device: 0,
            breaks_at: u64::MAX,
            changes: Vec::new(),
            scattered,
        })));
        let mut cpu = Cpu::new(Box::new(memory.clone()));
        if jit {
            let mut translator = Translator::new().expect("this host runs generated code");
            translator.haste = AT_ONCE;
            translator.aside = false;
            cpu.jit = Some(Box::new(translator));
        }
        Side { cpu, memory, polls: Rc::default() }
    }

    fn put(&mut self, at: u32, bytes: &[u8]) {
        let m = &mut *self.memory.0.borrow_mut();
        let (base, to) = if at >= FLASH { (FLASH, &mut m.flash) } else { (RAM, &mut m.ram) };
        to[(at - base) as usize..][..bytes.len()].copy_from_slice(bytes);
        m.changes.push(at..at + bytes.len() as u32);
    }

    fn state(&self) -> [u32; 18] {
        let r = |id: i32| self.cpu.reg_read(id).unwrap() as u32;
        std::array::from_fn(|i| match i {
            0..=12 => r(66 + i as i32),
            13 => r(12),
            14 => r(10),
            15 => r(11),
            16 => r(3),
            _ => self.cpu.icount as u32,
        })
    }

    fn data(&self) -> Vec<u8> {
        let m = self.memory.0.borrow();
        let at = (DATA - RAM) as usize;
        m.ram[at..at + DATA_SIZE as usize].to_vec()
    }
}

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0.wrapping_mul(0x9E37_79B9) ^ self.0 >> 15
    }

    fn below(&mut self, n: u32) -> u32 {
        ((u64::from(self.next()) * u64::from(n)) >> 32) as u32
    }

    fn one_in(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }

    /// A register's value: often an address, or a number at an edge.
    fn value(&mut self) -> u32 {
        match self.below(16) {
            0..=6 => DATA + 0x800 + (self.below(0x1000) & !3),
            7 => DATA + 0x800 + self.below(0x1000),
            8 => FLASH + (self.below(0x1000) & !3),
            9 => DEVICE + (self.below(64) & !3),
            10 => self.below(40),
            11 => [0, 1, 31, 32, 33, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF][self.below(8) as usize],
            // both sides of a window's end
            12 => RAM + RAM_SIZE - 32 + self.below(64),
            _ => self.next(),
        }
    }
}

/// Run `code` at `at` on both sides from the same random state.
fn compare(sides: &mut [Side; 2], random: &mut Random, at: u32, thumb: bool, code: &[u8], count: usize, what: &str) {
    let regs: [u32; 15] = std::array::from_fn(|_| random.value());
    let flags = random.next() & 0xF800_0000 | 0x1D3;
    let mut data = vec![0; DATA_SIZE as usize];
    data.iter_mut().for_each(|b| *b = random.next() as u8);
    let mut results = Vec::new();
    for side in sides.iter_mut() {
        side.put(at, code);
        side.put(DATA, &data);
        side.memory.0.borrow_mut().device = 0;
        side.cpu.reg_write(R::CPSR, flags.into()).unwrap();
        for (i, &v) in regs.iter().enumerate() {
            let id = match i {
                13 => 12,
                14 => 10,
                _ => 66 + i as i32,
            };
            side.cpu.reg_write(id, v.into()).unwrap();
        }
        let r = side.cpu.run((at | thumb as u32).into(), 0, 0, count);
        results.push((r, side.state(), side.data(), side.memory.0.borrow().device));
    }
    let (b, a) = (results.pop().unwrap(), results.pop().unwrap());
    if a != b {
        let bytes: Vec<_> = (0..a.2.len()).filter(|&i| a.2[i] != b.2[i]).map(|i| (i, a.2[i], b.2[i])).take(8).collect();
        panic!("{what}\nfrom {regs:x?} {flags:x}\ninterpreted {:?} {:x?}\ncompiled    {:?} {:x?}\ndata {bytes:x?}", a.0, a.1, b.0, b.1);
    }
}

#[cfg(target_arch = "wasm32")]
fn effort() -> u32 {
    node::wanted()
}

/// How much random code to try: a few seconds of it, or `NEMU_JIT_EFFORT` times as much.
#[cfg(not(target_arch = "wasm32"))]
fn effort() -> u32 {
    std::env::var("NEMU_JIT_EFFORT").map_or(1, |n| n.parse().expect("a number"))
}

fn instructions(scattered: bool, thumb: bool, n: u32) {
    let n = n * effort();
    let mut sides = [Side::new(false, scattered), Side::new(true, scattered)];
    let mut random = Random(0x1234_5678 + thumb as u32);
    let mut at = RAM + 0x1000;
    for i in 0..n {
        // the instruction, and then a loop that ends the run
        let (code, what) = if thumb {
            let mut op = random.next() as u16;
            if op >> 11 == 0x1D || op >> 11 == 0x1F {
                op ^= 0x8000; // half a call
            }
            // a second one that reads the flags or what was loaded
            let second = [0x4140u16, 0xD000, 0x1840, 0x4191][random.below(4) as usize]; // adcs, beq, adds, sbcs
            ([op, second, 0xE7FE, 0xE7FE].iter().flat_map(|h| h.to_le_bytes()).collect::<Vec<_>>(), format!("{i}: thumb {op:04x} {second:04x}"))
        } else {
            let mut op = random.next();
            if !random.one_in(3) {
                op = op & 0x0FFF_FFFF | 0xE000_0000;
            }
            let second = [0xE0A1_0002u32, 0x0A00_0000, 0xE081_1000, 0xC1A0_1003][random.below(4) as usize]; // adc, beq, add, movgt
            ([op, second, 0xEAFF_FFFE, 0xEAFF_FFFE].iter().flat_map(|w| w.to_le_bytes()).collect(), format!("{i}: arm {op:08x} {second:08x}"))
        };
        compare(&mut sides, &mut random, at, thumb, &code, 3, &what);
        at = RAM + 0x1000 + (i & 63) * 0x20;
    }
    let code = &sides[1].cpu.code;
    println!("entered {} times, interpreted {} and for compiled code {}", code.entered, code.interpreted, code.interpreted_one);
    assert!(code.entered > u64::from(n) * 9 / 10 && code.interpreted < u64::from(n));
}

#[test]
#[no_mangle]
fn arm_instructions() {
    instructions(false, false, 4_000);
}

#[test]
#[no_mangle]
fn thumb_instructions() {
    instructions(false, true, 4_000);
}

#[test]
#[no_mangle]
fn instructions_without_windows() {
    instructions(true, false, 1_000);
    instructions(true, true, 1_000);
}

// ----- random programs ------------------------------------------------------------------

/// Writes instructions one after another.
struct Asm {
    thumb: bool,
    code: Vec<u8>,
}

impl Asm {
    fn here(&self) -> usize {
        self.code.len()
    }

    fn w(&mut self, op: u32) {
        assert!(!self.thumb);
        self.code.extend(op.to_le_bytes());
    }

    fn h(&mut self, op: u32) {
        assert!(self.thumb && op < 0x1_0000);
        self.code.extend((op as u16).to_le_bytes());
    }

    /// A conditional branch (14: always) at `at` to `to`.
    fn branch(&mut self, at: usize, to: usize, cond: u32) {
        let offset = to as i32 - at as i32;
        if self.thumb {
            let op = match cond {
                14 => 0xE000 | (offset - 4) as u32 >> 1 & 0x7FF,
                _ => 0xD000 | cond << 8 | (offset - 4) as u32 >> 1 & 0xFF,
            };
            self.code[at..at + 2].copy_from_slice(&(op as u16).to_le_bytes());
        } else {
            let op = cond << 28 | 0x0A00_0000 | (offset - 8) as u32 >> 2 & 0xFF_FFFF;
            self.code[at..at + 4].copy_from_slice(&op.to_le_bytes());
        }
    }

    fn skip(&mut self) -> usize {
        let at = self.here();
        self.code.extend([0; 4].iter().take(if self.thumb { 2 } else { 4 }));
        at
    }
}

const FUNCTIONS: u32 = 8;
const SPACING: u32 = 0x400;

/// Functions call only later ones, so that programs go round. The first is an endless loop.
/// r0 to r3 hold anything, r4 counts a loop, r5 points into the data, r6 to the program,
/// r7 to the device.
fn function(random: &mut Random, base: u32, n: u32, thumbs: &[bool]) -> Vec<u8> {
    let thumb = thumbs[n as usize];
    let mut a = Asm { thumb, code: Vec::new() };
    if n > 0 {
        if thumb { a.h(0xB510) } else { a.w(0xE92D_4010) } // push {r4,lr}
    }
    let start = a.here();
    for _ in 0..random.below(3) + 1 {
        body(&mut a, random, base, n, thumbs);
        // a loop with a counter
        let count = random.below(6) + 1;
        if thumb { a.h(0x2400 | count) } else { a.w(0xE3A0_4000 | count) }
        let head = a.here();
        body(&mut a, random, base, n, thumbs);
        if random.one_in(3) {
            // leave it early
            let out = a.skip();
            body(&mut a, random, base, n, thumbs);
            if thumb { a.h(0x3C01) } else { a.w(0xE254_4001) } // subs r4,#1
            let at = a.skip();
            a.branch(at, head, 1);
            let end = a.here();
            a.branch(out, end, random.below(14));
        } else {
            if thumb { a.h(0x3C01) } else { a.w(0xE254_4001) }
            let at = a.skip();
            a.branch(at, head, 1);
        }
    }
    if n == 0 {
        let at = a.skip();
        a.branch(at, start, 14);
    } else if thumb {
        a.h(0xBD10); // pop {r4,pc}
    } else if random.one_in(2) {
        a.w(0xE8BD_8010); // the same
    } else {
        a.w(0xE8BD_4010); // pop {r4,lr} ; bx lr
        a.w(0xE12F_FF1E);
    }
    assert!(a.code.len() < SPACING as usize, "{}", a.code.len());
    a.code
}

fn body(a: &mut Asm, random: &mut Random, base: u32, n: u32, thumbs: &[bool]) {
    for _ in 0..random.below(5) + 1 {
        let (rd, rm) = (random.below(4), random.below(4));
        let near = random.below(0x20);
        if a.thumb {
            match random.below(20) {
                0..=3 => a.h(0x4000 | random.below(16) << 6 | rm << 3 | rd),
                4 => a.h(random.below(3) << 11 | random.below(32) << 6 | rm << 3 | rd),
                5 | 6 => a.h(0x1800 | random.below(4) << 9 | random.below(4) << 6 | rm << 3 | rd),
                7 => a.h(0x2000 | random.below(4) << 11 | rd << 8 | random.below(256)),
                8..=11 => a.h([0x6000, 0x6800, 0x7000, 0x7800, 0x8000, 0x8800][random.below(6) as usize] | near << 6 | 5 << 3 | rd),
                12 => a.h([0x6000, 0x6800][random.below(2) as usize] | near << 6 | 7 << 3 | rd), // the device
                13 => {
                    a.h(0xB407 & !(1 << rd)); // push and pop some
                    a.h(0xBC07 & !(1 << rm));
                    // the counts may differ
                    let (pushed, popped) = ((0x07u32 & !(1 << rd)).count_ones(), (0x07u32 & !(1 << rm)).count_ones());
                    match pushed.cmp(&popped) {
                        std::cmp::Ordering::Greater => a.h(0xB001),
                        std::cmp::Ordering::Less => a.h(0xB081),
                        _ => {}
                    }
                }
                14 | 15 => {
                    let at = a.skip();
                    a.h(0x4040 | rm << 3 | rd); // eors
                    a.h(0x3001 | rd << 8);
                    let to = a.here();
                    a.branch(at, to, random.below(14));
                }
                16 if base < FLASH && random.one_in(4) => rewrite(a, random),
                _ if n + 1 < FUNCTIONS && random.one_in(2) => {
                    let to = n + 1 + random.below(FUNCTIONS - n - 1);
                    let offset = (base + to * SPACING).wrapping_sub((base + n * SPACING + a.here() as u32 + 4) & if thumbs[to as usize] { !0 } else { !3 });
                    a.h(0xF000 | offset >> 12 & 0x7FF);
                    a.h(if thumbs[to as usize] { 0xF800 } else { 0xE800 } | offset >> 1 & 0x7FF & if thumbs[to as usize] { !0 } else { !1 });
                }
                _ => a.h(0x4240 | rm << 3 | rd), // negs
            }
            continue;
        }
        let cond = if random.one_in(3) { random.below(14) } else { 14 } << 28;
        match random.below(20) {
            0..=4 => {
                let op = random.below(16) << 21 | (random.below(2) << 20);
                // comparing without setting flags is something else
                let op = if op >> 23 & 3 == 2 { op | 1 << 20 } else { op };
                let by = if random.one_in(3) { rm << 8 | random.below(4) << 5 | 0x10 } else { random.below(32) << 7 | random.below(4) << 5 };
                a.w(cond | op | random.below(4) << 16 | rd << 12 | by | random.below(4));
            }
            5 => a.w(cond | 0x0290_0000 | rm << 16 | rd << 12 | random.below(4096)), // adds
            6 => a.w(cond | 0x0080_0090 | random.below(4) << 21 | random.below(2) << 20 | 0x0001_0302), // long multiply
            7 | 8 => a.w(cond | 0x0585_0000 | random.below(2) << 22 | random.below(2) << 20 | rd << 12 | near << 2), // [r5,#n]
            9 => a.w(cond | 0x01C5_00B0 | random.below(2) << 20 | rd << 12 | near & 14),
            10 => a.w(cond | 0x0587_0000 | random.below(2) << 20 | rd << 12 | near), // the device
            11 => a.w(cond | 0x0885_0000 | random.below(2) << 24 | random.below(2) << 20 | (random.below(15) + 1)),
            12 => {
                a.w(0xE1A0_C005); // mov ip,r5 ; ldrd or strd r2,[ip],#8
                a.w(cond | 0x00CC_20D8 | random.below(2) << 5);
            }
            13 | 14 => {
                let at = a.skip();
                a.w(0xE020_0000 | rm << 16 | rd << 12 | 1);
                a.w(0xE290_0001 | rd << 16 | rd << 12);
                let to = a.here();
                a.branch(at, to, random.below(14));
            }
            15 => {
                // a switch: add pc,pc,r with 4 ways
                a.w(0xE200_C003 | rd << 16); // and ip,rd,#3
                a.w(0xE08F_F18C); // add pc,pc,ip,lsl #3
                a.w(0xE1A0_0000);
                for k in 0..4 {
                    a.w(0xE280_0001 | k << 16 | k << 12); // add rk,rk,#1
                    a.w(0xEA00_0000 | (24 - 8 * k) >> 2 & 0xFF_FFFF);
                }
            }
            16 if base < FLASH && random.one_in(4) => rewrite(a, random),
            17 if n + 1 < FUNCTIONS => {
                // a call through a register
                let to = n + 1 + random.below(FUNCTIONS - n - 1);
                a.w(0xE286_CB00 | to); // add ip,r6,#to*1024
                if thumbs[to as usize] {
                    a.w(0xE28C_C001);
                }
                if random.one_in(2) {
                    a.w(cond | 0x012F_FF3C); // blx ip
                } else {
                    a.w(0xE1A0_E00F); // mov lr,pc ; bx ip
                    a.w(0xE12F_FF1C);
                }
            }
            _ if n + 1 < FUNCTIONS && random.one_in(2) => {
                let to = n + 1 + random.below(FUNCTIONS - n - 1);
                let offset = (to * SPACING).wrapping_sub(n * SPACING + a.here() as u32 + 8) >> 2 & 0xFF_FFFF;
                a.w(if thumbs[to as usize] { 0xFA00_0000 } else { cond | 0x0B00_0000 } | offset);
            }
            _ => a.w(cond | 0x016F_0F10 | rd << 12 | rm), // clz
        }
    }
}

/// Change the lowest byte of an instruction in the first function.
fn rewrite(a: &mut Asm, random: &mut Random) {
    let at = random.below(8) * 4;
    if a.thumb {
        a.h(0x1C30); // adds r0,r6,#0
        a.h(0x2100 | PATCHED >> 4); // movs r1,#PATCHED/16 ; lsls r1,#4 ; adds r0,r1
        a.h(0x0109);
        a.h(0x1840);
        a.h(0x7001 | (at & 31) << 6 | 2); // strb r2,[r0,#at] : the immediate of an instruction
    } else {
        a.w(0xE5C6_2000 | (PATCHED + at));
    }
}

/// Where the code begins that programs write to.
const PATCHED: u32 = 0xC0;

fn program(random: &mut Random, base: u32) -> Vec<u8> {
    let mut thumbs: Vec<bool> = (0..FUNCTIONS).map(|_| random.one_in(2)).collect();
    thumbs[0] = false;
    let mut code = Vec::new();
    for n in 0..FUNCTIONS {
        code.resize((n * SPACING) as usize, 0);
        code.extend(function(random, base, n, &thumbs));
    }
    code
}

const HANDLER: u32 = RAM + 0x60_0000;

/// Runs a program for a while as a machine does: with a timer that polls, writes to memory
/// and raises interrupts.
#[allow(clippy::too_many_arguments)]
fn run_program(side: &mut Side, seed: u32, base: u32, code: &[u8], regs: &[u32; 4], pointers: Option<[u32; 3]>, trouble: Option<u64>, end: u64) -> String {
    side.put(base, code);
    // the handler counts and returns: push {r0-r3,lr} ; load, add, store ; pop ; subs pc,lr,#4
    let handler = [0xE92D_500Fu32, 0xE59F_0010, 0xE590_1000, 0xE281_1001, 0xE580_1000, 0xE8BD_500F, 0xE25E_F004, DATA + 0x100];
    side.put(HANDLER, &handler.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    side.cpu.code.trouble = trouble;
    // must not show, so only one side does it
    side.cpu.idle_skip = side.cpu.jit.is_some();
    let polls = side.polls.clone();
    let memory = side.memory.clone();
    let mut timer = Random(seed);
    side.cpu
        .add_block_hook(1, 0, move |c, pc, _| {
            polls.borrow_mut().push((pc as u32, c.icount));
            c.poll_at = c.icount + 50 + u64::from(timer.below(600));
            if timer.one_in(8) {
                memory.0.borrow_mut().ram[(DATA - RAM) as usize + 0x40] ^= 1;
            }
            if base < FLASH && timer.one_in(8) {
                // a device writes into the first function, or beside it
                let at = base + (PATCHED + timer.below(24) * 4);
                let m = &mut *memory.0.borrow_mut();
                m.ram[(at - RAM) as usize] ^= 1;
                m.changes.push(at..at + 1);
            }
            if timer.one_in(4) {
                c.irq_request(true);
            }
        })
        .unwrap();
    let c = &mut side.cpu;
    c.reg_write(R::CPSR, 0x13).unwrap();
    for (i, &v) in regs.iter().chain(&[0, DATA, base, DEVICE]).enumerate() {
        c.reg_write(66 + i as i32, v.into()).unwrap();
    }
    for (i, v) in pointers.into_iter().flatten().enumerate() {
        c.reg_write(66 + 9 + i as i32, v.into()).unwrap();
    }
    c.reg_write(R::SP, (DATA + 0x1000).into()).unwrap();
    c.set_pc(base.into()).unwrap();
    let mut result = Ok(());
    let mut last = u64::MAX;
    while c.icount < end && result.is_ok() && c.icount != last {
        last = c.icount;
        let cpsr = c.reg_read(R::CPSR).unwrap() as u32;
        if c.interrupt_pending() && cpsr & 0x80 == 0 {
            c.irq_request(false);
            last = u64::MAX;
            let lr = c.reg_read(R::PC).unwrap() + 4;
            c.reg_write(R::CPSR, (cpsr & !0x3F | 0x92).into()).unwrap();
            c.reg_write(R::SPSR, cpsr.into()).unwrap();
            c.reg_write(R::LR, lr).unwrap();
            c.reg_write(R::SP, (DATA + 0x1800).into()).unwrap();
            c.set_pc(HANDLER.into()).unwrap();
        }
        let begin = c.reg_read(R::PC).unwrap() | c.reg_read(R::CPSR).unwrap() >> 5 & 1;
        result = c.run(begin, 0, 0, (end - c.icount) as usize);
    }
    format!("{result:?} {:x?}", side.state())
}

/// Run a program on both sides and compare everything, with all polls. Returns the side with
/// the JIT.
#[allow(clippy::too_many_arguments)]
fn same_program(
    seed: u32,
    base: u32,
    code: &[u8],
    regs: &[u32; 4],
    pointers: Option<[u32; 3]>,
    trouble: Option<u64>,
    scattered: bool,
    set: impl FnOnce(&mut Translator),
) -> Side {
    same_on(Side::new(false, scattered), Side::new(true, scattered), seed, base, code, regs, pointers, trouble, set)
}

/// [`same_program`] on sides that are prepared already.
#[allow(clippy::too_many_arguments)]
fn same_on(
    mut plain: Side,
    mut jit: Side,
    seed: u32,
    base: u32,
    code: &[u8],
    regs: &[u32; 4],
    pointers: Option<[u32; 3]>,
    trouble: Option<u64>,
    set: impl FnOnce(&mut Translator),
) -> Side {
    let mut translator = Translator::new().unwrap();
    translator.aside = false;
    set(&mut translator);
    // long enough that the other thread finishes something
    let end = if translator.aside { 2_000_000 } else { 40_000 };
    jit.cpu.jit = Some(Box::new(translator));
    let a = run_program(&mut plain, seed | 1, base, code, regs, pointers, None, end);
    let b = run_program(&mut jit, seed | 1, base, code, regs, pointers, trouble, end);
    let (p, q) = (plain.polls.borrow(), jit.polls.borrow());
    if let Some(i) = (0..p.len().max(q.len())).find(|&i| p.get(i) != q.get(i)) {
        panic!("seed {seed}: poll {i} differs: {:x?} {:x?}\n{a}\n{b}", p.get(i), q.get(i));
    }
    assert_eq!(a, b, "seed {seed}");
    assert!(plain.memory.0.borrow().ram == jit.memory.0.borrow().ram, "seed {seed}: memory");
    assert_eq!(plain.memory.0.borrow().device, jit.memory.0.borrow().device, "seed {seed}: device");
    drop((p, q));
    jit
}

fn programs(first: u32, n: u32, trouble: Option<u64>, scattered: bool, haste: u64, half: bool, aside: bool) {
    let seeds = first..first + n * effort();
    let (mut all, mut interpreted) = (0, 0);
    for seed in seeds {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B1) | 1);
        let base = if random.one_in(3) { FLASH + 0x1_0000 } else { RAM + 0x1_0000 };
        let code = program(&mut random, base);
        let regs = std::array::from_fn(|_| random.value());
        let jit = same_program(seed, base, &code, &regs, None, trouble, scattered, |t| {
            t.haste = haste;
            t.aside = aside;
            if half {
                t.only = base + 2 * SPACING..base + 6 * SPACING;
            }
        });
        all += jit.cpu.icount;
        interpreted += jit.cpu.code.interpreted;
    }
    println!("{}% ran in compiled code", 100 - 100 * interpreted / all);
    assert!(half || aside || haste == 1 || interpreted < all / 2);
    assert!(haste == 1 || interpreted < all);
}

#[test]
#[no_mangle]
fn random_programs() {
    programs(1, 80, None, false, SOON, false, false);
}

#[test]
#[no_mangle]
fn random_programs_without_windows() {
    programs(1_000_000, 20, None, true, SOON, false, false);
}

#[test]
#[no_mangle]
fn random_programs_when_code_is_dropped() {
    programs(2_000_000, 40, Some(977), false, SOON, false, false);
}

/// The other functions stay with the interpreter, so that both call each other.
#[test]
#[no_mangle]
fn random_programs_compiled_in_part() {
    programs(3_000_000, 40, None, false, SOON, true, false);
    programs(4_000_000, 10, Some(1499), false, 1, false, false);
}

/// Code comes from another thread at any time, also when what it was made from has changed.
#[test]
#[no_mangle]
fn random_programs_compiled_aside() {
    programs(5_000_000, 10, None, false, SOON, false, true);
    programs(6_000_000, 10, Some(200_003), false, SOON, false, true);
}

/// The interpreter goes on with functions that the engine does not take.
#[cfg(target_arch = "wasm32")]
#[test]
#[no_mangle]
fn random_programs_when_modules_are_refused() {
    for (every, first) in [(2, 12_000_000), (7, 13_000_000)] {
        // SAFETY: it only sets a number
        unsafe { node::refuse(every) };
        programs(first, 20, None, false, SOON, true, false);
        programs(first + 500_000, 3, Some(200_003), false, SOON, true, true);
    }
}

// ----- what an earlier session learned --------------------------------------------------

/// Change what was learned at random, in some of the numbers it consists of. What is refused
/// is changed in another way.
fn wrong(random: &mut Random, learned: &[u8]) -> Vec<u8> {
    loop {
        let mut bytes = learned.to_vec();
        for _ in 0..1 + random.below(bytes.len() as u32 / 16) {
            let at = 16 + random.below(bytes.len() as u32 - 16) as usize;
            // the highest bit says whether the number goes on
            bytes[at] ^= if random.one_in(2) { 1 << random.below(7) } else { random.below(128) as u8 };
        }
        let mut sum = FxHasher::default();
        sum.write_usize(bytes.len() - 16);
        sum.write(&bytes[16..]);
        bytes[8..16].copy_from_slice(&sum.finish().to_le_bytes());
        if Translator::new().unwrap().learn(&bytes) {
            return bytes;
        }
    }
}

/// Programs that ran before, with what was learned and compiled then, with what is from another
/// program or from before a change, and with nonsense.
fn learned_programs(first: u32, n: u32, trouble: Option<u64>, scattered: bool, aside: bool) {
    let (mut all, mut interpreted, mut interpreted_first) = (0, 0, 0);
    let mut other = (Vec::new(), Vec::new());
    for seed in first..first + n * effort() {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B1) | 1);
        // what is in RAM is not saved, but meets what others learned
        let base = if random.one_in(4) { RAM + 0x1_0000 } else { FLASH + 0x1_0000 };
        let code = program(&mut random, base);
        let regs = std::array::from_fn(|_| random.value());
        let run = |code: &[u8], saved: &(Vec<u8>, Vec<u8>), trusting: bool, haste: u64| {
            same_program(seed, base, code, &regs, None, trouble, scattered, |t| {
                (t.haste, t.aside, t.trusting) = (haste, aside, trusting);
                assert!(saved.0.is_empty() || t.learn(&saved.0));
                assert!(saved.1.is_empty() || t.take_code(saved.1.clone()));
            })
        };
        let mut before = run(&code, &Default::default(), false, SOON);
        let saved = (before.cpu.learned(), before.cpu.compiled_code());
        if !other.0.is_empty() {
            run(&code, &other, true, SOON);
        }
        if saved.0.len() <= 16 {
            continue; // it ended early, or is in RAM
        }
        run(&code, &(saved.0.clone(), Vec::new()), false, 1);
        let mut after = run(&code, &saved, false, 1);
        all += after.cpu.icount;
        interpreted += after.cpu.code.interpreted;
        interpreted_first += before.cpu.code.interpreted;
        // a third session gets what the second one loaded and compiled
        run(&code, &(after.cpu.learned(), after.cpu.compiled_code()), false, 1);
        for _ in 0..3 {
            let haste = if random.one_in(2) { 1 } else { SOON };
            let mut changed = code.clone();
            for _ in 0..1 + random.below(4) {
                changed[random.below(code.len() as u32) as usize] ^= 1 << random.below(8);
            }
            run(&changed, &saved, true, haste);
            run(&code, &(wrong(&mut random, &saved.0), saved.1.clone()), true, haste);
        }
        other = saved;
    }
    println!("{}% ran in compiled code, {}% before", 100 - 100 * interpreted / all, 100 - 100 * interpreted_first / all);
    // where compiling is cheap it is done earlier, and functions reach the limit of versions with
    // less known of them
    let most = if cfg!(target_arch = "wasm32") { all / 2 } else { all / 4 };
    assert!(trouble.is_some() || interpreted < most);
}

/// Damaged host code is not used, wherever the damage is. There is none to save on wasm32.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn damaged_code_is_refused() {
    let base = FLASH + 0x1_0000;
    let code = program(&mut Random(77), base);
    let run = |set: &dyn Fn(&mut Translator)| {
        same_program(77, base, &code, &[1, 2, 3, 4], None, None, false, |t| {
            t.haste = SOON;
            set(t);
        })
    };
    let mut before = run(&|_| ());
    let (learned, compiled) = (before.cpu.learned(), before.cpu.compiled_code());
    assert!(compiled.len() > 1000);
    let mut random = Random(1);
    let mut taken = 0;
    for i in 0..60 {
        let mut bad = compiled.clone();
        if i % 3 == 0 {
            bad.truncate(random.below(bad.len() as u32) as usize);
        } else {
            // the first third is about the code, and the rest is code
            let at = random.below(bad.len() as u32 / if i % 3 == 1 { 1 } else { 8 }) as usize;
            bad[at] ^= 1 << random.below(8);
        }
        run(&|t| {
            t.learn(&learned);
            t.take_code(bad.clone());
        });
        taken += Translator::new().unwrap().take_code(bad) as u32;
    }
    assert!((1..40).contains(&taken), "{taken}");
}

#[test]
#[no_mangle]
fn random_programs_that_ran_before() {
    learned_programs(7_000_000, 15, None, false, false);
    learned_programs(8_000_000, 5, None, true, false);
}

#[test]
#[no_mangle]
fn random_programs_that_ran_before_when_code_is_dropped() {
    learned_programs(9_000_000, 10, Some(977), false, false);
}

#[test]
#[no_mangle]
fn random_programs_that_ran_before_compiled_aside() {
    learned_programs(10_000_000, 2, None, false, true);
    learned_programs(11_000_000, 2, Some(200_003), false, true);
}

/// A device that panics while compiled code runs ends that run like in the interpreter, and
/// not the process. Where panics abort, as on wasm32, they end the emulator.
#[cfg(panic = "unwind")]
#[test]
fn a_panic_passes_compiled_code() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let base = RAM + 0x1_0000;
    // loop: bl f ; b loop ; f: ldr r0,[r5] ; bx lr
    let code = [0xEB00_0000u32, 0xEAFF_FFFD, 0xE595_0000, 0xE12F_FF1E];
    let code: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    for only in [0..u32::MAX, base..base + 4, base + 8..base + 12] {
        let mut side = Side::new(true, false);
        let mut t = Translator::new().unwrap();
        (t.haste, t.aside, t.only) = (SOON, false, only);
        side.cpu.jit = Some(Box::new(t));
        side.put(base, &code);
        side.cpu.reg_write(R::R5, DEVICE.into()).unwrap();
        side.memory.0.borrow_mut().breaks_at = 10_000;
        let run = catch_unwind(AssertUnwindSafe(|| side.cpu.run(base.into(), 0, 0, 20_000)));
        assert_eq!(run.unwrap_err().downcast_ref::<&str>(), Some(&"the device broke"));
        assert!(side.cpu.code.interpreted < 9_000 && side.cpu.icount >= 10_000 - 4, "{}", side.cpu.icount);
    }
}

/// Compiled code counts in memory between two calls of an interpreted function, whose own
/// state is the same each time. That is no idle loop.
#[test]
#[no_mangle]
fn a_callee_does_not_look_idle() {
    let base = RAM + 0x1_0000;
    // loop: ldr r0,[r5] ; add r0,r0,#1 ; str r0,[r5] ; mov r0,#0 ; bl f ; b loop ; f: bx lr
    let code = [0xE595_0000u32, 0xE280_0001, 0xE585_0000, 0xE3A0_0000, 0xEB00_0000, 0xEAFF_FFF9, 0xE12F_FF1E];
    let code: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    let counts = [false, true].map(|jit| {
        let mut side = Side::new(jit, false);
        if jit {
            let mut t = Translator::new().unwrap();
            t.haste = SOON;
            t.aside = false;
            t.only = base..base + 4;
            side.cpu.jit = Some(Box::new(t));
            side.cpu.idle_skip = true;
        }
        side.put(base, &code);
        side.put(DATA, &[0; 4]);
        side.cpu.reg_write(R::R5, DATA.into()).unwrap();
        side.cpu.run(base.into(), 0, 0, 70_000).unwrap();
        (side.data()[..4].to_vec(), side.state())
    });
    assert_eq!(counts[0], counts[1]);
}

/// A device changes a compiled function while the interpreter runs its callee, at any moment
/// up to the return. The caller goes on with its new code.
#[test]
#[no_mangle]
fn a_caller_changes_while_its_callee_runs() {
    let base = RAM + 0x1_0000;
    // loop: mov r2,#3 ; bl f ; add r0,r0,#1 ; b loop ; f: subs r2,r2,#1 ; bne f ; bx lr
    let code = [0xE3A0_2003u32, 0xEB00_0001, 0xE280_0001, 0xEAFF_FFFB, 0xE252_2001, 0x1AFF_FFFD, 0xE12F_FF1E];
    let code: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    for time in 1..60 {
        let states = [false, true].map(|jit| {
            let mut side = Side::new(jit, false);
            if jit {
                let mut t = Translator::new().unwrap();
                t.haste = SOON;
                t.aside = false;
                t.only = base..base + 4;
                side.cpu.jit = Some(Box::new(t));
            }
            side.put(base, &code);
            let memory = side.memory.clone();
            side.cpu.poll_at = time;
            side.cpu
                .add_block_hook(1, 0, move |c, _, _| {
                    c.poll_at = u64::MAX;
                    let m = &mut *memory.0.borrow_mut();
                    m.ram[(base + 8 - RAM) as usize] = 7; // add r0,r0,#7
                    m.changes.push(base + 8..base + 9);
                })
                .unwrap();
            side.cpu.run(base.into(), 0, 0, 200).unwrap();
            side.state()
        });
        assert_eq!(states[0], states[1], "changed at {time}");
    }
}

// ----- shared checks ----------------------------------------------------------------------

/// An address where a check matters: around an end of the RAM or the flash, or well inside.
fn edge(random: &mut Random) -> u32 {
    let near = random.below(96);
    let at = match random.below(8) {
        0 => RAM + near,
        1 | 2 => RAM + RAM_SIZE - near,
        3 => FLASH + near,
        4 => FLASH + FLASH_SIZE - near,
        5 => DEVICE + 0x100 + near,
        _ => DATA + 0x200 + near,
    };
    if random.one_in(4) { at } else { at & !3 }
}

/// Loads and stores at constants from r5 to r7, which move, are copied to each other, and are
/// changed in branches and loops. Each round begins with what r9 to r11 hold, in turns: so a
/// check that held for long fails at last.
fn pointer_program(random: &mut Random) -> Vec<u8> {
    let mut a = Asm { thumb: random.one_in(2), code: Vec::new() };
    if a.thumb {
        // add r0,pc,#1 ; bx r0
        a.code.extend([0xE28F_0001u32, 0xE12F_FF10].iter().flat_map(|w| w.to_le_bytes()));
    }
    let start = a.here();
    if a.thumb {
        [0x46CC, 0x46D1, 0x46DA, 0x46E3, 0x464D, 0x4656, 0x465F].into_iter().for_each(|op| a.h(op));
    } else {
        // mov ip,r9 ; mov r9,sl ; mov sl,fp ; mov fp,ip ; mov r5,r9 ; mov r6,sl ; mov r7,fp
        [0xE1A0_C009, 0xE1A0_900A, 0xE1A0_A00B, 0xE1A0_B00C, 0xE1A0_5009, 0xE1A0_600A, 0xE1A0_700B].into_iter().for_each(|op| a.w(op));
    }
    for _ in 0..random.below(3) + 1 {
        accesses(&mut a, random);
        let count = random.below(5) + 1;
        if a.thumb { a.h(0x2400 | count) } else { a.w(0xE3A0_4000 | count) }
        let head = a.here();
        accesses(&mut a, random);
        if random.one_in(2) {
            // one way changes a pointer, or accesses more
            let at = a.skip();
            accesses(&mut a, random);
            let to = a.here();
            a.branch(at, to, random.below(14));
            accesses(&mut a, random);
        }
        if a.thumb { a.h(0x3C01) } else { a.w(0xE254_4001) } // subs r4,#1
        let at = a.skip();
        a.branch(at, head, 1);
        accesses(&mut a, random);
    }
    let at = a.skip();
    a.branch(at, start, 14);
    a.code
}

fn accesses(a: &mut Asm, random: &mut Random) {
    let favourite = 5 + random.below(3);
    // these say nothing about the alignment for words
    let small = random.one_in(3);
    for _ in 0..random.below(7) + 1 {
        let (rd, load) = (random.below(4), random.below(2));
        let p = if random.one_in(4) { 5 + random.below(3) } else { favourite };
        let n = if random.one_in(6) { random.below(32) } else { random.below(8) };
        if a.thumb {
            match if small { 4 + random.below(3) } else { random.below(12) } {
                0..=3 => a.h(0x6000 | load << 11 | n << 6 | p << 3 | rd),
                4 | 5 => a.h(0x7000 | load << 11 | n << 6 | p << 3 | rd),
                6 => a.h(0x8000 | load << 11 | n << 6 | p << 3 | rd),
                7 => a.h(0xC000 | load << 11 | p << 8 | (random.below(15) + 1)), // ldmia p!,{..}
                8 => a.h([0x3000, 0x3800][random.below(2) as usize] | p << 8 | (n * [1, 4][random.below(2) as usize])),
                9 => a.h(0x4600 | p << 3 | (5 + random.below(3))), // mov
                10 => a.h(0x9000 | load << 11 | rd << 8 | n), // [sp,#n]
                _ => a.h(0x4048 | rd), // eors rd,r1
            }
            continue;
        }
        let cond = if random.one_in(5) { random.below(14) } else { 14 } << 28;
        let up = if random.one_in(3) { 0 } else { 1 << 23 };
        match if small { 4 + random.below(2) } else { random.below(12) } {
            0..=3 => a.w(cond | 0x0500_0000 | up | load << 20 | p << 16 | rd << 12 | (4 * n)),
            4 => a.w(cond | 0x0540_0000 | up | load << 20 | p << 16 | rd << 12 | n),
            5 => a.w(cond | 0x0140_00B0 | up | load << 20 | p << 16 | rd << 12 | (2 * (n & 7))),
            // with write back, before and after
            6 => a.w(cond | 0x0400_0000 | (random.below(2) * 0x0120_0000) | up | load << 20 | p << 16 | rd << 12 | (4 * (n & 7))),
            7 => a.w(cond | 0x0800_0000 | random.below(2) << 24 | random.below(2) << 21 | up | load << 20 | p << 16 | (random.below(15) + 1)),
            8 => a.w(cond | [0x0280_0000, 0x0240_0000][random.below(2) as usize] | p << 16 | (5 + random.below(3)) << 12 | n),
            9 => a.w(cond | 0x01A0_0000 | (5 + random.below(3)) << 12 | p),
            10 => a.w(cond | 0x0140_00D0 | up | random.below(2) << 5 | p << 16 | (rd & 2) << 12 | (4 * (n & 3))), // ldrd, strd
            _ => a.w(cond | 0x0021_0000 | rd << 12 | rd),
        }
    }
}

#[test]
#[no_mangle]
fn shared_checks() {
    let (mut all, mut interpreted, mut unwound) = (0, 0, 0);
    for seed in 3_000_000..3_000_000 + 150 * effort() {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B1) | 1);
        // a check in the flash's window needs code there
        let base = if random.one_in(2) { FLASH + 0x1_0000 } else { RAM + 0x1_0000 };
        let code = pointer_program(&mut random);
        let regs = std::array::from_fn(|_| random.next());
        let mut pointers = std::array::from_fn(|_| edge(&mut random));
        if base < FLASH && random.one_in(4) {
            // stores around the start of its own code
            pointers[0] = base - 0x20 + (random.below(0x60) & !3);
        }
        let trouble = random.one_in(4).then_some(1777);
        let jit = same_program(seed, base, &code, &regs, Some(pointers), trouble, false, |t| t.haste = SOON);
        all += jit.cpu.icount;
        interpreted += jit.cpu.code.interpreted;
        unwound += jit.cpu.code.unwound;
    }
    println!("{}% ran in compiled code, {} exits per 1000", 100 - 100 * interpreted / all, 1000 * unwound / all);
    assert!(interpreted < all / 2 && unwound > 0);
}

/// Two stores beside each other share the test for code, and only the second one hits some: an
/// instruction of the loop they are in, which adds more each time.
#[test]
#[no_mangle]
fn the_second_store_hits_code() {
    let base = RAM + 0x1_0000;
    // loop: str r2,[r5] ; str r3,[r5,#4] ; b next ; 5 words of data ;
    // next: add r0,r0,#1 ; add r3,r3,#1 ; b loop       with r5 at the last word of data
    let code = [0xE585_2000u32, 0xE585_3004, 0xEA00_0004, 0, 0, 0, 0, 0, 0xE280_0001, 0xE283_3001, 0xEAFF_FFF4];
    let code: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    let states = [false, true].map(|jit| {
        let mut side = Side::new(jit, false);
        if jit {
            let mut t = Translator::new().unwrap();
            t.haste = SOON;
            t.aside = false;
            side.cpu.jit = Some(Box::new(t));
        }
        side.put(base, &code);
        side.cpu.reg_write(R::R5, (base + 0x1C).into()).unwrap();
        side.cpu.reg_write(R::R3, 0xE280_0001).unwrap();
        side.cpu.run(base.into(), 0, 0, 1200).unwrap();
        assert!(!jit || side.cpu.code.entered > 10);
        side.state()
    });
    assert_eq!(states[0], states[1]);
}

// ----- aborts -----------------------------------------------------------------------------

/// Four pages: one to use, one that is not mapped, one that is read-only, one to use.
const PAGES: u32 = DATA + 0x4000;
const TABLE: u32 = RAM + 0x50_0000;
const ABORT_HANDLER: u32 = RAM + 0x61_0000;

/// Turns the MMU on. Everything is where it was, but for [`PAGES`], and nothing is mapped
/// around the RAM and the flash. Aborts go to a handler that stores DFSR and FAR and skips the
/// instruction. A jump to where nothing is mapped returns to LR.
fn with_aborts(jit: bool) -> Side {
    let mut side = Side::new(jit, false);
    let word = |side: &mut Side, at: u32, v: u32| side.put(at, &v.to_le_bytes());
    for section in (RAM >> 20..(RAM + RAM_SIZE) >> 20).chain(FLASH >> 20..(FLASH + FLASH_SIZE) >> 20).chain([DEVICE >> 20]) {
        word(&mut side, TABLE + 4 * section, section << 20 | 0x41E);
    }
    word(&mut side, TABLE + 4 * (DATA >> 20), (TABLE + 0x4000) | 0x11);
    for page in 0..256 {
        let at = (DATA & 0xFFF0_0000) + (page << 12);
        let entry = match at.wrapping_sub(PAGES) >> 12 {
            1 => 0,
            2 => at | 0x00E, // with the R bit of the control register: only to read
            _ => at | 0x55E,
        };
        word(&mut side, TABLE + 0x4000 + 4 * page, entry);
    }
    // push {r0,r1} ; mrc r0,DFSR ; mrc r1,FAR ; push {r0,r1} ; add sp,#8 ; mrs r0,spsr ; tst r0,#0x20 ;
    // pop {r0,r1} ; subeqs pc,lr,#4 ; subs pc,lr,#6
    let handler = [
        0xE92D_0003u32, 0xEE15_0F10, 0xEE16_1F10, 0xE92D_0003, 0xE28D_D008, 0xE14F_0000, 0xE310_0020, 0xE8BD_0003, 0x025E_F004,
        0xE25E_F006,
    ];
    let start = [0xEE02_0F10u32, 0xEE03_1F10, 0xEE01_2F10, 0xEAFF_FFFE]; // mcr TTBR, DACR, control ; b .
    for (at, code) in [(ABORT_HANDLER, &handler[..]), (ABORT_HANDLER + 0x100, &start[..])] {
        side.put(at, &code.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    }
    for (i, v) in [TABLE, 1, 0x201].into_iter().enumerate() {
        side.cpu.reg_write(66 + i as i32, v.into()).unwrap();
    }
    side.cpu.reg_write(R::CPSR, 0xD3).unwrap();
    let translator = side.cpu.jit.take(); // it may be exchanged until it has run something
    side.cpu.run((ABORT_HANDLER + 0x100).into(), 0, 0, 4).unwrap();
    side.cpu.jit = translator;
    let log = side.polls.clone();
    side.cpu
        .add_intr_hook(move |c, n| {
            let (pc, cpsr) = (c.reg_read(R::PC).unwrap() as u32, c.reg_read(R::CPSR).unwrap() as u32);
            log.borrow_mut().push((n << 28 | (pc & 0x0FFF_FFFF) | cpsr >> 5 & 1, c.icount));
            if n == 3 {
                let lr = c.reg_read(R::LR).unwrap();
                return c.set_pc(lr).unwrap();
            }
            assert_eq!(n, 4);
            c.reg_write(R::CPSR, (cpsr & !0x3F | 0x97).into()).unwrap();
            c.reg_write(R::SPSR, cpsr.into()).unwrap();
            c.reg_write(R::LR, (pc + 8).into()).unwrap();
            c.reg_write(R::SP, (DATA + 0x3000 - 16 * (c.icount as u32 & 0x7F)).into()).unwrap();
            c.set_pc(ABORT_HANDLER.into()).unwrap();
        })
        .unwrap();
    side
}

#[test]
#[no_mangle]
fn data_aborts() {
    let (mut all, mut interpreted, mut aborts) = (0, 0, 0);
    for seed in 5_000_000..5_000_000 + 150 * effort() {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B1) | 1);
        let base = if random.one_in(2) { FLASH + 0x1_0000 } else { RAM + 0x1_0000 };
        let code = pointer_program(&mut random);
        let regs = std::array::from_fn(|_| random.next());
        let pointers = std::array::from_fn(|_| match random.below(3) {
            0 => edge(&mut random),
            // around the ends of the pages
            _ => PAGES + (random.below(5) << 12) + (random.below(128) & !3) - 64,
        });
        let trouble = random.one_in(4).then_some(1777);
        let run = |learned: &[u8], code_before: Vec<u8>| {
            same_on(with_aborts(false), with_aborts(true), seed, base, &code, &regs, Some(pointers), trouble, |t| {
                t.haste = SOON;
                assert!(learned.is_empty() || t.learn(learned));
                assert!(code_before.is_empty() || t.take_code(code_before));
            })
        };
        let mut jit = run(&[], Vec::new());
        let (learned, compiled) = (jit.cpu.learned(), jit.cpu.compiled_code());
        run(&learned, Vec::new());
        run(&learned, compiled);
        all += jit.cpu.icount;
        interpreted += jit.cpu.code.interpreted;
        aborts += jit.polls.borrow().iter().filter(|p| p.0 >> 28 >= 4).count();
    }
    println!("{}% ran in compiled code, {aborts} aborts in {all} instructions", 100 - 100 * interpreted / all);
    assert!(interpreted < all * 3 / 4 && aborts > 1000);
}

/// Compiled code calls an address that is not mapped, and a function that runs into one.
#[test]
#[no_mangle]
fn prefetch_aborts() {
    let base = RAM + 0x1_0000;
    // loop: mov lr,pc ; mov pc,r5 ; add r0,r0,#1 ; b loop
    let code: Vec<u8> = [0xE1A0_E00Fu32, 0xE1A0_F005, 0xE280_0001, 0xEAFF_FFFB].iter().flat_map(|w| w.to_le_bytes()).collect();
    for target in [PAGES + 0x1000, PAGES + 0x1234, PAGES + 0xFF0] {
        let states = [false, true].map(|jit| {
            let mut side = with_aborts(jit);
            side.put(base, &code);
            side.put(PAGES + 0xFF0, &0xE281_1001u32.to_le_bytes().repeat(4)); // add r1,r1,#1
            side.cpu.reg_write(R::R5, target.into()).unwrap();
            side.cpu.run(base.into(), 0, 0, 2_000).unwrap();
            assert!(!jit || side.cpu.code.entered > 10);
            let log = side.polls.borrow().clone();
            assert!(log.len() > 100);
            (side.state(), log)
        });
        assert!(states[0] == states[1], "to {target:x}: {:x?} {:x?}", states[0].0, states[1].0);
    }
}
