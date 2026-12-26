//! Unit tests pinning the four documented gaps and the decode paths around
//! them. Instruction encodings verified with
//! `llvm-mc --triple=armv5te-none-eabi --show-encoding`.

use crate::bus::{Bus, RamBus};
use crate::{uc_error, Cpu, RegisterARM as RA};

const RAM: u32 = 0x1000_0000;
const RAM_SZ: u64 = 0x1_0000;

/// A CPU with `code` at RAM and a scratch data area at RAM+0x8000.
fn cpu(code: &[u8]) -> Cpu<'static> {
    let mut bus = RamBus::new();
    bus.map(RAM as u64, RAM_SZ).unwrap();
    bus.write_block(RAM, code).unwrap();
    Cpu::new(Box::new(bus))
}

/// Little-endian ARM code words at offset 0.
fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

const DATA: u32 = RAM + 0x8000;

fn r32(c: &mut Cpu, a: u32) -> u32 {
    c.bus_mut().read32(a).unwrap()
}

fn w32(c: &mut Cpu, a: u32, v: u32) {
    c.bus_mut().write32(a, v).unwrap()
}

fn wr(c: &mut Cpu, r: i32, v: u32) {
    c.reg_write(r, v as u64).unwrap()
}

fn rd(c: &Cpu, r: i32) -> u32 {
    c.reg_read(r).unwrap() as u32
}

const R0: i32 = 66;
const R1: i32 = 67;
const R2: i32 = 68;
const R3: i32 = 69;
const R4: i32 = 70;
const R5: i32 = 71;

// ----- fix 1: LDRD/STRD ------------------------------------------------------

