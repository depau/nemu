//! nemu-family-rap — BB5/RAP (Series 40) system integration, RM-561 first.
//!
//! What is special about a model comes from its profile, see [`board`]. Where the parts of the
//! firmware are comes from the flash, see [`bootinfo`].
//!
//! # Two buses, one accessor
//!
//! * `nemu_cpu_arm926::Bus` is what the CPU calls: byte/halfword/word accesses
//!   that can fail.
//! * [`nemu_core::Bus`] dispatches device registers to [`Component`]s, with
//!   the width of the access. It is word-valued and carries no code or RAM.
//!
//! [`PhysBus`] implements the first and owns the second: memory windows (NOR,
//! RAM) are served directly, everything else goes to the component bus. All
//! accesses funnel through [`PhysBus::load`] and [`PhysBus::store`]; the CPU
//! trait impl only forwards to them. That pair is the "thin accessor" of
//! docs/architecture.md § JIT strategy: a JIT replaces it with a host pointer
//! plus MMU check for memory windows and keeps calling it for the rest.
//!
//! # Address map
//!
//! Evidence tags as in docs/phones-as-data.md; details in
//! docs/research/2026-12-26-c3emu-core-porting-inventory.md §2.2.
//!
//! * NOR: the whole chip at `0xC0000000 + flash offset` and at PA 0 (the
//!   type-0 boot tag's bank base, where the MMU-on maps point \[M, lori47
//!   harness\]), and the MCUSW partition at its link address (`0xF0100000` in the RM-561)
//!   and at the constructed PA that the firmware maps there (`0x30100000`) \[M,
//!   lori47\]. The PPM partition is seen through the same shift. The boot loader that sets up the real physical layout is
//!   not emulated, so these are mapped on the bus directly.
//! * Peripheral windows: physical bases from the firmware's static MMU table
//!   \[M\]. `0xFFDxxxxx` addresses (such as the USB controller `0xFFD36600`) are
//!   the virtual aliases of `0x200xxxxx` and are therefore not mapped here.
//! * RAM: the SDRAM of the profile, and [`bootinfo::IRAM`].
//! * Secure ROM `0xFFFF0000`: not mapped; calls through its gateway are
//!   answered by the HLE in [`secure_rom`]. The exception vectors need no
//!   stand-in: before it unmasks IRQs the firmware maps RAM at VA 0xFFFF0000
//!   and writes its own table there \[M, 0xF01009C8\]. 0xF0482986 sets the IRQ slot to
//!   0xF0DA01A0; 0xF0100C58 is the handler of undefined instructions.
//! * The reader of SIM cards at PA 0x20036000 is not modelled. Its driver (0xF0420394 to
//!   0xF04217B4, lines 0x8F to 0x93) waits 2 s for a card, tries twice, then reports "no SIM"
//!   \[M\].

mod accessory;
pub mod bluetooth;
pub mod board;
pub mod bootinfo;
mod camera;
pub mod cbus;
pub mod clock;
mod converter;
pub mod d3300;
mod dma;
pub mod dsp;
pub mod gpio;
pub mod i2c;
mod irda;
pub mod identity;
pub mod intc;
pub mod keypad;
pub mod lcd;
mod microphone;
pub mod mmc;
pub mod nor;
mod radio;
mod sim;
mod requests;
pub mod secure_rom;
mod speech;
mod tea5761;
pub mod tuner;
mod tearing;
mod snapshot;
pub use snapshot::Snapshot;

#[cfg(feature = "snapshot-schema")]
pub fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    nemu_core::event::snapshot_schema(tracer);
    nemu_cpu_arm926::snapshot_schema(tracer);
    nemu_gsm::snapshot_schema(tracer);
    nemu_bluetooth::snapshot_schema(tracer);
    clock::snapshot_schema(tracer);
    requests::snapshot_schema(tracer);
    nor::snapshot_schema(tracer);
    i2c::snapshot_schema(tracer);
    tuner::snapshot_schema(tracer);
    dsp::snapshot_schema(tracer);
    mmc::snapshot_schema(tracer);
    camera::snapshot_schema(tracer);
    tracer.trace_simple_type::<Fault>().unwrap();
    tracer.trace_simple_type::<FaultKind>().unwrap();
    tracer.trace_simple_type::<Faults>().unwrap();
    tracer.trace_simple_type::<Snapshot>().unwrap();
}

pub mod udc;

use std::cell::{Cell, Ref, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chacha20::{rand_core::SeedableRng, ChaCha20Rng};
use nemu_core::{
    usb::{Unplugged, UsbHost},
    BlockDevice, CameraFrame, Component, Event, Width,
};
use nemu_cpu_arm926::{uc_error, Cpu, RegisterARM};
use nemu_firmware::FpsxImage;
pub use nemu_gsm::{Network, HOST, LONGEST, PHONE};
pub use nemu_profile::ProfileError;

use accessory::AccessoryBus;
use bluetooth::{Bluetooth, BtState};
pub use board::{Board, Hz, FIRMWARE_PARTS};
use board::overlap;
pub use bootinfo::Unfit;
use bootinfo::{Layout, IRAM};
use camera::{Camera, CameraState};
use cbus::{Cbus, CbusState};
use clock::{ClockAdvance, NextAlarm};
use dma::{Dma, DmaState};
use dsp::{Dsp, DspState};
use gpio::{Gpio, GpioState};
use i2c::{I2cState, RapI2c};
use tuner::Station;
use identity::Identity;
use intc::{IntcState, RapIntc};
use keypad::{Keypad, KeypadState};
use lcd::{Lcd, LcdState};
use mmc::{CardError, Mmc, MmcState};
use nor::Nor;
use secure_rom::SecureCall;
use tearing::{Tearing, TearingState};
use udc::{Port, Udc, UdcState};

/// NOR window: flash offset 0 \[M\].
pub const NOR_BASE: u32 = 0xC000_0000;
/// The NOR chip also answers at PA 0: the type-0 boot tag's bank base is 0
/// and the boot-info tags put flash offset == physical address \[M, lori47
/// harness physical map\]. The MMU-on maps built from those tags translate
/// VA 0xCxxxxxxx to these PAs.
pub const NOR_PA_BASE: u32 = 0x0000_0000;
/// The architectural IRQ vector (high vectors).
const IRQ_VECTOR: u32 = 0xFFFF_0018;
/// What the CPU calls these exceptions.
const SWI: u32 = 2;
const PREFETCH_ABORT: u32 = 3;
const DATA_ABORT: u32 = 4;
const BKPT: u32 = 7;
/// The IRQ-44 timer's interrupt line \[M, lori47\].
pub const TIMER_IRQ: u32 = 44;
/// Base of the timers block \[M\]; [`RapTimers`] offsets count from here.
const TIMERS_BASE: u32 = 0x2004_0000;
/// Interrupt line of timer 36 \[M: 0xF03D1D82 registers it\].
pub const TIMER36_IRQ: u32 = 36;
/// Timer 36 runs at 9.6 MHz, a quarter of 38.4 MHz: the driver (0xF03D1D4C)
/// loads 384/40 ticks per unit of its argument \[M\], and the unit is taken as
/// 1 us \[I\]. The LED client passes 1000 after the enable write and 500 after the
/// mode write; the chip needs 488 us and 153 us (Linux's leds-lp5521 driver).
const TIMER36_HZ: u64 = 9_600_000;
/// How guest time follows from the instruction count.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Pace {
    /// Guest time was `time` at `icount`, and advances by 100 for each `percent`
    /// instructions since.
    icount: u64,
    time: u64,
    percent: u32,
}

impl Pace {
    fn time(&self, icount: u64) -> u64 {
        self.time + (icount - self.icount) * 100 / u64::from(self.percent)
    }

    /// Instructions until at least `time` has passed.
    fn instructions(&self, time: u64) -> u64 {
        (time * u64::from(self.percent)).div_ceil(100)
    }
}

/// Peripheral windows (name, physical base, size), from the static MMU table
/// at MCUSW+0x5500 \[M\]. The trace port takes the data of channel n at base + (n << 12), short
/// ones at + 0x800; the FIQ dispatcher writes to channel 0xED. Names say what is known to live inside. The table's
/// 0x20020000 window is split around the camera and the display controller, the 0x20030000
/// window around the CBUS, accessory bus and I2C controllers, the GPIO banks and the DSP's
/// start bit, the 0x20040000 window around the semaphore block, the DSP's
/// doorbell and the DMA controller.
pub const PERIPHERALS: [(&str, u32, u32); 46] = [
    ("block-14000000", 0x1400_0000, 0x1000),
    ("block-20010000", 0x2001_0000, 0x1000),
    ("block-20020000", 0x2002_0000, 0x700),
    ("camera", camera::BASE, camera::SIZE),
    ("block-20020000", 0x2002_0740, 0x1AC0),
    ("lcd", lcd::BASE, lcd::SIZE),
    ("block-20020000", 0x2002_2220, 0xDE0),
    ("irda", irda::BASE, irda::SIZE),
    ("block-20030000", 0x2003_0300, 0x400),
    ("cbus", cbus::BASE, 0x40),
    ("pin-mux (0x20031C00)", 0x2003_0740, 0x1560),
    ("gpio-2", gpio::FUNCTION, 4),
    ("pin-mux (0x20031C00)", 0x2003_1CA4, 0x20),
    ("keypad", keypad::OUTPUT_BASE, 8),
    ("pin-mux (0x20031C00)", 0x2003_1CCC, 4),
    ("gpio-2", gpio::OUTPUT_BASE, 0x10),
    ("pin-mux (0x20031C00)", 0x2003_1CE0, 0x14),
    ("keypad", keypad::DIRECTION_BASE, 8),
    ("pin-mux (0x20031C00)", 0x2003_1CFC, 0x44),
    ("gpio-0", tearing::BASE, 0x40),
    ("keypad", keypad::INPUT_BASE, 0x40),
    ("gpio-2", gpio::INPUT_BASE, 0x40),
    ("pin-mux (0x20031C00)", 0x2003_1E00, 0x200),
    ("accessory-bus", accessory::BASE, accessory::SIZE),
    ("pin-mux (0x20031C00)", 0x2003_2020, 0x1E0),
    ("i2c", i2c::BASE, 0x40),
    ("clock", 0x2003_2240, 0x4C0),
    ("mmc", mmc::BASE, mmc::SIZE),
    ("clock", 0x2003_2780, 0x594),
    ("reset", RESET, 4),
    ("dsp", dsp::START, 4),
    ("clock-control", CLOCK_CONTROL, 0x32E4),
    ("sim", sim::BASE, 0x80),
    ("clock-control", 0x2003_6080, 0x580),
    ("usb", udc::BASE, udc::SIZE),
    ("block-20036710", 0x2003_6710, 0x8F0),
    ("timers", TIMERS_BASE, 0x200),
    ("rap-semaphores", 0x2004_0200, 0x20),
    ("timers", 0x2004_0220, 0x60),
    ("dsp", dsp::MDI_BASE, 0x10),
    ("timers", 0x2004_0290, 0x4F0),
    ("dma", dma::BASE, dma::SIZE),
    ("timers", 0x2004_2800, 0x1800),
    ("block-20050000", 0x2005_0000, 0x3000),
    ("trace-port", 0x2010_0000, 0x10_0000),
    ("intc", 0x4000_0000, 0x1000),
];

/// The firmware restarts the phone with a write here (0xF029A268) \[M\]: 4 for reason 12, else 2.
const RESET: u32 = 0x2003_2D14;

