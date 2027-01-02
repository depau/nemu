use std::sync::{Arc, Mutex};
use std::time::Duration;

use nemu_core::usb::{Answer, UsbDevice, UsbHost};
use nemu_core::{block::BLOCK, fat::format_fat32, BlockDevice, Output};
use nemu_cpu_arm926::{uc_error, Reg, RegisterARM};
use nemu_family_rap::{clock::ClockAdvance, identity::Identity, *};
use nemu_firmware::{load_fpsx, FpsxImage, FpsxRecord};

fn record(flash_addr: u32, words: &[u32]) -> FpsxRecord {
    let data = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    FpsxRecord { asic: 0, device: 0, index: 0, flash_addr, data }
}

/// The tables of mcusw 09.98: name, offset from the table, size.
fn table(at: u32, parts: &[(&[u8; 8], u32, u32)]) -> Vec<FpsxRecord> {
    let name = |half: &[u8]| u32::from_le_bytes(half.try_into().unwrap());
    let entry = |&(n, start, size): &(&[u8; 8], u32, u32)| [start, size, 0, 0, 0, name(&n[..4]), name(&n[4..]), 0];
    parts.iter().enumerate().map(|(i, part)| record(at + 32 * i as u32, &entry(part))).collect()
}

/// The tables that a machine needs, then `records`.
fn image(records: Vec<FpsxRecord>) -> FpsxImage {
    let mut all = table(0x4_0000, &[
        (b"PASUBTOC", 0x92C0, 0xEA30),
        (b"PAPUBKEY", 0x1_82C0, 0x1000),
        (b"DSP0\0\0\0\0", 0x134_0000, 0x18_B444),
        (b"MCUSW\0\0\0", 0x10_0000, 0x115_1AC4),
        (b"NOR_DATA", 0x1_92C0, 0x484),
        (b"PPM\0\0\0\0\0", 0x14E_0000, 0x8A_0000),
    ]);
    // where the flash points to its own TOC (0x480 + this word = 0x4_0000)
    all.push(record(0x480, &[0x4_0000 - 0x480]));
    // the names that are longer
    all.push(record(0x4_0000 + 32 + 0x1C, &[u32::from(b'S')]));
    all.push(record(0x4_0000 + 4 * 32 + 0x1C, &[u32::from_le_bytes(*b"_CF\0")]));
    all.extend(table(0x4_92C0, &[(b"PA_ESN\0\0", 0x1A0, 0xBE0), (b"PA_CRYPT", 0x6F10, 0x7F0), (b"PA_SL3\0\0", 0x2240, 0x9F0)]));
    all.push(record(0x14_0148, &[0x3D0]));
    all.extend(records);
    FpsxImage { records: all, ..Default::default() }
}

/// An RM-561 whose flash holds only these records, with this RAM.
fn machine(records: Vec<FpsxRecord>, ram: &[(u32, u32)]) -> RapMachine {
    let board = Board::rm561();
    RapMachine::bare(&board, nor_from_fpsx(&board, &[image(records)]).unwrap(), ram).unwrap()
}

const MCUSW_BASE: u32 = 0xF010_0000;
const MCUSW_FLASH: u32 = 0x14_0000;
const ENTRY: u32 = 0xF010_03D0;
const ENTRY_FLASH: u32 = ENTRY - MCUSW_BASE + MCUSW_FLASH;
const HZ: Hz = Hz(235_000_000);
const COUNTER_TICK_INSNS: u64 = 7172;
const CTS_IRQ: u32 = 207;
const TIMER44_TICK_INSNS: u64 = 4 * COUNTER_TICK_INSNS;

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
fn the_headset_has_a_key_while_it_is_in() {
    let mut m = machine(vec![], &[]);
    assert!(!m.set_key("headset", true));
    m.set_headset(true);
    assert!(m.set_key("headset", true));
    let down = |m: &mut RapMachine| {
        let bus = m.cpu.bus_mut();
        bus.write32(0x2003_0718, 1 << 6 | 1 << 5 | 0x16).unwrap();
        bus.read32(0x2003_0720).unwrap() & 1 << 6 != 0
    };
    assert!(down(&mut m));
    m.set_headset(true);
    assert!(down(&mut m), "that it is still in does not let go of the key");
    m.set_headset(false);
    assert!(!down(&mut m) && !m.set_key("headset", true));
}

#[test]
fn record_outside_chip_is_rejected() {
    let img = FpsxImage { records: vec![record(0x03FF_FFFC, &[0, 0])], ..Default::default() };
    assert!(nor_from_fpsx(&Board::rm561(), &[img]).is_err());
}

#[test]
fn retail_records_round_trip() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561");
    let files = ["mcusw", "ppm_mh", "image_mh_blac"].map(|ext| std::fs::read(format!("{dir}/rm561__09.98.{ext}")));
    let [Ok(mcusw), Ok(ppm), Ok(image)] = files else {
        eprintln!("skipping: retail firmware not present");
        return;
    };
    let files = [mcusw, ppm, image].map(|f| load_fpsx(&f).unwrap());
    let mut m = RapMachine::new(&Board::rm561(), nor_from_fpsx(&Board::rm561(), &files).unwrap()).unwrap();
    assert_eq!(m.pc(), ENTRY);
    let bus = m.cpu.bus_mut();
    // no file overwrites another one's records
    for r in files.iter().flat_map(|f| &f.records) {
        let word = u32::from_le_bytes(r.data[..4].try_into().unwrap());
        assert_eq!(bus.read32(NOR_BASE + r.flash_addr), Ok(word), "flash {:#x}", r.flash_addr);
    }
    // the code's own literal pool states its link address
    assert_eq!(bus.read32(ENTRY + 0x74), Ok(ENTRY));
    // what 0xF061FD84 wants to see at the start of the PPM
    assert_eq!(bus.read32(0x314E_0000), Ok(0x5050_4D00));
}

#[test]
fn mmio_is_logged_and_reads_zero() {
    let mut m = machine(vec![], &[]);
    let bus = m.cpu.bus_mut();
    bus.write32(0x2002_2104, 0x0550_0000).unwrap();
    assert_eq!(bus.read32(0x2002_2104), Ok(0));
    // The INTC pending register now reads the pending IRQ number
    // (0xFFFFFFFF = none) [M] — as a byte load that is 0xFF.
    assert_eq!(bus.read8(0x4000_0008), Ok(0xFF));
    assert_eq!(bus.read8(0x4000_0008), Ok(0xFF));
    let log = m.mmio.lock().unwrap();
    assert_eq!(log[&(0x2002_2104, true)], (1, 0x0550_0000));
    assert_eq!(log[&(0x2002_2104, false)], (1, 0));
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
    assert!(m.run(100).is_err(), "there is no handler");
    assert_eq!(m.fault(), Some(Fault { kind: FaultKind::Undefined, pc: ENTRY + 4 }));
}