/// ldrd r2,[r1,#8] loads the doubleword at r1+8 into (r2,r3).
#[test]
fn ldrd_loads_pair() {
    // ldrd r2, [r1, #8] = 0xE1C1_20D8
    let code = words(&[0xE1C1_20D8, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA + 8, 0x1122_3344);
    w32(&mut c, DATA + 12, 0x5566_7788);
    wr(&mut c, R1, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    assert_eq!(rd(&c, R2), 0x1122_3344);
    assert_eq!(rd(&c, R3), 0x5566_7788);
}

/// strd r2,[r3,#0] stores the (r2,r3) pair. These encodings used to be
/// mis-decoded: without working STRD the second word is never written.
#[test]
fn strd_stores_pair() {
    // strd r2, [r4, #0] = 0xE1C4_20F0 (r4 = base, (r2,r3) = stored pair)
    let code = words(&[0xE1C420F0, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    wr(&mut c, R2, 0xA000_0001);
    wr(&mut c, R3, 0xB000_0002);
    wr(&mut c, R4, DATA); // base
    c.run(RAM as u64, 0, 0, 1).unwrap();
    assert_eq!(r32(&mut c, DATA), 0xA000_0001);
    assert_eq!(r32(&mut c, DATA + 4), 0xB000_0002);
}

/// strd r0,[r2,#8]! (pre-indexed writeback): stores at r2+8, base updated.
#[test]
fn strd_pre_indexed_writeback() {
    // strd r0, [r2, #8]! = 0xE1E2_00F8
    let code = words(&[0xE1E2_00F8, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    wr(&mut c, R0, 0xAABB_CCDD);
    wr(&mut c, R1, 0xEEFF_0011);
    wr(&mut c, R2, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    assert_eq!(r32(&mut c, DATA + 8), 0xAABB_CCDD);
    assert_eq!(r32(&mut c, DATA + 12), 0xEEFF_0011);
    assert_eq!(rd(&c, R2), DATA + 8);
}

/// ldrd r4,[r2],#8 (post-indexed writeback): loads from r2, then r2 += 8.
#[test]
fn ldrd_post_indexed_writeback() {
    // ldrd r4, [r2], #8 = 0xE0C2_40D8
    let code = words(&[0xE0C2_40D8, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x0102_0304);
    w32(&mut c, DATA + 4, 0x0506_0708);
    wr(&mut c, R2, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    assert_eq!(rd(&c, R4), 0x0102_0304);
    assert_eq!(rd(&c, R5), 0x0506_0708);
    assert_eq!(rd(&c, R2), DATA + 8);
}

/// ldrd r0,[r2,#-8] (negative offset): the U bit subtracts.
#[test]
fn ldrd_negative_offset() {
    // ldrd r0, [r2, #-8] = 0xE142_00D8
    let code = words(&[0xE142_00D8, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x1234_5678);
    w32(&mut c, DATA + 4, 0x9ABC_DEF0);
    wr(&mut c, R2, DATA + 8);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    assert_eq!(rd(&c, R0), 0x1234_5678);
    assert_eq!(rd(&c, R1), 0x9ABC_DEF0);
}

// ----- fix 2: unaligned load rotation ----------------------------------------

/// ldr r0,[r1,#k] with a doubledword: the loaded word rotates right 8*k.
/// Without the rotation fix every k gives the plain word (0x1122_3344).
#[test]
fn unaligned_ldr_rotates() {
    for k in 0..4u32 {
        // ldr r0, [r1, #0] = 0xE591_0000; base unaligned by k
        let code = words(&[0xE591_0000, 0xEAFF_FFFE]);
        let mut c = cpu(&code);
        let word = 0x1122_3344;
        w32(&mut c, DATA, word);
        w32(&mut c, DATA + 4, word);
        wr(&mut c, R1, DATA + k);
        c.run(RAM as u64, 0, 0, 1).unwrap();
        // ARMv5: aligned word, rotated right 8*k
        assert_eq!(rd(&c, R0), word.rotate_right(8 * k), "k={k}");
    }
}

/// ldrh r0,[r1,#0] and ldrh r0,[r1,#2]: aligned halfword loads.
/// (An odd-address LDRH is UNPREDICTABLE on ARMv5; nemu rotates the
/// halfword right by 8 — documented, not pinned here.)
#[test]
fn ldrh_aligned_loads() {
    // ldrh r0, [r1, #0] = 0xE1D1_00B0
    let code = words(&[0xE1D1_00B0, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x1122_3344);
    wr(&mut c, R1, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    assert_eq!(rd(&c, R0), 0x3344);
    // ldrh r0, [r1, #2]
    let code = words(&[0xE1D1_00B2, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x1122_3344);
    wr(&mut c, R1, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    assert_eq!(rd(&c, R0), 0x1122);
}

// ----- fix 3: icount determinism ---------------------------------------------

/// Fixed-cycle contract: N instructions retire exactly N icount, one per step().
#[test]
fn icount_and_step_determinism() {
    let code = words(&[0xE1A0_0000; 10]); // mov r0,r0 (nop) x10
    let mut c = cpu(&code);
    assert_eq!(c.icount, 0);
    for i in 0..10u32 {
        c.step((RAM + i * 4) as u64).unwrap();
    }
    assert_eq!(c.icount, 10);
    assert_eq!(c.pc, RAM + 40);
    // run() with a count retires exactly that many
    let mut c2 = cpu(&code);
    c2.run(RAM as u64, 0, 0, 7).unwrap();
    assert_eq!(c2.icount, 7);
    assert_eq!(c2.pc, RAM + 28);
    // deterministic: same clean CPU, same icount after the same instruction count
    let mut c3 = cpu(&code);
    c3.run(RAM as u64, 0, 0, 7).unwrap();
    assert_eq!(c3.icount, c2.icount);
}

// ----- fix 4: CP14 UNDEF advances pc -----------------------------------------

/// mcr p14,0,r0,c1,c0,0 is CP14 (unimplemented) -> UNDEF; with no invalid
/// hook the run continues past it (pc +4) instead of failing. Without this
/// fix the run ends with INSN_INVALID and r2 keeps 0.
#[test]
fn cp14_undef_advances_pc() {
    // mcr p14, #0, r0, c1, c0, #0 = 0xEE01_0E10
    let code = words(&[0xEE01_0E10, 0xE3A0_2003, 0xEAFF_FFFE]); // mcr; mov r2,#3; b .
    let mut c = cpu(&code);
    c.run(RAM as u64, 0, 0, 3).unwrap();
    assert_eq!(rd(&c, R2), 3, "execution continued past the CP14 access");
    assert_eq!(c.pc, RAM + 8, "the trailing self-branch retires into itself");
}

/// With an invalid hook that declines the instruction, the run fails with
/// INSN_INVALID (hook semantics preserved).
#[test]
fn cp14_undef_with_hook_fails() {
    let code = words(&[0xEE01_0E10, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    c.add_insn_invalid_hook(|_cpu| false).unwrap();
    let r = c.run(RAM as u64, 0, 0, 2);
    assert!(matches!(r, Err(uc_error::INSN_INVALID)));
}

// ----- decode smoke ----------------------------------------------------------

/// Thumb: adds r0,#1 ; subs r0,#1 — exact icount, register state kept.
#[test]
fn thumb_smoke() {
    // adds r0,#1 = 0x3001 ; subs r0,#1 = 0x3801 ; b . = 0xE7FE
    let code: Vec<u8> = [0x3001u16, 0x3801, 0xE7FE].iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut c = cpu(&code);
    wr(&mut c, R0, 5);
    c.run(RAM as u64 | 1, 0, 0, 2).unwrap();
    assert_eq!(c.icount, 2);
    assert_eq!(rd(&c, R0), 5);
}

/// RegisterARM ids (Unicorn numbers) read the same registers.
#[test]
fn registerarm_ids() {
    let code = words(&[0xEAFF_FFFE]);
    let mut c = cpu(&code);
    wr(&mut c, R0, 42);
    assert_eq!(c.reg_read(RA::R0).unwrap(), 42);
    let _ = RA::CPSR;
}


#[test]
fn zz_dbg() {
    let code = words(&[0xE1D1_00B1, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x1122_3344);
    wr(&mut c, R1, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    eprintln!("ldrh@+1 r0={:08x} (mem bytes 44 33 22 11; bytes@+1,+2=33,22 -> 0x2233; rotated -> 0x3322)", rd(&c, R0));
    let code = words(&[0xE591_0000, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x1122_3344);
    wr(&mut c, R1, DATA + 1);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    eprintln!("ldr@+1 r0={:08x} (expect 0x44112233)", rd(&c, R0));
    let code = words(&[0xE1C1_20D8, 0xEAFF_FFFE]);
    let mut c = cpu(&code);
    w32(&mut c, DATA + 8, 0x1122_3344);
    w32(&mut c, DATA + 12, 0x5566_7788);
    wr(&mut c, R1, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    eprintln!("ldrd r2,[r1,#8]: r2={:08x} r3={:08x}", rd(&c, R2), rd(&c, R3));
}


#[test]
fn zz_dbg2() {
    let code = words(&[0xE1D1_00B1, 0xEAFF_FFFE]); // ldrh r0,[r1,#1]
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x1122_3344);
    wr(&mut c, R1, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    eprintln!("ldrh r0={:08x}", rd(&c, R0));
    let code = words(&[0xE1D1_00B0, 0xEAFF_FFFE]); // ldrh r0,[r1,#0]
    let mut c = cpu(&code);
    w32(&mut c, DATA, 0x1122_3344);
    wr(&mut c, R1, DATA);
    c.run(RAM as u64, 0, 0, 1).unwrap();
    eprintln!("ldrh aligned r0={:08x} expect 0x3344", rd(&c, R0));
}
