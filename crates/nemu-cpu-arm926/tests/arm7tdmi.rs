//! The ARMv4T, big-endian variant of the core.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use nemu_cpu_arm926::{uc_error, Arm7tdmiBe, Bus, Cpu, RamBus, Reg, RegisterARM};

type Cpu7 = Cpu<'static, Arm7tdmiBe>;

// ----- memory ---------------------------------------------------------------------------

/// RAM at 0 that holds the big-endian `image`, as a loader has to put it there.
fn cpu(image: &[u8]) -> Cpu7 {
    let mut bus = RamBus::new();
    bus.map(0, 0x2000).unwrap();
    for (i, &b) in image.iter().enumerate() {
        bus.write8(i as u32 ^ 3, b).unwrap();
    }
    Cpu::with_variant(Box::new(bus))
}

fn r(n: usize) -> Reg {
    [RegisterARM::R13, RegisterARM::R14].get(n.wrapping_sub(13)).copied().unwrap_or(Reg(66 + n as i32))
}

#[test]
fn bytes_and_halfwords_are_big_endian() {
    #[rustfmt::skip]
    let mut c = cpu(&[
        0, 0, 0, 0,
        0xE5, 0xD0, 0x10, 0x01, // ldrb r1, [r0, #1]
        0xE1, 0xD0, 0x20, 0xB2, // ldrh r2, [r0, #2]
        0xE5, 0x90, 0x30, 0x00, // ldr r3, [r0]
        0xE5, 0xC0, 0x30, 0x05, // strb r3, [r0, #5]
        0xE1, 0xC0, 0x30, 0xB6, // strh r3, [r0, #6]
        0xE5, 0x90, 0x40, 0x04, // ldr r4, [r0, #4]
        0, 0, 0, 0, 0, 0, 0, 0,
        0x12, 0x34, 0x56, 0x78, 0, 0, 0, 0, // at 0x24
    ]);
    c.reg_write(r(0), 0x24).unwrap();
    // twice: the first accesses to a page go through the bus, later ones to host memory
    for _ in 0..2 {
        (4..28).step_by(4).for_each(|pc| assert_eq!(c.step(pc).unwrap(), pc as u32 + 4));
        assert_eq!([1, 2, 3, 4].map(|n| c.reg_read(r(n)).unwrap()), [0x34, 0x5678, 0x1234_5678, 0x0078_5678]);
    }
}

#[test]
fn thumb_code_is_big_endian_and_pop_stays_in_thumb() {
    let mut c = cpu(&[0, 0, 0, 0, 0x21, 0x07, 0xBD, 0x00]); // movs r1, #7; pop {pc}
    c.bus_mut().write32(0x100, 0x40).unwrap();
    c.reg_write(r(13), 0x100).unwrap();
    assert_eq!(c.step(5).unwrap(), 6);
    assert_eq!(c.reg_read(r(1)).unwrap(), 7);
    assert_eq!(c.step(7).unwrap(), 0x40);
    assert_ne!(c.reg_read(RegisterARM::CPSR).unwrap() & 0x20, 0);
}

// ----- https://github.com/SingleStepTests/ARM7TDMI ----------------------------------------

/// A state in the files: r0 to r15 of the user mode, the banked registers, CPSR, the SPSRs.
type State = [u32; 37];
const CPSR: usize = 31;
const SPSR: usize = 32;
/// The modes with banked registers, in the order of the SPSRs, and where their r13 is.
const BANKS: [(u32, usize); 5] = [(0x11, 21), (0x13, 23), (0x17, 25), (0x12, 27), (0x1B, 29)];

/// An access to data.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Access {
    write: bool,
    size: u32,
    addr: u32,
    data: u32,
}

struct Vector {
    before: State,
    after: State,
    accesses: Vec<Access>,
    opcode: u32,
    base: u32,
}