#[test]
fn faults_go_to_the_firmware() {
    // the MMU goes on with two sections, for the code and the vectors
    let code = [
        0xE3A0_0306, // mov r0, #0x18000000
        0xE380_0901, // orr r0, #0x4000
        0xEE02_0F10, // mcr p15, 0, r0, c2, c0, 0
        0xE3E0_0000, // mvn r0, #0
        0xEE03_0F10, // mcr p15, 0, r0, c3, c0, 0
        0xEE11_0F10, // mrc p15, 0, r0, c1, c0, 0
        0xE380_0001, // orr r0, #1
        0xEE01_0F10, // mcr p15, 0, r0, c1, c0, 0
        0xE3A0_1306, // mov r1, #0x18000000
        0xE5B1_2004, // ldr r2, [r1, #4]!
        0xEAFF_FFFE, // b .
    ];
    let start = |handler: &[u32]| {
        let mut m = machine(vec![record(ENTRY_FLASH, &code)], &[(0x1800_0000, 0x8000), (0xFFFF_0000, 0x1000)]);
        for section in [0xF010_0000u32, 0xFFF0_0000] {
            m.write_ram(0x1800_4000 + (section >> 20) * 4, &(section | 0xC12).to_le_bytes());
        }
        m.write_ram(0xFFFF_0010, &handler.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        let before = m.cpu.reg_read(RegisterARM::CPSR).unwrap();
        (m.run(100), before, m)
    };
    let fault = Some(Fault { kind: FaultKind::Access(0x1800_0004), pc: ENTRY + 36 });

    // mov r5, lr; mrs r6, spsr; subs pc, lr, #4: on with the next instruction
    let (end, before, m) = start(&[0xE1A0_500E, 0xE14F_6000, 0xE25E_F004]);
    let reg = |i| m.cpu.reg_read(Reg(66 + i)).unwrap();
    assert_eq!((end, m.pc(), m.fault()), (Ok(()), ENTRY + 40, fault));
    assert_eq!((reg(1), reg(5), reg(6)), (0x1800_0000, u64::from(ENTRY) + 44, before));
    assert_eq!(m.cpu.reg_read(RegisterARM::CPSR), Ok(before));

    // ldr r2, [r1]: the handler has a fault itself
    let (end, _, m) = start(&[0xE591_2000]);
    assert_eq!((end, m.fault()), (Err(uc_error::EXCEPTION), fault));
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

/// A read sees the time of its own instruction, however long the code before it is.
#[test]
fn a_register_sees_the_time_of_the_access() {
    for before in [COUNTER_TICK_INSNS as usize - 1, COUNTER_TICK_INSNS as usize] {
        let mut code = vec![0xE1A0_0000; before]; // nop
        code.extend([0xE593_1010, 0xEAFF_FFFE]); // ldr r1,[r3,#0x10] ; b .
        let mut m = machine(vec![record(ENTRY_FLASH, &code)], &[]);
        m.reg_write(69, 0x2004_0480).unwrap();
        m.run(before + 2).unwrap();
        assert_eq!(m.cpu.reg_read(RegisterARM::R1), Ok((before as u64 == COUNTER_TICK_INSNS).into()));
    }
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

#[test]
fn timer_36_runs_past_zero_and_takes_relative_loads() {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[]);
    let line = |m: &mut RapMachine| m.cpu.bus_mut().read32(0x4000_0008).unwrap() == TIMER36_IRQ;
    let left = |m: &mut RapMachine| m.cpu.bus_mut().read32(0x2004_01A8).unwrap() as i32;
    let ms = |n: usize| n * 235_000; // 9600 ticks
    m.cpu.bus_mut().write32(0x4000_000C, TIMER36_IRQ).unwrap();
    m.run(ms(1)).unwrap();
    assert!(!line(&mut m), "never loaded");

    m.cpu.bus_mut().write32(0x2004_01A8, 5 * 9600).unwrap();
    m.run(ms(1)).unwrap();
    assert!((left(&mut m) - 4 * 9600).abs() <= 1);
    // a 2 ms timeout goes in front of the 4 ms one: add the difference
    m.cpu.bus_mut().write32(0x2004_01C8, (-2 * 9600_i32) as u32).unwrap();
    m.run(ms(1)).unwrap();
    assert!(!line(&mut m));
    m.run(ms(2)).unwrap();
    assert!(line(&mut m));
    assert!((left(&mut m) + 9600).abs() <= 1, "1 ms late");
    // the handler adds the rest; the delay does not shift the next timeout
    m.cpu.bus_mut().write32(0x2004_01C8, 2 * 9600).unwrap();
    assert!(!line(&mut m));
    assert!((left(&mut m) - 9600).abs() <= 1);
    m.run(ms(1) + COUNTER_TICK_INSNS as usize).unwrap();
    assert!(line(&mut m));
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

/// Twice the instructions in the same guest time, also when the speed changes on the way.
#[test]
fn cpu_speed_changes_the_work_and_not_the_time() {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[]);
    let line = |m: &mut RapMachine| m.cpu.bus_mut().read32(0x4000_0008).unwrap() == 44;
    let tick = TIMER44_TICK_INSNS as usize;
    m.cpu.bus_mut().write32(0x4000_000C, 44).unwrap();
    m.cpu.bus_mut().write32(0x2004_0128, 10).unwrap();
    m.run(2 * tick).unwrap();
    m.set_cpu_speed(200);
    assert_eq!(m.guest_time(), 2 * tick as u64, "the change itself takes no time");
    m.run(8 * tick).unwrap();
    assert_eq!(m.guest_time(), 6 * tick as u64);
    assert_eq!(m.cpu.bus_mut().read32(0x2004_0128), Ok(4), "ticks left");
    m.set_cpu_speed(50);
    m.run(2 * tick - 100).unwrap();
    assert!(!line(&mut m));
    m.run(100 + COUNTER_TICK_INSNS as usize / 2).unwrap();
    assert!(line(&mut m), "after 2 + 4 + 4 ticks, within one poll");
}

/// Time passes in a WFI until an interrupt comes, masked or not. Slices do not matter.
#[test]
fn a_wait_for_interrupt_lets_time_pass() {
    // mcr p15,0,r0,c7,c0,4 ; add r5,r5,#1 ; b .
    let code = [0xEE07_0F90, 0xE285_5001, 0xEAFF_FFFE];
    for cpsr in [0x13, 0x93] {
        let run = |slice: usize| {
            let mut m = machine(vec![record(ENTRY_FLASH, &code)], &[(0xFFFF_0000, 0x1000)]);
            m.write_ram(0xFFFF_0018, &[0xE582_3000u32, 0xE25E_F004].map(u32::to_le_bytes).concat());
            m.reg_write(68, 0x2004_0128).unwrap();
            m.reg_write(3, cpsr).unwrap();
            m.cpu.bus_mut().write32(0x4000_000C, 44).unwrap();
            m.cpu.bus_mut().write32(0x2004_0128, 3).unwrap();
            let r5 = |m: &RapMachine| m.cpu.reg_read(nemu_cpu_arm926::Reg(71)).unwrap();
            let (before, end) = (3 * TIMER44_TICK_INSNS - 10, 4 * TIMER44_TICK_INSNS);
            while m.cpu.icount < before {
                m.run(slice.min((before - m.cpu.icount) as usize)).unwrap();
            }
            assert_eq!((r5(&m), m.irq_count), (0, 0), "still waiting");
            while m.cpu.icount < end {
                m.run(slice.min((end - m.cpu.icount) as usize)).unwrap();
            }
            assert_eq!(r5(&m), 1);
            assert_eq!(m.irq_count, (cpsr == 0x13).into());
            assert!(m.cpu.skipped >= 3 * TIMER44_TICK_INSNS - 10);
            (m.cpu.icount, m.cpu.skipped, m.pc())
        };
        let whole = run(usize::MAX);
        assert_eq!([1000, 7171, 7173].map(run), [whole; 3]);
    }
}

#[test]
fn irq_enters_the_vector_and_resumes() {
    for thumb in [false, true] {
        let mut m = interrupted_loop(thumb);
        m.run(3 * TIMER44_TICK_INSNS as usize).unwrap();
        assert_resumed_after_one_irq(&m, thumb);
    }
}

/// How the caller cuts a run into pieces does not change when interrupts come.
#[test]
fn slices_do_not_move_interrupts() {
    let run = |slice: usize| {
        let mut m = interrupted_loop(false);
        // str r3,[r2] ; mov r5,r0 ; subs pc,lr,#4 : r5 says when it came
        m.write_ram(0xFFFF_0018, &[0xE582_3000u32, 0xE1A0_5000, 0xE25E_F004].map(u32::to_le_bytes).concat());
        // the timer runs out between two polls
        m.run(1000).unwrap();
        m.cpu.bus_mut().write32(0x2004_0128, 1).unwrap();
        let end = 3 * TIMER44_TICK_INSNS;
        while m.cpu.icount < end {
            m.run(slice.min((end - m.cpu.icount) as usize)).unwrap();
        }
        assert_eq!(m.irq_count, 1);
        let regs = [66, 67, 70, 71].map(|r| m.cpu.reg_read(nemu_cpu_arm926::Reg(r)).unwrap());
        (regs, m.pc(), m.cpu.icount)
    };
    let whole = run(usize::MAX);
    assert_eq!([1, 100, 1009, 7171, 20_011].map(run), [whole; 5]);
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

#[test]
fn a_zero_in_the_watchdog_switches_the_phone_off() {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[]); // b .
    let watchdog = |m: &mut RapMachine, value| {
        let bus = m.cpu.bus_mut();
        bus.write32(0x2003_0720, value).unwrap();
        bus.write32(0x2003_071C, 1 << 6 | 0x17).unwrap();
    };
    watchdog(&mut m, 0x20);
    m.run(1000).unwrap();
    assert!(!m.powered_off(), "a kick");
    assert_eq!(m.cpu.icount, 1000);
    watchdog(&mut m, 0);
    assert!(m.powered_off());
    m.run(1000).unwrap();
    assert_eq!(m.cpu.icount, 1000);
}

#[test]
fn a_write_to_the_reset_register_ends_the_run_and_tells_why() {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[]); // b .
    m.run(1000).unwrap();
    assert_eq!(m.restart(), None);
    m.cpu.reg_write(RegisterARM::R4, 0x16).unwrap();
    m.cpu.bus_mut().write32(0x2003_2D14, 2).unwrap();
    m.run(1000).unwrap();
    assert_eq!((m.cpu.icount, m.powered_off()), (1000, false));
    assert_eq!(m.restart().map(|r| r.reason), Some(0x16));
}

/// The firmware at midnight: the day goes from register 3 to the flash, twice.
#[test]
fn a_phone_saved_while_its_clock_changes_is_the_one_from_before() {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[]); // b .
    m.set_cpu_speed(1);
    let avilma = |m: &mut RapMachine, register: u32, value| {
        let bus = m.cpu.bus_mut();
        bus.write32(0x2003_0720, value).unwrap();
        bus.write32(0x2003_071C, 1 << 6 | register).unwrap();
    };
    let second = HZ.0 as usize / 100;
    let program = |m: &mut RapMachine, offset, value| {
        nor_write(m, &[(offset, 0x40), (offset, value), (offset, 0xFF)]);
    };
    let date = |flash: &[u8]| [flash[0x16_0000], flash[0x16_0002], flash[0x18_0000]];
    m.cbus.lock().unwrap().set_rtc([0x100, 0, 0x7D, 0x12]);
    program(&mut m, 0x16_0000, 0x0F);
    assert_eq!((date(&m.saved().0), m.saved().1), ([0x0F, 0xFF, 0xFF], [0x100, 0, 0x7D, 0x12]));

    let before = m.flash().to_vec();
    avilma(&mut m, 3, 0);
    program(&mut m, 0x16_0000, 0x07);
    program(&mut m, 0x16_0000, 0x03);
    m.run(5 * second / 2).unwrap();
    avilma(&mut m, 5, 0x91E);
    nor_write(&mut m, &[(0x18_0000, 0x20), (0x18_0000, 0xD0), (0x18_0000, 0xFF)]);
    program(&mut m, 0x16_0002, 0x01);
    assert_eq!(date(&m.flash()), [0x03, 0x01, 0xFF]);
    let (flash, rtc) = m.saved();
    assert_eq!((date(&flash), rtc), ([0x0F, 0xFF, 0xFF], [0x102, 0, 0x7D, 0x12]), "with the day");
    assert!(*flash == before[..]);

    m.run(2 * second).unwrap();
    assert_eq!(m.saved().1, [0x104, 0, 0x7D, 0x12], "the second write counts");
    m.run(2 * second).unwrap();
    assert_eq!((date(&m.saved().0), m.saved().1), ([0x03, 0x01, 0xFF], [0x006, 0, 0x91E, 0x12]));
}

/// Calls the secure-ROM gateway once from ARM or Thumb code in flash.
fn gateway_caller(thumb: bool) -> RapMachine {
    // blx r3; b .
    let code: &[u32] = if thumb { &[0xE7FE_4798] } else { &[0xE12F_FF33, 0xEAFF_FFFE] };
    let mut m = machine(vec![record(ENTRY_FLASH, code)], &[(0x1800_0000, 0x1000)]);
    let mut descriptor = secure_rom::UUID.to_vec();
    descriptor.extend([0, 0, 0x18, 0]);
    m.write_ram(0x1800_0100, &descriptor);
    m.write_ram(0x1800_0200, &0x1234_5678u32.to_le_bytes());
    for (reg, v) in [(66, 0x1800_0100), (67, 0x1F), (68, 0x1800_0200), (69, secure_rom::GATEWAY)] {
        m.reg_write(reg, v).unwrap();
    }
    m.cpu.set_pc(u64::from(ENTRY | thumb as u32)).unwrap();
    m
}

#[test]
fn secure_rom_call_succeeds_and_returns_to_its_caller() {
    for thumb in [false, true] {
        let mut m = gateway_caller(thumb);
        // one at a time: a run may also begin at the gateway
        for _ in 0..3 {
            m.run(1).unwrap();
        }
        let size = if thumb { 2 } else { 4 };
        assert_eq!((m.pc(), m.thumb()), (ENTRY + size, thumb));
        let regs = [66, 67, 68, 69].map(|r| m.cpu.reg_read(nemu_cpu_arm926::Reg(r)).unwrap() as u32);
        assert_eq!(regs, [1, 0x1F, 0x1800_0200, secure_rom::GATEWAY]);
        let call = secure_rom::SecureCall {
            icount: 1,
            service: Some(0x18), // from the descriptor, not r1
            args: [0x1800_0100, 0x1F, 0x1800_0200, secure_rom::GATEWAY],
            at_r2: Some(0x1234_5678),
            ret: 1,
            caller: (ENTRY + size) | thumb as u32,
        };
        assert_eq!(m.secure_calls, [call]);
        assert_eq!(m.cpu.bus_mut().read32(0x1800_0200), Ok(0));
        assert_eq!(call.at_r2, Some(0x1234_5678), "the call log does not keep what the buffer held");
    }
}

/// PA_CRYPT asked for the DRM key, as 0xF0401BBE does it. Returns status, length and
/// the buffer.
fn ask_for_drm_key(item: u32, opt_in: bool) -> (u32, u32, [u8; 16]) {
    let mut m = gateway_caller(true);
    m.synthetic_drm_key |= opt_in;
    m.write_ram(0x1800_010E, &0x12u16.to_le_bytes());
    let words = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>();
    let (command, result, buffer) = (0x1800_0300, 0x1800_0340, 0x1800_0400);
    m.write_ram(command, &words(&[0xAA0C_BBCC, item, 1, 0x1800_0500, 16, 0x30]));
    m.write_ram(result, &words(&[0, buffer, 0]));
    m.write_ram(0x1800_0800, &words(&[command, result, 1]));
    m.reg_write(68, 0x0005_01D0).unwrap();
    m.reg_write(12, 0x1800_0800).unwrap(); // sp
    m.run(10).unwrap();
    assert_eq!(m.secure_calls[0].service, Some(0x12));
    let mut word = |addr| m.cpu.bus_mut().read32(addr).unwrap();
    let key: Vec<u8> = (0..4).flat_map(|i| word(buffer + 4 * i).to_le_bytes()).collect();
    (word(result), word(result + 8), key.try_into().unwrap())
}