/// What the CPU could not do, see [`RapMachine::fault`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fault {
    pub kind: FaultKind,
    /// The instruction.
    pub pc: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FaultKind {
    /// No instruction can be read there, or it is a breakpoint.
    Fetch,
    /// It may not read or write this address.
    Access(u32),
    /// There is no such instruction.
    Undefined,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self.kind {
            FaultKind::Fetch => write!(f, "no instruction at 0x{:08X}", self.pc),
            FaultKind::Access(address) => write!(f, "no access to 0x{address:08X} at 0x{:08X}", self.pc),
            FaultKind::Undefined => write!(f, "undefined instruction at 0x{:08X}", self.pc),
        }
    }
}

/// More faults than this in one start are a chain without an end: the handler has one itself.
const MOST_FAULTS: u32 = 16;

/// The first fault, which caused the others, and their number.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Faults {
    first: Option<Fault>,
    count: u32,
}

impl Faults {
    fn and(self, cpu: &mut Cpu<'static>, kind: FaultKind, pc: u32) -> Self {
        let (fault, count) = (Fault { kind, pc }, self.count + 1);
        if count <= 4 {
            eprintln!("warning: {fault}"); // it can be nemu's own
        }
        if count > MOST_FAULTS {
            cpu.emu_stop().unwrap();
        }
        Faults { first: self.first.or(Some(fault)), count }
    }
}

/// See [`RapMachine::restart`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Restart {
    /// The firmware's number for it, for example 0x16 = its memory manager found damage.
    pub reason: u32,
    /// Where it was decided.
    pub from: u32,
    /// The fault that led to it. The other fields say nothing then.
    pub fault: Option<Fault>,
}

/// A flash record lies outside the chip.
#[derive(Debug, thiserror::Error)]
#[error("flash record 0x{addr:08X}+0x{len:X} is outside the NOR chip")]
pub struct OutsideNor {
    pub addr: u32,
    pub len: usize,
}

/// Build the chip contents from the files of a firmware package: erased (0xFF),
/// then data records and certificates, each at the flash address it carries.
///
/// Each certificate exists once per root key; the copies differ in their
/// signature bytes and the last one wins. RM-146's package writes no address into its
/// PAPUBKEYS record (0xFFFFFFFF); the TOC of the half-built flash says where such a
/// part belongs \[H, both files\].
pub fn nor_from_fpsx(board: &Board, files: &[FpsxImage]) -> Result<std::sync::Arc<[u8]>, OutsideNor> {
    let mut nor = vec![0xFF; board.flash_size()];
    for (addr, data) in files.iter().flat_map(|f| &f.records).map(|r| (r.flash_addr, &r.data)) {
        let start = addr as usize;
        nor.get_mut(start..start.saturating_add(data.len()))
            .ok_or(OutsideNor { addr, len: data.len() })?
            .copy_from_slice(data);
    }
    for c in files.iter().flat_map(|f| &f.certificates) {
        // A record with no address cannot be placed when the TOC does not know it either.
        let addr = if c.flash_addr == u32::MAX {
            bootinfo::toc_address(&nor, &c.name).unwrap_or(u32::MAX)
        } else {
            c.flash_addr
        };
        let start = addr as usize;
        nor.get_mut(start..start.saturating_add(c.data.len()))
            .ok_or(OutsideNor { addr, len: c.data.len() })?
            .copy_from_slice(&c.data);
    }
    Ok(nor.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Flash,
    /// Secure ROM, not mapped.
    Rom,
    Ram,
    Peripheral,
    Unmapped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Access {
    pub addr: u32,
    pub size: u32,
    /// The stored value; `None` for a load.
    pub stored: Option<u32>,
}

/// Accesses to stubbed registers, by (address, is-write): count and last value.
pub type MmioLog = Arc<Mutex<BTreeMap<(u32, bool), (u64, u32)>>>;

/// Stand-in for an unmodelled peripheral: logs accesses, reads as 0.
struct MmioLogger {
    name: &'static str,
    base: u32,
    log: MmioLog,
}

impl MmioLogger {
    fn record(&self, offset: u32, write: bool, value: u32) {
        let addr = self.base + offset;
        let mut log = self.log.lock().unwrap();
        let e = log.entry((addr, write)).or_insert_with(|| {
            let what = if write { format!("write 0x{value:X}") } else { "read, returning 0".into() };
            eprintln!("warning: unmodelled register 0x{addr:08X} [{}]: {what}", self.name);
            (0, 0)
        });
        *e = (e.0 + 1, value);
    }
}

impl Component for MmioLogger {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        self.record(offset, false, 0);
        0
    }
    fn write(&mut self, offset: u32, value: u32, _: Width) {
        self.record(offset, true, value);
    }
    fn name(&self) -> &str {
        self.name
    }
}

/// The outputs of GPIO bank 0, with the pin that lets the Bluetooth chip sleep.
struct WakePin {
    others: MmioLogger,
    bluetooth: Bluetooth,
    timers: Arc<Mutex<TimersState>>,
}

impl WakePin {
    const BASE: u32 = 0x2003_1CA4;
    const SET: u32 = 0x2003_1CB4 - Self::BASE;
    const CLEAR: u32 = 0x2003_1CB8 - Self::BASE;
}

impl Component for WakePin {
    fn read(&mut self, offset: u32, width: Width) -> u32 {
        self.others.read(offset, width)
    }
    fn write(&mut self, offset: u32, value: u32, width: Width) {
        let mut bt = self.bluetooth.state.lock().unwrap();
        if matches!(offset, Self::SET | Self::CLEAR) && value & bt.wake() != 0 {
            bt.wake_pin(offset == Self::SET, self.timers.lock().unwrap().now);
            bt.update_irq(&mut self.bluetooth.intc.lock().unwrap());
        }
        self.others.write(offset, value, width);
    }
    fn name(&self) -> &str {
        self.others.name()
    }
}

struct ResetRegister {
    written: Arc<AtomicBool>,
}

impl Component for ResetRegister {
    fn read(&mut self, _: u32, _: Width) -> u32 {
        0
    }
    fn write(&mut self, _: u32, value: u32, _: Width) {
        self.written.store(value != 0, Relaxed);
    }
    fn name(&self) -> &str {
        "reset"
    }
}

/// How long a card takes past the switch of a slot that is low only then, in milliseconds \[I\].
const CARD_PASSES: u64 = 200;

const CLOCK_CONTROL: u32 = 0x2003_2D1C;
/// This register and the next one say how fast the clock of the inner bus is. The boot program sets them, and
/// that is Nokia's and not here; some firmware asks for it, others never read them. From 0xF034B7A0 in the
/// 5310's 10.10 \[H\]: with bit 4 of the first, it is 19.2 MHz * n / (bits 5-6 + 1) / 2, and n has its low 5
/// bits in bits 7-11 of the first and the others in those of the second.
const CLOCK_RATIO: u32 = 0x2003_2D20;

/// Registers that must answer "ready" inside an otherwise unmodelled block:
/// the firmware polls them in bounded loops and parks in a deliberate
/// `b .` when they time out (observed at 0xF010330C for 0x20050014 bit 1).
struct ReadyRegs {
    log: MmioLog,
    /// (base, name) of the window, for the log.
    base: u32,
    name: &'static str,
    /// (offset, bits): reads return the bits, per the evidence named at the
    /// attach site.
    ready: Vec<(u32, u32)>,
}

impl Component for ReadyRegs {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        if let Some(&(_, bits)) = self.ready.iter().find(|r| r.0 == offset) {
            note(&self.log, self.base + offset, false, bits, self.name);
            return bits;
        }
        note(&self.log, self.base + offset, false, 0, self.name);
        0
    }
    fn write(&mut self, offset: u32, value: u32, _: Width) {
        note(&self.log, self.base + offset, true, value, self.name);
    }
    fn name(&self) -> &str {
        self.name
    }
}

/// Note an access in the MMIO log (first access also warns on stderr).
fn note(log: &MmioLog, addr: u32, write: bool, value: u32, name: &str) {
    let mut log = log.lock().unwrap();
    let e = log.entry((addr, write)).or_insert_with(|| {
        let what = if write { format!("write 0x{value:X}") } else { format!("read, returning 0x{value:X}") };
        eprintln!("warning: unmodelled register 0x{addr:08X} [{name}]: {what}");
        (0, 0)
    });
    *e = (e.0 + 1, value);
}

/// The timer block at PA 0x20040000: the one-shot countdown timers that raise
/// IRQ 44 (`+0x128` \[M\]) and IRQ 36 (`+0x1A8`, `+0x1C8` \[M\]), and the
/// free-running counter the firmware calibrates its delay loops with (`+0x490`,
/// latch `+0x494` \[M\]). Its clock is the guest time.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TimersState {
    hz: Hz,
    /// Current guest time, in cycles.
    now: u64,
    /// Last value loaded into timer 44; 0 = never armed.
    pub load: u32,
    /// When it was loaded.
    loaded_at: u64,
    /// Timer 44 is counting down.
    armed: bool,
    /// Tick at which timer 36 reaches 0; `None` = never loaded.
    timer36_zero: Option<i64>,
}

impl TimersState {
    pub(crate) fn new(board: &Board) -> Self {
        TimersState { hz: board.hz, ..Default::default() }
    }

    fn counter(&self) -> u32 {
        (self.now / self.hz.counter_tick()) as u32
    }

    /// Timer-44 ticks left. The OS computes the elapsed time as load - read.
    fn remaining(&self) -> u32 {
        let elapsed = (self.now - self.loaded_at) / self.hz.timer44_tick();
        u64::from(self.load).saturating_sub(elapsed) as u32
    }

    /// Set the time; an expiry raises [`TIMER_IRQ`].
    fn advance(&mut self, now: u64, intc: &mut IntcState) {
        self.now = now;
        if self.armed && self.remaining() == 0 {
            self.armed = false;
            intc.set_line(TIMER_IRQ, true);
        }
        if self.timer36_zero.is_some_and(|zero| zero <= self.timer36_now()) {
            intc.set_line(TIMER36_IRQ, true);
        }
    }

    /// The guest time at which the next running timer expires.
    pub fn next_expiry(&self) -> Option<u64> {
        let timer44 = self.armed.then(|| self.loaded_at + u64::from(self.load) * self.hz.timer44_tick());
        let timer36 = self.timer36_zero.map(|zero| (zero.max(0) as u128 * u128::from(self.hz.0)).div_ceil(TIMER36_HZ.into()) as u64);
        timer44.into_iter().chain(timer36).filter(|&t| t > self.now).min()
    }

    fn timer36_now(&self) -> i64 {
        self.hz.count(self.now, TIMER36_HZ) as i64
    }

    /// Timer-36 ticks left. Runs on below 0: the driver reads it as signed and
    /// makes up for the delay (0xF03D1DF6) \[M\].
    fn timer36(&self) -> i32 {
        self.timer36_zero.map_or(0, |zero| (zero - self.timer36_now()) as i32)
    }

    /// `+0x1A8`: start timer 36 with this many ticks.
    fn timer36_load(&mut self, ticks: u32, intc: &mut IntcState) {
        self.timer36_zero = Some(self.timer36_now() + i64::from(ticks));
        intc.set_line(TIMER36_IRQ, false);
    }

