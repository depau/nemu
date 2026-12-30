//! Stock firmware is optional, as in stock.rs. Run this target in release mode with
//! --nocapture to measure the in-memory snapshot, including the automatic undo on restore.

use std::{alloc::{GlobalAlloc, Layout, System}, cell::Cell, time::{Duration, Instant}};

use nemu_family_dct3::{Board, Dct3Machine};

struct Allocator;

thread_local! {
    // Per-thread counting excludes the test harness and other tests. Only enabled for capture.
    static ALLOCATED: Cell<Option<usize>> = const { Cell::new(None) };
}

fn allocated(bytes: usize) {
    let _ = ALLOCATED.try_with(|count| {
        if let Some(total) = count.get() {
            count.set(Some(total + bytes));
        }
    });
}

// SAFETY: all allocation operations go unchanged to the system allocator. Counting uses
// allocation-free thread-local cells and does not inspect or retain the allocated memory.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        allocated(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        allocated(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        allocated(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

const MS: u64 = 4815;

fn phone(network: bool) -> Option<Dct3Machine> {
    let path = format!("{}/../../firmware/nhm5/files/noki3310/3310 nr1 v5.79.fls", env!("CARGO_MANIFEST_DIR"));
    let Ok(mut image) = std::fs::read(&path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    image.truncate(0x1D_0000);
    let mut phone = Dct3Machine::new(Board::nhm5(), &image);
    phone.insert_fake_sim(None);
    if network {
        phone.start_network(nemu_family_dct3::Network::default());
        phone.take_texts();
        phone.with_cell(|cell| cell.take_calls());
    }
    phone.set_outputs(true);
    phone.run(15_000 * MS).unwrap();
    Some(phone)
}

fn press(phone: &mut Dct3Machine, key: &str) {
    for (down, ms) in [(true, 200), (false, 300)] {
        assert!(phone.set_key(key, down));
        phone.run(ms * MS).unwrap();
    }
}

fn ram(phone: &mut Dct3Machine) -> Vec<u8> {
    let mut bytes = vec![0; 128 * 1024];
    phone.cpu.bus_mut().read_block(0x10_0000, &mut bytes).unwrap();
    bytes
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

#[test]
fn menu_snapshot_replays_keys_display_memory_and_sound() {
    let Some(mut phone) = phone(false) else { return };
    let standby = phone.lcd().to_string();
    press(&mut phone, "menu");
    assert_ne!(phone.lcd().to_string(), standby, "reached the menu");
    phone.take_outputs();

    ALLOCATED.with(|count| count.set(Some(0)));
    let saved = phone.snapshot();
    let bytes = ALLOCATED.with(|count| count.replace(None).unwrap()) + std::mem::size_of_val(&saved);
    let replay = |phone: &mut Dct3Machine| {
        for key in ["down", "menu", "clear", "up"] {
            press(phone, key);
        }
    };
    replay(&mut phone);
    let (display, memory, sound) = (phone.lcd().to_string(), ram(&mut phone), phone.take_outputs());
    assert!(!sound.is_empty(), "key sound is collected");
    let first = phone.snapshot();
    let undo = phone.restore(&saved).unwrap();
    replay(&mut phone);
    assert_eq!(phone.lcd().to_string(), display);
    assert!(ram(&mut phone) == memory, "RAM differs on replay");
    assert_eq!(phone.take_outputs(), sound);
    assert!(phone.snapshot() == first, "whole guest state differs on replay");
    // Undo is the exact state immediately before going back, not a second copy of the slot.
    drop(phone.restore(&undo).unwrap());
    assert!(phone.snapshot() == first);

    let mut takes = Vec::with_capacity(31);
    let mut restores = Vec::with_capacity(31);
    for _ in 0..31 {
        let start = Instant::now();
        let sample = std::hint::black_box(phone.snapshot());
        takes.push(start.elapsed());
        drop(sample);
        let start = Instant::now();
        let previous = std::hint::black_box(phone.restore(&saved).unwrap());
        restores.push(start.elapsed());
        drop(previous);
    }
    eprintln!("snapshot: {bytes} owned bytes (immutable sound samples shared), capture median {:.3} ms, restore with undo median {:.3} ms (31 samples, {})",
        median(takes).as_secs_f64() * 1000.0, median(restores).as_secs_f64() * 1000.0,
        if cfg!(debug_assertions) { "debug" } else { "release" });
}

#[test]
fn sim_and_flash_changes_go_back() {
    let Some(mut phone) = phone(false) else { return };
    let saved = phone.snapshot();
    let (sim, flash, clock) = (phone.sim(), phone.flash(), phone.clock());
    // Phone book, Add name: A, 12. This writes the SIM through the running firmware.
    for key in ["menu", "menu", "down", "menu", "2", "menu", "1", "2", "menu", "clear"] {
        press(&mut phone, key);
        phone.run(1200 * MS).unwrap();
    }
    assert_ne!(phone.sim(), sim, "firmware writes its phone book");
    // Silent profile activation changes flash, not just the SIM. Keep the two menu digits close.
    for (key, wait) in [("clear", 1700), ("clear", 1700), ("clear", 1700),
        ("menu", 700), ("1", 200), ("2", 1700), ("2", 1700), ("1", 5000)] {
        phone.set_key(key, true);
        phone.run(300 * MS).unwrap();
        phone.set_key(key, false);
        phone.run(wait * MS).unwrap();
    }
    assert_ne!(phone.flash(), flash, "firmware saves its profile");
    drop(phone.restore(&saved).unwrap());
    assert_eq!((phone.sim(), phone.clock()), (sim, clock));
    assert!(phone.flash() == flash, "flash must return to the captured contents");
    assert!(phone.snapshot() == saved);
}

#[test]
fn radio_and_serial_connections_end_on_restore() {
    let Some(mut phone) = phone(true) else { return };
    phone.run(10_000 * MS).unwrap();
    assert!(phone.is_registered());
    assert_eq!(phone.reboots(), 0, "network boot succeeds before the snapshot");
    phone.plug_serial();
    let saved = phone.snapshot();
    drop(phone.restore(&saved).unwrap());
    assert!(phone.is_registered(), "local subscriber registration is guest state");
    // A disconnected serial service cannot send to the old wire.
    phone.serial_in(&[0x1E, 0, 0, 0, 0, 0, 0x1E, 0], phone.guest_time());
    assert!(phone.serial_out(phone.guest_time() + 13_000_000).is_empty());
    let letters = nemu_family_dct3::text::letters("After restore").unwrap();
    let message = nemu_family_dct3::text::Text {
        protocol: 0,
        coding: 0,
        header: false,
        length: letters.len() as u8,
        data: nemu_family_dct3::text::pack(&letters),
    };
    phone.with_cell(|cell| {
        assert!(cell.can_deliver());
        cell.deliver(message.deliver("12345", (1_800_000_000, 0)));
    });
    phone.run(15_000 * MS).unwrap();
    assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))),
        "a new message must arrive after restore");
    phone.with_cell(|cell| {
        assert!(cell.can_call());
        cell.call("12345");
    });
    phone.run(10_000 * MS).unwrap();
    let events = phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    assert!(events.contains(&nemu_gsm::CallEvent::Rings), "a new call must ring after restore: {events:?}");
    // A snapshot taken during a call must not restore that call or leave the guest ringing.
    let ringing = phone.lcd().to_string();
    let during_call = phone.snapshot();
    drop(phone.restore(&during_call).unwrap());
    assert_eq!(phone.with_cell(|cell| cell.take_call()),
        Some(Some(nemu_gsm::CallEvent::Ends(nemu_gsm::cause::AWAY))));
    phone.run(5000 * MS).unwrap();
    assert_ne!(phone.lcd().to_string(), ringing, "the guest must leave the ended call");
    phone.with_cell(|cell| {
        assert!(cell.can_call());
        cell.call("54321");
    });
    phone.run(10_000 * MS).unwrap();
    let events = phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    assert!(events.contains(&nemu_gsm::CallEvent::Rings), "new calls still work after an in-call restore: {events:?}");
    assert_eq!(phone.reboots(), 0, "reception loss and new deliveries must not restart the phone");
}
