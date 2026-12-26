//! Lockup-discovery boot of RM-561 v09.98 (docs/architecture.md § Lockup
//! discovery). Runs from reset until something stops the firmware, applies the
//! documented fix for that stop if there is one, and starts over.
//!
//! `cargo run --release --example nemu-boot-rm561 [path/to/rm561__09.98.mcusw]`

use std::process::ExitCode;
use std::rc::Rc;

use nemu_cpu_arm926::{uc_error, Reg, RegisterARM};
use nemu_family_rap::{
    bootinfo::{build_image_table, BootInfoBuilder, ImageEntry},
    nor_from_fpsx, RapMachine, Region, ENTRY, MCUSW_BASE,
};
use nemu_firmware::load_fpsx;

/// Boot-info layout in IRAM, mirroring the working lori47 harness geometry
/// (default_cfg in research/rm561-2700/boot.py): tags above the image table,
/// the small images below it, so their entry offsets stay negative and the
/// firmware's image-span identity map covers only the DSP0 window.
const TAGS: u32 = 0x0802_3800;
const IMGTAB: u32 = 0x0801_4000;
const PASUBTOC: u32 = 0x0800_4800; // IMGTAB - 0xF800, size 0xEA40
const PAPUBKEYS: u32 = 0x0801_3300; // IMGTAB - 0xD00, size 0x600
const NOR_DATA_CF: u32 = 0x0801_3900; // IMGTAB - 0x700, size 0x4C0

/// The boot info this stand-in boot loader hands the firmware (r2 at entry):
/// the tag list and the image table, plus RAM copies of the small images
/// (their flash sources: PASUBTOC 0x492C0, PAPUBKEYS 0x582C0, NOR_DATA_CF
/// 0x592C0) \[M, lori47 default_cfg\].
struct BootInfo {
    tags: Vec<u8>,
    image_table: Vec<u8>,
    copies: Vec<(u32, Vec<u8>)>,
}

/// Build the boot-info tag list and image table for RM-561 \[M, lori47
/// default_cfg; payload layouts verified against the firmware walkers\].
fn build_boot_info(nor: &[u8]) -> BootInfo {
    let image_entries = [
        // MCUSW runs in place at 0xF0100000 [M]
        ImageEntry::new(MCUSW_BASE.wrapping_sub(IMGTAB), 0x0115_2000, 0, 0, "MCUSW"),
        // RAM copies below the table [M, lori47: images placed in RAM and
        // the table pointing there]
        ImageEntry::new(PASUBTOC.wrapping_sub(IMGTAB), 0xEA40, 0, 0, "PASUBTOC"),
        ImageEntry::new(PAPUBKEYS.wrapping_sub(IMGTAB), 0x600, 0, 0, "PAPUBKEYS"),
        ImageEntry::new(NOR_DATA_CF.wrapping_sub(IMGTAB), 0x4C0, 0, 0, "NOR_DATA_CF"),
        // DSP0 read from the NOR linear window [M, lori47: ("DSP0",
        // 0xC1380000, 0x18B480)]
        ImageEntry::new(0xC138_0000u32.wrapping_sub(IMGTAB), 0x18_B480, 0, 0, "DSP0"),
        // No terminator entry: the lori47 table has none, every name the
        // firmware looks up exists, and a fake one distorts the image-span
        // identity map.
    ];

    let mut builder = BootInfoBuilder::new();
    // Tag order and payloads from the working lori47 default_cfg
    builder.power_on_reason(1);
    builder.image_table(IMGTAB);
    builder.iram(0x4000, 0x0800_0000);
    builder.sdram(0x0200_0000, 0x1800_0000);
    builder.reserved_sdram(0x10_0000, 0x19E0_0000);
    builder.reserved_region(0x10_0000, 0x19F0_0000);
    builder.nor_bank(0x4000_0000, 0, 0xEC, 0x220C);
    builder.nor_subregion(0x0115_2000, 0x3010_0000); // -> VA 0xF0100000
    builder.nor_subregion(0x0300_0000, 0x0100_0000); // -> VA 0xC1000000
    builder.end();

    let flash = |addr: u32, size: u32| nor[addr as usize..(addr + size) as usize].to_vec();
    BootInfo {
        tags: builder.build(),
        image_table: build_image_table(&image_entries),
        copies: vec![
            (PASUBTOC, flash(0x492C0, 0xEA40)),
            (PAPUBKEYS, flash(0x582C0, 0x600)),
            (NOR_DATA_CF, flash(0x592C0, 0x4C0)),
        ],
    }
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
    let timers = m.timers.lock().unwrap();
    println!(
        "  IRQs delivered {}, INTC pending {:?}, timer-44 compare 0x{:X} flag {}",
        m.irq_count,
        m.intc.lock().unwrap().pending(),
        timers.compare,
        timers.int_flag,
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
    let (nor, boot): (Rc<[u8]>, BootInfo) = match load_fpsx(&bytes)
        .map_err(|e| e.to_string())
        .and_then(|i| {
            let nor = nor_from_fpsx(&i).map_err(|e| e.to_string())?;
            let boot = build_boot_info(&nor);
            Ok((nor, boot))
        })
    {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("error: {path}: {e}");
            return ExitCode::FAILURE;
        }
    };

    println!(
        "boot info: {} bytes of tags + {} bytes of image table + 3 RAM image copies",
        boot.tags.len(),
        boot.image_table.len()
    );

    // IRAM is the first RAM we need; boot info goes there
    const IRAM_BASE: u32 = 0x0800_0000;
    const IRAM_SIZE: u32 = 0x100000; // 1MB max per porting inventory

    let mut ram = Vec::new();

    for iteration in 1..=MAX_ITERATIONS {
        println!("iteration {iteration}: reset, entry 0x{ENTRY:08X}, {} RAM window(s)", ram.len());
        let mut m = RapMachine::new(nor.clone(), &ram);

        // Once IRAM is mapped, write the boot info and set r2 (every
        // iteration: each reset builds a fresh machine and RAM)
        if ram.iter().any(|&(base, size)| base == IRAM_BASE && size >= IRAM_SIZE) {
            m.write_ram(TAGS, &boot.tags);
            m.write_ram(IMGTAB, &boot.image_table);
            for (addr, data) in &boot.copies {
                m.write_ram(*addr, data);
            }
            // R2 is register 68 (R0=66, R1=67, R2=68)
            m.reg_write(68, TAGS).unwrap();

            println!("  boot info written to IRAM: tags at 0x{TAGS:08X}, image table at 0x{IMGTAB:08X}");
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