    /// `+0x1C8`: add signed ticks to timer 36. The driver keeps a list of
    /// deltas: the handler adds the next one to the expired count (0xF03D1D3A),
    /// and a shorter timeout is put first by adding a negative difference
    /// (0xF03D1E10) \[M\].
    fn timer36_add(&mut self, ticks: u32, intc: &mut IntcState) {
        if let Some(zero) = &mut self.timer36_zero {
            *zero += i64::from(ticks as i32);
            intc.set_line(TIMER36_IRQ, self.timer36() <= 0);
        }
    }

    /// A load restarts the countdown and drops the interrupt; 0 disarms.
    fn load(&mut self, value: u32, intc: &mut IntcState) {
        self.load = value;
        self.loaded_at = self.now;
        self.armed = value != 0;
        intc.set_line(TIMER_IRQ, false);
    }
}

/// Register file of the timers block, or of a window into it.
struct RapTimers {
    /// Offset of this window from [`TIMERS_BASE`].
    start: u32,
    state: Arc<Mutex<TimersState>>,
    intc: Arc<Mutex<IntcState>>,
    log: MmioLog,
}

impl Component for RapTimers {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let offset = self.start + offset;
        match offset {
            0x128 => self.state.lock().unwrap().remaining(),
            0x1A8 => self.state.lock().unwrap().timer36() as u32,
            0x490 => self.state.lock().unwrap().counter(),
            _ => {
                note(&self.log, TIMERS_BASE + offset, false, 0, "timers");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let offset = self.start + offset;
        match offset {
            0x128 => self.state.lock().unwrap().load(value, &mut self.intc.lock().unwrap()),
            0x1A8 => self.state.lock().unwrap().timer36_load(value, &mut self.intc.lock().unwrap()),
            0x1C8 => self.state.lock().unwrap().timer36_add(value, &mut self.intc.lock().unwrap()),
            // The firmware writes this before nearly every counter read, with
            // varying values \[M\]; reads are live here, so it has no effect.
            0x494 => {}
            _ => note(&self.log, TIMERS_BASE + offset, true, value, "timers"),
        }
    }

    fn name(&self) -> &str {
        "timers"
    }
}

/// Bring the timers up to `now` and return the CPU's IRQ line.
fn irq_level(timers: &Mutex<TimersState>, intc: &Mutex<IntcState>, now: u64) -> bool {
    let mut intc = intc.lock().unwrap();
    timers.lock().unwrap().advance(now, &mut intc);
    intc.irq_level()
}

enum Backing {
    /// View of the chip from this flash offset.
    Nor(u32),
    Ram(Vec<u8>),
}

/// The width of an access of `N` bytes.
const fn width<const N: usize>() -> Width {
    match N {
        1 => Width::Byte,
        2 => Width::Half,
        4 => Width::Word,
        _ => panic!("the CPU has no such access"),
    }
}

/// A directly served memory window.
pub struct Window {
    pub base: u32,
    pub size: u32,
    backing: Backing,
}

impl Window {
    pub fn region(&self) -> Region {
        match self.backing {
            Backing::Nor(_) => Region::Flash,
            Backing::Ram(_) => Region::Ram,
        }
    }
}

/// Physical memory of a RAP phone. See the module doc.
pub struct PhysBus {
    nor: Nor,
    /// Address ranges that changed other than by a CPU store: flash, and RAM written by
    /// a device. The CPU collects them and drops the code it decoded from there.
    code_changes: Vec<Range<u32>>,
    /// Part of the flash started or stopped reading as the array.
    remap: bool,
    timers: Arc<Mutex<TimersState>>,
    cbus: Arc<Mutex<CbusState>>,
    pub windows: Vec<Window>,
    regs: nemu_core::Bus,
    /// The most recent access nothing answered.
    pub last_fault: Option<Access>,
    /// How often the flash was programmed or erased. If it has not moved, there is nothing
    /// new to save.
    pub flash_changes: u64,
}

/// The devices behind the registers, shared with the [`RapMachine`].
struct Devices<'a> {
    clock_ratio: [u32; 2],
    log: &'a MmioLog,
    timers: &'a Arc<Mutex<TimersState>>,
    i2c: &'a Arc<Mutex<I2cState>>,
    cbus: &'a Arc<Mutex<CbusState>>,
    bt: &'a Bluetooth,
    dsp: &'a Arc<Mutex<DspState>>,
    lcd: &'a Arc<Mutex<LcdState>>,
    keypad: &'a Arc<Mutex<KeypadState>>,
    mmc: &'a Arc<Mutex<MmcState>>,
    udc: &'a Arc<Mutex<UdcState>>,
    reset: &'a Arc<AtomicBool>,
    pins: &'a Arc<Mutex<GpioState>>,
    tearing: &'a Arc<Mutex<TearingState>>,
    camera: &'a Option<Arc<Mutex<CameraState>>>,
    sim: &'a Arc<Mutex<sim::SimState>>,
}

impl PhysBus {
    fn new(board: &Board, nor: std::sync::Arc<[u8]>, layout: &Layout, devices: Devices) -> Self {
        let Devices { clock_ratio, log, timers, i2c, cbus, bt, dsp, lcd, keypad, mmc, udc, reset, pins, tearing, camera, sim } = devices;
        let intc = &bt.intc;
        let mut regs = nemu_core::Bus::new();
        for (name, base, size) in PERIPHERALS {
            let comp: Box<dyn Component> = match name {
                "camera" => match camera {
                    Some(camera) => Box::new(Camera { state: camera.clone(), intc: intc.clone() }),
                    None => Box::new(MmioLogger { name, base, log: log.clone() }),
                },
                "gpio-0" => Box::new(Tearing { state: tearing.clone(), timers: timers.clone(), intc: intc.clone(), log: log.clone() }),
                "sim" => Box::new(sim::Sim { state: sim.clone(), intc: intc.clone(), timers: timers.clone(), log: log.clone() }),
                "intc" => Box::new(RapIntc::new(intc.clone(), log)),
                "timers" => Box::new(RapTimers {
                    start: base - TIMERS_BASE,
                    state: timers.clone(),
                    intc: intc.clone(),
                    log: log.clone(),
                }),
                // Hardware semaphores 0..5 at +4 + 4*n [I]. A take (0xF03D35BC)
                // only polls until the read is >= 1; the release (0xF03D35D4)
                // writes -1 [M, its code]. So a register that reads back
                // the last write would deadlock the second take. All 7 takers
                // release, and the ARM is the only bus master here, so every
                // read finds the semaphore free: constant 1, as lori47 does.
                // Users: 0 = CBUS, 1 = 0xF03D2136 and 0xF03D21A2, 2 = clock control,
                // 3 = 0xF05DCB22; 4 and 5 are only initialised.
                // ponytail: needs real take-on-read once a DSP contends.
                "rap-semaphores" => Box::new(ReadyRegs {
                    log: log.clone(),
                    base,
                    name,
                    ready: (1..=6).map(|n| (4 * n, 1)).collect(),
                }),
                "lcd" => Box::new(Lcd { state: lcd.clone(), log: log.clone() }),
                "keypad" => Box::new(Keypad {
                    base,
                    state: keypad.clone(),
                    intc: intc.clone(),
                    log: log.clone(),
                }),
                "mmc" => Box::new(Mmc { state: mmc.clone(), intc: intc.clone(), log: log.clone() }),
                "accessory-bus" => Box::new(AccessoryBus { intc: intc.clone(), log: log.clone() }),
                "reset" => Box::new(ResetRegister { written: reset.clone() }),
                "usb" => Box::new(Udc { state: udc.clone(), intc: intc.clone() }),
                "gpio-2" => Box::new(Gpio {
                    base,
                    state: pins.clone(),
                    bluetooth: bt.state.clone(),
                    cbus: cbus.clone(),
                    timers: timers.clone(),
                    intc: intc.clone(),
                    log: log.clone(),
                }),
                _ if base == WakePin::BASE && bt.state.lock().unwrap().wake() != 0 => Box::new(WakePin {
                    others: MmioLogger { name, base, log: log.clone() },
                    bluetooth: bt.clone(),
                    timers: timers.clone(),
                }),
                "dma" => Box::new(Dma { state: bt.dma.clone(), intc: intc.clone(), log: log.clone() }),
                "dsp" => Box::new(Dsp {
                    base,
                    state: dsp.clone(),
                    timers: timers.clone(),
                    intc: intc.clone(),
                    log: log.clone(),
                }),
                "irda" => Box::new(irda::Irda::default()),
                "cbus" => Box::new(Cbus { state: cbus.clone(), timers: timers.clone(), intc: intc.clone(), log: log.clone() }),
                "i2c" => Box::new(RapI2c {
                    state: i2c.clone(),
                    timers: timers.clone(),
                    intc: intc.clone(),
                    cbus: cbus.clone(),
                    log: log.clone(),
                }),
                // Clock control: bit 0 of 0x20032D80 = ready [M, lori47 models it].
                "clock-control" if base == CLOCK_CONTROL => Box::new(ReadyRegs {
                    log: log.clone(),
                    base,
                    name,
                    ready: [(0x64, 1)].into_iter().chain((CLOCK_RATIO - base..).step_by(4).zip(clock_ratio)).collect(),
                }),
                "clock-control" => Box::new(ReadyRegs {
                    log: log.clone(),
                    base,
                    name,
                    ready: vec![(0x64, 0x1)],
                }),
                // Unknown block: the boot polls bit 1 of 0x20050014 in a
                // bounded loop and dead-loops on timeout [M, observed];
                // identity of the block unproven [I]
                "block-20050000" => Box::new(ReadyRegs {
                    log: log.clone(),
                    base,
                    name,
                    ready: vec![(0x14, 0x2)],
                }),
                _ => Box::new(MmioLogger { name, base, log: log.clone() }),
            };
            regs.attach(base, size, comp)
                .expect("PERIPHERALS do not overlap");
        }
        let nor_window = |base, size, offset| Window { base, size, backing: Backing::Nor(offset) };
        let (size, mcusw, ppm) = (board.flash.size, layout.mcusw, layout.ppm);
        let windows = vec![
            nor_window(board.program_va, mcusw.1, mcusw.0),
            nor_window(NOR_BASE, size, 0),
            nor_window(NOR_PA_BASE, size, 0),
            nor_window(bootinfo::physical(board.program_va), mcusw.1, mcusw.0),
            nor_window(bootinfo::ppm_physical(board, layout), ppm.1, ppm.0),
        ];
        PhysBus {
            nor: Nor::new(nor, board.flash.block, board.flash.command_set,
                board.flash.ids.map(|id| id as u16)),
            code_changes: Vec::new(),
            remap: false,
            timers: timers.clone(),
            cbus: cbus.clone(),
            windows,
            regs,
            last_fault: None,
            flash_changes: 0,
        }
    }

    fn window(&self, addr: u32) -> Option<usize> {
        self.windows.iter().position(|w| addr.wrapping_sub(w.base) < w.size)
    }

    pub fn classify(&self, addr: u32) -> Region {
        if let Some(i) = self.window(addr) {
            self.windows[i].region()
        } else if PERIPHERALS.iter().any(|p| addr.wrapping_sub(p.1) < p.2) {
            Region::Peripheral
        } else if addr >= 0xFFFF_0000 {
            Region::Rom
        } else {
            Region::Unmapped
        }
    }

    /// Load `N` little-endian bytes. The CPU never crosses a 4 KB page.
    #[inline]
    pub fn load<const N: usize>(&mut self, addr: u32) -> Result<[u8; N], uc_error> {
        if let Some(i) = self.window(addr) {
            let w = &self.windows[i];
            let o = (addr - w.base) as usize;
            return Ok(match &w.backing {
                Backing::Nor(flash) => self.nor.read(o + *flash as usize),
                Backing::Ram(ram) => ram[o..o + N].try_into().unwrap(),
            });
        }
        match self.regs.read(addr, width::<N>()) {
            Ok(v) => Ok(v.to_le_bytes()[..N].try_into().unwrap()),
            Err(_) => {
                self.last_fault = Some(Access { addr, size: N as u32, stored: None });
                Err(uc_error::READ_UNMAPPED)
            }
        }
    }