#[test]
fn the_drm_key_is_opt_in_and_answers_nothing_else() {
    assert_eq!(ask_for_drm_key(15, false), (0, 0, [0; 16]));
    assert_eq!(ask_for_drm_key(15, true), (1, 16, secure_rom::SYNTHETIC_DRM_KEY));
    assert_eq!(ask_for_drm_key(0x65, true), (0, 0, [0; 16]));
}

#[test]
fn the_secure_rom_gives_out_the_identity() {
    let read = |m: &mut RapMachine, at: u32, n: u32| (at..at + n).map(|a| m.cpu.bus_mut().read8(a).unwrap()).collect::<Vec<_>>();
    // the IMEI, as 0xF0401E1E asks for it
    let imei = |identity: Option<Identity>| {
        let mut m = gateway_caller(true);
        m.write_ram(0x1800_010E, &0x1Bu16.to_le_bytes());
        // Thumb: blx r12, since r3 is an argument; b .
        m.cpu.bus_mut().write32(0x1800_0600, 0xE7FE_47E0).unwrap();
        m.cpu.set_pc(0x1800_0601).unwrap();
        for (reg, value) in [(68, 1), (69, 0x1800_0200), (78, secure_rom::GATEWAY)] {
            m.reg_write(reg, value).unwrap();
        }
        identity.into_iter().for_each(|i| m.set_identity(i));
        m.run(2).unwrap();
        (m.secure_calls[0].ret, read(&mut m, 0x1800_0200, 8))
    };
    let identity = Identity::from_random(*b"nemu test phone 1");
    let digits: Vec<u8> = identity.imei.unwrap().to_string().bytes().map(|b| b - b'0').collect();
    let (ret, bytes) = imei(Some(identity.clone()));
    assert_eq!(ret, 1);
    // what `*#06#` makes of it (0xF0471CEC)
    let shown = (0..7).flat_map(|i| [bytes[i] >> 4, bytes[i + 1] & 0xF]).chain([bytes[7] >> 4]);
    assert_eq!(shown.collect::<Vec<_>>(), digits);
    assert_eq!(imei(None), (0, vec![0x78, 0x56, 0x34, 0x12, 0, 0, 0, 0]), "an error, for the firmware's default");

    // the Bluetooth address, as 0xF040177C does
    let bluetooth = |name: &[u8; 8]| {
        let mut m = gateway_caller(true);
        m.set_identity(identity.clone());
        m.write_ram(0x1800_010E, &0x12u16.to_le_bytes());
        let (command, result) = (0x1800_0300u32, 0x1800_0340u32);
        m.write_ram(command, &[&[0xAA, 0xAA, 0x21, 0xAA], &name[..]].concat());
        m.write_ram(0x1800_0800, &[command.to_le_bytes(), result.to_le_bytes()].concat());
        m.reg_write(68, 0x0004_9460).unwrap();
        m.reg_write(12, 0x1800_0800).unwrap(); // sp
        m.run(10).unwrap();
        read(&mut m, result, 10)
    };
    let [a, b, c, d, e, f] = identity.bluetooth.unwrap().0;
    assert_eq!(bluetooth(b"BT_ID\0\0\0"), [1, 0, 0, 0, f, e, d, c, b, a]);
    assert_eq!(bluetooth(b"BT_ID\0\x85\xD8"), [1, 0, 0, 0, f, e, d, c, b, a], "the 5300 does not clear the rest");
    assert_eq!(bluetooth(b"GSM\0\0\0\0\0"), [0; 10]);
}

/// The 2700 has such an application too, but its profile does not ask for answers.
#[test]
fn nothing_is_said_about_a_sim_lock_without_the_fact_in_the_profile() {
    for operation in [1u8, 3] {
        let mut m = gateway_caller(true);
        m.write_ram(0x1800_010E, &0x12u16.to_le_bytes());
        let (command, result) = (0x1800_0300u32, 0x1800_0340u32);
        m.write_ram(command, &[0xAA, 0xAA, operation, 0xAA, 6, 0, 0, 0]);
        m.write_ram(result, &[0x55; 0x40]);
        m.write_ram(result + 0x28, &0x1800_0400u32.to_le_bytes());
        m.write_ram(0x1800_0400, &[0x55; 0x40]);
        m.write_ram(0x1800_0800, &[command.to_le_bytes(), result.to_le_bytes()].concat());
        let memory = |m: &mut RapMachine| (0..0x80).map(|i| m.cpu.bus_mut().read32(command + 4 * i).unwrap()).collect::<Vec<_>>();
        let before = memory(&mut m);
        m.reg_write(68, 0x0004_B500).unwrap();
        m.reg_write(12, 0x1800_0800).unwrap(); // sp
        m.run(10).unwrap();
        assert_eq!(m.secure_calls[0].ret, 1);
        assert_eq!(memory(&mut m), before, "operation {operation}");
    }
}

#[test]
fn random_numbers_come_from_the_seed_alone() {
    let ask = |seed: Option<[u8; 32]>, count: u32| {
        let mut m = gateway_caller(true);
        seed.into_iter().for_each(|s| m.set_random_seed(s));
        m.write_ram(0x1800_010E, &0x0Au16.to_le_bytes());
        m.cpu.bus_mut().write32(0x1800_0600, 0xE7FE_47E0).unwrap(); // blx r12; b .
        m.reg_write(69, count).unwrap();
        m.reg_write(78, secure_rom::GATEWAY).unwrap();
        let mut answers = Vec::new();
        for _ in 0..2 {
            m.cpu.set_pc(0x1800_0601).unwrap();
            m.run(2).unwrap();
            m.reg_write(66, 0x1800_0100).unwrap();
            answers.extend((0..5).map(|i| m.cpu.bus_mut().read8(0x1800_0200 + i).unwrap()));
        }
        (m.secure_calls.iter().map(|c| c.ret).collect::<Vec<_>>(), answers)
    };
    // the ChaCha20 key stream for a key and a nonce of zeros (RFC 8439, A.1, vector 1)
    assert_eq!(ask(Some([0; 32]), 4), (vec![1, 1], vec![0x76, 0xB8, 0xE0, 0xAD, 0, 0xA0, 0xF1, 0x3D, 0x90, 0]));
    assert_eq!(ask(None, 4), (vec![0, 0], vec![0x78, 0x56, 0x34, 0x12, 0, 0x78, 0x56, 0x34, 0x12, 0]), "no made-up success");
}

#[test]
fn only_the_thumb_gateway_is_answered() {
    let mut m = gateway_caller(false);
    m.reg_write(69, secure_rom::GATEWAY & !1).unwrap(); // enters in ARM state
    assert_eq!(m.run(10), Err(uc_error::FETCH_UNMAPPED));
    assert_eq!(m.secure_calls, []);
}

#[test]
fn a_secure_rom_call_without_a_descriptor_is_logged() {
    let mut m = gateway_caller(true);
    m.reg_write(66, 0xDEAD_BEE0).unwrap();
    m.run(10).unwrap();
    assert_eq!(m.secure_calls[0].service, None);
}

/// Write command cycles to the chip through the window at PA 0.
fn nor_write(m: &mut RapMachine, cycles: &[(u32, u16)]) {
    for &(offset, value) in cycles {
        assert_eq!(m.cpu.bus_mut().write16(offset, value), Ok(()), "0x{value:X} at 0x{offset:X}");
    }
}

#[test]
fn nor_programs_and_erases_like_the_firmware_driver() {
    let mut m = machine(vec![record(0x15_FFFC, &[0x1111_1111, 0x2222_2222])], &[]);
    let block = 0x16_0000;
    let read = |m: &mut RapMachine, a: u32| m.cpu.bus_mut().read16(a).unwrap();

    // unlock, then program one halfword (0xFE0012A8)
    nor_write(&mut m, &[(block, 0x60), (block, 0xD0), (block, 0xFF), (block, 0x40), (block, 0x3302)]);
    assert_eq!(read(&mut m, block), 0x80, "status: ready, no errors");
    assert_eq!(read(&mut m, block - 2), 0x1111, "other blocks stay readable");
    nor_write(&mut m, &[(block, 0x50), (block, 0xFF)]);
    assert_eq!(m.bus().flash_changes, 1, "only the program changed the chip");
    assert_eq!(read(&mut m, block), 0x2222 & 0x3302, "programming only clears bits");
    assert_eq!(read(&mut m, 0xF012_0000), 0x2202, "seen in every window");

    // buffered program (0xFE00112A); 0xFF and 0xD0 are data here
    nor_write(&mut m, &[(block + 8, 0xE8)]);
    assert_eq!(read(&mut m, block + 8), 0x80, "buffer available");
    nor_write(&mut m, &[(block + 8, 1), (block + 8, 0xFF), (block + 10, 0xD0), (block + 8, 0xD0), (block, 0xFF)]);
    assert_eq!(m.cpu.bus_mut().read32(block + 8), Ok(0x00D0_00FF));

    // erase (0xFE001410), polling until busy was seen and then until ready
    nor_write(&mut m, &[(block, 0x20), (block, 0xD0)]);
    assert_eq!(read(&mut m, block) & 0x80, 0, "busy first");
    nor_write(&mut m, &[(block, 0x70)]);
    assert_eq!(read(&mut m, block), 0x80);
    nor_write(&mut m, &[(block, 0xFF)]);
    for a in [block, block + 8, block + 0x1_FFFC] {
        assert_eq!(m.cpu.bus_mut().read32(a), Ok(u32::MAX));
    }
    assert_eq!(read(&mut m, block - 2), 0x1111, "only its own block");
    assert_eq!(m.bus().flash_changes, 3);
}

#[test]
fn nor_refuses_what_it_does_not_model() {
    let mut m = machine(vec![], &[]);
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.write16(0x10_0000, 0x98), Err(uc_error::WRITE_UNMAPPED), "CFI query");
    assert_eq!(bus.write32(0x10_0000, 0xFF), Err(uc_error::WRITE_UNMAPPED), "not a halfword");
}

/// An RM-561 whose chip answers with the Samsung/AMD grammar, like rm146's.
fn amd_machine(records: Vec<FpsxRecord>) -> RapMachine {
    let source = nemu_profile::RM561.replace("command-set \"intel\"", "command-set \"amd\"");
    let board = Board::load(&source).unwrap();
    RapMachine::bare(&board, nor_from_fpsx(&board, &[image(records)]).unwrap(), &[]).unwrap()
}

/// The unlock addresses the driver writes (0xFE000702), offsets of the window.
const UNLOCK: [(u32, u16); 2] = [(0x0AAA, 0xAA), (0x0554, 0x55)];

