//! Physical address lines are board wiring. Guest addresses, including PC and writeback,
//! remain 32-bit; interpreter and native code must agree on the decoded memory.

use nemu_cpu_arm926::{uc_error, Arm7tdmiBe, Bus, Cpu, RamBus, Reg, RegisterARM as R};
use nemu_jit::Translator;

const CODE: u32 = 0x1000;
const DATA: u32 = 0x2000;
const FUNCTION: u32 = 0x3000;
const TAG: u32 = 0x0300_0000;

struct NarrowBus {
    ram: RamBus,
    direct: bool,
}

impl NarrowBus {
    fn new(code: &[u32], direct: bool) -> Self {
        let mut ram = RamBus::new();
        ram.map(0, 0x4000).unwrap();
        ram.map(0xFFF000, 0x1000).unwrap();
        for (i, &word) in code.iter().enumerate() {
            ram.write32(CODE + 4 * i as u32, word).unwrap();
        }
        Self { ram, direct }
    }
}

impl Bus for NarrowBus {
    fn address_mask(&self) -> u32 { 0x00FF_FFFF }
    fn read8(&mut self, a: u32) -> Result<u8, uc_error> { self.ram.read8(a) }
    fn read16(&mut self, a: u32) -> Result<u16, uc_error> { self.ram.read16(a) }
    fn read32(&mut self, a: u32) -> Result<u32, uc_error> { self.ram.read32(a) }
    fn write8(&mut self, a: u32, v: u8) -> Result<(), uc_error> { self.ram.write8(a, v) }
    fn write16(&mut self, a: u32, v: u16) -> Result<(), uc_error> { self.ram.write16(a, v) }
    fn write32(&mut self, a: u32, v: u32) -> Result<(), uc_error> { self.ram.write32(a, v) }
    fn mapped(&self, a: u32) -> bool { self.ram.mapped(a) }
    fn host_page(&mut self, a: u32, write: bool) -> *mut u8 {
        // Code is always readable directly, so the JIT still runs when data needs the bus.
        if self.direct || a == CODE || a == FUNCTION {
            self.ram.host_page(a, write)
        } else {
            std::ptr::null_mut()
        }
    }
}

fn cpu(code: &[u32], direct: bool, native: bool) -> Option<Cpu<'static>> {
    let mut cpu = Cpu::new(Box::new(NarrowBus::new(code, direct)));
    if native {
        let Some(mut jit) = Translator::new() else {
            eprintln!("no native translator on this host");
            return None;
        };
        jit.haste = 1 << 40;
        jit.aside = false;
        cpu.jit = Some(Box::new(jit));
    }
    Some(cpu)
}

fn read(cpu: &Cpu, r: Reg) -> u32 { cpu.reg_read(r).unwrap() as u32 }
fn set(cpu: &mut Cpu, r: Reg, value: u32) { cpu.reg_write(r, value.into()).unwrap(); }

fn ran_native(cpu: &Cpu, native: bool) {
    if native {
        assert!(cpu.code.interpreted < cpu.icount, "the native path must actually execute");
    }
}

#[test]
fn aliases_share_data_without_truncating_registers_or_pc() {
    // ldr r1,[r0]; add r1,r1,#1; str r1,[r0]; ldr r3,[r2]; add r4,r4,#1; b loop
    let code = [0xE5901000, 0xE2811001, 0xE5801000, 0xE5923000, 0xE2844001, 0xEAFFFFF9];
    for native in [false, true] {
        for direct in [false, true] {
            let Some(mut cpu) = cpu(&code, direct, native) else { continue };
            cpu.bus_mut().write32(DATA, 41).unwrap();
            set(&mut cpu, R::R0, 0xAB00_0000 | DATA);
            set(&mut cpu, R::R2, 0xCD00_0000 | DATA);
            cpu.run((TAG | CODE).into(), 0, 0, 6000).unwrap();
            assert_eq!(read(&cpu, R::R1), 1041);
            assert_eq!(read(&cpu, R::R3), 1041);
            assert_eq!(cpu.bus_mut().read32(DATA).unwrap(), 1041);
            assert_eq!(read(&cpu, R::R0), 0xAB00_0000 | DATA);
            assert_eq!(read(&cpu, R::R2), 0xCD00_0000 | DATA);
            assert_eq!(read(&cpu, R::PC) & 0xFF00_0000, TAG);
            ran_native(&cpu, native);
        }
    }
}

