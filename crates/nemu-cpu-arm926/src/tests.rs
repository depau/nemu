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
}

/// A run ends at the first poll point after its count. Backward branches, calls and
/// jumps through registers lead to one; forward branches, long straight code and the end
/// of a decoded block do not.
#[test]
fn runs_end_and_devices_are_polled_at_poll_points() {
    let mut code = vec![0xE1A0_0000; 200]; // nop
    code[100] = 0xEA00_0000; // b 102
    code[150] = 0xEB00_0000; // bl 152
    code[160] = 0xE28F_0000; // add r0,pc,#0 : 162
    code[161] = 0xE12F_FF10; // bx r0
    code[199] = 0xEAFF_FF37; // b 0
    let mut c = cpu(&words(&code));
    let mut ends = vec![];
    for _ in 0..4 {
        c.run(c.pc.max(RAM) as u64, 0, 0, 1).unwrap();
        ends.push(((c.pc - RAM) / 4, c.icount));
    }
    assert_eq!(ends, [(152, 150), (162, 160), (0, 198), (152, 348)]);

    let polls = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let log = polls.clone();
    let mut c = cpu(&words(&code));
    c.add_block_hook(1, 0, move |c, pc, _| log.borrow_mut().push(((pc as u32 - RAM) / 4, c.icount))).unwrap();
    c.run(RAM as u64, 0, 0, 198).unwrap();
    assert_eq!(*polls.borrow(), [(0, 0), (152, 150), (162, 160)]);
}

/// How a run is cut into pieces changes nothing, whether one piece or many.
#[test]
fn slices_do_not_matter() {
    // loop: add r0,r0,#1 ; tst r0,#3 ; beq skip ; add r1,r1,r0 ; skip: b loop
    let code = words(&[0xE280_0001, 0xE310_0003, 0x0A00_0000, 0xE081_1000, 0xEAFF_FFFA]);
    let run = |slice: usize| {
        let mut c = cpu(&code);
        c.add_block_hook(1, 0, |c, _, _| {
            c.poll_at = c.icount + 37;
            c.regs[2] = c.regs[2].wrapping_mul(31).wrapping_add(c.icount as u32 ^ c.regs[1]);
        })
        .unwrap();
        c.pc = RAM;
        while c.icount < 5_000 {
            let left = 5_000 - c.icount as usize;
            c.run(c.pc as u64, 0, 0, slice.min(left)).unwrap();
        }
        (c.regs, c.pc, c.icount)
    };
    let whole = run(usize::MAX);
    for slice in [1, 2, 3, 7, 64, 999] {
        assert_eq!(run(slice), whole, "slices of {slice}");
    }
}