    /// Store `N` little-endian bytes. Stores to NOR are chip commands; the ones
    /// [`nor`] does not model fail, and so does any that is not a halfword.
    #[inline]
    pub fn store<const N: usize>(&mut self, addr: u32, bytes: [u8; N]) -> Result<(), uc_error> {
        let mut value = [0; 4];
        value[..N].copy_from_slice(&bytes);
        let value = u32::from_le_bytes(value);
        let ok = match self.window(addr) {
            Some(i) => {
                let w = &mut self.windows[i];
                match &mut w.backing {
                    Backing::Ram(ram) => {
                        let o = (addr - w.base) as usize;
                        ram[o..o + N].copy_from_slice(&bytes);
                        true
                    }
                    Backing::Nor(flash) if N == 2 => {
                        let offset = (addr - w.base + *flash) as usize;
                        let read_array = self.nor.reads_array(offset);
                        let changed = self.nor.write(offset, value as u16, self.cbus.lock().unwrap().undo());
                        self.remap |= self.nor.reads_array(offset) != read_array;
                        if let Some(r) = changed.clone().filter(|r| !r.is_empty()) {
                            self.flash_changes += 1;
                            self.flash_changed(r.start as u32..r.end as u32);
                        }
                        changed.is_some()
                    }
                    Backing::Nor(_) => false,
                }
            }
            None => self.regs.write(addr, value, width::<N>()).is_ok(),
        };
        if ok {
            return Ok(());
        }
        self.last_fault = Some(Access { addr, size: N as u32, stored: Some(value) });
        Err(uc_error::WRITE_UNMAPPED)
    }

    /// Append `len` bytes of memory for a DMA channel to `to`. False for registers.
    fn copy_memory(&mut self, mut addr: u32, mut len: usize, to: &mut Vec<u8>) -> bool {
        while len > 0 {
            let Some(w) = self.window(addr).map(|i| &self.windows[i]) else { return false };
            let at = (addr - w.base) as usize;
            let n = len.min(w.size as usize - at);
            match &w.backing {
                Backing::Ram(ram) => to.extend_from_slice(&ram[at..at + n]),
                // it may be in one of its command modes
                Backing::Nor(flash) => to.extend((at..at + n).map(|at| self.nor.read::<1>(at + *flash as usize)[0])),
            }
            addr = addr.wrapping_add(n as u32);
            len -= n;
        }
        true
    }

    /// Store bytes in RAM for a DMA channel. False, and nothing is stored, if they do not all lie in the same RAM.
    fn store_ram_block(&mut self, addr: u32, bytes: &[u8]) -> bool {
        let Some(w) = self.window(addr).map(|i| &mut self.windows[i]) else { return false };
        let at = (addr - w.base) as usize;
        let Backing::Ram(ram) = &mut w.backing else { return false };
        let Some(to) = ram.get_mut(at..at + bytes.len()) else { return false };
        to.copy_from_slice(bytes);
        let end = addr + bytes.len() as u32;
        match self.code_changes.last_mut() {
            Some(r) if r.end == addr => r.end = end,
            _ => self.code_changes.push(addr..end),
        }
        true
    }

    /// Store a byte in RAM for a DMA channel; false for anything else.
    fn store_ram(&mut self, addr: u32, byte: u8) -> bool {
        let stored = self.classify(addr) == Region::Ram && self.store(addr, [byte]).is_ok();
        if stored {
            match self.code_changes.last_mut() {
                Some(r) if r.end == addr => r.end += 1,
                _ => self.code_changes.push(addr..addr + 1),
            }
        }
        stored
    }

    /// Note a changed range of flash offsets at every address it appears at.
    fn flash_changed(&mut self, range: Range<u32>) {
        for w in &self.windows {
            if let Backing::Nor(flash) = w.backing {
                let (start, end) = (range.start.max(flash), range.end.min(flash + w.size));
                if start < end {
                    self.code_changes.push(start - flash + w.base..end - flash + w.base);
                }
            }
        }
    }
}

/// The CPU's end of the bus; the machine keeps the other reference.
struct CpuPort(Rc<RefCell<PhysBus>>, Rc<Cell<Pace>>);

impl nemu_cpu_arm926::Bus for CpuPort {
    fn read8(&mut self, addr: u32) -> Result<u8, uc_error> {
        self.0.borrow_mut().load(addr).map(u8::from_le_bytes)
    }
    fn read16(&mut self, addr: u32) -> Result<u16, uc_error> {
        self.0.borrow_mut().load(addr).map(u16::from_le_bytes)
    }
    fn read32(&mut self, addr: u32) -> Result<u32, uc_error> {
        self.0.borrow_mut().load(addr).map(u32::from_le_bytes)
    }
    fn write8(&mut self, addr: u32, v: u8) -> Result<(), uc_error> {
        self.0.borrow_mut().store(addr, v.to_le_bytes())
    }
    fn write16(&mut self, addr: u32, v: u16) -> Result<(), uc_error> {
        self.0.borrow_mut().store(addr, v.to_le_bytes())
    }
    fn write32(&mut self, addr: u32, v: u32) -> Result<(), uc_error> {
        self.0.borrow_mut().store(addr, v.to_le_bytes())
    }
    fn take_code_changes(&mut self) -> Vec<Range<u32>> {
        std::mem::take(&mut self.0.borrow_mut().code_changes)
    }
    fn host_page(&mut self, pa: u32, write: bool) -> *mut u8 {
        let bus = &mut *self.0.borrow_mut();
        let Some(i) = bus.window(pa) else { return std::ptr::null_mut() };
        let w = &mut bus.windows[i];
        let page = (pa - w.base) as usize..(pa - w.base) as usize + 0x1000;
        match &mut w.backing {
            Backing::Ram(ram) => ram.get_mut(page).map_or(std::ptr::null_mut(), <[u8]>::as_mut_ptr),
            // stores to flash are commands
            Backing::Nor(flash) if !write && bus.nor.reads_array(page.start + *flash as usize) => bus
                .nor
                .array()
                .get(page.start + *flash as usize..page.end + *flash as usize)
                .map_or(std::ptr::null_mut(), |p| p.as_ptr().cast_mut()),
            Backing::Nor(_) => std::ptr::null_mut(),
        }
    }
    fn host_range(&mut self, pa: u32, size: u32, write: bool) -> *mut u8 {
        let bus = &mut *self.0.borrow_mut();
        let Some(i) = bus.window(pa) else { return std::ptr::null_mut() };
        let w = &mut bus.windows[i];
        let range = (pa - w.base) as usize..(pa - w.base) as usize + size as usize;
        match &mut w.backing {
            Backing::Ram(ram) => ram.get_mut(range).map_or(std::ptr::null_mut(), <[u8]>::as_mut_ptr),
            Backing::Nor(flash) if !write && range.end <= w.size as usize => {
                let flash = *flash as usize + range.start;
                let readable = (flash..flash + size as usize).step_by(bus.nor.block_size()).chain([flash + size as usize - 1]).all(|at| bus.nor.reads_array(at));
                if readable { bus.nor.array()[flash..].as_ptr().cast_mut() } else { std::ptr::null_mut() }
            }
            Backing::Nor(_) => std::ptr::null_mut(),
        }
    }
    fn take_remap(&mut self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().remap)
    }
    fn set_time(&mut self, icount: u64) {
        self.0.borrow().timers.lock().unwrap().now = self.1.get().time(icount);
    }
    /// Only memory is executable: a jump into registers is a fetch fault.
    fn mapped(&self, addr: u32) -> bool {
        self.0.borrow().window(addr).is_some()
    }
}

/// Enter an exception: LR as given, SPSR = CPSR, the mode in ARM state with I set, pc = the vector.
fn enter(cpu: &mut Cpu<'static>, mode: u32, vector: u32, lr: u32) {
    let cpsr = cpu.reg_read(RegisterARM::CPSR).unwrap() as u32;
    cpu.reg_write(RegisterARM::CPSR, ((cpsr & !0x3F) | 0x80 | mode).into()).unwrap();
    cpu.reg_write(RegisterARM::SPSR, cpsr.into()).unwrap();
    cpu.reg_write(RegisterARM::LR, lr.into()).unwrap();
    cpu.set_pc(vector.into()).unwrap();
}

/// Distinct code blocks remembered for the transcript.
const TRAIL: usize = 16;

/// What the phone notices of a cable that is pulled out, in milliseconds since then: first nothing
/// comes any more, which the controller calls suspended after 3 ms (USB 2.0, 7.1.7.6), and then the power goes.
/// The firmware needs this order. If the power goes first while it has something to send, its
/// servers answer nothing any more until the phone is restarted \[H\].
const SUSPEND: u64 = 3;
const POWER_OFF: u64 = 10;
/// Another computer gets the phone only then.
const PLUG_AGAIN: u64 = 100;

/// The phone's USB socket.
#[derive(Default)]
struct Cable {
    /// At the other end.
    computer: Option<Arc<Mutex<dyn UsbHost>>>,
    /// When it was pulled out, until the phone has noticed all of it.
    pulled: Option<u64>,
}

/// CPU, bus and bring-up diagnostics.
pub struct RapMachine {
    board: Board,
    /// Flash offsets of the secure ROM's applications.
    applications: secure_rom::Applications,
    pub cpu: Cpu<'static>,
    pub mmio: MmioLog,
    /// Shared interrupt-controller state (also drives [`TIMER_IRQ`]).
    pub intc: Arc<Mutex<IntcState>>,
    /// Shared timer state; its clock follows [`RapMachine::guest_time`].
    pub timers: Arc<Mutex<TimersState>>,
    /// I2C controller state, with its transfer log.
    pub i2c: Arc<Mutex<I2cState>>,
    /// Registers of the power chips, with their transaction log.
    pub cbus: Arc<Mutex<CbusState>>,
    /// Bluetooth chip, with its packet log.
    pub bluetooth: Arc<Mutex<BtState>>,
    /// The DSP's end of the message link, with its message log.
    pub dsp: Arc<Mutex<DspState>>,
    /// The display, with what it shows.
    pub lcd: Arc<Mutex<LcdState>>,
    keypad: Arc<Mutex<KeypadState>>,
    mmc: Arc<Mutex<MmcState>>,
    sim: Arc<Mutex<sim::SimState>>,
    camera: Option<Arc<Mutex<CameraState>>>,
    usb: Rc<RefCell<Cable>>,
    dma: Arc<Mutex<DmaState>>,
    udc: Arc<Mutex<UdcState>>,
    pins: Arc<Mutex<GpioState>>,
    tearing: Arc<Mutex<TearingState>>,
    charging: Rc<Cell<bool>>,
    /// When a card that goes in or out has passed the switch, or 0.
    card_passed: Rc<Cell<u64>>,
    snapshot_base: RefCell<std::sync::Weak<snapshot::FlashBase>>,
    /// IRQ exception entries performed by [`RapMachine::run`].
    pub irq_count: u64,
    /// Every secure-ROM call so far, in order.
    pub secure_calls: Vec<SecureCall>,
    /// Give the DRM database [`secure_rom::SYNTHETIC_DRM_KEY`]. Off by default.
    pub synthetic_drm_key: bool,
    /// See [`Board`].
    lock_server: bool,
    identity: Identity,
    random: Option<ChaCha20Rng>,
    bus: Rc<RefCell<PhysBus>>,
    pace: Rc<Cell<Pace>>,
    /// The firmware has restarted the phone.
    reset: Arc<AtomicBool>,
    faults: Rc<Cell<Faults>>,
    /// Lets the devices act and sets the next `poll_at`.
    poll: Rc<dyn Fn(&mut Cpu<'static>)>,
}

/// Nemu's card, with the number for texts if the saved card has none.
fn nemu_card(saved: Option<&[u8]>) -> nemu_sim::Card {
    let mut card = nemu_sim::Card::new();
    card.set_imsi([0x09, 0x10, 0x10, 0x10, 0x10, 0x03, 0x10, 0x93]);
    card.restore(saved.unwrap_or_default());
    card.set_message_centre();
    card
}

impl RapMachine {
    /// The phone at reset, as its boot loader would leave it: with its RAM, the boot info, and
    /// r2 pointing to that. `nor` is what the flash holds, from [`nor_from_fpsx`] or
    /// [`RapMachine::saved`].
    pub fn new(board: &Board, nor: std::sync::Arc<[u8]>) -> Result<Self, Unfit> {
        let layout = Self::layout(board, &nor)?;
        let mut machine = Self::with_layout(board, nor, &layout, &[IRAM, board.ram]);
        let blocks = bootinfo::boot_info(board, &layout);
        for (addr, data) in &blocks {
            machine.write_ram(*addr, data);
        }
        machine.cpu.reg_write(RegisterARM::R2, blocks[0].0.into()).unwrap();
        Ok(machine)
    }

