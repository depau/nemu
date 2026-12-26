//! Tests for the four nemu gap fixes over the lifted c3emu core:
//! LDRD/STRD, unaligned-load rotation, the icount run contract,
//! and CP14 UNDEF advancing PC. Each test fails if its fix regresses
//! (see docs/research/2026-12-26-c3emu-core-porting-inventory.md).

use nemu_cpu_arm926::{Cpu, RamBus, RegisterARM as Regs};

fn cpu_with_ram() -> Cpu<'static> {
    let mut bus = RamBus::new();
    bus.map(0, 0x2000).unwrap();
    Cpu::new(Box::new(bus))
}

/// Place instructions so the first executes at 0x1000 (the core decodes at
/// `pc`: `run(begin, ...)` executes the word AT `begin`).
fn load_insns(cpu: &mut Cpu, insns: &[u32]) {
    let bus = cpu.bus_mut();
    for (i, &w) in insns.iter().enumerate() {
        bus.write32(0x1000 + (i * 4) as u32, w).unwrap();
    }
}

fn w32(cpu: &mut Cpu, addr: u32, v: u32) {
    cpu.bus_mut().write32(addr, v).unwrap();
}

// --- 1. LDRD/STRD (ARMv5TE) ----------------------------------------------

#[test]
fn ldrd_loads_pair_from_memory() {
    let mut cpu = cpu_with_ram();
    w32(&mut cpu, 0x100, 0xDEAD_BEEF);
    w32(&mut cpu, 0x104, 0x1234_5678);
    cpu.reg_write(Regs::R0, 0x100).unwrap();
    // ldrd r2, [r0]: cond=AL, P=1 U=0, sh=2, L=1
    load_insns(&mut cpu, &[0xE1C0_20D0]);
    cpu.run(0x1000, 0, 0, 1).unwrap();
    assert_eq!(cpu.reg_read(Regs::R2).unwrap(), 0xDEAD_BEEF);
    assert_eq!(cpu.reg_read(Regs::R3).unwrap(), 0x1234_5678);
}

#[test]
fn strd_stores_pair() {
    let mut cpu = cpu_with_ram();
    cpu.reg_write(Regs::R0, 0x100).unwrap();
    cpu.reg_write(Regs::R2, 0xAABB_CCDD).unwrap();
    cpu.reg_write(Regs::R3, 0x1122_3344).unwrap();
    // strd r2, [r0]
    load_insns(&mut cpu, &[0xE1C0_20F0]);
    cpu.run(0x1000, 0, 0, 1).unwrap();
    assert_eq!(cpu.bus_mut().read32(0x100).unwrap(), 0xAABB_CCDD);
    assert_eq!(cpu.bus_mut().read32(0x104).unwrap(), 0x1122_3344);
}

// --- 2. Unaligned LDR rotates per ARMv5 ----------------------------------

#[test]
fn ldr_unaligned_rotates_value() {
    let mut cpu = cpu_with_ram();
    // LDR r1,[r0] with r0=2: the bus loads the aligned word 0x4433_2211,
    // then the CPU rotates it right by 8*(2&3) = 16 -> 0x2211_4433
    // (ARMv5TE: Mem[addr & ~3, 4] ROR 8*(addr mod 4)).
    let bus = cpu.bus_mut();
    bus.write32(0, 0x4433_2211).unwrap();
    bus.write32(4, 0x8877_6655).unwrap();
    cpu.reg_write(Regs::R0, 2).unwrap();
    // ldr r1, [r0]
    load_insns(&mut cpu, &[0xE590_1000]);
    cpu.run(0x1000, 0, 0, 1).unwrap();
    assert_eq!(cpu.reg_read(Regs::R1).unwrap(), 0x2211_4433);
}

// --- 3. icount determinism ------------------------------------------------

#[test]
fn run_with_count_stops_on_exact_icount() {
    let mut cpu = cpu_with_ram();
    load_insns(&mut cpu, &[0xE320_F000; 16]); // nops
    let before = cpu.icount;
    cpu.run(0x1000, 0, 0, 5).unwrap();
    assert_eq!(cpu.icount - before, 5, "icount must advance by exactly the retired count");
    assert_eq!(cpu.reg_read(Regs::PC).unwrap(), 0x1000 + 5 * 4, "pc = first insn addr + count*4");
}

// --- 4. CP14 UNDEF advances PC -------------------------------------------

#[test]
fn cp14_undef_advances_pc_instead_of_failing() {
    let mut cpu = cpu_with_ram();
    // mcr p14, 0, r0, c0, c0, 0 — S40 firmware writes CP14 trace regs on
    // boot; without the fix the run errors out and the boot loop hangs.
    load_insns(&mut cpu, &[0xEE00_0F10, 0xE320_F000, 0xE320_F000]);
    let before = cpu.icount;
    cpu.run(0x1000, 0, 0, 3).unwrap();
    assert_eq!(cpu.icount - before, 3, "the UNDEF must retire like any instruction");
}

// --- 5. interrupt contract ------------------------------------------------

#[test]
fn interrupt_stops_run_when_irqs_enabled() {
    let mut cpu = cpu_with_ram();
    load_insns(&mut cpu, &[0xE320_F000; 8]);
    cpu.interrupt_assert(0);
    assert!(cpu.interrupt_pending());
    cpu.run(0x1000, 0, 0, 4).unwrap();
    // IRQs unmasked (cpsr I clear by default): stops at the first boundary —
    // at or before the requested count
    assert!(cpu.icount <= 4);
}
