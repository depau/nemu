use nemu_cpu_arm926::{uc_error, RegisterARM};
use nemu_family_rap::*;
use nemu_firmware::{load_fpsx, FpsxImage, FpsxRecord};

fn record(flash_addr: u32, words: &[u32]) -> FpsxRecord {
    let data = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    FpsxRecord { asic: 0, device: 0, index: 0, flash_addr, data }
}

fn machine(records: Vec<FpsxRecord>, ram: &[(u32, u32)]) -> RapMachine {
    let img = FpsxImage { records, ..Default::default() };
    RapMachine::new(nor_from_fpsx(&img).unwrap(), ram)
}

const ENTRY_FLASH: u32 = ENTRY - MCUSW_BASE + MCUSW_FLASH;

#[test]
fn nor_words_visible_in_both_windows() {
    let mut m = machine(vec![record(0x0014_0400, &[0x1122_3344, 0x5566_7788])], &[]);
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.read32(0xC014_0404), Ok(0x5566_7788));
    assert_eq!(bus.read32(0xF010_0404), Ok(0x5566_7788));
    assert_eq!(bus.read16(0xF010_0402), Ok(0x1122));
    assert_eq!(bus.read32(0xC3FF_FFFC), Ok(0xFFFF_FFFF), "erased, last word");
    assert_eq!(bus.read32(0xC400_0000), Err(uc_error::READ_UNMAPPED));
    assert_eq!(bus.write16(0xC014_0400, 0), Err(uc_error::WRITE_UNMAPPED));
}

#[test]
fn record_outside_chip_is_rejected() {
    let img = FpsxImage { records: vec![record(0x03FF_FFFC, &[0, 0])], ..Default::default() };
    assert!(nor_from_fpsx(&img).is_err());
}

#[test]
fn retail_records_round_trip() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.mcusw"
    );
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("skipping: retail mcusw not present");
        return;
    };
    let img = load_fpsx(&bytes).unwrap();
    let mut m = RapMachine::new(nor_from_fpsx(&img).unwrap(), &[]);
    let bus = m.cpu.bus_mut();
    for r in &img.records {
        let word = u32::from_le_bytes(r.data[..4].try_into().unwrap());
        assert_eq!(bus.read32(NOR_BASE + r.flash_addr), Ok(word), "flash {:#x}", r.flash_addr);
    }
    // the code's own literal pool states its link address
    assert_eq!(bus.read32(ENTRY + 0x74), Ok(ENTRY));
}

#[test]
fn mmio_is_logged_and_reads_zero() {
    let mut m = machine(vec![], &[]);
    let bus = m.cpu.bus_mut();
    bus.write32(0x2002_2204, 0x0550_0000).unwrap();
    assert_eq!(bus.read32(0x2002_2204), Ok(0));
    // The INTC pending register now reads the pending IRQ number
    // (0xFFFFFFFF = none) [M] — as a byte load that is 0xFF.
    assert_eq!(bus.read8(0x4000_0008), Ok(0xFF));
    assert_eq!(bus.read8(0x4000_0008), Ok(0xFF));
    let log = m.mmio.lock().unwrap();
    assert_eq!(log[&(0x2002_2204, true)], (1, 0x0550_0000));
    assert_eq!(log[&(0x2002_2204, false)], (1, 0));
    // the pending read is logged with the value it returned (0xFFFFFFFF)
    assert_eq!(log[&(0x4000_0008, false)], (2, 0xFFFF_FFFF));
    assert_eq!(log.len(), 3);
}

#[test]
fn semaphores_can_be_taken_again_after_release() {
    let mut m = machine(vec![], &[]);
    let bus = m.cpu.bus_mut();
    for reg in (0x2004_0204..=0x2004_0218).step_by(4) {
        bus.write32(reg, 1).unwrap(); // init, 0xF03D2C18
        for _ in 0..2 {
            // take: loop while the read is < 1 (signed), 0xF03D35CC
            assert!(bus.read32(reg).unwrap() as i32 >= 1, "{reg:#x}");
            bus.write32(reg, u32::MAX).unwrap(); // release, 0xF03D35DE
        }
    }
    // not semaphores: still unmodelled
    assert_eq!(bus.read32(0x2004_0200), Ok(0));
    assert_eq!(bus.read32(0x2004_021C), Ok(0));
    // the timers on both sides keep their addresses
    bus.write32(0x2004_0128, 0x29).unwrap();
    assert_eq!(bus.read32(0x2004_0128), Ok(0x29));
}

#[test]
fn unmapped_ram_faults_with_its_address_until_mapped() {
    // mov r1, #0x08000000; str r1, [r1, #16]; b .
    let code = || vec![record(ENTRY_FLASH, &[0xE3A0_1302, 0xE581_1010, 0xEAFF_FFFE])];
    let mut m = machine(code(), &[]);
    assert_eq!(m.run(100), Err(uc_error::WRITE_UNMAPPED));
    assert_eq!(m.pc(), ENTRY + 4);
    let fault = Access { addr: 0x0800_0010, size: 4, stored: Some(0x0800_0000) };
    assert_eq!(m.bus().last_fault, Some(fault));
    assert_eq!(m.bus().classify(fault.addr), Region::Unmapped);

    let mut m = machine(code(), &[(0x0800_0000, 0x4000)]);
    assert_eq!(m.run(100), Ok(()));
    assert_eq!(m.cpu.icount, 100);
    assert_eq!(m.trail(), [ENTRY, ENTRY + 8]);
}