#[test]
fn rewriting_through_an_alias_invalidates_warmed_code() {
    // bl function; add r5,r5,#1; b loop
    let code = [0xEB0007FE, 0xE2855001, 0xEAFFFFFC];
    for native in [false, true] {
        for direct in [false, true] {
            let Some(mut cpu) = cpu(&code, direct, native) else { continue };
            let writer = CODE + 0x100;
            cpu.bus_mut().write32(writer, 0xE5801000).unwrap(); // str r1,[r0]
            cpu.bus_mut().write32(writer + 4, 0xE12FFF17).unwrap(); // bx r7
            cpu.bus_mut().write32(FUNCTION, 0xE3A06001).unwrap(); // mov r6,#1
            cpu.bus_mut().write32(FUNCTION + 4, 0xE12FFF1E).unwrap(); // bx lr
            set(&mut cpu, R::R0, 0xAB00_0000 | FUNCTION);
            set(&mut cpu, R::R1, 0xE3A06001);
            set(&mut cpu, R::R7, TAG | CODE);
            // Prime the writable alias before code is decoded from the same physical page.
            cpu.run((0x0500_0000 | writer).into(), 0, 0, 1).unwrap();
            cpu.run((TAG | CODE).into(), 0, 0, 6000).unwrap();
            assert_eq!(read(&cpu, R::R6), 1);
            assert_eq!(read(&cpu, R::LR), TAG | (CODE + 4));
            ran_native(&cpu, native);
            set(&mut cpu, R::R1, 0xE3A06002); // mov r6,#2, written by guest code
            cpu.run((0x0500_0000 | writer).into(), 0, 0, 2).unwrap();
            cpu.run((TAG | CODE).into(), 0, 0, 6000).unwrap();
            assert_eq!(read(&cpu, R::R6), 2, "stale code: native={native}, direct={direct}");
            assert_eq!(read(&cpu, R::R0), 0xAB00_0000 | FUNCTION);
            assert_eq!(read(&cpu, R::LR), TAG | (CODE + 4));
        }
    }
}

#[test]
fn split_accesses_wrap_at_the_physical_boundary_not_the_guest_address() {
    // An unaligned halfword store splits at the last physical page. Read both bytes back:
    // strh r1,[r0]; ldrb r3,[r0]; ldrb r4,[r2]; add r1,r1,#1; add r5,r5,#1; b loop
    let code = [0xE1C010B0, 0xE5D03000, 0xE5D24000, 0xE2811001, 0xE2855001, 0xEAFFFFF9];
    for native in [false, true] {
        for direct in [false, true] {
            let Some(mut cpu) = cpu(&code, direct, native) else { continue };
            set(&mut cpu, R::R0, 0x12FF_FFFF);
            set(&mut cpu, R::R1, 0x4000);
            set(&mut cpu, R::R2, 0x1300_0000);
            cpu.run((TAG | CODE).into(), 0, 0, 6000).unwrap();
            assert_eq!(read(&cpu, R::R1), 0x43E8);
            assert_eq!(read(&cpu, R::R3), 0xE7);
            assert_eq!(read(&cpu, R::R4), 0x43);
            assert_eq!(cpu.bus_mut().read8(0xFFFFFF).unwrap(), 0xE7);
            assert_eq!(cpu.bus_mut().read8(0).unwrap(), 0x43);
            assert_eq!(read(&cpu, R::R0), 0x12FF_FFFF);
            assert_eq!(read(&cpu, R::R2), 0x1300_0000);
            ran_native(&cpu, native);
        }
    }
}

#[test]
fn arm7_big_endian_byte_lanes_keep_the_guest_tag() {
    // strb r1,[r0]; ldrb r3,[r2]; ldr r5,[r4]
    let bus = NarrowBus::new(&[0xE5C01000, 0xE5D23000, 0xE5945000], true);
    let mut cpu = Cpu::<Arm7tdmiBe>::with_variant(Box::new(bus));
    cpu.bus_mut().write32(DATA, 0xAABBCCDD).unwrap();
    for (r, v) in [(R::R0, 0xAB00_0000 | DATA | 1), (R::R1, 0x7A),
        (R::R2, 0xCD00_0000 | DATA | 1), (R::R4, DATA)] {
        cpu.reg_write(r, v.into()).unwrap();
    }
    for i in 0..3 {
        let pc = TAG | (CODE + 4 * i);
        assert_eq!(cpu.step(pc.into()).unwrap(), pc + 4);
    }
    assert_eq!(cpu.reg_read(R::R3).unwrap(), 0x7A);
    assert_eq!(cpu.reg_read(R::R5).unwrap(), 0xAA7ACCDD);
    assert_eq!(cpu.reg_read(R::R0).unwrap(), u64::from(0xAB00_0000 | DATA | 1));
    assert_eq!(cpu.reg_read(R::PC).unwrap() as u32 & 0xFF00_0000, TAG);
    let saved = cpu.snapshot();
    cpu.reg_write(R::R0, 0).unwrap();
    cpu.restore(&saved);
    for i in 0..3 {
        let pc = TAG | (CODE + 4 * i);
        assert_eq!(cpu.step(pc.into()).unwrap(), pc + 4);
    }
    assert_eq!(cpu.reg_read(R::R5).unwrap(), 0xAA7ACCDD);
}