    /// Without boot info, and with this RAM (address, size) instead of the phone's: for tests
    /// of the devices.
    pub fn bare(board: &Board, nor: std::sync::Arc<[u8]>, ram: &[(u32, u32)]) -> Result<Self, Unfit> {
        let layout = Self::layout(board, &nor)?;
        Ok(Self::with_layout(board, nor, &layout, ram))
    }

    fn layout(board: &Board, nor: &[u8]) -> Result<Layout, Unfit> {
        if nor.len() != board.flash_size() {
            let [has, wants] = [nor.len(), board.flash_size()].map(|n| n >> 20);
            return Err(Unfit(format!("its storage has {has} MB, but the model has {wants} MB")));
        }
        let layout = Layout::read(nor, &board.loader_images)?;
        // The flash is at 0 as well, so the windows of its parts must lie behind it. What is mapped to
        // the last page of all addresses is there, too.
        let used = [("the flash", NOR_PA_BASE, board.flash.size), ("the IRAM", IRAM.0, IRAM.1), ("the memory", board.ram.0, board.ram.1), ("the last page", 0x3FFF_F000, 0x1000)];
        let parts = [
            ("the program", bootinfo::physical(board.program_va), layout.mcusw.1),
            ("the PPM", bootinfo::ppm_physical(board, &layout), layout.ppm.1),
        ];
        for (part, base, size) in parts {
            let other = used.into_iter().chain(PERIPHERALS).find(|&(_, b, s)| overlap((base, size), (b, s)));
            if let Some((other, ..)) = other {
                return Err(Unfit(format!("{part} would lie over {other}, at 0x{base:08X}; is `program-va` right?")));
            }
        }
        Ok(layout)
    }

    fn with_layout(board: &Board, nor: std::sync::Arc<[u8]>, layout: &Layout, ram: &[(u32, u32)]) -> Self {
        let mmio = MmioLog::default();
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let timers = Arc::new(Mutex::new(TimersState::new(board)));
        let i2c = Arc::new(Mutex::new(I2cState::new(board)));
        let cbus = Arc::new(Mutex::new(CbusState::new(board)));
        let bluetooth = Arc::new(Mutex::new(BtState::new(board)));
        let dma = Arc::new(Mutex::new(DmaState::default()));
        let bt = Bluetooth { state: bluetooth.clone(), dma: dma.clone(), intc: intc.clone() };
        let dsp = Arc::new(Mutex::new(DspState::new(board)));
        let lcd = Arc::new(Mutex::new(LcdState::new(board)));
        let keypad = Arc::new(Mutex::new(KeypadState::new(board)));
        let mmc = Arc::new(Mutex::new(MmcState::default()));
        let udc = Arc::new(Mutex::new(UdcState::default()));
        let usb: Rc<RefCell<Cable>> = Default::default();
        let reset: Arc<AtomicBool> = Default::default();
        let faults: Rc<Cell<Faults>> = Default::default();
        let tearing = Arc::new(Mutex::new(TearingState::new(board)));
        let pins = Arc::new(Mutex::new(GpioState::default()));
        let charging = Rc::new(Cell::new(false));
        let card_passed = Rc::new(Cell::new(0));
        keypad.lock().unwrap().set_card(board.card_rests_high, &mut intc.lock().unwrap());
        let camera = board.camera.as_ref().map(|c| Arc::new(Mutex::new(CameraState::new(c.size, board.hz))));
        let sim = Arc::new(Mutex::new(sim::SimState::new(board.hz)));
        let devices = Devices {
            clock_ratio: board.clock_ratio,
            log: &mmio,
            timers: &timers,
            i2c: &i2c,
            cbus: &cbus,
            bt: &bt,
            dsp: &dsp,
            lcd: &lcd,
            keypad: &keypad,
            mmc: &mmc,
            udc: &udc,
            reset: &reset,
            pins: &pins,
            tearing: &tearing,
            camera: &camera,
            sim: &sim,
        };
        let mut phys = PhysBus::new(board, nor, layout, devices);
        for &(base, size) in ram {
            let backing = Backing::Ram(vec![0; size as usize]);
            phys.windows.push(Window { base, size, backing });
        }
        let bus = Rc::new(RefCell::new(phys));
        let pace = Rc::new(Cell::new(Pace { icount: 0, time: 0, percent: 100 }));
        let mut cpu = Cpu::new(Box::new(CpuPort(bus.clone(), pace.clone())));

        let (clock, lines) = (timers.clone(), intc.clone());
        let (chip, coprocessor, display) = (bt, dsp.clone(), lcd.clone());
        let (i2c_bus, power, memory, card) = (i2c.clone(), cbus.clone(), bus.clone(), mmc.clone());
        let (controller, cable) = (udc.clone(), usb.clone());
        let tearing_signal = tearing.clone();
        let converter = board.converter;
        let (eye, keys) = (camera.clone(), keypad.clone());
        let reader = sim.clone();
        // Devices act and interrupts are checked once per counter tick. Register accesses in
        // between get the time from `Bus::set_time`.
        let (speed, stops) = (pace.clone(), reset.clone());
        let (charger_state, switch) = (charging.clone(), card_passed.clone());
        let (hz, tick) = (board.hz, board.hz.counter_tick());
        let poll = Rc::new(move |cpu: &mut Cpu<'static>| {
            cpu.poll_at = cpu.icount + speed.get().instructions(tick);
            let now = speed.get().time(cpu.icount);
            clock.lock().unwrap().now = now;
            chip.poll(now, &mut memory.borrow_mut());
            reader.lock().unwrap().poll(now, &mut lines.lock().unwrap());
            display.lock().unwrap().poll(
                now,
                &mut chip.dma.lock().unwrap(),
                &mut memory.borrow_mut(),
                &mut lines.lock().unwrap(),
            );
            card.lock().unwrap().poll(
                now,
                &mut chip.dma.lock().unwrap(),
                &mut memory.borrow_mut(),
                &mut lines.lock().unwrap(),
            );
            let mut cable = cable.borrow_mut();
            if let Some(since) = cable.pulled {
                let gone = now.saturating_sub(since);
                if gone >= hz.millis(SUSPEND) {
                    controller.lock().unwrap().suspend(&mut lines.lock().unwrap());
                }
                if gone >= hz.millis(POWER_OFF) {
                    power.lock().unwrap().set_usb_power(false, &mut lines.lock().unwrap());
                }
                if gone >= hz.millis(PLUG_AGAIN) {
                    cable.pulled = None;
                    power.lock().unwrap().set_usb_power(cable.computer.is_some(), &mut lines.lock().unwrap());
                }
            } else if let Some(computer) = &cable.computer {
                let mut port = Port {
                    udc: &mut controller.lock().unwrap(),
                    dma: &mut chip.dma.lock().unwrap(),
                    bus: &mut memory.borrow_mut(),
                    intc: &mut lines.lock().unwrap(),
                };
                computer.lock().unwrap().poll(hz.duration(now), &mut port);
            }
            drop(cable);
            let mut avilma = power.lock().unwrap();
            avilma.poll(now, &mut lines.lock().unwrap());
            if avilma.powered_off || stops.load(Relaxed) {
                cpu.emu_stop().unwrap();
            }
            let alarm = avilma.chip_read(cbus::AVILMA, 5);
            drop(avilma);
            if (1..=now).contains(&switch.get()) {
                switch.set(0);
                keys.lock().unwrap().set_card(true, &mut lines.lock().unwrap());
            }
            tearing_signal.lock().unwrap().poll(now, &mut lines.lock().unwrap());
            let mut i2c = i2c_bus.lock().unwrap();
            i2c.poll(now, &mut lines.lock().unwrap());
            if let (Some(chip), Some(registers)) = (converter, i2c.converter()) {
                let wants = converter::asks(chip.kind, registers) && coprocessor.lock().unwrap().wants_music(now);
                keys.lock().unwrap().set_edge(chip.pin, wants, &mut lines.lock().unwrap());
            }
            if let Some(tuner) = i2c.tuner() {
                tuner.poll(now);
                keys.lock().unwrap().set_tuner(tuner.interrupts(), &mut lines.lock().unwrap());
            }
            if let (Some(eye), Some(sensor)) = (&eye, i2c.sensor()) {
                eye.lock().unwrap().poll(
                    now,
                    sensor,
                    &mut chip.dma.lock().unwrap(),
                    &mut memory.borrow_mut(),
                    &mut lines.lock().unwrap(),
                );
            }
            drop(i2c);
            let mut dsp = coprocessor.lock().unwrap();
            dsp.requests.clock.register = alarm;
            dsp.poll(now, &mut memory.borrow_mut(), &mut lines.lock().unwrap());
            let paid = dsp.requests.clock.take_paid();
            let charger = dsp.requests.calibrated && dsp.requests.charger;
            drop(dsp);
            if charger_state.replace(charger) != charger {
                power.lock().unwrap().set_charger(charger, &mut lines.lock().unwrap());
            }
            if paid > 0 {
                power.lock().unwrap().paid(paid);
            }
            cpu.irq_request(irq_level(&clock, &lines, now));
        });
        let hook = poll.clone();
        cpu.add_block_hook(1, 0, move |cpu, _, _| hook(cpu)).unwrap();
        // Without a hook the CPU silently skips every undefined instruction. Skip only CP14 (trace
        // configuration, which the firmware expects to work [M]). A register of CP15 that the CPU
        // does not know is nemu's gap and ends the run.
        // ponytail: reads the opcode at pc as a physical address; needs a CPU
        // translate API once the MMU maps code elsewhere.
        let taken = faults.clone();
        cpu.add_insn_invalid_hook(move |cpu| {
            let pc = Self::pc_of(cpu);
            let thumb = Self::thumb_of(cpu);
            let transfer = cpu.bus_mut().read32(pc).ok().filter(|i| !thumb && i >> 28 != 0xF).map(|i| i & 0x0F00_0F00);
            if transfer == Some(0x0E00_0F00) && cpu.reg_read(RegisterARM::CPSR).unwrap() & 0x1F != 0x10 {
                return false;
            }
            if transfer == Some(0x0E00_0E00) {
                eprintln!("warning: skipped CP14 access at 0x{pc:08X}");
                cpu.set_pc(u64::from(pc.wrapping_add(4))).unwrap();
            } else {
                taken.set(taken.get().and(cpu, FaultKind::Undefined, pc));
                enter(cpu, 0x1B, 0xFFFF_0004, pc.wrapping_add(if thumb { 2 } else { 4 }));
            }
            true
        })
        .unwrap();
        // The firmware's own handlers write down what happened and restart the phone.
        let taken = faults.clone();
        cpu.add_intr_hook(move |cpu, number| {
            let pc = Self::pc_of(cpu);
            match number {
                SWI => enter(cpu, 0x13, 0xFFFF_0008, pc), // pc is at the next instruction already
                PREFETCH_ABORT | BKPT => {
                    taken.set(taken.get().and(cpu, FaultKind::Fetch, pc));
                    enter(cpu, 0x17, 0xFFFF_000C, pc.wrapping_add(4));
                }
                DATA_ABORT => {
                    let address = cpu.cp15(6, 0, 0).expect("it has this register");
                    taken.set(taken.get().and(cpu, FaultKind::Access(address), pc));
                    enter(cpu, 0x17, 0xFFFF_0010, pc.wrapping_add(8));
                }
                n => unreachable!("the CPU has no exception {n}"),
            }
        })
        .unwrap();
        cpu.set_pc((board.program_va + layout.entry).into()).unwrap();
        let applications = secure_rom::Applications { crypt: layout.pa_crypt, esn: layout.pa_esn, sl: layout.pa_sl };
        RapMachine { board: board.clone(), applications, cpu, mmio, intc, timers, i2c, cbus, bluetooth, dsp, lcd, keypad, mmc, sim, camera, usb, dma, udc, pins, tearing, charging, card_passed, snapshot_base: Default::default(), irq_count: 0, secure_calls: Vec::new(), lock_server: board.lock_server, synthetic_drm_key: board.synthetic_drm_key, identity: Identity::default(), random: None, bus, pace, reset, faults, poll }
    }

