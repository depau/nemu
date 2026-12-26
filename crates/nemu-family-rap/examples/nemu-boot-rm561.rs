//! Lockup-discovery boot of RM-561 v09.98 (docs/architecture.md § Lockup
//! discovery). Runs from reset until something stops the firmware, applies the
//! documented fix for that stop if there is one, and starts over.
//!
//! `cargo run --release --example nemu-boot-rm561 [path/to/rm561__09.98.mcusw]`

use std::process::ExitCode;

use nemu_cpu_arm926::{uc_error, Reg, RegisterARM};
use nemu_family_rap::{
    bootinfo::{build_image_table, BootInfoBuilder, ImageEntry},
    nor_from_fpsx, RapMachine, Region, ENTRY, MCUSW_FLASH,
};
use nemu_firmware::load_fpsx;

/// Build the boot-info tag list and image table for RM-561.
///
/// Returns the tag list bytes and the image table bytes.
/// The tag list is placed in RAM and r2 points to it.
fn build_boot_info() -> (Vec<u8>, Vec<u8>) {
    // Build the image table first (it lives in RAM, pointed to by tag 0x0A)
    let image_entries = [
        // MCUSW: the main firmware image
        ImageEntry::new(
            MCUSW_FLASH,
            0x0115_2000,
            0xF010_0000,
            0xF010_03D0,
            "MCUSW",
        ),
        // PASUBTOC: protocol app sub-TOC
        ImageEntry::new(0x492C0, 0x180, 0xF004_92C0, 0, "PASUBTOC"),
        // PAPUBKEYS: public keys
        ImageEntry::new(0x582C0, 0x600, 0xF005_82C0, 0, "PAPUBKEYS"),
        // DSP0: DSP image
        ImageEntry::new(0x138_0000, 0x18_B480, 0xC138_0000, 0, "DSP0"),
        // NOR_DATA_CF: NOR config data (copied from flash 0x592C0)
        ImageEntry::new(0x592C0, 0x1000, 0xF005_92C0, 0, "NOR_DATA_CF"),
        ImageEntry::terminator(),
    ];
    let image_table = build_image_table(&image_entries);

    // Build the tag list
    let mut builder = BootInfoBuilder::new();

    // NOR bank with Samsung IDs (required or NOR init fails)
    builder.nor_bank(0xEC, 0x220C);

    // IRAM: 16 KB at 0x08000000, mapped to VA 0xFF000000
    builder.iram(0x4000, 0x0800_0000);

    // SDRAM: 32 MB at 0x18000000, mapped to VA 0xD8000000
    builder.sdram(0x0200_0000, 0x1800_0000);

    // NOR subregions for VA calculation:
    // VA = 0xC0000000 + (type8_base - type0_base)
    // MCUSW: base 0x30100000, size 0x01152000 -> VA 0xF0100000
    builder.nor_subregion(0x0115_2000, 0x3010_0000);
    // NOR partition: base 0x01000000, size 0x03000000 -> VA 0xC1000000
    builder.nor_subregion(0x0300_0000, 0x0100_0000);

    // Reserved region (needed for alloc to pass later)
    builder.reserved_region(0x10_0000, 0x19F0_0000);

    // Power-on reason: 1 = power-on reset
    builder.power_on_reason(1);

    // Image table pointer (will point to RAM address after placement)
    // We'll patch this in once we know where the table goes in RAM
    builder.image_table(0); // placeholder, will be updated

    builder.end();

    let mut tags = builder.build();

    // Patch the image table pointer (tag 0x0A payload)
    // Find tag 0x0A and update its payload
    let mut pos = 0;
    while pos + 8 <= tags.len() {
        let tag_type = u32::from_le_bytes([
            tags[pos],
            tags[pos + 1],
            tags[pos + 2],
            tags[pos + 3],
        ]);
        let tag_size = u32::from_le_bytes([
            tags[pos + 4],
            tags[pos + 5],
            tags[pos + 6],
            tags[pos + 7],
        ]);

        if tag_type == 0x0A {
            // Patch the pointer (payload starts at pos+8)
            // Image table will be at 0x08000000 (start of IRAM)
            let image_table_addr = 0x0800_0000u32;
            tags[pos + 8..pos + 12].copy_from_slice(&image_table_addr.to_le_bytes());
            break;
        }

        pos += tag_size as usize;
    }

    (tags, image_table)
}

const FIRMWARE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.mcusw"
);
const CHUNK: usize = 100_000;
const CLEAN_ICOUNT: u64 = 1_000_000;
const MAX_ITERATIONS: usize = 5;
/// A whole chunk inside this few distinct blocks counts as a stall.
const STALL_BLOCKS: usize = 8;

/// RAM the research notes document: (base, size, evidence).
const DOCUMENTED_RAM: [(u32, u32, &str); 2] = [
    (0x0800_0000, 0x100000, "[M] IRAM, porting inventory 2.2 boot tag 5 (1MB max"),
    (0x1800_0000, 0x0200_0000, "[I] SDRAM, porting inventory 2.2 boot tag 4"),
];

/// Why a run ended.
enum Stop {
    Clean,
    Stall,
    Idle,
    Fault(uc_error),
}

fn run(m: &mut RapMachine) -> Stop {
    while m.cpu.icount < CLEAN_ICOUNT {
        let before = m.cpu.icount;
        if let Err(e) = m.run(CHUNK) {
            return Stop::Fault(e);
        }
        if m.cpu.wfi {
            return Stop::Idle;
        }
        println!("  icount {:>8}  pc 0x{:08X}", m.cpu.icount, m.pc());
        // ponytail: a long memset also looks like this; the report shows the
        // blocks, compare registers between chunks if it ever misfires
        if m.cpu.icount - before == CHUNK as u64 && m.trail().len() <= STALL_BLOCKS {
            return Stop::Stall;
        }
    }
    Stop::Clean
}