/// Straight code that crosses a page end continues where the next virtual page is
/// mapped, which need not be the next physical one.
#[test]
fn code_crosses_a_page_end_by_virtual_address() {
    let mut bus = RamBus::new();
    bus.map(RAM as u64, 0x2_0000).unwrap();
    let (l2, first, second) = (RAM + 0x4000, RAM + 0x8000, RAM + 0xC000);
    for (at, v) in [
        (RAM + 4 * 0x401, l2 | 0x11),
        (l2, first | 0x552),
        (l2 + 4, second | 0x552),
        (first + 0xFFC, 0xE3A0_0001),  // mov r0,#1
        (first + 0x1000, 0xE3A0_1009), // mov r1,#9 : physically next, never to run
        (first + 0x1004, 0xEAFF_FFFE),
        (second, 0xE3A0_1002), // mov r1,#2
        (second + 4, 0xEAFF_FFFE),
    ] {
        bus.write32(at, v).unwrap();
    }
    let mut c = Cpu::new(Box::new(bus));
    for (crn, v) in [(2, RAM), (3, 1), (1, 1)] {
        c.cp15_write_reg(0, crn, 0, 0, v).unwrap();
    }
    c.run(0x4010_0FFC, 0, 0, 3).unwrap();
    assert_eq!((rd(&c, R0), rd(&c, R1)), (1, 2));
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

/// Thumb: adds r0,#1 ; subs r0,#1 ; b . — exact icount, register state kept.
#[test]
fn thumb_smoke() {
    // adds r0,#1 = 0x3001 ; subs r0,#1 = 0x3801 ; b . = 0xE7FE
    let code: Vec<u8> = [0x3001u16, 0x3801, 0xE7FE].iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut c = cpu(&code);
    wr(&mut c, R0, 5);
    c.run(RAM as u64 | 1, 0, 0, 3).unwrap();
    assert_eq!(c.icount, 3);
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

// ----- stores, code and the TLB -----------------------------------------------

/// A store beside code leaves the decoded blocks alone; one into it is executed from
/// the next pass on.
#[test]
fn only_stores_into_code_drop_it() {
    // loop: mov r0,#1 ; str r2,[r1] ; subs r3,r3,#1 ; bne loop ; b .
    let code = words(&[0xE3A0_0001, 0xE581_2000, 0xE253_3001, 0x1AFF_FFFB, 0xEAFF_FFFE]);
    let run = |target: u32, value: u32| {
        let mut c = cpu(&code);
        wr(&mut c, R1, target);
        wr(&mut c, R2, value);
        wr(&mut c, R3, 3);
        c.run(RAM as u64, 0, 0, 12).unwrap();
        (rd(&c, R0), c.stat_smc)
    };
    assert_eq!(run(RAM + 0x20, 7), (1, 0), "a variable on the same page");
    // mov r0,#9 over the first instruction
    let (r0, dropped) = run(RAM, 0xE3A0_0009);
    assert_eq!(r0, 9);
    assert!(dropped > 0);
}

/// With alignment checking on, a misaligned store still faults after an aligned one to
/// the same page has filled the TLB.
#[test]
fn misaligned_store_faults_on_a_tlb_hit() {
    // str r0,[r1] ; str r0,[r1,#2]
    let mut c = cpu(&words(&[0xE581_0000, 0xE581_0002]));
    c.cp15_write_reg(0, 1, 0, 0, 2).unwrap(); // SCTLR.A
    wr(&mut c, R1, DATA);
    assert!(matches!(c.run(RAM as u64, 0, 0, 2), Err(uc_error::EXCEPTION)));
    assert_eq!(c.cp15(6, 0, 0), Some(DATA + 2), "FAR");
}

/// Skipping an idle loop gives the state that running it gives, also when the loop
/// stores, ends at a poll, and the instruction limit falls inside it.
#[test]
fn idle_skip_changes_nothing() {
    // loop: str r2,[r1,#4] ; ldr r0,[r1] ; cmp r0,#0 ; beq loop
    // then: add r3,r3,#1 ; b then     (never idle: r3 changes)
    let code = words(&[0xE581_2004, 0xE591_0000, 0xE350_0000, 0x0AFF_FFFB, 0xE283_3001, 0xEAFF_FFFD]);
    for limit in [4_000, 4_001, 4_003, 9_998, 12_345] {
        let run = |skip: bool| {
            let mut c = cpu(&code);
            c.idle_skip = skip;
            wr(&mut c, R1, DATA);
            c.add_block_hook(1, 0, |c, _, _| {
                c.poll_at = c.icount + 1_000;
                if c.icount >= 5_000 {
                    c.bus_mut().write32(DATA, 1).unwrap(); // a device
                }
            })
            .unwrap();
            c.run(RAM as u64, 0, 0, limit).unwrap();
            ((c.regs, c.pc, c.cpsr, c.icount), c.skipped)
        };
        let ((ran, none), (skipped, some)) = (run(false), run(true));
        assert_eq!(ran, skipped, "limit {limit}");
        assert!(none == 0 && some > limit as u64 / 4, "limit {limit}: skipped {some}");
    }
}

/// A small random generator, the same on every run.
fn random(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

/// Page tables that change all the time, each change followed by the invalidation that
/// the architecture asks for and no more: every access gives what a new table walk says.
#[test]
fn tlb_follows_partial_invalidations() {
    const L1: u32 = RAM; // 16 KB
    const L2: u32 = RAM + 0x4000; // one 1 KB table for each megabyte used
    const PAGES_AT: u32 = RAM + 0x10_0000;
    let mut bus = RamBus::new();
    bus.map(RAM as u64, 0x40_0000).unwrap();
    for pa in (PAGES_AT..RAM + 0x40_0000).step_by(4) {
        bus.write32(pa, pa).unwrap();
    }
    let mut c = Cpu::new(Box::new(bus));
    let cp15 = |c: &mut Cpu, crn, crm, op2, v| c.cp15_write_reg(0, crn, crm, op2, v).map(|_| ()).unwrap();
    cp15(&mut c, 2, 0, 0, L1);
    cp15(&mut c, 3, 0, 0, 0x5555_5555);
    cp15(&mut c, 1, 0, 0, 1);
    // two of the megabytes share their TLB slots
    let megabytes = [0x401u32, 0x411, 0x402, 0x403];
    let seed = &mut 0x1234_5678;
    let (mut hits, mut faults) = (0, 0);
    for step in 0..200_000 {
        let n = random(seed) as usize % megabytes.len();
        let mb = megabytes[n];
        let table = L2 + 0x400 * n as u32;
        let va = mb << 20 | (random(seed) & 0x1F) << 12 | random(seed) & 0xFFC;
        let descriptor = L1 + 4 * mb;
        let domain = (random(seed) % 3) << 5;
        match random(seed) % 40 {
            0 => {
                // the whole megabyte: a section or a table. Any address in it will do if
                // it was a section, a table needs all its pages invalidated.
                let was_section = r32(&mut c, descriptor) & 3 == 2;
                let section = (PAGES_AT + ((random(seed) % 3) << 20)) | 1 << 10 | domain | 0x12;
                let new = if random(seed) & 1 == 0 { section } else { table | domain | 0x11 };
                w32(&mut c, descriptor, new);
                let pages = if was_section { 1 } else { 256 };
                (0..pages).for_each(|p| cp15(&mut c, 8, 7, 1, (va & !0xF_FFFF) | (((va >> 12 & 0xFF) + p) & 0xFF) << 12));
            }
            1..=3 => {
                // one small page or 16 entries of a large one
                let page = va >> 12 & 0xFF;
                let pa = PAGES_AT + ((random(seed) & 0x1F) << 16);
                let large = random(seed) & 3 == 0;
                let was_large = r32(&mut c, table + 4 * page) & 3 == 1;
                let (from, count) = if large || was_large { (page & !15, 16) } else { (page, 1) };
                for p in from..from + count {
                    let v = if large { pa | 0x551 } else { (pa + ((p << 12) & 0xF000)) | 0x552 };
                    w32(&mut c, table + 4 * p, v);
                }
                (from..from + count).for_each(|p| cp15(&mut c, 8, 6, 1, mb << 20 | p << 12));
            }
            4 => cp15(&mut c, 3, 0, 0, [0x5555_5555, 0x5555_5554, 0x5555_5551, 0x5555_5545, 0x5555_5557][random(seed) as usize % 5]),
            _ => {
                let expected = c.walk(va).ok().map(|w| w.0);
                let got = c.load(va, 4, crate::P_PR).ok();
                assert_eq!(got, expected, "step {step}, address {va:#x}");
                *if got.is_some() { &mut hits } else { &mut faults } += 1;
            }
        }
    }
    assert!(hits > 50_000 && faults > 10_000, "{hits} {faults}");
}

/// Linked blocks notice, within one run, that another page was mapped at their address
/// or that its domain was closed.
#[test]
fn remapped_code_runs_the_new_code() {
    let mut bus = RamBus::new();
    bus.map(RAM as u64, 0x40_0000).unwrap();
    for (at, n) in [(0x10_0000, 1), (0x20_0000, 2)] {
        // loop: add r0,r0,#n ; b loop
        bus.write_block(RAM + at, &words(&[0xE280_0000 | n, 0xEAFF_FFFD])).unwrap();
    }
    let mut c = Cpu::new(Box::new(bus));
    let descriptor = RAM + 4 * 0x401;
    w32(&mut c, descriptor, (RAM + 0x10_0000) | (1 << 10) | 0x12);
    for (crn, v) in [(2, RAM), (3, 1), (1, 1)] {
        c.cp15_write_reg(0, crn, 0, 0, v).unwrap();
    }
    c.add_block_hook(1, 0, move |c, _, _| {
        if c.icount == 20 {
            w32(c, descriptor, (RAM + 0x20_0000) | (1 << 10) | 0x12);
            c.cp15_write_reg(0, 8, 5, 1, 0x4010_0000).unwrap();
        } else if c.icount == 40 {
            c.cp15_write_reg(0, 3, 0, 0, 0).unwrap();
        }
    })
    .unwrap();
    assert!(c.run(0x4010_0000, 0, 0, 60).is_err(), "the domain is closed");
    assert_eq!((rd(&c, R0), c.icount), (10 + 10 * 2, 40));
}

/// A code hook registered over a *range* (per-instruction tracing) must not stop the
/// covered instruction from running when it sits mid-block. `code_hooks` decides "the
/// hook moved pc" by comparing `self.pc` with the dispatched address, so the ops loop
/// must set `self.pc` before the dispatch, not after: with the stale previous pc the
/// comparison was always true and the run restarted the block forever, retiring only
/// its first instruction (seen on the rm146 bring-up as a "hook changes the boot").
#[test]
fn range_code_hook_mid_block_runs_the_instruction() {
    // mov r0,#1 ; mov r1,#2 ; b .
    let code = words(&[0xE3A0_0001, 0xE3A0_1002, 0xEAFF_FFFE]);
    let hits = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let h = hits.clone();
    let mut c = cpu(&code);
    c.add_code_hook((RAM + 4).into(), (RAM + 8).into(), move |_, _, _| {
        h.set(h.get() + 1);
    })
    .unwrap();
    c.run(RAM as u64, 0, 0, 20).unwrap();
    assert_eq!(rd(&c, R1), 2, "the hooked instruction must run");
    assert_eq!(rd(&c, R0), 1);
    assert!(hits.get() > 0, "the hook must fire");
}