#[test]
fn nor_answers_the_samsung_driver() {
    let mut m = amd_machine(vec![record(0x15_FFFC, &[0x1111_1111, 0x2222_2222])]);
    let read = |m: &mut RapMachine, a: u32| m.cpu.bus_mut().read16(a).unwrap();

    // its first write, the reset (0xFE000C04), puts the chip back in the array
    nor_write(&mut m, &[(0x10_0000, 0xF0)]);
    assert_eq!(read(&mut m, 0x10_0000), 0xFFFF);

    // unlock and autoselect (0xFE000702, 0xFE000740): the ids answer
    nor_write(&mut m, &[(UNLOCK[0].0, 0xAA), (UNLOCK[1].0, 0x55), (0x10_0000, 0x90)]);
    assert_eq!(read(&mut m, 0x10_0000), 0x89, "maker");
    assert_eq!(read(&mut m, 0x10_0002), 0x8982, "device");
    nor_write(&mut m, &[(0x10_0000, 0xF0)]);
    assert_eq!(read(&mut m, 0x10_0000), 0xFFFF, "reset ends it");

    // unlock and program a word: 0xA0 at the word, then the data (0xFE00073C).
    // AMD answers with the array again when it is done: the driver's DQ poll
    // (0xFE0004E) reads the word back until it matches.
    nor_write(&mut m, &[(UNLOCK[0].0, 0xAA), (UNLOCK[1].0, 0x55), (0x15_FFFC, 0xA0), (0x15_FFFC, 0x3302)]);
    assert_eq!(read(&mut m, 0x15_FFFC), 0x1111 & 0x3302, "programming only clears bits");
    nor_write(&mut m, &[(0x15_FFFC, 0xF0)]);
    assert_eq!(read(&mut m, 0x15_FFFC), 0x1111 & 0x3302, "reset keeps the array out");
    assert_eq!(m.bus().flash_changes, 1, "only the program changed the chip");

    // unlock, arm the erase, unlock again, then the block's 0x30 (0xFE0009CA)
    let block = 0x16_0000;
    nor_write(&mut m, &[
        (UNLOCK[0].0, 0xAA), (UNLOCK[1].0, 0x55), (block, 0x80),
        (UNLOCK[0].0, 0xAA), (UNLOCK[1].0, 0x55), (block, 0x30),
    ]);
    assert_eq!(read(&mut m, block) & 0x80, 0, "busy first");
    nor_write(&mut m, &[(block, 0x70)]);
    assert_eq!(read(&mut m, block), 0x80, "then ready");
    nor_write(&mut m, &[(block, 0xF0)]);
    assert_eq!(m.cpu.bus_mut().read32(block), Ok(u32::MAX));
    assert_eq!(read(&mut m, 0x15_FFFC), 0x1111 & 0x3302, "only its own block");
}

/// As 0xFE000554 to 0xFE000598: something more urgent is written while a block is erased.
#[test]
fn nor_lets_the_samsung_driver_write_during_an_erase() {
    let mut m = amd_machine(vec![record(0x15_FFFC, &[0x1111_1111]), record(0x16_0000, &[0x2222_2222])]);
    let block = 0x16_0000;
    nor_write(&mut m, &[(0xAAA, 0xAA), (0x554, 0x55), (block, 0x80), (0xAAA, 0xAA), (0x554, 0x55), (block, 0x30), (block, 0xB0)]);
    assert_eq!(m.cpu.bus_mut().read16(block).unwrap() & 0x80, 0x80, "suspended, and not busy");
    nor_write(&mut m, &[(0xAAA, 0xAA), (0x554, 0x55), (0x15_FFFC, 0xA0), (0x15_FFFC, 0x1100), (block, 0x30)]);
    assert_eq!(m.cpu.bus_mut().read32(0x15_FFFC), Ok(0x1111_1100));
    assert_eq!(m.cpu.bus_mut().read32(block), Ok(u32::MAX), "erased");
}

/// The chip's last block is eight small ones, as 0xF08A24EC in the 5300's 07.20 counts.
#[test]
fn nor_erases_a_small_block_at_the_end_of_samsungs_chip() {
    let size = 0x400_0000;
    for (at, block) in [(size - 0x4_0000, 0x2_0000), (size - 0x8000, 0x4000)] {
        let mut m = amd_machine(vec![record(at - 4, &[0, 0]), record(at + block - 4, &[0, 0])]);
        nor_write(&mut m, &[(0xAAA, 0xAA), (0x554, 0x55), (at, 0x80), (0xAAA, 0xAA), (0x554, 0x55), (at, 0x30), (at, 0xF0), (at + block, 0xF0)]);
        let words = [at - 4, at, at + block - 4, at + block].map(|a| m.cpu.bus_mut().read32(a).unwrap());
        assert_eq!(words, [0, u32::MAX, u32::MAX, 0]);
    }
}

#[test]
fn nor_refuses_a_half_command_of_the_samsung_driver() {
    let mut m = amd_machine(vec![]);
    // the unlock's 0x55 without the 0xAA before it
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.write16(UNLOCK[1].0, 0x55), Err(uc_error::WRITE_UNMAPPED), "unlock's second write alone");
}

#[test]
fn nor_programs_the_samsung_driver_s_buffer() {
    let mut m = amd_machine(vec![record(0x16_0000, &[u32::MAX])]);
    // unlock, 0x25 at the buffer, one less than the count, the words, 0x29
    nor_write(&mut m, &[
        (UNLOCK[0].0, 0xAA), (UNLOCK[1].0, 0x55), (0x16_0000, 0x25),
        (0x16_0000 + 0x20, 1), (0x16_0000, 0x1234), (0x16_0002, 0x5678), (0x16_0000, 0x29),
    ]);
    nor_write(&mut m, &[(0x16_0000, 0xF0)]);
    assert_eq!(m.cpu.bus_mut().read32(0x16_0000), Ok(0x5678_1234), "the buffer wrote both halfwords");
    assert_eq!(m.bus().flash_changes, 1);
}

#[test]
fn flash_writes_drop_decoded_code_in_every_window() {
    let function = 0x18_2000;
    let run = |target: u32, setup: u32, confirm: u32| {
        // mov r0, #3; bx lr
        let code = record(function, &[0xE3A0_0003, 0xE12F_FF1E]);
        let mut m = machine(vec![code], &[(0x1800_0000, 0x1000)]);
        // blx r4; mov r5, r0; strh r6, [r7]; strh r8, [r7]; strh r9, [r7]; blx r4; b .
        let caller = [
            0xE12F_FF34u32, 0xE1A0_5000, 0xE1C7_60B0, 0xE1C7_80B0, 0xE1C7_90B0, 0xE12F_FF34, 0xEAFF_FFFE,
        ];
        m.write_ram(0x1800_0000, &caller.map(u32::to_le_bytes).concat());
        let called = MCUSW_BASE + function - MCUSW_FLASH;
        for (reg, v) in [(70, called), (72, setup), (73, target), (74, confirm), (75, 0xFF)] {
            m.reg_write(reg, v).unwrap();
        }
        m.cpu.set_pc(0x1800_0000).unwrap();
        let end = m.run(50);
        assert_eq!(m.cpu.reg_read(RegisterARM::R5), Ok(3), "ran before the write");
        (end, m.cpu.reg_read(RegisterARM::R0).unwrap(), m.fault())
    };
    // program the immediate from 3 to 1 through another window
    let (end, r0, _) = run(function, 0x40, 1);
    assert_eq!((end, r0), (Ok(()), 1));
    // erase the block by its first address, in another page
    let (_, _, fault) = run(function & !0x1_FFFF, 0x20, 0xD0);
    assert_eq!(fault, Some(Fault { kind: FaultKind::Undefined, pc: MCUSW_BASE + function - MCUSW_FLASH }));
}

/// Reset the Bluetooth chip and set up DMA for it as the firmware does.
fn bluetooth_machine() -> RapMachine {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[(0x1800_0000, 0x2000)]);
    let bus = m.cpu.bus_mut();
    for line in [0, 6, CTS_IRQ] {
        bus.write32(0x4000_000C, line).unwrap();
    }
    // chip in reset; interrupt when CTS goes low; out of reset
    for (reg, v) in [(0x2003_1CD8, 1), (0x2003_1DF8, 0x20), (0x2003_1DD0, 0x20), (0x2003_1CD4, 1)] {
        bus.write32(reg, v).unwrap();
    }
    // ring channel 0: device, 1024 bytes at 0x18001000, 4 before the end, all free
    for (reg, v) in [
        (0x2004_25C0, bluetooth::RX_DATA),
        (0x2004_2600, 0x1800_1000),
        (0x2004_2680, 1024),
        (0x2004_26C0, 1020),
        (0x2004_2480, 1024),
        (0x2004_2700, 1024 - 4 + 1), // interrupt from 4 bytes on
        (0x2004_2440, 2),
    ] {
        bus.write32(reg, v).unwrap();
    }
    m
}

/// Send a packet from an odd address through one-shot channel 0.
fn bluetooth_send(m: &mut RapMachine, packet: &[u8]) {
    m.write_ram(0x1800_0101, packet);
    let bus = m.cpu.bus_mut();
    let head = bus.read32(0x1800_0100).unwrap();
    let channel = 0x2004_0C00;
    for (offset, v) in [
        (0x0C, head),
        (0x10, 24),
        (0x14, 0x1800_0104),
        (0x20, bluetooth::TX_DATA),
        (0x28, 8),
        (0x2C, packet.len() as u32 - 1),
        (0x08, 2),
    ] {
        bus.write32(channel + offset, v).unwrap();
    }
}

fn pending(m: &mut RapMachine) -> u32 {
    m.cpu.bus_mut().read32(0x4000_0008).unwrap()
}

const MS: usize = 235_000;

#[test]
fn bluetooth_negotiation_goes_through_dma_and_cts() {
    let mut m = bluetooth_machine();
    assert_eq!(m.cpu.bus_mut().read32(0x2003_1DC8).unwrap() & 0x20, 0x20, "not clear to send while it starts");
    assert_eq!(pending(&mut m), u32::MAX);
    m.run(20 * MS).unwrap();
    assert_eq!(pending(&mut m), CTS_IRQ);
    m.cpu.bus_mut().write32(0x2003_1DD4, 0x20).unwrap();
    assert_eq!(pending(&mut m), u32::MAX);

    bluetooth_send(&mut m, &[6, 10, 0, 0xA1, 1, 0, 0, 0x4C, 0, 0x96, 0, 0]);
    m.run(MS / 20).unwrap();
    assert_eq!(pending(&mut m), u32::MAX, "12 bytes need 0.13 ms; the driver misses an earlier end");
    m.run(MS / 5).unwrap();
    assert_eq!(pending(&mut m), 0, "sent");
    m.cpu.bus_mut().write32(0x2004_0C08, 0).unwrap();
    assert_eq!(pending(&mut m), u32::MAX);

    m.run(2 * MS).unwrap();
    assert_eq!(pending(&mut m), 6, "answer received");
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.read32(0x1800_13FC), Ok(0xA120_0C06), "accepted");
    assert_eq!(bus.read32(0x1800_1000), Ok(0x4C00_0001), "wraps around");
    assert_eq!(bus.read32(0x2004_26C0), Ok(10));
    assert_eq!(bus.read32(0x2003_1DC8).unwrap() & 0x20, 0x20, "CTS goes away for the change of speed");
    bus.write32(0x2004_24C0, 14).unwrap(); // all taken out
    assert_eq!(pending(&mut m), u32::MAX);
    m.run(20 * MS).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(0x2003_1DC8).unwrap() & 0x20, 0);
}