    /// What it was made from.
    pub fn board(&self) -> &Board {
        &self.board
    }

    /// A length of the phone's time.
    pub fn duration(&self, cycles: u64) -> Duration {
        self.board.hz.duration(cycles)
    }

    fn pc_of(cpu: &Cpu) -> u32 {
        cpu.reg_read(RegisterARM::PC).unwrap() as u32
    }

    fn thumb_of(cpu: &Cpu) -> bool {
        cpu.reg_read(RegisterARM::CPSR).unwrap() & 0x20 != 0
    }

    pub fn pc(&self) -> u32 {
        Self::pc_of(&self.cpu)
    }

    pub fn thumb(&self) -> bool {
        Self::thumb_of(&self.cpu)
    }

    /// Set a general-purpose register (0-15) or CPSR/SPSR (13).
    pub fn reg_write(&mut self, reg: u32, value: u32) -> Result<(), uc_error> {
        use nemu_cpu_arm926::Reg;
        self.cpu.reg_write(Reg(reg as i32), value.into())
    }

    /// Give the phone its IMEI, Bluetooth address and serial numbers. Before the first
    /// [`RapMachine::run`], and at every start: only the serial numbers are saved in the
    /// flash, and corrected there if they differ. Another identity costs the phone its
    /// Bluetooth pairings, because the other side knows the old address.
    pub fn set_identity(&mut self, identity: Identity) {
        self.dsp.lock().unwrap().requests.set_identity(&identity);
        self.identity = identity;
    }

    /// Where the phone's random numbers come from: 32 bytes from the host's secure generator,
    /// new ones at every start and unrelated to the [`Identity`]. Before the first
    /// [`RapMachine::run`].
    ///
    /// They are an input of the run like a key press: a recording must contain them, and the
    /// same ones give the same run. Keep them secret otherwise. Without them the firmware's
    /// requests fail, with a warning.
    pub fn set_random_seed(&mut self, seed: [u8; 32]) {
        self.random = Some(ChaCha20Rng::from_seed(seed));
    }

    /// Start the phone with the fake SIM that the firmware contains (0xF0420904): no question
    /// about the missing card, and no flight mode. Before the first [`RapMachine::run`], at
    /// every start.
    ///
    /// **The first start with it deletes the phone's call log.** So leave it out for a phone
    /// that was used without one, until its owner asks for it.
    pub fn insert_fake_sim(&mut self) {
        self.dsp.lock().unwrap().requests.insert_fake_sim();
    }

    /// Insert Nemu's card in the reader before the first run. Its subscriber identity matches
    /// the firmware's built-in card, and it has a message centre for texts if the saved card
    /// has none. `saved` comes from [`RapMachine::sim`].
    /// Existing phones must keep their selected card unless a change was approved.
    pub fn insert_sim(&mut self, saved: Option<&[u8]>) {
        self.sim.lock().unwrap().card = Some(nemu_card(saved));
        self.cbus.lock().unwrap().sim_reader = true;
    }

    /// The writable contents of Nemu's card; absent for the built-in card or no card.
    pub fn sim(&self) -> Option<Vec<u8>> {
        self.sim.lock().unwrap().card.as_ref().map(nemu_sim::Card::saved)
    }

    /// Changes to the card since this start, for saving it with the phone.
    pub fn sim_changes(&self) -> u64 {
        self.sim.lock().unwrap().card.as_ref().map_or(0, |card| card.changes)
    }

    /// Update only names that Nemu put on its card, as on a 3310.
    pub fn update_names(&mut self, names: &[(String, String)]) {
        if let Some(card) = &mut self.sim.lock().unwrap().card { card.update_names(names); }
    }

    /// Give Nemu's card the number assigned to this phone.
    pub fn set_number(&mut self, number: &str) {
        if let Some(card) = &mut self.sim.lock().unwrap().card { card.set_number(number); }
    }

    /// Let the phone find a GSM network that lives in this machine: it registers and shows the
    /// network's name. It refuses calls and messages, and the phone does not even
    /// try emergency calls. IP packets go to [`RapMachine::take_packet`] and no further. At every
    /// start; a phone that runs finds it when it searches again. Without a call to this, there is no network.
    ///
    /// Panics if there is no SIM: call [`RapMachine::insert_fake_sim`] first.
    pub fn start_network(&mut self, network: Network) {
        let mut dsp = self.dsp.lock().unwrap();
        assert!(dsp.requests.has_fake_sim() || self.sim.lock().unwrap().card.is_some(), "a phone without a SIM does not register");
        dsp.come_into_reach(network);
    }

    /// Take the phone out of the reach of its network, as in a tunnel. Its calls end. To the caller there is no network
    /// then, until [`RapMachine::start_network`] brings the phone back to this one. A phone that is to find a network
    /// later needs this before its first [`RapMachine::run`]: one that gets no answer when it searches waits for minutes.
    pub fn leave_network(&mut self) {
        let now = self.guest_time();
        self.dsp.lock().unwrap().leave_reach(now);
    }

    /// Let the network tell the phone the time when it registers: seconds since 1970 in UTC,
    /// and the time zone in quarters of an hour east of it. The phone only takes it if "Auto-update
    /// of time" is on in its settings, which it is not in a new phone. Ignored without a network.
    ///
    /// The network's clock goes on with the phone's time, and [`RapMachine::advance_clock`]
    /// moves it too. An input like a key press.
    pub fn set_network_clock(&mut self, utc: u64, zone: i8) {
        let now = self.guest_time();
        if let Some(radio) = self.dsp.lock().unwrap().radio() {
            radio.set_clock(now, utc, zone);
        }
    }

    /// How full the battery is, in percent; 100 in a new machine. The phone gets the voltage for
    /// that part of its bars, and never so little that it warns or switches off. It shows a
    /// change within 3 minutes. An input like a key press.
    pub fn set_battery(&mut self, percent: u8) {
        self.cbus.lock().unwrap().set_battery(percent);
    }

    /// The voltage of the battery in mV instead, from 2581 to 5249, whatever the phone does then. Until the next
    /// [`RapMachine::set_battery`].
    pub fn set_battery_voltage(&mut self, millivolts: u16) {
        self.cbus.lock().unwrap().set_battery_voltage(millivolts);
    }

    /// How warm the battery is, in degrees Celsius; 25 in a new machine. An input like a key press.
    pub fn set_battery_temperature(&mut self, celsius: i8) {
        self.cbus.lock().unwrap().set_battery_temperature(celsius);
    }

    /// Have the phone save the calibration of its measurements that it gets in the factory, if it has none. Without one it
    /// does not charge. Before the first [`RapMachine::run`]. It counts from the next start on, see
    /// [`RapMachine::can_charge`].
    pub fn calibrate(&mut self) {
        self.dsp.lock().unwrap().requests.calibrate();
    }

    /// Does this phone know since its start how to charge? It says so only some seconds after that.
    pub fn can_charge(&self) -> bool {
        self.dsp.lock().unwrap().requests.calibrated
    }

    /// Plug a charger in or pull it out. The phone hears of it only if it can charge, or it would say "Charger not
    /// supported". An input like a key press.
    pub fn set_charger(&mut self, on: bool) {
        self.dsp.lock().unwrap().requests.charger = on;
    }

    /// Open a slide phone or close it. It starts closed; other phones have no slider.
    pub fn set_slider(&mut self, open: bool) {
        self.keypad.lock().unwrap().set_slider(open, &mut self.intc.lock().unwrap());
    }

    /// Whether a slide phone is open. `None` for the others.
    pub fn slider(&self) -> Option<bool> {
        self.board.slider?;
        Some(self.keypad.lock().unwrap().is_open())
    }

    /// Plug a headset in or pull it out. An input like a key press. Its own key is `headset` in [`RapMachine::set_key`].
    pub fn set_headset(&mut self, on: bool) {
        let (on, mut intc) = (on && self.board.headset, self.intc.lock().unwrap());
        let mut cbus = self.cbus.lock().unwrap();
        let key = cbus.has_headset_key();
        cbus.set_headset(on, key, &mut intc);
        self.keypad.lock().unwrap().set_plug(on, &mut intc);
        self.tearing.lock().unwrap().set_switch(self.board.plug, !on, &mut intc);
    }

    /// The stations that the FM radio can receive.
    pub fn set_stations(&mut self, stations: Vec<Station>) {
        match self.i2c.lock().unwrap().tuner() {
            Some(tuner) => tuner.stations = stations,
            None => self.cbus.lock().unwrap().radio.stations = stations,
        }
    }

    /// While the FM radio is on: its frequency in kHz, and whether it is to be heard. The host has to play the station.
    pub fn radio(&self) -> Option<(u32, bool)> {
        match self.i2c.lock().unwrap().tuner() {
            Some(tuner) => tuner.plays(),
            None => self.cbus.lock().unwrap().plays(),
        }
    }

    /// How well the phone receives its network, 0 to 4 bars; 4 in a new machine. It gets at least
    /// one, so that it stays in the network. Ignored without a network. An input like a key press.
    pub fn set_signal(&mut self, bars: u8) {
        if let Some(radio) = self.dsp.lock().unwrap().radio() {
            radio.set_signal(bars);
        }
    }

