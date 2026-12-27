//! Lockup-discovery boot of RM-561 v09.98 (docs/architecture.md § Lockup
//! discovery). Runs from reset until something stops the firmware and reports
//! the state there; the next model change comes from that report.
//!
//! `cargo run --release --example nemu-boot-rm561 [path/to/rm561__09.98.mcusw [icount limit]]`
//!
//! The other flash files of the package ([`OTHER_FILES`]) must lie beside it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nemu_cpu_arm926::{uc_error, Reg, RegisterARM};
use nemu_family_rap::{
    bootinfo::{rm561_boot_info, RM561_IMAGE_TABLE, RM561_TAGS},
    keypad::Key,
    lcd, nor_from_fpsx, RapMachine, COUNTER_TICK_INSNS, ENTRY,
};
use nemu_firmware::{load_fpsx, FpsxImage};
use nemu_profile::Profile;

const FIRMWARE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.mcusw"
);
const PROFILE: &str = include_str!("../../../docs/models/rm561.kdl");
/// Extensions of the PPM (texts and fonts) and the content image. The package has
/// three content images; this one belongs to product code 0579811 (its .vpl).
const OTHER_FILES: [&str; 2] = ["ppm_mh", "image_mh_blac"];
/// Where the frames go, as `rm561-<name>.ppm`; the last one is `rm561-frame.ppm`.
const FRAMES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target");
const CHUNK: usize = 100_000;
/// Default limit, 37 s of the phone's time. By then Settings > Date and time is open; the
/// home screen is up at 5500 M.
const CLEAN_ICOUNT: u64 = 8_800_000_000;
/// A whole chunk inside this few distinct blocks, without a store to memory
/// (a memset or memcpy makes progress), may be a stall.
const STALL_BLOCKS: usize = 8;
/// It is one if the registers come back to old values within this many
/// instructions (a delay loop counts down).
const STALL_PERIOD: usize = 1000;

/// Keys to press, in order: when, which, and the name of the screen each goes to. That
/// screen is saved first, so there is a frame of every step.
///
/// nemu has no SIM card, so the firmware asks "Start up phone without SIM card?" at 1373 M;
/// the first press is "Accept". The second is "Save" in "Date and time settings". That is
/// on the display before 3300 M, but gets its final theme only by 4400 M. The third opens
/// the main menu, on "Messaging" (5). The arrows then go to 6, 9, 8, 5, 4 and 7, which is
/// "Settings", and in there down to the sixth entry, "Date and time".
const KEYS: [(u64, Key, &str); 16] = [
    (1_500_000_000, Key::CENTRE, "no-sim"),
    (4_800_000_000, Key::CENTRE, "first-date-time"),
    (5_600_000_000, Key::CENTRE, "home"),
    (6_000_000_000, Key::RIGHT, "menu"),
    (6_200_000_000, Key::DOWN, "menu-gallery"),
    (6_400_000_000, Key::LEFT, "menu-media"),
    (6_600_000_000, Key::UP, "menu-life-tools"),
    (6_800_000_000, Key::LEFT, "menu-messaging"),
    (7_000_000_000, Key::DOWN, "menu-web"),
    (7_200_000_000, Key::CENTRE, "menu-settings"),
    (7_500_000_000, Key::DOWN, "submenu"),
    (7_700_000_000, Key::DOWN, "submenu-themes"),
    (7_900_000_000, Key::DOWN, "submenu-tones"),
    (8_100_000_000, Key::DOWN, "submenu-lights"),
    (8_300_000_000, Key::DOWN, "submenu-display"),
    (8_500_000_000, Key::CENTRE, "submenu-date-time"),
];
/// A press of 100 ms.
const KEY_HOLD: u64 = 23_500_000;

/// RAM named by the boot tags: IRAM (tag 5; the window is larger than the
/// tag's 16 KB) and SDRAM (tag 4), which also holds the boot info.
const RAM: [(u32, u32); 2] = [(0x0800_0000, 0x10_0000), (0x1800_0000, 0x0200_0000)];