#[test]
fn the_bluetooth_chip_answers_its_makers_commands_and_passes_on_the_others() {
    let mut m = bluetooth_machine();
    m.keep_logs();
    m.run(20 * MS).unwrap();
    m.cpu.bus_mut().write32(0x2003_1DD4, 0x20).unwrap();
    // an unknown one of the maker's, write BD_ADDR, and the standard command to read it
    for packet in [&[1, 3, 0xFC, 0][..], &[1, 1, 0xFC, 6, 0xA5, 0xA5, 0, 0x5B, 2, 0], &[1, 9, 0x10, 0]] {
        bluetooth_send(&mut m, packet);
        m.run(3 * MS).unwrap();
        m.cpu.bus_mut().write32(0x2004_0C08, 0).unwrap();
    }
    let bt = m.bluetooth.lock().unwrap();
    let packets: Vec<_> = bt.packets.iter().map(|p| (p.to_chip, &p.bytes[..])).collect();
    assert_eq!(
        packets,
        [
            (true, &[1, 3, 0xFC, 0][..]),
            (true, &[1, 1, 0xFC, 6, 0xA5, 0xA5, 0, 0x5B, 2, 0]),
            (false, &[4, 0x0E, 4, 1, 1, 0xFC, 0, 0]),
            (true, &[1, 9, 0x10, 0]),
            // padded to an even length
            (false, &[4, 0x0E, 10, 1, 9, 0x10, 0, 0xA5, 0xA5, 0, 0x5B, 2, 0, 0]),
        ]
    );
    assert!(bt.packets[0].to_string().contains("NOT ANSWERED"));
}

#[test]
fn a_bluetooth_packet_may_be_longer_than_the_ring() {
    let mut m = bluetooth_machine();
    m.run(20 * MS).unwrap();
    m.cpu.bus_mut().write32(0x2003_1DD4, 0x20).unwrap();
    // the ring is as good as full: 100 of 1024 bytes are free
    m.cpu.bus_mut().write32(0x2004_2480, 100).unwrap();
    bluetooth_send(&mut m, &[1, 0x14, 0x0C, 0]); // read name: 256 bytes
    m.run(3 * MS).unwrap();
    let free = |m: &mut RapMachine| m.cpu.bus_mut().read32(0x2004_2480).unwrap();
    assert_eq!(free(&mut m), 0);
    for (taken, left) in [(100, 0), (50, 0), (100, 94)] {
        m.cpu.bus_mut().write32(0x2004_24C0, taken).unwrap();
        m.run(MS).unwrap();
        assert_eq!(free(&mut m), left);
    }
}

#[test]
fn a_recorded_bluetooth_controller_can_be_replayed() {
    let run = |replay: Option<Vec<bluetooth::Input>>| {
        let mut m = bluetooth_machine();
        m.keep_logs();
        m.record_bluetooth();
        let live = replay.is_none();
        replay.into_iter().for_each(|r| m.replay_bluetooth(r));
        for packet in [&[1, 9, 0x10, 0][..], &[1, 1, 4, 5, 0x33, 0x8B, 0x9E, 1, 1]] {
            m.run(20 * MS).unwrap();
            if live {
                // another phone comes into range; this one answers a search after 0.1 s
                let peer = nemu_bluetooth::State { address: [0, 0, 0, 0, 0, 2], access_codes: vec![[0x33, 0x8B, 0x9E]], ..Default::default() };
                m.with_bluetooth(|c, _| c.in_range(peer));
            }
            bluetooth_send(&mut m, packet);
            m.run(3 * MS).unwrap();
            m.cpu.bus_mut().write32(0x2004_0C08, 0).unwrap();
        }
        m.run(120 * MS).unwrap();
        let packets = m.bluetooth.lock().unwrap().packets.clone();
        (packets, m.take_bluetooth_recording())
    };
    let (packets, inputs) = run(None);
    let events: Vec<_> = inputs.iter().map(|i| i.packet[1]).collect();
    assert_eq!(events, [0x0E, 0x0F, 2, 1], "address, search, one phone, end");
    assert_eq!(run(Some(inputs.clone())), (packets, inputs));
}

const TO_DSP: u32 = 0x0800_3800;
const FROM_DSP: u32 = 0x0800_3C00;
const DSP_BELL: u32 = 0x2004_0284;
const DSP_CLEAR: u32 = 0x2004_0288;

/// Send cell `n` to the DSP; the CPU has taken `taken` of its cells.
fn dsp_send(m: &mut RapMachine, n: u32, taken: u32, cell: &[u8; 16]) {
    m.write_ram(TO_DSP + 4 + n % 16 * 16, cell);
    let bus = m.cpu.bus_mut();
    bus.write32(TO_DSP, ((n + 1) % 32) | (taken << 16)).unwrap();
    bus.write32(DSP_BELL, 1).unwrap();
}

/// Start the DSP and set the link up as the firmware does.
fn dsp_machine() -> RapMachine {
    let ram = [(0x0800_0000, 0x4000), (0x1800_0000, 0x1000), (0x19F0_0000, 0x1_1000)];
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &ram);
    m.keep_logs();
    for line in [19, 23] {
        m.cpu.bus_mut().write32(0x4000_000C, line).unwrap();
    }
    m.run(3 * MS).unwrap();
    assert_eq!(pending(&mut m), u32::MAX, "silent until it is started");
    for (reg, value) in [(0x2003_2D18, 1), (DSP_BELL, 0x10)] {
        m.cpu.bus_mut().write32(reg, value).unwrap();
        assert_eq!(pending(&mut m), u32::MAX);
        m.run(3 * MS).unwrap();
        assert_eq!(pending(&mut m), 23);
        m.cpu.bus_mut().write32(DSP_CLEAR, 0x20).unwrap();
        assert_eq!(pending(&mut m), u32::MAX);
    }
    m
}

const DSP_HELLO: [u8; 16] = [0, 0, 0x10, 0, 4, 3, 2, 1, 0, 0, 1, 0x18, 0, 0, 0xF0, 9];

#[test]
fn dsp_speaks_first_and_answers_the_alive_poll_and_the_mode_request() {
    let mut m = dsp_machine();
    m.run(3 * MS).unwrap();
    assert_eq!(pending(&mut m), u32::MAX, "no message before the shared memory is known");

    dsp_send(&mut m, 0, 0, &DSP_HELLO);
    m.run(3 * MS).unwrap();
    assert_eq!(pending(&mut m), 19);
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.read32(FROM_DSP), Ok(0x0001_0001), "one sent, one read");
    assert_eq!(bus.read32(FROM_DSP + 4), Ok(0xDA7C_0012));
    assert_eq!(bus.read32(FROM_DSP + 12), Ok(0x0400_0000), "a short ISI message");
    bus.write32(DSP_CLEAR, 2).unwrap();
    assert_eq!(pending(&mut m), u32::MAX);

    // the poll of 0xF0456050, from object 5 with transaction 9
    dsp_send(&mut m, 1, 1, &[0x12, 0x7C, 0, 0xDA, 0, 4, 0, 5, 9, 0, 0, 4, 0, 0, 0, 0]);
    // one that nemu does not answer
    dsp_send(&mut m, 2, 1, &[0x12, 0x7C, 0, 0xF2, 0, 6, 1, 0x30, 1, 0x0C, 0, 4, 0, 0, 0, 0]);
    m.run(3 * MS).unwrap();
    assert_eq!(pending(&mut m), 19);
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP), Ok(0x0003_0002));
    let dsp = m.dsp.lock().unwrap();
    let last = dsp.messages.last().unwrap();
    assert_eq!((last.to_dsp, &last.bytes[..]), (false, &[0x12, 0, 0x7C, 0xDA, 0, 4, 5, 0, 9, 0][..]));
    assert!(dsp.messages.iter().any(|d| d.bytes[3] == 0xF2 && d.to_string().contains("no answer")));
    drop(dsp);

    // the MTC's request from 0xF044A9B0, transaction 1: transmitter off
    dsp_send(&mut m, 3, 2, &[0x12, 0x7C, 0, 0xE6, 0, 6, 6, 0x3A, 1, 0xF0, 0, 4, 0x15, 0, 0, 0]);
    m.run(3 * MS).unwrap();
    let dsp = m.dsp.lock().unwrap();
    assert_eq!(dsp.messages.last().unwrap().bytes, [0x12, 0, 0x7C, 0xE6, 0, 6, 0x3A, 6, 1, 0xF0, 0x16, 0]);
}

#[test]
fn dsp_says_when_it_took_buffers_back_or_a_full_ring_has_room() {
    let mut m = dsp_machine();
    m.cpu.bus_mut().write32(0x4000_000C, 21).unwrap();
    let message = [0x12, 0x7C, 0, 0xF2, 0, 6, 1, 0x30, 1, 0x0C, 0, 4, 0, 0, 0, 0];
    let mut give_back = [0; 16];
    give_back[8..12].copy_from_slice(&[1, 0, 2, 0x19]);
    let mut sent = 0;
    for (cells, cell, line) in [(1, message, u32::MAX), (1, give_back, 21), (15, message, u32::MAX), (16, message, 21)] {
        for _ in 0..cells {
            dsp_send(&mut m, sent % 32, 0, &cell);
            sent += 1;
        }
        m.run(3 * MS).unwrap();
        assert_eq!(pending(&mut m), line, "after {sent} cells");
        m.cpu.bus_mut().write32(DSP_CLEAR, 8).unwrap();
        assert_eq!(pending(&mut m), u32::MAX);
    }
}

#[test]
fn dsp_reads_long_messages_from_memory_and_gives_the_buffer_back() {
    let mut m = dsp_machine();
    let message: Vec<u8> = [0x12, 0x7C, 0, 0x15, 0, 0x10].into_iter().chain(1..=16).collect();
    m.write_ram(0x1800_0100, &message);
    // the DSP address of 0x18000100
    let cell = [0x12, 0x7C, 0, 0x15, 0, 0x10, 1, 2, 3, 4, 0, 6, 0, 1, 0, 8];
    // counters wrap at 32, cells at 16
    m.cpu.bus_mut().write32(FROM_DSP, (31 << 16) | 31).unwrap();
    dsp_send(&mut m, 31, 31, &cell);
    m.run(3 * MS).unwrap();
    assert_eq!(m.dsp.lock().unwrap().messages[0].bytes, message);
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.read32(FROM_DSP), Ok(0), "both counters wrapped");
    assert_eq!(bus.read32(FROM_DSP + 4 + 15 * 16), Ok(0x0800_0100));
    assert_eq!(bus.read32(FROM_DSP + 4 + 15 * 16 + 8), Ok(0x1902_0001), "free the first address");
}

/// Send message `n` for the audio side, as a long one.
fn audio_send(m: &mut RapMachine, n: u32, taken: u32, body: &[u8]) {
    let mut message = vec![0x12, 0x7C, 0, 0xF3, 0, body.len() as u8 + 2, 6, 0x49];
    message.extend(body);
    m.write_ram(0x1800_0100, &message);
    let mut cell = [0; 16];
    cell[..6].copy_from_slice(&message[..6]);
    cell[11] = 6;
    cell[12..].copy_from_slice(&0x0800_0100u32.to_le_bytes());
    dsp_send(m, n, taken, &cell);
}

/// How many cells the DSP has sent, and the body of the last, a long message, as the
/// driver finds it (0xF0454154).
fn audio_answer(m: &mut RapMachine) -> (u32, Vec<u8>) {
    let bus = m.cpu.bus_mut();
    let sent = bus.read32(FROM_DSP).unwrap() & 0x1F;
    let mut cell = [0; 16];
    bus.read_block(FROM_DSP + 4 + (sent - 1) % 16 * 16, &mut cell).unwrap();
    assert_eq!(cell[10..12], [0, 0x16], "a long message");
    let at = u32::from_le_bytes(cell[12..].try_into().unwrap()) + 0x1000_0000;
    let mut message = vec![0; usize::from(cell[5]) + 10];
    bus.read_block(at, &mut message).unwrap();
    message[..4].reverse();
    assert_eq!(message[..4], cell[..4], "the buffer's mark");
    assert_eq!(message[4..8], [0x12, 0, 0x7C, 0xF3]);
    (sent, message[12..].to_vec())
}

