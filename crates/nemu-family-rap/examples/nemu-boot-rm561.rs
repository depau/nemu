//! Lockup-discovery boot of RM-561 v09.98 (docs/architecture.md § Lockup
//! discovery). Runs from reset until something stops the firmware, applies the
//! documented fix for that stop if there is one, and starts over.
//!
//! `cargo run --release --example nemu-boot-rm561 [path/to/rm561__09.98.mcusw]`

use std::process::ExitCode;

use nemu_cpu_arm926::{uc_error, Reg, RegisterARM};
use nemu_family_rap::{nor_from_fpsx, RapMachine, Region, ENTRY};
use nemu_firmware::load_fpsx;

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
    (0x0800_0000, 0x4000, "[M] IRAM, porting inventory 2.2 boot tag 5"),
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

    let mut ram = Vec::new();
    for iteration in 1..=MAX_ITERATIONS {
        println!("iteration {iteration}: reset, entry 0x{ENTRY:08X}, {} RAM window(s)", ram.len());
        let mut m = RapMachine::new(nor.clone(), &ram);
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