/// Print the state at the stop; returns the faulting address, if any.
fn report(m: &RapMachine, stop: &Stop) -> Option<u32> {
    let what = match stop {
        Stop::Clean => "clean run, icount limit reached".into(),
        Stop::Stall => "stall: a full chunk in a tight loop".into(),
        Stop::Idle => "wait for interrupt".into(),
        Stop::Fault(e) => format!("fault {e}"),
    };
    let bus = m.bus();
    println!("  stop: {what}");
    println!(
        "  pc 0x{:08X} ({}, {:?}), icount {}",
        m.pc(),
        if m.thumb() { "Thumb" } else { "ARM" },
        bus.classify(m.pc()),
        m.cpu.icount
    );
    let mut addr = None;
    match stop {
        Stop::Fault(uc_error::READ_UNMAPPED | uc_error::WRITE_UNMAPPED) => {
            let a = bus.last_fault.expect("the bus recorded the failing access");
            let kind = a.stored.map_or("load".into(), |v| format!("store of 0x{v:X}"));
            println!("  access: {}-byte {kind} at 0x{:08X} ({:?})", a.size, a.addr, bus.classify(a.addr));
            addr = Some(a.addr);
        }
        Stop::Fault(uc_error::EXCEPTION) => println!(
            "  exception: DFSR 0x{:X} IFSR 0x{:X} FAR 0x{:08X}",
            m.cpu.cp15(5, 0, 0).unwrap(),
            m.cpu.cp15(5, 0, 1).unwrap(),
            m.cpu.cp15(6, 0, 0).unwrap()
        ),
        _ => {}
    }
    let reg = |r: Reg| m.cpu.reg_read(r).unwrap();
    let regs: Vec<String> = (66..=78).map(|i| format!("{:X}", reg(Reg(i)))).collect();
    println!("  r0-r12: {}", regs.join(" "));
    println!(
        "  sp {:08X} lr {:08X} cpsr {:08X} sctlr {:08X}",
        reg(RegisterARM::SP),
        reg(RegisterARM::LR),
        reg(RegisterARM::CPSR),
        m.cpu.cp15(1, 0, 0).unwrap()
    );
    let trail: Vec<String> = m.trail().iter().map(|p| format!("{p:08X}")).collect();
    println!("  recent blocks: {}", trail.join(" "));
    for w in bus.windows.iter().filter(|w| w.loads + w.stores > 0) {
        println!("  {:?} 0x{:08X}+0x{:X}: {} loads, {} stores", w.region(), w.base, w.size, w.loads, w.stores);
    }
    let mmio = m.mmio.lock().unwrap();
    println!("  registers touched: {}", mmio.len());
    for ((a, write), (count, last)) in mmio.iter() {
        let op = if *write { "write" } else { "read" };
        println!("    0x{a:08X} {op:5} x{count}, last 0x{last:X}");
    }
    addr
}

fn main() -> ExitCode {
    let path = std::env::args().nth(1).unwrap_or_else(|| FIRMWARE.into());
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: cannot read firmware {path}: {e}\nnemu ships no firmware; pass the path to rm561__09.98.mcusw");
            return ExitCode::FAILURE;
        }
    };
    let nor = match load_fpsx(&bytes).map_err(|e| e.to_string()).and_then(|i| nor_from_fpsx(&i).map_err(|e| e.to_string())) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("error: {path}: {e}");
            return ExitCode::FAILURE;
        }
    };

    // Build the boot-info tag list and image table once
    let (tags, image_table) = build_boot_info();
    println!(
        "boot info: {} bytes of tags + {} bytes of image table",
        tags.len(),
        image_table.len()
    );

    // IRAM is the first RAM we need; boot info goes there
    const IRAM_BASE: u32 = 0x0800_0000;
    const IRAM_SIZE: u32 = 0x100000; // 1MB max per porting inventory

    let mut ram = Vec::new();
    let mut boot_info_ready = false;

    for iteration in 1..=MAX_ITERATIONS {
        println!("iteration {iteration}: reset, entry 0x{ENTRY:08X}, {} RAM window(s)", ram.len());
        let mut m = RapMachine::new(nor.clone(), &ram);

        // Once IRAM is mapped, write the boot info and set r2
        if !boot_info_ready && ram.iter().any(|&(base, size)| base == IRAM_BASE && size >= IRAM_SIZE) {
            let image_table_addr = IRAM_BASE;
            let tag_list_addr = image_table_addr + image_table.len() as u32;

            m.write_ram(image_table_addr, &image_table);
            m.write_ram(tag_list_addr, &tags);
            // R2 is register 68 (R0=66, R1=67, R2=68)
            m.reg_write(68, tag_list_addr).unwrap();

            println!("  boot info written to IRAM: tags at 0x{tag_list_addr:08X}");
            boot_info_ready = true;
        }

        let stop = run(&mut m);
        let fault = report(&m, &stop);
        let fix = fault
            .filter(|&a| m.bus().classify(a) == Region::Unmapped)
            .and_then(|a| DOCUMENTED_RAM.iter().find(|r| a.wrapping_sub(r.0) < r.1));
        match fix {
            Some(&(base, size, why)) => {
                println!("  fix: map RAM 0x{base:08X}+0x{size:X} ({why})\n");
                ram.push((base, size));
            }
            None => {
                println!("  {}", if matches!(stop, Stop::Clean) { "done" } else { "no documented fix, stopping here" });
                return ExitCode::SUCCESS;
            }
        }
    }
    println!("iteration limit reached");
    ExitCode::SUCCESS
}