#[test]
fn dsp_plays_at_the_rate_of_the_samples() {
    let mut m = dsp_machine();
    dsp_send(&mut m, 0, 0, &DSP_HELLO);
    m.run(3 * MS).unwrap();
    audio_send(&mut m, 1, 1, &[0, 0x30, 0, 0]);
    m.run(3 * MS).unwrap();
    // cell 2 gives the buffer of the request back, cell 3 is the answer
    let (sent, places) = audio_answer(&mut m);
    assert_eq!((sent, &places[..8]), (3, &[0, 0x31, 0, 0, 9, 0xF0, 0, 0][..]));
    assert_eq!(places[20..24], [0, 0, 0x78, 0], "two halves of 8 blocks");

    // both halves are full; each lasts 40 ms
    let play = |half: u8| [0, 0x34, 0, 0, 0, 0, half * 0x3C, 0, 0, 8, 0, 1, 2, 0];
    audio_send(&mut m, 2, 3, &play(0));
    m.run(39 * MS).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP).unwrap() & 0x1F, 4, "still playing");
    m.run(3 * MS).unwrap();
    assert_eq!(audio_answer(&mut m), (5, vec![0, 0x35, 0, 0, 0, 0, 0x3C, 0]));
    // 2 ms late, but the DSP went on with the other half
    audio_send(&mut m, 3, 5, &play(1));
    m.run(37 * MS).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP).unwrap() & 0x1F, 6);
    m.run(3 * MS).unwrap();
    assert_eq!(audio_answer(&mut m), (7, vec![0, 0x35, 0, 0, 0, 0, 0, 0]));

    // closing gives back what was still to play, before the answer to the close
    audio_send(&mut m, 4, 7, &play(0));
    m.run(3 * MS).unwrap();
    audio_send(&mut m, 5, 8, &[1, 0x32, 0, 0, 0, 0, 0, 1, 0, 3, 2, 0, 0, 0]);
    m.run(3 * MS).unwrap();
    let dsp = m.dsp.lock().unwrap();
    assert_eq!(dsp.messages.last().unwrap().bytes[8..], [1, 0x33, 0, 0, 0, 0]);
    drop(dsp);
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP).unwrap() & 0x1F, 11, "0x35, 0x33 and a buffer");

    // four long messages so far; the first three buffers come back, the next goes there
    let mark = |n: u32| (0x09F1_0000 + n * 0x40u32).to_le_bytes();
    let mut free = [0; 16];
    free[..4].copy_from_slice(&mark(0));
    free[4..8].copy_from_slice(&mark(1));
    free[8..12].copy_from_slice(&[7, 0, 2, 0x19]);
    free[12..].copy_from_slice(&mark(2));
    dsp_send(&mut m, 6, 11, &free);
    audio_send(&mut m, 7, 11, &[0, 0x30, 0, 0]);
    m.run(3 * MS).unwrap();
    assert_eq!(audio_answer(&mut m).0, 13);
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP + 4 + 12 * 16 + 12), Ok(0x09F1_0000));
}

/// Send message `n` for the audio side, when the CPU has taken everything, and wait 3 ms.
fn audio_ask(m: &mut RapMachine, n: u32, body: &[u8]) {
    let taken = m.cpu.bus_mut().read32(FROM_DSP).unwrap() & 0x1F;
    audio_send(m, n, taken, body);
    m.run(3 * MS).unwrap();
}

#[test]
fn dsp_gives_the_host_each_sample_once_and_ahead_of_time() {
    let mut m = dsp_machine();
    dsp_send(&mut m, 0, 0, &DSP_HELLO);
    m.run(3 * MS).unwrap();
    m.set_outputs(true);
    // the left channel of each block starts with its number
    for block in 0..16 {
        m.write_ram(0x19F0_0000 + block * 0x780, &((block as i32 + 1) << 8).to_le_bytes());
    }
    let open = |open: u8| [0, 0x32, 0, 0, 0, open, 0, 1, 0, 3, 2, 0, 0, 0];
    let play = |half: u8| [0, 0x34, 0, 0, 0, 0, half * 0x3C, 0, 0, 8, 0, 1, 2, 0];
    audio_ask(&mut m, 1, &[0, 0x30, 0, 0]);
    audio_ask(&mut m, 2, &open(1));
    for (n, half) in [(3, 0), (4, 1), (5, 0)] {
        audio_ask(&mut m, n, &play(half));
        m.run(37 * MS).unwrap();
    }
    m.run(10 * MS).unwrap();
    audio_ask(&mut m, 6, &open(0));

    let outputs = m.take_outputs();
    let start = outputs[0].at;
    let mut due = start;
    let mut blocks: Vec<i16> = Vec::new();
    for event in &outputs {
        match &event.output {
            Output::Samples { voice: false, samples } => {
                assert_eq!(event.at, due, "no gap");
                due += samples.len() as u64 / 2;
                assert!(samples.iter().skip(1).step_by(2).all(|&right| right == 0));
                blocks.extend(samples.iter().step_by(240 * 2));
            }
            other => assert_eq!(*other, Output::Cut { voice: false }),
        }
    }
    assert_eq!(blocks, (1..=16).chain(1..=16).collect::<Vec<_>>());
    let cut = outputs.back().unwrap();
    assert!(cut.output == Output::Cut { voice: false } && cut.at < due);
    // the table says how far it got
    let played = (cut.at - start) / 48;
    assert!((120..160).contains(&played), "{played} ms");
    assert!(played - u64::from(m.cpu.bus_mut().read32(0x0800_000C).unwrap()) <= 1);
    assert!(m.take_outputs().is_empty());
}

#[test]
fn dsp_records_the_microphone_at_its_rate() {
    let mut m = dsp_machine();
    dsp_send(&mut m, 0, 0, &DSP_HELLO);
    m.run(3 * MS).unwrap();
    audio_ask(&mut m, 1, &[0, 0x30, 0, 0]);
    m.hear(&[7; 100]);
    assert!(!m.wants_microphone());
    audio_ask(&mut m, 2, &[0, 0x32, 0, 3, 0, 1, 0, 1, 0, 3, 2, 0, 0, 0]);
    assert!(m.wants_microphone());
    // 8 blocks of 20 ms, nothing read yet (0xF0121A6A)
    audio_ask(&mut m, 3, &[0, 0x36, 0, 3, 0, 0, 0, 0, 0, 8]);
    let sent = m.cpu.bus_mut().read32(FROM_DSP).unwrap() & 0x1F;
    m.hear(&(1..=1180).collect::<Vec<_>>());
    m.run(155 * MS).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP).unwrap() & 0x1F, sent);
    m.run(5 * MS).unwrap();
    assert_eq!(audio_answer(&mut m), (sent + 1, vec![0, 0x37, 0, 3, 0, 0, 0x0A, 0]));
    // 100 samples were missing; the second block begins with number 61
    let mut sample = |n: u32| m.cpu.bus_mut().read16(0x19F0_E000 + 2 * n).unwrap();
    assert_eq!([0, 99, 100, 160, 1279, 1280].map(&mut sample), [0, 0, 1, 61, 1180, 0]);
}

/// The messages the phone got from the DSP since the last call, without header.
fn dsp_received(m: &mut RapMachine) -> Vec<(u8, Vec<u8>)> {
    let messages = std::mem::take(&mut m.dsp.lock().unwrap().messages);
    messages.into_iter().filter(|d| !d.to_dsp).map(|d| (d.bytes[3], d.bytes[9..].to_vec())).collect()
}

/// Send a short message as resource `resource` and let the DSP answer.
fn dsp_say(m: &mut RapMachine, n: u32, resource: u8, body: &[u8]) {
    let mut bytes = vec![0x12, 0x7C, 0, resource, 0, body.len() as u8 + 3, 0, 0x43, 1];
    bytes.extend(body);
    bytes.resize(14, 0);
    let mut cell = [0; 16];
    cell[..10].copy_from_slice(&bytes[..10]);
    cell[11] = 4;
    cell[12..].copy_from_slice(&bytes[10..]);
    let taken = m.cpu.bus_mut().read32(FROM_DSP).unwrap() & 0x1F;
    dsp_send(m, n, taken, &cell);
    m.run(3 * MS).unwrap();
}

#[test]
fn the_fake_sim_is_asked_for_until_the_phone_agrees() {
    let mut m = dsp_machine();
    m.insert_fake_sim();
    dsp_send(&mut m, 0, 0, &DSP_HELLO);
    m.run(3 * MS).unwrap();
    dsp_received(&mut m);
    let ask = (0x48, vec![0xBE, 0x25, 0, 2, 0]);
    dsp_say(&mut m, 1, 0xE6, &[0xF0, 0x15, 1]);
    assert_eq!(dsp_received(&mut m), [(0xE6, vec![0xF0, 0x16, 0]), ask.clone()]);
    m.run(100 * MS).unwrap();
    assert_eq!(dsp_received(&mut m), [], "no answer yet");
    dsp_say(&mut m, 2, 0x48, &[0xF0, 0x14, 0xBE, 0, 0]);
    assert_eq!(dsp_received(&mut m), []);
    m.run(20 * MS).unwrap();
    assert_eq!(dsp_received(&mut m), [ask]);
    dsp_say(&mut m, 3, 0x48, &[0xBF, 0x25, 0x3D]);
    dsp_say(&mut m, 4, 0xE6, &[0xF0, 0x15, 0]);
    m.run(100 * MS).unwrap();
    assert_eq!(dsp_received(&mut m), [(0xE6, vec![0xF0, 0x16, 0])], "asked for once");
}

#[test]
fn the_phone_moves_its_clock_when_the_host_asks() {
    let mut m = dsp_machine();
    m.cbus.lock().unwrap().set_rtc([0x25, 0xC22, 0x7D, 0]); // 12:34:37, no alarm
    assert_eq!(m.advance_clock(72000), ClockAdvance::Pending);
    assert_eq!(m.saved().1[..2], [0x125, 0x822], "a phone saved now has them");
    dsp_send(&mut m, 0, 0, &DSP_HELLO);
    m.run(3 * MS).unwrap();
    dsp_received(&mut m);
    dsp_say(&mut m, 1, 0xE6, &[0xF0, 0x15, 1]);
    assert_eq!(dsp_received(&mut m)[1..], [(0x19, vec![0x0A])], "once it has started");

    // 2010-12-25 12:34:37, as a long message
    let time = [0x0B, 1, 2, 1, 0x0C, 1, 3, 7, 0xDA, 12, 25, 12, 34, 37, 0, 4, 4, 1, 0];
    let message = [&[0x12, 0x7C, 0, 0x19, 0, 22, 0, 0x33, 1], &time[..]].concat();
    m.write_ram(0x1800_0100, &message);
    let mut cell = [0; 16];
    cell[..10].copy_from_slice(&message[..10]);
    cell[10..].copy_from_slice(&[0, 6, 0, 1, 0, 8]);
    dsp_send(&mut m, 2, 1, &cell);
    m.run(3 * MS).unwrap();
    assert_eq!(dsp_received(&mut m), [(0x19, vec![0x19, 0, 8])]);
    dsp_say(&mut m, 3, 0x19, &[0x1A, 9, 0]);
    // the answer, 26 bytes long with header, goes through the shared memory
    let set = vec![1, 0, 1, 1, 0x0C, 1, 3, 7, 0xDA, 12, 26, 8, 34, 37, 0];
    assert_eq!(dsp_received(&mut m), [(0x19, set)]);
    assert_eq!(m.clock_advance(), ClockAdvance::Pending);
    dsp_say(&mut m, 4, 0x19, &[2, 1, 0]);
    assert_eq!(m.clock_advance(), ClockAdvance::Done { seconds: 72000, missed: None });
    assert!(m.settling());
    assert_eq!(m.saved().1[..2], [0x125, 0x822], "the chip has not been set yet");
}