#[test]
fn only_cp14_undefs_are_skipped() {
    // mcr p14,0,r0,c0,c0,0; then erased flash
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEE00_0E10])], &[]);
    assert_eq!(m.run(100), Err(uc_error::INSN_INVALID));
    assert_eq!(m.pc(), ENTRY + 4);
}

#[test]
fn counter_advances_within_a_run_and_ignores_the_latch() {
    // The firmware's wait for the next tick, 0xF03D2598:
    // l: str r0, [r3, #0x14]; ldr r1, [r3, #0x10]; cmp r1, r2; beq l; b .
    let code = [0xE583_0014, 0xE593_1010, 0xE151_0002, 0x0AFF_FFFB, 0xEAFF_FFFE];
    let mut m = machine(vec![record(ENTRY_FLASH, &code)], &[]);
    m.reg_write(66, 0x1234).unwrap();
    m.reg_write(69, 0x2004_0480).unwrap();
    m.run(COUNTER_TICK_INSNS as usize - 10).unwrap();
    assert_eq!(m.cpu.reg_read(RegisterARM::R1), Ok(0));
    m.run(20).unwrap();
    assert_eq!(m.cpu.reg_read(RegisterARM::R1), Ok(1));
    m.run(3 * COUNTER_TICK_INSNS as usize).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(0x2004_0490), Ok(4));
}

#[test]
fn timer_44_counts_down_once_and_holds_its_line_until_reloaded() {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[]);
    let line = |m: &mut RapMachine| m.cpu.bus_mut().read32(0x4000_0008).unwrap() == 44;
    let ticks = |n| n * TIMER44_TICK_INSNS as usize;
    m.cpu.bus_mut().write32(0x4000_000C, 44).unwrap();
    m.run(ticks(3)).unwrap();
    assert!(!line(&mut m), "not armed");

    m.cpu.bus_mut().write32(0x2004_0128, 5).unwrap();
    m.run(ticks(2) + 100).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(0x2004_0128), Ok(3), "ticks left");
    assert!(!line(&mut m));
    m.run(ticks(4)).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(0x2004_0128), Ok(0));
    assert!(line(&mut m));

    m.cpu.bus_mut().write32(0x2004_0128, 0).unwrap();
    assert!(!line(&mut m));
    m.run(ticks(10)).unwrap();
    assert!(!line(&mut m), "0 disarms, and it does not fire twice");
}

/// Runs a loop that adds 1 to r0, r1 and r4 in turn, with timer 44 armed and
/// an IRQ handler that disarms it and returns like the firmware's.
fn interrupted_loop(thumb: bool) -> RapMachine {
    let code: &[u32] = if thumb {
        &[0x3101_3001, 0xE7FB_3401] // adds r0, r1, r4; b
    } else {
        &[0xE280_0001, 0xE281_1001, 0xE284_4001, 0xEAFF_FFFB]
    };
    let mut m = machine(vec![record(ENTRY_FLASH, code)], &[(0xFFFF_0000, 0x1000)]);
    // str r3, [r2]; subs pc, lr, #4
    m.write_ram(0xFFFF_0018, &[0xE582_3000u32, 0xE25E_F004].map(u32::to_le_bytes).concat());
    m.reg_write(68, 0x2004_0128).unwrap();
    let bus = m.cpu.bus_mut();
    bus.write32(0x4000_000C, 44).unwrap();
    bus.write32(0x2004_0128, 1).unwrap();
    m.reg_write(3, 0x13).unwrap(); // supervisor mode, IRQs on
    m.cpu.set_pc(u64::from(ENTRY | thumb as u32)).unwrap();
    m
}

fn assert_resumed_after_one_irq(m: &RapMachine, thumb: bool) {
    assert_eq!(m.irq_count, 1);
    assert_eq!(m.thumb(), thumb);
    assert_eq!(m.cpu.reg_read(RegisterARM::CPSR).unwrap() & 0x9F, 0x13);
    // every loop instruction ran exactly once: none skipped, none repeated
    let done = m.cpu.icount - 2; // the handler's two
    let regs = [66, 67, 70].map(|r| m.cpu.reg_read(nemu_cpu_arm926::Reg(r)).unwrap());
    assert_eq!(regs, [done.div_ceil(4), (done + 2) / 4, (done + 1) / 4]);
}

#[test]
fn irq_enters_the_vector_and_resumes() {
    for thumb in [false, true] {
        let mut m = interrupted_loop(thumb);
        m.run(3 * TIMER44_TICK_INSNS as usize).unwrap();
        assert_resumed_after_one_irq(&m, thumb);
    }
}

#[test]
fn irq_waits_for_the_global_mask_and_the_cpu_mask() {
    let mut m = interrupted_loop(true);
    m.cpu.bus_mut().write32(0x4000_0088, 1).unwrap();
    m.run(2 * TIMER44_TICK_INSNS as usize).unwrap();
    assert_eq!(m.irq_count, 0, "masked in the controller");

    m.reg_write(3, 0xB3).unwrap();
    m.cpu.bus_mut().write32(0x4000_008C, 1).unwrap();
    m.run(100).unwrap();
    assert_eq!(m.irq_count, 0, "masked in the CPU");

    m.reg_write(3, 0x33).unwrap();
    m.run(100).unwrap();
    assert_resumed_after_one_irq(&m, true);
}
