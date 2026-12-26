use nemu_cpu_arm926::uc_error;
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
    assert_eq!(bus.read32(0x2004_0490), Ok(u32::MAX));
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
fn calibration_timer_returns_nonzero() {
    // Calibration timer at PA 0x20040480 should return non-zero at counter (+0x10) and latch (+0x14)
    // Evidence: porting inventory notes "calibration timer VA 0xFFD40480 / PA 0x20040480,
    // counter +0x10, latch +0x14"
    // The timer peripheral is at base 0x20040000, so calibration timer is at offset 0x480
    // Counter is at offset 0x480+0x10=0x490, latch at 0x480+0x14=0x494 from base
    let mut m = machine(vec![], &[]);
    let bus = m.cpu.bus_mut();
    
    // Counter register
    assert_eq!(bus.read32(0x2004_0490), Ok(0xFFFF_FFFF), "counter returns non-zero");
    
    // Latch register
    assert_eq!(bus.read32(0x2004_0494), Ok(0xFFFF_FFFF), "latch returns non-zero");
    
    // Other registers in the calibration timer block return 0 and log the access
    assert_eq!(bus.read32(0x2004_0480), Ok(0), "unknown register returns 0");
    
    let log = m.mmio.lock().unwrap();
    assert!(log.contains_key(&(0x2004_0480, false)), "access was logged");
}