#[test]
#[should_panic = "without a SIM"]
fn there_is_no_network_without_a_sim() {
    dsp_machine().start_network(Network::default());
}

#[test]
fn a_search_finds_the_network_only_if_there_is_one() {
    for on in [false, true] {
        let mut m = dsp_machine();
        m.insert_fake_sim();
        if on {
            m.start_network(Network::default());
        }
        dsp_send(&mut m, 0, 0, &DSP_HELLO);
        m.run(3 * MS).unwrap();
        dsp_received(&mut m);
        dsp_say(&mut m, 1, 0xF0, &[0x55, 3, 0]);
        let found = (0xF0, vec![0x8B, 0, 0x30, 0, 20, 0, 0xC4, 0, 0, 0, 0x80]);
        assert_eq!(dsp_received(&mut m), Vec::from_iter(on.then_some(found)));
    }
}

#[test]
fn dsp_waits_while_its_ring_is_full() {
    let mut m = dsp_machine();
    m.cpu.bus_mut().write32(FROM_DSP, 16).unwrap(); // 16 sent, none taken
    dsp_send(&mut m, 0, 0, &DSP_HELLO);
    m.run(3 * MS).unwrap();
    assert_eq!(pending(&mut m), u32::MAX);
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP), Ok(0x0001_0010));
    m.cpu.bus_mut().write32(TO_DSP, (1 << 16) | 1).unwrap(); // the CPU takes one
    m.run(MS).unwrap();
    assert_eq!(pending(&mut m), 19);
    assert_eq!(m.cpu.bus_mut().read32(FROM_DSP), Ok(0x0001_0011));
}

/// A card's content that the test can look at while the phone has it. Blocks above its end
/// are zero and cannot be written.
#[derive(Clone)]
struct Disk {
    blocks: u64,
    data: Arc<Mutex<Vec<u8>>>,
}

impl Disk {
    fn new(blocks: u64) -> Self {
        let data = (0..64 * BLOCK).map(|i| (i % 251) as u8).collect();
        Disk { blocks, data: Arc::new(Mutex::new(data)) }
    }

    fn part(&self, start: usize, len: usize) -> Vec<u8> {
        self.data.lock().unwrap()[start * BLOCK..][..len].to_vec()
    }
}

impl BlockDevice for Disk {
    fn blocks(&self) -> std::io::Result<u64> {
        Ok(self.blocks)
    }

    fn read(&mut self, block: u64, out: &mut [u8]) -> std::io::Result<()> {
        out.fill(0);
        let data = self.data.lock().unwrap();
        if let Some(from) = data.get(block as usize * BLOCK..) {
            let len = out.len().min(from.len());
            out[..len].copy_from_slice(&from[..len]);
        }
        Ok(())
    }

    fn write(&mut self, block: u64, bytes: &[u8]) -> std::io::Result<()> {
        let at = block as usize * BLOCK;
        self.data.lock().unwrap().get_mut(at..at + bytes.len()).ok_or(std::io::ErrorKind::StorageFull)?.copy_from_slice(bytes);
        Ok(())
    }
}

const CARD: u32 = 0x2003_2700;
const CARD_STATUS: u32 = CARD + 0x10;
const CARD_DATA: u32 = CARD + 0x20;

/// Send a command as 0xF02EDDEC does. The controller's status, and the first 32 bits of the
/// answer.
fn card_command(m: &mut RapMachine, command: u32, argument: u32) -> (u32, u32) {
    let bus = m.cpu.bus_mut();
    for (reg, v) in [(0x10, 0xFFFF), (0x04, argument & 0xFFFF), (0x08, argument >> 16), (0, command)] {
        bus.write32(CARD + reg, v).unwrap();
    }
    let answer = bus.read32(CARD + 0x5C).unwrap() << 16 | bus.read32(CARD + 0x58).unwrap();
    (bus.read32(CARD_STATUS).unwrap() & 0xFF, answer)
}

/// Start a card as the firmware does, and prepare for `blocks` blocks of data.
fn start_card(m: &mut RapMachine, blocks: u32) {
    card_command(m, 0x0040, 0);
    assert_eq!(card_command(m, 0x1408, 0x1AA), (1, 0x1AA));
    card_command(m, 0x2137, 0);
    assert_eq!(card_command(m, 0x1329, 0xC001_8000).1 >> 31, 1, "awake");
    card_command(m, 0x1202, 0);
    let (_, address) = card_command(m, 0x2603, 0);
    assert_eq!(card_command(m, 0x2907, address & 0xFFFF_0000).0, 0x11);
    let bus = m.cpu.bus_mut();
    bus.write32(CARD + 0x24, BLOCK as u32 - 1).unwrap();
    bus.write32(CARD + 0x28, blocks - 1).unwrap();
}

fn card_machine(disk: &Disk, read_only: bool) -> RapMachine {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[(0x1800_0000, 0x2000)]);
    m.insert_card(Box::new(disk.clone()), read_only).unwrap();
    start_card(&mut m, 2);
    m
}

/// The card's status without errors: selected, ready for data.
const CARD_READY: u32 = 0x900;

#[test]
fn a_card_moves_data_by_dma_in_both_directions() {
    // above 2 GB the argument counts blocks, below it bytes
    for (size, unit) in [(1 << 23, 1), (1 << 17, BLOCK as u32)] {
        let disk = Disk::new(size);
        let mut m = card_machine(&disk, false);
        let channel = |m: &mut RapMachine, source, dest| {
            let bus = m.cpu.bus_mut();
            for (offset, v) in [(0x0C, 0), (0x10, 0), (0x14, source), (0x1C, 16), (0x20, dest), (0x28, 16), (0x2C, 511), (0x08, 2)] {
                bus.write32(0x2004_0C00 + offset, v).unwrap();
            }
        };
        // DMA starts first, as 0xF02EE0C4 does it
        m.cpu.bus_mut().write32(CARD + 0x2C, 0x8000).unwrap();
        channel(&mut m, CARD_DATA, 0x1800_1000);
        assert_eq!(card_command(&mut m, 0xB112, 3 * unit), (1, CARD_READY));
        m.run(MS).unwrap();
        assert_eq!(m.cpu.bus_mut().read32(CARD_STATUS), Ok(9), "all data");
        let mut ram = vec![0; 2 * BLOCK];
        m.cpu.bus_mut().read_block(0x1800_1000, &mut ram).unwrap();
        assert_eq!(ram, disk.part(3, 2 * BLOCK));

        m.cpu.bus_mut().write32(CARD + 0x2C, 0x80).unwrap();
        channel(&mut m, 0x1800_1000, CARD_DATA);
        assert_eq!(card_command(&mut m, 0x3119, 9 * unit), (1, CARD_READY));
        m.run(MS).unwrap();
        assert_eq!(m.cpu.bus_mut().read32(CARD_STATUS), Ok(0x19), "all data, and the card is done");
        assert_eq!(disk.part(9, 2 * BLOCK), ram);
        assert_ne!(disk.part(8, BLOCK), ram[..BLOCK]);
    }
}

#[test]
fn a_card_taken_out_keeps_the_whole_blocks_and_times_out() {
    let disk = Disk::new(1 << 23);
    let mut m = card_machine(&disk, false);
    let before = disk.part(1, BLOCK);
    // without DMA, 32 halfwords for each interrupt
    m.cpu.bus_mut().write32(CARD + 0x2C, 0x1F1F).unwrap();
    m.cpu.bus_mut().write32(CARD + 0x14, 0xC00).unwrap();
    m.cpu.bus_mut().write32(0x4000_000C, 139).unwrap();
    card_command(&mut m, 0x3119, 0);
    assert_eq!(pending(&mut m), 139, "wants data");
    for _ in 0..BLOCK / 2 + 100 {
        m.cpu.bus_mut().write16(CARD_DATA, 0xABCD).unwrap();
    }
    assert!(m.remove_card().is_some());
    assert_eq!(m.cpu.bus_mut().read32(CARD_STATUS), Ok(0x21), "data timeout");
    assert_eq!(disk.part(0, BLOCK), [0xCD, 0xAB].repeat(BLOCK / 2));
    assert_eq!(disk.part(1, BLOCK), before, "half a block does not count");
    assert_eq!(card_command(&mut m, 0x210D, 1 << 16).0, 0x80, "nobody answers");

    // the next card starts from the beginning
    let next = Disk::new(1 << 23);
    m.insert_card(Box::new(next.clone()), false).unwrap();
    assert_eq!(card_command(&mut m, 0x210D, 1 << 16).0, 0x80);
    start_card(&mut m, 1);
    card_command(&mut m, 0xB111, 5);
    let read: Vec<u8> = (0..BLOCK / 2).flat_map(|_| m.cpu.bus_mut().read16(CARD_DATA).unwrap().to_le_bytes()).collect();
    assert_eq!(read, next.part(5, BLOCK));
    assert_eq!(m.cpu.bus_mut().read32(CARD_STATUS), Ok(9));
}

#[test]
fn a_card_refuses_writes_when_protected_and_blocks_it_does_not_have() {
    let disk = Disk::new(1 << 23);
    let mut m = card_machine(&disk, true);
    let before = disk.part(0, 64 * BLOCK);
    assert_eq!(card_command(&mut m, 0x3118, 0).1, CARD_READY | 1 << 26, "write protected");
    for command in [0x2120, 0x2121, 0x2926] {
        card_command(&mut m, command, 0); // erase block 0
    }
    m.cpu.bus_mut().write16(CARD_DATA, 0xABCD).unwrap();
    assert_eq!(disk.part(0, 64 * BLOCK), before);
    assert_eq!(card_command(&mut m, 0xB112, (1 << 23) - 1).1 >> 31, 1, "the second block is past the end");
    m.remove_card();

    // the host fails: the phone hears about it with the next command
    let mut m = card_machine(&disk, false);
    card_command(&mut m, 0x3118, 100);
    for _ in 0..BLOCK {
        m.cpu.bus_mut().write16(CARD_DATA, 0).unwrap();
    }
    assert_eq!(card_command(&mut m, 0x210D, 1 << 16).1, CARD_READY | 1 << 19);
    assert_eq!(card_command(&mut m, 0x210D, 1 << 16).1, CARD_READY);
}

/// The size as the firmware calculates it, 0xF0185340 to 0xF018538E.
fn card_blocks(csd: [u32; 4]) -> u32 {
    if csd[0] >> 30 != 0 {
        return ((csd[1] << 16 | csd[2] >> 16) + 1) << 10;
    }
    let size = (csd[1] & 0x3FF) << 2 | csd[2] >> 30;
    (size + 1) << ((csd[2] >> 15 & 7) + (csd[1] >> 16 & 0xF) + 2) >> 9
}