/// Why a run ended.
enum Stop {
    Clean,
    Stall,
    Idle,
    Fault(uc_error),
}

/// Do pc, CPSR and all registers come back to their current values? If finding out would
/// take until `limit`, the answer is no.
fn loops(m: &mut RapMachine, limit: u64) -> bool {
    let state = |m: &RapMachine| {
        let regs = (66..=78).map(Reg).chain([RegisterARM::SP, RegisterARM::LR, RegisterARM::CPSR]);
        (m.pc(), regs.map(|r| m.cpu.reg_read(r).unwrap()).collect::<Vec<_>>())
    };
    let start = state(m);
    // Two counter ticks, so that a wait on the counter does not look stuck. With
    // IRQs on, the loop may wait for the handler of the next timer (0xF01777A2).
    let irqs_on = m.cpu.reg_read(RegisterARM::CPSR).unwrap() & 0x80 == 0;
    let expiry = m.timers.lock().unwrap().next_expiry().filter(|_| irqs_on);
    let wait = expiry.map_or(0, |t| t.saturating_sub(m.cpu.icount)) + 2 * COUNTER_TICK_INSNS;
    let left = limit.saturating_sub(m.cpu.icount);
    if wait >= left || m.run(wait as usize).is_err() {
        return false;
    }
    // an error here comes back in the next chunk
    let repeats = (0..STALL_PERIOD).any(|_| m.run(1).is_ok() && state(m) == start);
    // stepping left one block in the trail
    repeats && m.run(STALL_PERIOD).is_ok()
}

fn run(m: &mut RapMachine, limit: u64) -> Stop {
    let stores = |m: &RapMachine| m.bus().windows.iter().map(|w| w.stores).sum::<u64>();
    let mut keys = KEYS.iter().flat_map(|&(at, key, screen)| [(at, key, Some(screen)), (at + KEY_HOLD, key, None)]).peekable();
    while m.cpu.icount < limit {
        let before = m.cpu.icount;
        while let Some((_, key, screen)) = keys.next_if(|k| k.0 <= before) {
            println!("  icount {before:>10}  {key:?} {}", if screen.is_some() { "down" } else { "up" });
            if let Some(screen) = screen {
                save_frame(m, screen);
            }
            m.set_key(key, screen.is_some());
        }
        let stores_before = stores(m);
        if let Err(e) = m.run(CHUNK) {
            return Stop::Fault(e);
        }
        if m.cpu.wfi {
            return Stop::Idle;
        }
        println!("  icount {:>10}  pc 0x{:08X}", m.cpu.icount, m.pc());
        // ponytail: a poll that stores to memory is not detected and runs to
        // the instruction limit; a loop waiting for an interrupt
        // other than a timer's is reported
        if m.cpu.icount - before == CHUNK as u64
            && m.trail().len() <= STALL_BLOCKS
            && stores(m) == stores_before
            // a key that waits for this would go down late, or down and up at once
            && loops(m, keys.peek().map_or(limit, |k| k.0.min(limit)))
        {
            return Stop::Stall;
        }
    }
    Stop::Clean
}

/// Write what the panel shows now.
fn save_frame(m: &RapMachine, name: &str) {
    // The DRM key's origin stays with the picture (docs/architecture.md, decision 5).
    let origin = if m.synthetic_drm_key { "# synthetic DRM key\n" } else { "" };
    let header = format!("P6\n{origin}{} {}\n255\n", lcd::WIDTH, lcd::HEIGHT);
    let path = format!("{FRAMES}/rm561-{name}.ppm");
    match std::fs::write(&path, [header.as_bytes(), &m.lcd.lock().unwrap().frame].concat()) {
        Ok(()) => println!("  frame: {path}"),
        Err(e) => eprintln!("warning: cannot write {path}: {e}"),
    }
}