    /// The same in dBm, whatever the phone does then. A good one has -60, and below -110 there is hardly any.
    pub fn set_signal_level(&mut self, dbm: i8) {
        if let Some(radio) = self.dsp.lock().unwrap().radio() {
            radio.set_level(dbm);
        }
    }

    /// Have the network send the phone the settings for a data connection, as an operator does,
    /// with this start page for the browser. The phone shows them to its user, who can save them.
    /// Ignored without a network; until the phone has registered, the message waits.
    pub fn send_settings(&mut self, page: &str) {
        if let Some(radio) = self.dsp.lock().unwrap().radio() {
            radio.send_settings(page);
        }
    }

    /// Has the phone not received all of [`RapMachine::send_settings`] yet?
    pub fn is_sending_settings(&self) -> bool {
        self.dsp.lock().unwrap().radio().is_some_and(|r| r.is_sending())
    }

    /// Let the phone send text messages to the network, see [`nemu_gsm::Cell::take_texts`].
    /// The built-in card needs a message centre saved through the phone. Nemu's card has one
    /// before startup. Call again on a running phone to restore its centre if it has none.
    /// Ignored without a network.
    pub fn take_texts(&mut self) {
        let built_in_card = self.sim.lock().unwrap().card.is_none();
        let dsp = &mut *self.dsp.lock().unwrap();
        if let Some(radio) = &mut dsp.radio {
            radio.cell().take_texts();
            dsp.requests.set_message_centre(built_in_card);
        }
    }

    /// The network, for text messages. `None` without one. Messages for the phone are an input
    /// like a key press.
    pub fn with_cell<T>(&mut self, f: impl FnOnce(&mut nemu_gsm::Cell) -> T) -> Option<T> {
        self.dsp.lock().unwrap().radio().map(|radio| f(radio.cell()))
    }

    /// The next IP packet that the phone sends over its data connection. Between two calls of
    /// [`RapMachine::run`], like everything that comes from the outside. The network itself
    /// leads nowhere: what becomes of the packets is up to the caller.
    pub fn take_packet(&mut self) -> Option<Vec<u8>> {
        self.dsp.lock().unwrap().radio()?.take_packet()
    }

    /// Has the phone a data connection?
    pub fn is_connected(&self) -> bool {
        self.dsp.lock().unwrap().radio().is_some_and(|r| r.is_connected())
    }

    /// Has the phone a data connection, with room for another packet? The radio is slow.
    pub fn has_packet_room(&self) -> bool {
        self.dsp.lock().unwrap().radio().is_some_and(|r| r.has_packet_room())
    }

    /// Send the phone an IP packet, to the address [`PHONE`] and of at most [`LONGEST`] octets.
    /// An input like a key press.
    pub fn send_packet(&mut self, packet: &[u8]) {
        if let Some(radio) = self.dsp.lock().unwrap().radio() {
            radio.send_packet(packet);
        }
    }

    /// Put a memory card in, before the start or while the phone runs. Up to 32 GB. The phone
    /// writes to it at once, unless it is `read_only`.
    ///
    /// Everything the phone writes goes straight to `device`. Nobody else may change the
    /// content until [`RapMachine::remove_card`], or it will be damaged.
    pub fn insert_card(&mut self, device: Box<dyn BlockDevice>, read_only: bool) -> Result<(), CardError> {
        if !self.board.card_slot() {
            return Err(CardError::NoSlot);
        }
        self.mmc.lock().unwrap().insert(device, read_only)?;
        self.move_switch(true);
        Ok(())
    }

    /// Take the memory card out; `None` if there is none. As with a real phone, what it was
    /// writing is lost. Before the next card goes in, let the phone run for a
    /// moment, or it may not notice the change; 0.2 s of its time were enough \[H\].
    pub fn remove_card(&mut self) -> Option<Box<dyn BlockDevice>> {
        self.move_switch(false);
        self.mmc.lock().unwrap().remove()
    }

    /// What the switch of the card slot says when a card has gone in or out.
    fn move_switch(&self, card: bool) {
        let passes = self.board.card_rests_high;
        if passes {
            self.card_passed.set(self.guest_time() + self.board.hz.millis(CARD_PASSES));
        }
        self.keypad.lock().unwrap().set_card(card && !passes, &mut self.intc.lock().unwrap());
        self.tearing.lock().unwrap().set_switch(self.board.card_on_bank_0.unwrap_or(0), card, &mut self.intc.lock().unwrap());
    }

    /// Does the phone want pictures of the host's camera now? Never without a camera. It goes on
    /// for a moment after the phone has switched the camera off, because it often does so only to change its settings.
    pub fn wants_camera(&self) -> bool {
        self.camera.as_ref().is_some_and(|c| c.lock().unwrap().wanted())
    }

    /// What the host's camera sees now, in the place of the last picture, which comes back in `frame` for its
    /// memory. Ignored unless [`RapMachine::wants_camera`]. The phone takes 15 pictures in a second of its
    /// time; it sees the same one again if there is no new one, and black before the first.
    ///
    /// The phone holds it upright and sees its middle in its own shape, 3 to 4. An input like a key press.
    pub fn set_camera_frame(&mut self, frame: &mut CameraFrame) {
        if let Some(camera) = &self.camera {
            camera.lock().unwrap().set_frame(frame);
        }
    }

    /// Does the phone listen to its microphone now?
    pub fn wants_microphone(&self) -> bool {
        self.dsp.lock().unwrap().listens()
    }

    /// In a call: the volume that the user chose, 0 to 9, and whether he has muted the microphone.
    pub fn call_sound(&self) -> (u8, bool) {
        self.dsp.lock().unwrap().call_sound
    }

    /// What the host's microphone has heard since the last call: 8000 samples in a second of the phone's time, one channel.
    /// Ignored unless [`RapMachine::wants_microphone`]. The phone hears silence where there is nothing. An input like a
    /// key press.
    pub fn hear(&mut self, samples: &[i16]) {
        let mut dsp = self.dsp.lock().unwrap();
        if dsp.listens() {
            dsp.microphone.hear(samples);
        }
    }

    /// Connect the phone to a computer with the USB cable, before the start or while it runs.
    /// Another computer that was connected loses it. Nothing happens if the phone has no socket,
    /// see [`Board::usb`].
    ///
    /// The computer acts within [`RapMachine::run`]. What it takes in from the outside is an
    /// input like a key press: for runs that can be repeated, give it that only between runs.
    /// A real computer has timeouts, so run the phone at its normal speed.
    pub fn plug_usb(&mut self, computer: Arc<Mutex<dyn UsbHost>>) {
        self.unplug_usb();
        if !self.board.usb {
            return;
        }
        let mut cable = self.usb.borrow_mut();
        cable.computer = Some(computer);
        if cable.pulled.is_none() {
            self.cbus.lock().unwrap().set_usb_power(true, &mut self.intc.lock().unwrap());
        }
    }

    /// Pull the USB cable out. The computer hears about it before this returns, the phone within
    /// the next milliseconds of its time.
    pub fn unplug_usb(&mut self) {
        let mut cable = self.usb.borrow_mut();
        if cable.pulled.is_none() && self.cbus.lock().unwrap().has_usb_power() {
            cable.pulled = Some(self.guest_time());
        }
        if let Some(computer) = cable.computer.take() {
            computer.lock().unwrap().poll(self.duration(self.guest_time()), &mut Unplugged);
        }
    }

    /// Use the Bluetooth controller, which is told the phone's time. Between two calls of
    /// [`RapMachine::run`], to exchange messages with other phones.
    pub fn with_bluetooth<T>(&self, f: impl FnOnce(&mut nemu_bluetooth::Controller, nemu_bluetooth::Time) -> T) -> T {
        f(&mut self.bluetooth.lock().unwrap().controller, self.board.hz.count(self.guest_time(), 1_000_000))
    }

    /// Use a real Bluetooth adapter from now on, or Nemu's own controller again. Before the first
    /// [`RapMachine::run`].
    pub fn set_bluetooth_adapter(&self, adapter: Option<nemu_bluetooth::Adapter>) {
        self.bluetooth.lock().unwrap().adapter = adapter;
    }

    /// The same as [`RapMachine::with_bluetooth`] for that adapter. `None` if there is none.
    pub fn with_adapter<T>(&self, f: impl FnOnce(&mut nemu_bluetooth::Adapter) -> T) -> Option<T> {
        self.bluetooth.lock().unwrap().adapter.as_mut().map(f)
    }

    /// Keep the packets of the Bluetooth controller from now on, for
    /// [`RapMachine::replay_bluetooth`]. Before the first [`RapMachine::run`].
    pub fn record_bluetooth(&mut self) {
        self.bluetooth.lock().unwrap().recording = Some(Vec::new());
    }