#[test]
fn a_card_tells_the_firmware_its_size_and_that_it_can_write() {
    // 512 KB, 1 GB, 1 GB and a bit, 2 GB, more, 32 GB
    for blocks in [1 << 10, 1 << 21, (1 << 21) + 1024, 1 << 22, (1 << 22) + 1024, 1 << 26] {
        for read_only in [false, true] {
            let mut m = machine(vec![], &[]);
            // an incomplete unit at the end is left out
            let extra = if blocks < 1 << 26 { 1023 } else { 0 };
            m.insert_card(Box::new(Disk::new(blocks + extra)), read_only).unwrap();
            for (command, argument) in [(0x40, 0), (0x1408, 0x1AA), (0x2137, 0), (0x1329, 0xC001_8000), (0x1202, 0), (0x2603, 0)] {
                card_command(&mut m, command, argument);
            }
            card_command(&mut m, 0x2209, 1 << 16);
            let mut half = |i: u32| m.cpu.bus_mut().read32(CARD + 0x40 + 4 * i).unwrap();
            let csd = [7, 5, 3, 1].map(|i| half(i) << 16 | half(i - 1));
            assert_eq!(u64::from(card_blocks(csd)), blocks);
            // 0xF018510E: writing and erasing are there, no write protection
            assert_eq!(csd[1] >> 24 & 3, 3);
            assert_eq!(csd[3] & 0x3000 != 0, read_only);
        }
    }
    let mut m = machine(vec![], &[]);
    for blocks in [1023, (1 << 26) + 1024] {
        assert!(m.insert_card(Box::new(Disk::new(blocks)), false).is_err());
    }
}

/// Keeps the blocks that were written.
struct Sparse(u64, std::collections::BTreeMap<u64, Vec<u8>>);

impl BlockDevice for Sparse {
    fn blocks(&self) -> std::io::Result<u64> {
        Ok(self.0)
    }

    fn read(&mut self, _: u64, _: &mut [u8]) -> std::io::Result<()> {
        unreachable!("a new card has nothing to read")
    }

    fn write(&mut self, block: u64, data: &[u8]) -> std::io::Result<()> {
        assert!(block < self.0);
        self.1.insert(block, data.to_vec());
        Ok(())
    }
}

#[test]
fn a_new_card_is_fat32_at_every_size() {
    for mb in [40, 64, 512, 2048, 4096, 32768] {
        let mut card = Sparse(mb << 11, Default::default());
        format_fat32(&mut card, 1).unwrap();
        assert!(card.1.len() < 10, "the image stays sparse");
        let boot = &card.1[&8192];
        let word = |at: usize| u32::from_le_bytes(boot[at..at + 4].try_into().unwrap());
        let (cluster, size, fat) = (u32::from(boot[13]), word(32), word(36));
        assert_eq!(u64::from(size) + 8192, mb << 11);
        let clusters = (size - 32 - 2 * fat) / cluster;
        assert!((65525..0x0FFF_FFF5).contains(&clusters), "{mb} MB: {clusters}");
        assert!(fat * 128 >= clusters + 2, "{mb} MB: the FAT covers all clusters");
        assert!(card.1.contains_key(&u64::from(8192 + 32 + fat)), "the second FAT");
    }
    assert!(format_fat32(&mut Sparse(30 << 11, Default::default()), 1).is_err());
}

const USB: u32 = 0x2003_6600;

/// A computer that does one step whenever the phone is ready for it.
#[derive(Default)]
struct Steps {
    /// To the phone: an endpoint and a packet.
    send: Vec<(u8, Vec<u8>)>,
    request: Option<[u8; 8]>,
    /// Fetch from this endpoint until a packet is short.
    fetch: Option<u8>,
    got: Vec<u8>,
    seen: bool,
}

impl UsbHost for Steps {
    fn poll(&mut self, _: Duration, phone: &mut dyn UsbDevice) {
        self.seen = phone.connected();
        if self.request.is_some_and(|r| phone.setup(r) == Answer::Done) {
            self.request = None;
        }
        if self.send.first().is_some_and(|(e, p)| phone.send(*e, p) == Answer::Done) {
            self.send.remove(0);
        }
        if let Some(endpoint) = self.fetch {
            let before = self.got.len();
            if phone.receive(endpoint, &mut self.got) == Answer::Done && self.got.len() - before < 64 {
                self.fetch = None;
            }
        }
    }
}

/// The phone with its cable in and its pull-up on, as 0xF01A66D4 and 0xF01A815E leave it.
fn usb_machine() -> (RapMachine, Arc<Mutex<Steps>>) {
    let mut m = machine(vec![record(ENTRY_FLASH, &[0xEAFF_FFFE])], &[(0x1800_0000, 0x4_0000)]);
    let computer = Arc::new(Mutex::new(Steps::default()));
    m.plug_usb(computer.clone());
    m.run(MS).unwrap();
    assert!(!computer.lock().unwrap().seen, "the phone has not looked at the cable yet");
    let bus = m.cpu.bus_mut();
    for line in [0, 217, 153, 154] {
        bus.write32(0x4000_000C, line).unwrap();
    }
    bus.write32(0x2003_0718, 2 << 6 | 0x20 | 2).unwrap(); // BETTY register 2
    assert_eq!(bus.read32(0x2003_0720).unwrap() & 1, 1, "power from the computer");
    bus.write32(0x2003_0720, 1).unwrap();
    bus.write32(0x2003_071C, 2 << 6 | 1).unwrap();
    for (reg, v) in [(0x28, 0xB9), (0x10C, 1 << 18), (0x30, 8), (0x18, 1)] {
        bus.write32(USB + reg, v).unwrap();
    }
    m.run(MS).unwrap();
    assert!(computer.lock().unwrap().seen);
    (m, computer)
}

#[test]
fn usb_requests_reach_the_firmware_except_the_address() {
    let (mut m, computer) = usb_machine();
    {
        let mut c = computer.lock().unwrap();
        (c.request, c.fetch) = (Some([0, 5, 9, 0, 0, 0, 0, 0]), Some(0));
    }
    m.run(MS).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(USB + 0x20), Ok(7), "addressed");
    assert_eq!(m.cpu.bus_mut().read32(USB + 0x30), Ok(8));
    assert_eq!(pending(&mut m), 153);
    m.cpu.bus_mut().write32(USB + 0x30, 8).unwrap();

    computer.lock().unwrap().request = Some([0x80, 6, 0, 1, 0, 0, 18, 0]);
    computer.lock().unwrap().fetch = Some(0);
    m.run(MS).unwrap();
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.read32(USB + 0x30), Ok(4));
    bus.write32(USB + 4, 0x40).unwrap();
    let request: Vec<u8> = (0..8).map(|_| bus.read8(USB + 8).unwrap()).collect();
    assert_eq!(request, [0x80, 6, 0, 1, 0, 0, 18, 0]);
    // answer with 3 bytes: one halfword and one byte
    bus.write32(USB + 4, 0x30).unwrap();
    bus.write16(USB + 8, 0x0112).unwrap();
    bus.write8(USB + 8, 0x77).unwrap();
    bus.write32(USB + 0xC, 4).unwrap();
    m.run(MS).unwrap();
    assert_eq!(computer.lock().unwrap().got, [0x12, 1, 0x77]);
    assert_eq!(m.cpu.bus_mut().read32(USB + 0x30), Ok(1), "sent");

    // The cable goes. The computer knows at once. The phone finds itself suspended first, and then
    // without power: the other way round its firmware gets stuck.
    m.cpu.bus_mut().write32(USB + 0x30, 1).unwrap();
    m.unplug_usb();
    assert!(!computer.lock().unwrap().seen);
    assert_eq!(pending(&mut m), u32::MAX);
    // another computer has to wait until the phone has noticed
    m.plug_usb(computer.clone());
    m.run(5 * MS).unwrap();
    assert_eq!(m.cpu.bus_mut().read32(USB + 0x20), Ok(0x17), "suspended");
    assert_eq!(pending(&mut m), 153);
    m.cpu.bus_mut().write32(USB + 0x30, 8).unwrap();
    m.run(10 * MS).unwrap();
    assert_eq!(pending(&mut m), 217);
    assert!(!computer.lock().unwrap().seen);
    m.cpu.bus_mut().write32(0x2003_0720, 1).unwrap();
    m.run(100 * MS).unwrap();
    assert!(computer.lock().unwrap().seen);
}

#[test]
fn usb_data_goes_through_the_fifo_or_dma() {
    let (mut m, computer) = usb_machine();
    // endpoint 8 without DMA, 65 bytes: a full packet and a short one
    let data: Vec<u8> = (0..65).collect();
    computer.lock().unwrap().send = data.chunks(64).map(|p| (8, p.to_vec())).collect();
    m.run(MS).unwrap();
    assert_eq!(pending(&mut m), u32::MAX, "the endpoint is not enabled");
    let mut got = Vec::new();
    for size in [64, 1] {
        m.cpu.bus_mut().write32(USB + 4, 0x28).unwrap();
        m.cpu.bus_mut().write32(USB + 0xC, 4).unwrap();
        m.run(MS).unwrap();
        assert_eq!(pending(&mut m), 154);
        let bus = m.cpu.bus_mut();
        assert_eq!(bus.read32(USB + 0x34).unwrap() >> 8 & 0xF, 8);
        assert_eq!(bus.read32(USB + 0x14), Ok(size));
        got.extend((0..size).map(|_| bus.read8(USB + 8).unwrap()));
        bus.write32(USB + 0x30, 0x20).unwrap();
    }
    assert_eq!(got, data);

    // DMA to the computer as 0xF01A6020 does it: 64 KB, then 3 bytes
    let channel = |m: &mut RapMachine, source, dest, units: u32| {
        for (offset, v) in [(0x0C, 0), (0x10, 0), (0x14, source), (0x1C, 8), (0x20, dest), (0x28, 8), (0x2C, units - 1), (0x08, 2)] {
            m.cpu.bus_mut().write32(0x2004_0C00 + offset, v).unwrap();
        }
    };
    let data: Vec<u8> = (0..65536 + 3).map(|i| (i % 249) as u8).collect();
    m.write_ram(0x1800_1000, &data);
    m.cpu.bus_mut().write32(USB + 0x44, 1).unwrap();
    computer.lock().unwrap().got.clear();
    computer.lock().unwrap().fetch = Some(1);
    for (from, size, start) in [(0, 65536, 0x4000), (65536, 3, 0xC003)] {
        channel(&mut m, 0x1800_1000 + from, USB + 0x48, size + 2);
        m.cpu.bus_mut().write32(USB + 0x50, start).unwrap();
        m.run(100 * MS).unwrap();
        assert_eq!(m.cpu.bus_mut().read32(USB + 0x30), Ok(0x400));
        assert_eq!(pending(&mut m), 154, "and no interrupt from the DMA controller: 2 bytes are left");
        m.cpu.bus_mut().write32(USB + 0x30, 0x400).unwrap();
    }
    assert!(computer.lock().unwrap().got == data);

    // DMA from the computer, ended early by a short packet
    channel(&mut m, USB + 0x48, 0x1802_0000, 514);
    for (reg, v) in [(0x40, 1), (0x60, 7), (4, 0x21), (0xC, 4)] {
        m.cpu.bus_mut().write32(USB + reg, v).unwrap();
    }
    computer.lock().unwrap().send = data[..100].chunks(64).map(|p| (1, p.to_vec())).collect();
    m.run(MS).unwrap();
    let bus = m.cpu.bus_mut();
    assert_eq!(bus.read32(USB + 0x30), Ok(0x100));
    assert_eq!(bus.read32(0x2004_0C2C), Ok(513 - 100), "0xF01A628C calculates the length from this");
    let mut got = [0; 100];
    bus.read_block(0x1802_0000, &mut got).unwrap();
    assert_eq!(got, data[..100]);
}