/// The parts of a `.json.bin` file, see `transcode_json.py` beside them.
fn vectors(file: &[u8]) -> Vec<Vector> {
    let words: Vec<u32> = file.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(words[0], 0xD33D_BAE0);
    let mut at = 2;
    (0..words[1])
        .map(|_| {
            let state = |at: usize| -> State { words[at + 2..at + 39].try_into().unwrap() };
            let before = at + 1;
            let after = before + words[before] as usize / 4;
            let accesses = after + words[after] as usize / 4;
            let opcode = accesses + words[accesses] as usize / 4;
            at += words[at] as usize / 4;
            Vector {
                before: state(before),
                after: state(after),
                accesses: words[accesses + 3..][..6 * words[accesses + 2] as usize]
                    .chunks_exact(6)
                    .filter(|t| t[0] != 0)
                    // the chip does not see the low address bits
                    .map(|t| Access { write: t[0] == 2, size: t[1], addr: t[2] & !(t[1] - 1), data: t[3] })
                    .collect(),
                opcode: words[opcode + 2],
                base: words[opcode + 3],
            }
        })
        .collect()
}

#[derive(Default)]
struct Recorder {
    code: (u32, u32),
    /// The instruction runs: accesses are to data.
    running: bool,
    answers: VecDeque<Access>,
    seen: Vec<Access>,
}

/// Answers loads as the vector does, and records all accesses with their big-endian address.
struct TestBus(Rc<RefCell<Recorder>>);

impl TestBus {
    fn load(&self, size: u32, addr: u32) -> Result<u32, uc_error> {
        let t = &mut *self.0.borrow_mut();
        if !t.running {
            let (base, opcode) = t.code;
            let offset = addr.wrapping_sub(base & !3);
            return if offset < 4 { Ok(opcode >> (8 * (offset & 1))) } else { Err(uc_error::READ_UNMAPPED) };
        }
        let data = t.answers.pop_front().map_or(0, |a| a.data);
        t.seen.push(Access { write: false, size, addr: addr ^ (4 - size) & 3, data });
        Ok(data)
    }

    fn store(&self, size: u32, addr: u32, data: u32) -> Result<(), uc_error> {
        self.0.borrow_mut().seen.push(Access { write: true, size, addr: addr ^ (4 - size) & 3, data });
        Ok(())
    }
}

impl Bus for TestBus {
    fn read8(&mut self, addr: u32) -> Result<u8, uc_error> {
        self.load(1, addr).map(|v| v as u8)
    }
    fn read16(&mut self, addr: u32) -> Result<u16, uc_error> {
        self.load(2, addr).map(|v| v as u16)
    }
    fn read32(&mut self, addr: u32) -> Result<u32, uc_error> {
        self.load(4, addr)
    }
    fn write8(&mut self, addr: u32, v: u8) -> Result<(), uc_error> {
        self.store(1, addr, v.into())
    }
    fn write16(&mut self, addr: u32, v: u16) -> Result<(), uc_error> {
        self.store(2, addr, v.into())
    }
    fn write32(&mut self, addr: u32, v: u32) -> Result<(), uc_error> {
        self.store(4, addr, v)
    }
    /// Only accesses to data have a time.
    fn set_time(&mut self, _icount: u64) {
        self.0.borrow_mut().running = true;
    }
    /// Another vector may have had other code there.
    fn take_code_changes(&mut self) -> Vec<Range<u32>> {
        let base = self.0.borrow().code.0 & !3;
        vec![base..base.saturating_add(4)]
    }
}

fn set_state(c: &mut Cpu7, s: &State) {
    let set = |c: &mut Cpu7, reg, v: u32| c.reg_write(reg, v.into()).unwrap();
    for (i, (mode, r13)) in BANKS.into_iter().enumerate() {
        set(c, RegisterARM::CPSR, mode);
        for n in if mode == 0x11 { 8 } else { 13 }..15 {
            set(c, r(n), s[r13 + n - 13]);
        }
        set(c, RegisterARM::SPSR, s[SPSR + i]);
    }
    set(c, RegisterARM::CPSR, 0x1F);
    (0..15).for_each(|n| set(c, r(n), s[n]));
    set(c, RegisterARM::CPSR, s[CPSR]);
}