    /// What was kept since the last call.
    pub fn take_bluetooth_recording(&mut self) -> Vec<bluetooth::Input> {
        self.bluetooth.lock().unwrap().recording.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Give the phone these packets at their times, instead of what the controller says. The
    /// same start, keys and packets give the same run, without the other phones. Before the
    /// first [`RapMachine::run`].
    pub fn replay_bluetooth(&mut self, inputs: Vec<bluetooth::Input>) {
        self.bluetooth.lock().unwrap().replay = Some(inputs.into());
    }

    /// Press or release a key, by its name in the profile. False if the phone has no such key. `headset` is the key on the
    /// cable of the headset, if one is in.
    pub fn set_key(&mut self, name: &str, down: bool) -> bool {
        if name == "headset" {
            let mut cbus = self.cbus.lock().unwrap();
            let on = cbus.has_headset();
            cbus.set_headset(on, down, &mut self.intc.lock().unwrap());
            return on;
        }
        if name == self.board.power_key {
            self.set_power_key(down);
            return true;
        }
        let Some(key) = self.board.keys.iter().position(|key| key == name && !name.is_empty()) else { return false };
        self.keypad.lock().unwrap().set(key, down, &mut self.intc.lock().unwrap());
        true
    }

    /// Press or release the power key, which is the end key of the 2700. It is down in a new
    /// machine, as it is when a phone is switched on, and goes up by itself after 1 s of
    /// the phone's time unless this is called first. Up too early, the firmware switches off.
    pub fn set_power_key(&mut self, down: bool) {
        self.cbus.lock().unwrap().set_power_key(down, &mut self.intc.lock().unwrap());
    }

    /// Has the firmware switched the phone off? Then [`RapMachine::run`] stops within one
    /// counter tick and does nothing more. To switch the phone on again, make a new machine
    /// from [`RapMachine::saved`].
    pub fn powered_off(&self) -> bool {
        self.cbus.lock().unwrap().powered_off
    }

    /// Has the firmware restarted the phone? It does that when it finds a fault in itself, and
    /// when it wants to start anew. Then [`RapMachine::run`] stops as for
    /// [`RapMachine::powered_off`], and the new machine is made in the same way.
    pub fn restart(&mut self) -> Option<Restart> {
        if !self.reset.load(Relaxed) {
            return None;
        }
        // 0xF029A214 keeps the reason in r4, and pushed its own r4 and return address [M]
        let [reason, stack] = [RegisterARM::R4, RegisterARM::SP].map(|r| self.cpu.reg_read(r).unwrap() as u32);
        Some(Restart { reason, from: self.cpu.peek(stack.wrapping_add(4)).unwrap_or(0) & !1, fault: self.fault() })
    }

    /// The first instruction since the start that the CPU could not do. As on a real phone, the
    /// firmware's handler decides what follows: it restarts the phone. [`RapMachine::run`] ends
    /// with [`uc_error::EXCEPTION`] only if the faults do not stop.
    pub fn fault(&self) -> Option<Fault> {
        self.faults.get().first
    }

    /// Move the phone's clock forward by this many seconds, for example after a pause in which
    /// [`RapMachine::run`] was not called. The firmware does it itself, as when the user sets
    /// the time, within some milliseconds of the phone's time after it has started.
    ///
    /// * An alarm in this time does not ring; the answer names it. It moves to the next day it
    ///   is set for. Reminders of the calendar are shown late. An alarm that rings now stops.
    ///   To let an alarm ring, see [`RapMachine::next_alarm`].
    /// * Less than a minute is kept for the next call. So is a call within 65 s of the last
    ///   time the clock was moved, until these are over.
    /// * Whatever is still to be done is already in [`RapMachine::saved`].
    ///
    /// The seconds are an input like a key press. Ask [`RapMachine::clock_advance`] later for
    /// the result.
    pub fn advance_clock(&mut self, seconds: u64) -> ClockAdvance {
        let now = self.guest_time();
        self.cbus.lock().unwrap().owe(seconds);
        let dsp = &mut *self.dsp.lock().unwrap();
        if let Some(radio) = &mut dsp.radio {
            radio.advance_clock(seconds);
        }
        let requests = &mut dsp.requests;
        if let Some(at) = requests.clock.advance(now, seconds, !self.powered_off()) {
            requests.ask_time(at);
        }
        requests.clock.status()
    }

    /// Set the phone's date and time if they are wrong by more than `tolerance` seconds. `local` counts
    /// from 1970, in the phone's time zone. It does that itself, once it has started and its user has
    /// filled in the form of a new phone; see [`RapMachine::is_correcting`]. An input like a key press.
    pub fn correct_clock(&mut self, local: u64, tolerance: u64) {
        let now = self.guest_time();
        let requests = &mut self.dsp.lock().unwrap().requests;
        requests.clock.correct(now, local.saturating_sub(clock::EPOCH), tolerance);
        requests.ask_time(now);
    }

    /// Is [`RapMachine::correct_clock`] still to be done, or not yet in [`RapMachine::saved`]?
    pub fn is_correcting(&self) -> bool {
        self.dsp.lock().unwrap().requests.clock.is_correcting() || self.settling()
    }

    /// What became of the last [`RapMachine::advance_clock`].
    pub fn clock_advance(&self) -> ClockAdvance {
        self.dsp.lock().unwrap().requests.clock.status()
    }

    /// Ask the phone for its alarms. The answer is in [`RapMachine::next_alarm`] after a few
    /// milliseconds of its time, if it has started. An input like a key press.
    pub fn ask_next_alarm(&mut self) {
        let now = self.guest_time();
        let requests = &mut self.dsp.lock().unwrap().requests;
        requests.clock.ask_alarms();
        requests.ask_time(now);
    }

    /// The next alarm, as of the last [`RapMachine::ask_next_alarm`]. Later changes by the
    /// user are not in it, so ask before the phone is paused or saved. With `others`, not only
    /// the alarm clock counts, see [`clock::AlarmKind::Other`].
    ///
    /// To let a paused phone ring in time, go on 2 minutes before the alarm, with the length
    /// of the pause for [`RapMachine::advance_clock`]. That does not work for
    /// [`clock::AlarmKind::Snooze`].
    pub fn next_alarm(&self, others: bool) -> NextAlarm {
        self.dsp.lock().unwrap().requests.clock.next_alarm(self.guest_time(), others)
    }

    /// Collect the sound, the tones and the vibration for [`RapMachine::take_outputs`], from
    /// now on. Off in a new machine. The phone does the same either way.
    pub fn set_outputs(&mut self, on: bool) {
        self.dsp.lock().unwrap().outputs = on.then(VecDeque::new);
    }

    /// What the phone played since the last call, in order; empty unless
    /// [`RapMachine::set_outputs`] is on. Take it after each [`RapMachine::run`]: only the
    /// last 128 events are kept.
    pub fn take_outputs(&mut self) -> VecDeque<Event> {
        self.dsp.lock().unwrap().outputs.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Keep every I2C transfer, Bluetooth packet and DSP message from now on, to look at
    /// later. They grow without limit.
    pub fn keep_logs(&mut self) {
        self.i2c.lock().unwrap().log = true;
        self.bluetooth.lock().unwrap().log = true;
        self.dsp.lock().unwrap().log = true;
    }

    /// Write bytes to a RAM window at `addr`. Panics if the address is not in a RAM window.
    pub fn write_ram(&mut self, addr: u32, data: &[u8]) {
        let mut bus = self.bus.borrow_mut();
        for (i, &byte) in data.iter().enumerate() {
            // the CPU hears of it like of a device's write, in case it is code
            assert!(bus.store_ram(addr + i as u32, byte), "write_ram failed at 0x{:08X}", addr + i as u32);
        }
    }

    pub fn bus(&self) -> Ref<'_, PhysBus> {
        self.bus.borrow()
    }

    /// What the NOR chip holds now, to look at. To keep the phone, use [`RapMachine::saved`].
    pub fn flash(&self) -> Ref<'_, [u8]> {
        Ref::map(self.bus.borrow(), |bus| &bus.nor.array()[..])
    }

    /// The phone as it is without power: the flash, and the registers of its clock for
    /// [`CbusState::set_rtc`]. A machine made from both goes on with everything the firmware
    /// saved. Always take the two from the same call.
    ///
    /// It can be called at any moment. While the firmware changes the clock, which it does at
    /// midnight, when the time or an alarm is set, and at the start, a real phone that loses
    /// its power forgets the date. Then this returns the phone as it was before the change,
    /// at most some seconds ago.
    ///
    /// Drop the flash before the next [`RapMachine::run`], or the chip is copied at the next
    /// write to it.
    pub fn saved(&self) -> (std::sync::Arc<[u8]>, [u16; 4]) {
        let mut flash = self.bus.borrow().nor.array().clone();
        let cbus = self.cbus.lock().unwrap();
        cbus.settle_flash(&mut flash);
        (flash, cbus.rtc())
    }

    /// Does [`RapMachine::saved`] return an earlier state now? It takes 3 s of the phone's time
    /// until the last change of the clock or the alarm is in it.
    pub fn settling(&self) -> bool {
        self.cbus.lock().unwrap().settling()
    }

    /// Most recent distinct block addresses of the last run, oldest first.
    pub fn trail(&self) -> Vec<u32> {
        self.cpu.recent_blocks(TRAIL)
    }

    /// The phone's time in cycles of its CPU at normal speed. Everything but the CPU follows it.
    pub fn guest_time(&self) -> u64 {
        self.pace.get().time(self.cpu.icount)
    }

    /// Let the CPU run this many percent of its normal instructions in the same guest time.
    /// 200 makes the firmware's own work twice as fast, while clocks, timers, sound and the
    /// display keep their pace. 100 in a new machine. An input like a key press: the same
    /// calls at the same instruction counts give the same state.
    pub fn set_cpu_speed(&mut self, percent: u32) {
        assert!(percent > 0, "time would stand still");
        let icount = self.cpu.icount;
        let pace = Pace { icount, time: self.guest_time(), percent };
        self.pace.set(pace);
        self.cpu.poll_at = self.cpu.poll_at.min(icount + pace.instructions(self.board.hz.counter_tick()));
    }

    /// Continue from the current pc for `count` instructions, and on to the next poll point
    /// (see [`Cpu::poll_at`]), entering the IRQ exception whenever the interrupt controller
    /// asks for it. While the CPU waits for an interrupt, time passes and counts as
    /// instructions. Returns early when the phone is off, see [`RapMachine::powered_off`]
    /// and [`RapMachine::restart`].
    pub fn run(&mut self, count: usize) -> Result<(), uc_error> {
        self.cpu.clear_recent_blocks();
        let end = self.cpu.icount + count as u64;
        loop {
            if self.powered_off() || self.reset.load(Relaxed) {
                return Ok(());
            }
            if self.cpu.icount >= end {
                // for whoever reads the registers between runs
                self.timers.lock().unwrap().now = self.guest_time();
                return Ok(());
            }
            // Interrupts are looked for at polls, when the guest unmasks them and when it
            // waits for one, but not because a run begins: how a caller cuts its runs must
            // not matter.
            let line = || self.intc.lock().unwrap().irq_level();
            // an interrupt ends a WFI even if it is masked
            if self.cpu.wfi && !line() {
                let to = self.cpu.poll_at.clamp(self.cpu.icount, end);
                self.cpu.skipped += to - self.cpu.icount;
                self.cpu.icount = to;
                if to >= self.cpu.poll_at {
                    (self.poll)(&mut self.cpu);
                }
                continue;
            }
            if self.cpu.interrupt_pending() && !self.irqs_masked() {
                // the line may have dropped since the last poll
                if line() {
                    self.enter_irq();
                } else {
                    self.cpu.irq_request(false);
                }
            }
            // `run` takes the Thumb state from bit 0 of the address
            let begin = self.pc() | self.thumb() as u32;
            let left = (end - self.cpu.icount) as usize;
            match self.cpu.run(begin.into(), u32::MAX.into(), 0, left) {
                Err(uc_error::FETCH_UNMAPPED) if self.pc() | self.thumb() as u32 == secure_rom::GATEWAY => {
                    self.secure_rom_call()
                }
                r => r?,
            }
            if self.faults.get().count > MOST_FAULTS {
                return Err(uc_error::EXCEPTION);
            }
        }
    }

    fn irqs_masked(&self) -> bool {
        self.cpu.reg_read(RegisterARM::CPSR).unwrap() & 0x80 != 0
    }

    /// The architectural IRQ entry; the CPU core leaves it to the machine. LR_irq = next instruction
    /// + 4 in both ARM and Thumb state (handlers return with `subs pc, lr, #4`).
    fn enter_irq(&mut self) {
        let lr = self.pc().wrapping_add(4);
        enter(&mut self.cpu, 0x12, IRQ_VECTOR, lr);
        self.irq_count += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre_range(saved: &[u8]) -> std::ops::Range<usize> {
        let mut at = 0;
        while let Some(header) = saved.get(at..at + 6) {
            let directory = u16::from_be_bytes([header[0], header[1]]);
            let id = u16::from_be_bytes([header[2], header[3]]);
            let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
            if (directory, id) == (0x7F10, 0x6F42) {
                return at + 6..at + 6 + length;
            }
            at += 6 + length;
        }
        panic!("no message centre file");
    }

    #[test]
    fn a_card_has_the_message_centre_before_the_first_run() {
        const CENTRE: [u8; 4] = [3, 0x81, 0x36, 0x86];
        let number = |card: &nemu_sim::Card| {
            let saved = card.saved();
            saved[centre_range(&saved)][25..29].to_vec()
        };

        // A new card has the centre 6368.
        let new = nemu_card(None);
        assert_eq!(number(&new), CENTRE);

        // A restored card without one gets it.
        let empty = nemu_sim::Card::new().saved();
        assert_eq!(nemu_card(Some(&empty)).saved(), new.saved());

        // A restored card whose record has another number keeps it, byte for byte.
        let mut other = new.saved();
        let file = centre_range(&other);
        other[file][25..29].copy_from_slice(&[3, 0x81, 0x21, 0x43]);
        assert_eq!(nemu_card(Some(&other)).saved(), other);

        // A restored card that has 6368 already is not changed.
        assert_eq!(nemu_card(Some(&new.saved())).saved(), new.saved());
    }
}