/// Print the state at the stop.
fn report(m: &RapMachine, stop: &Stop) {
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
    match stop {
        Stop::Fault(uc_error::READ_UNMAPPED | uc_error::WRITE_UNMAPPED) => {
            let a = bus.last_fault.expect("the bus recorded the failing access");
            let kind = a.stored.map_or("load".into(), |v| format!("store of 0x{v:X}"));
            println!("  access: {}-byte {kind} at 0x{:08X} ({:?})", a.size, a.addr, bus.classify(a.addr));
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
    println!(
        "  IRQs delivered {}, INTC pending {:?}, timer-44 load 0x{:X}",
        m.irq_count,
        m.intc.lock().unwrap().pending(),
        m.timers.lock().unwrap().load,
    );
    println!("  secure-ROM calls (HLE): {}", m.secure_calls.len());
    for call in &m.secure_calls {
        println!("    {call}");
    }
    let i2c = m.i2c.lock().unwrap();
    println!("  I2C transfers: {}", i2c.transfers.len());
    for t in &i2c.transfers {
        println!("    {t}");
    }
    let bluetooth = m.bluetooth.lock().unwrap();
    println!("  Bluetooth packets: {}", bluetooth.packets.len());
    for p in &bluetooth.packets {
        println!("    {p}");
    }
    let dsp = m.dsp.lock().unwrap();
    println!("  DSP messages: {}", dsp.messages.len());
    for d in &dsp.messages {
        println!("    {d}");
    }
    let cbus = m.cbus.lock().unwrap();
    println!("  CBUS registers used: {}", cbus.log.len());
    for ((device, register, write), (count, last)) in &cbus.log {
        let op = if *write { "write" } else { "read" };
        println!("    device {device} register 0x{register:02X} {op:5} x{count}, last 0x{last:X}");
    }
    let lcd = m.lcd.lock().unwrap();
    println!("  LCD: {} bytes of pixels", lcd.received);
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
}

fn load(path: &Path) -> Result<FpsxImage, String> {
    let bytes = std::fs::read(path).map_err(|e| {
        format!(
            "cannot read firmware {}: {e}\nnemu ships no firmware; pass the path to rm561__09.98.mcusw, \
             with the .ppm_mh and .image_mh_blac files beside it",
            path.display()
        )
    })?;
    load_fpsx(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    let path = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| FIRMWARE.into()));
    let limit = match std::env::args().nth(2).map(|n| n.parse()).transpose() {
        Ok(n) => n.unwrap_or(CLEAN_ICOUNT),
        Err(e) => {
            eprintln!("error: icount limit: {e}");
            return ExitCode::FAILURE;
        }
    };
    let paths = [path.clone()].into_iter().chain(OTHER_FILES.map(|ext| path.with_extension(ext)));
    let files: Result<Vec<_>, _> = paths.map(|p| load(&p)).collect();
    let nor = match files.and_then(|f| nor_from_fpsx(&f).map_err(|e| e.to_string())) {
        Ok(nor) => nor,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    // The boot needs a DRM key in group 24. This opts in to nemu's own, which the
    // profile leaves off; everything after that point ran with a synthetic DRM key.
    let profile = Profile { synthetic_drm_key: true, ..nemu_profile::load(PROFILE).expect("the profile is valid") };

    let mut m = RapMachine::new(nor.clone(), &RAM);
    m.synthetic_drm_key = profile.synthetic_drm_key;
    for (addr, data) in rm561_boot_info() {
        m.write_ram(addr, &data);
    }
    m.reg_write(68, RM561_TAGS).unwrap(); // r2
    println!("reset, entry 0x{ENTRY:08X}, tags at 0x{RM561_TAGS:08X}, image table at 0x{RM561_IMAGE_TABLE:08X}");

    let stop = run(&mut m, limit);
    report(&m, &stop);
    save_frame(&m, "frame");
    ExitCode::SUCCESS
}