fn state(c: &mut Cpu7, pc: u32) -> State {
    let get = |c: &Cpu7, reg| c.reg_read(reg).unwrap() as u32;
    let mut s = [0; 37];
    s[15] = pc;
    s[CPSR] = get(c, RegisterARM::CPSR);
    for (i, (mode, r13)) in BANKS.into_iter().enumerate() {
        c.reg_write(RegisterARM::CPSR, mode.into()).unwrap();
        for n in if mode == 0x11 { 8 } else { 13 }..15 {
            s[r13 + n - 13] = get(c, r(n));
        }
        s[SPSR + i] = get(c, RegisterARM::SPSR);
    }
    c.reg_write(RegisterARM::CPSR, 0x1F).unwrap();
    (0..15).for_each(|n| s[n] = get(c, r(n)));
    s
}

/// Does the architecture leave the result open (UNPREDICTABLE in the ARM Architecture
/// Reference Manual)? The files have what one emulator does then.
fn unpredictable(v: &Vector) -> bool {
    let i = v.opcode;
    if v.before[CPSR] & 0x20 != 0 {
        let no_registers = i & 0xFF == 0 && (i >> 12 == 0xC || i & 0xF700 == 0xB400);
        return no_registers || i >> 8 == 0xDE; // the emulator takes 0xDE.. for a branch
    }
    let bit = |n: u32| i >> n & 1 != 0;
    let pc_at = |n: u32| i >> n & 15 == 15;
    let no_spsr = matches!(v.before[CPSR] & 0x1F, 0x10 | 0x1F);
    let writeback = !bit(24) || bit(21);
    match i >> 25 & 7 {
        0 if i & 0xF0 == 0x90 => [16, 12, 8, 0].into_iter().any(pc_at),
        0 if i & 0x90 == 0x90 => pc_at(12) || pc_at(16) && writeback || !bit(22) && pc_at(0),
        0 if i & 0x01B0_00F0 == 0x0100_0000 => pc_at(12) || bit(22) && no_spsr,
        0 | 1 if i & 0x01B0_0000 == 0x0120_0000 && (bit(25) || i & 0xF0 == 0) => {
            let n = (i & 15) as usize;
            let operand = match BANKS.into_iter().find(|b| b.0 == v.before[CPSR] & 0x1F) {
                _ if bit(25) => (i & 0xFF).rotate_right(i >> 7 & 30),
                Some((mode, r13)) if n < 15 && n >= if mode == 0x11 { 8 } else { 13 } => v.before[r13 + n - 13],
                _ => v.before[n],
            };
            // MSR must not write the T bit, nor a mode that does not exist
            if bit(22) { no_spsr } else { bit(16) && operand & 0x30 != 0x10 }
        }
        0 if bit(4) && [16, 12, 8, 0].into_iter().any(pc_at) => true,
        0 | 1 => bit(20) && pc_at(12) && (no_spsr || i >> 23 & 3 == 2),
        2 | 3 => pc_at(16) && writeback || pc_at(12) && bit(22) || bit(25) && pc_at(0),
        4 => pc_at(16) || i & 0xFFFF == 0 || bit(22) && (no_spsr || bit(21)),
        _ => false,
    }
}

/// The CPSR bits that the instruction defines: not the reserved ones, nor C after a multiplication.
fn defined_flags(v: &Vector) -> u32 {
    let multiplies = if v.before[CPSR] & 0x20 != 0 {
        v.opcode & 0xFFC0 == 0x4340
    } else {
        v.opcode & 0x0F00_00F0 == 0x90 && v.opcode & 1 << 20 != 0
    };
    if multiplies { 0xD000_00FF } else { 0xF000_00FF }
}

/// What is different after the instruction, if anything.
fn run(c: &mut Cpu7, bus: &RefCell<Recorder>, exception: &Cell<u32>, v: &Vector) -> Option<String> {
    let thumb = v.before[CPSR] >> 5 & 1;
    *bus.borrow_mut() = Recorder {
        code: (v.base, v.opcode),
        answers: v.accesses.iter().copied().filter(|a| !a.write).collect(),
        ..Recorder::default()
    };
    set_state(c, &v.before);
    exception.set(0);
    let pc = match c.step((v.base & if thumb != 0 { !1 } else { !3 } | thumb).into()) {
        Ok(pc) => pc,
        Err(e) => return Some(format!("error {e}")),
    };
    // theirs is two instructions ahead
    let thumb_after = v.after[CPSR] & 0x20 != 0;
    let pc_after = if thumb_after { (v.after[15] & !1).wrapping_sub(4) } else { (v.after[15] & !3).wrapping_sub(8) };
    let theirs = match (pc_after, v.after[CPSR] & 0x1F) {
        (4, 0x1B) | (8, 0x13) => pc_after,
        _ => 0,
    };
    let ours = exception.get();
    if ours != 0 || theirs != 0 {
        // the machine enters exceptions, not the CPU
        return (ours != theirs).then(|| format!("exception {ours} for {theirs}"));
    }
    let (mut after, mut expected) = (state(c, pc), v.after);
    expected[15] = pc_after;
    after[CPSR] &= defined_flags(v);
    expected[CPSR] &= defined_flags(v);
    if let Some(i) = (0..37).find(|&i| after[i] != expected[i]) {
        let name = match i {
            0..=15 => "r",
            CPSR => "cpsr",
            SPSR.. => "spsr",
            _ => "bank",
        };
        return Some(format!("{name} {i}: {:08x} for {:08x}", after[i], expected[i]));
    }
    let seen = &bus.borrow().seen;
    (*seen != v.accesses).then(|| format!("accesses {seen:x?} for {:x?}", v.accesses))
}

/// Set `NEMU_ARM7TDMI_TESTS` to the folder with the `.json.bin` files.
#[test]
fn single_steps() {
    let Some(folder) = std::env::var_os("NEMU_ARM7TDMI_TESTS").map(PathBuf::from) else {
        eprintln!("skipped: NEMU_ARM7TDMI_TESTS is not set");
        return;
    };
    let mut files: Vec<_> = folder.read_dir().unwrap().map(|f| f.unwrap().path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "bin"));
    files.sort();
    assert!(!files.is_empty());
    let mut failed = false;
    for path in files {
        let file = path.file_name().unwrap().to_string_lossy().replace(".json.bin", "");
        let bus = Rc::new(RefCell::new(Recorder::default()));
        let exception = Rc::new(Cell::new(0));
        let mut c = Cpu7::with_variant(Box::new(TestBus(bus.clone())));
        let e = exception.clone();
        c.add_insn_invalid_hook(move |_| { e.set(4); true }).unwrap();
        let e = exception.clone();
        c.add_intr_hook(move |_, n| e.set(if n == 2 { 8 } else { 0x100 + n })).unwrap();
        let mut wrong: BTreeMap<String, (u32, String)> = BTreeMap::new();
        let all = vectors(&std::fs::read(&path).unwrap());
        let mut open = 0;
        for v in &all {
            if let Some(what) = run(&mut c, &bus, &exception, v) {
                if unpredictable(v) {
                    open += 1;
                    continue;
                }
                let kind = what.split_whitespace().next().unwrap().to_owned();
                wrong.entry(kind).or_insert_with(|| (0, format!("{:08x} at {:08x}: {what}", v.opcode, v.base))).0 += 1;
            }
        }
        let sum: u32 = wrong.values().map(|w| w.0).sum();
        println!("{file}: {} vectors, {open} differ where unpredictable, {sum} wrong", all.len());
        for (n, example) in wrong.values() {
            println!("  {n} x {example}");
            failed = true;
        }
    }
    assert!(!failed);
}
