//! nemu-family-rap — BB5/RAP (Series 40) system integration, RM-561 first.
//!
//! # Two buses, one accessor
//!
//! * `nemu_cpu_arm926::Bus` is what the CPU calls: byte/halfword/word accesses
//!   that can fail.
//! * [`nemu_core::Bus`] dispatches device registers to [`Component`]s. It is
//!   word-valued and has no access width, so it cannot carry code or RAM.
//!
//! [`PhysBus`] implements the first and owns the second: memory windows (NOR,
//! RAM) are served directly, everything else goes to the component bus. All
//! accesses funnel through [`PhysBus::load`] and [`PhysBus::store`]; the CPU
//! trait impl only forwards to them. That pair is the "thin accessor" of
//! docs/architecture.md § JIT strategy: a JIT replaces it with a host pointer
//! plus MMU check for memory windows and keeps calling it for the rest.
//!
//! `nemu_core::Machine` is not used: it has no CPU, and [`RapMachine`] needs
//! one attached to the bus.
//!
//! # Address map
//!
//! Evidence tags as in docs/phones-as-data.md; details in
//! docs/research/2026-12-26-c3emu-core-porting-inventory.md §2.2.
//!
//! * NOR: the whole chip at `0xC0000000 + flash offset` and at PA 0 (the
//!   type-0 boot tag's bank base, where the MMU-on maps point \[M, lori47
//!   harness\]), and the MCUSW partition (flash `0x140000`) at its link
//!   address `0xF0100000` and at the constructed PA `0x30100000` \[M,
//!   lori47\]. The boot loader that sets up the real physical layout is not
//!   emulated, so these are mapped on the bus directly.
//! * Peripheral windows: physical bases from the firmware's static MMU table
//!   \[M\]. `0xFFDxxxxx` addresses (such as the DSP mailbox `0xFFD36600`) are
//!   the virtual aliases of `0x200xxxxx` and are therefore not mapped here.
//! * RAM: nothing by default, so its first use is reported as a fault.
//! * Secure ROM `0xFFFF0000`: not modelled, except a 4 KB vector-page
//!   stand-in at the ROM base (see [`vectors_content`]) so IRQ exception entry
//!   can fetch the vector.
 
 pub mod bootinfo;
pub mod intc;

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nemu_core::Component;
use nemu_cpu_arm926::{uc_error, Cpu, RegisterARM};
use nemu_firmware::FpsxImage;

use intc::{IntcState, RapIntc, RapIrqAck};

/// 64 MB Intel NOR \[H\].
pub const NOR_SIZE: usize = 0x0400_0000;
/// NOR window: flash offset 0 \[M\].
pub const NOR_BASE: u32 = 0xC000_0000;
/// MCUSW link address \[M\], flash offset and length (checked on 09.98 \[H\]).
pub const MCUSW_BASE: u32 = 0xF010_0000;
pub const MCUSW_FLASH: u32 = 0x0014_0000;
/// Length 0x1151B00 rounded up to a 4 KB page.
pub const MCUSW_SIZE: u32 = 0x0115_2000;
/// The NOR chip also answers at PA 0: the type-0 boot tag's bank base is 0
/// and the boot-info tags put flash offset == physical address \[M, lori47
/// harness physical map\]. The MMU-on maps built from those tags translate
/// VA 0xCxxxxxxx to these PAs.
pub const NOR_PA_BASE: u32 = 0x0000_0000;
/// MCUSW duplicate at PA 0x30100000, the constructed type-8 physical base
/// that gives VA 0xF0100000 through the VA formula \[M, lori47 harness\].
pub const MCUSW_PA_BASE: u32 = 0x3010_0000;
/// MCUSW entry point \[M\].
pub const ENTRY: u32 = 0xF010_03D0;
/// Vector page: the ROM base holds the exception vectors \[M, lori47\]; the
/// IRQ vector at `+0x18` enters the firmware trampoline at 0xF0100C58 \[M,
/// lori47\]. The rest of the ROM stays unmapped.
pub const VECTOR_BASE: u32 = 0xFFFF_0000;
/// The IRQ-44 timer's interrupt line \[M, lori47\].
pub const TIMER_IRQ: u32 = 44;
/// Base of the timers block \[M\]; [`RapTimers`] offsets count from here.
const TIMERS_BASE: u32 = 0x2004_0000;
/// Timer cycles advance once per this many retired instructions \[I\]: the
/// icount is the only clock, and no source fixes the timer's prescaler.
pub const TIMER_TICK_INSNS: u64 = 4096;

/// The 4 KB vector page stand-in \[I\]: reset vector to the entry point, IRQ
/// vector to the observed handler, unknown slots branch to themselves.
pub fn vectors_content() -> Vec<u8> {
    let branch = |from: u32, to: u32| -> u32 {
        0xEA00_0000 | (((to.wrapping_sub(from + 8)) >> 2) & 0x00FF_FFFF)
    };
    let mut words = vec![0xEAFF_FFFE; 0x400]; // b . (self-loop)
    words[0] = branch(VECTOR_BASE, ENTRY);
    words[6] = branch(VECTOR_BASE + 0x18, 0xF010_0C58);
    let mut v = Vec::with_capacity(0x1000);
    for w in words {
        v.extend_from_slice(&w.to_le_bytes());
    }
    v
}

/// Peripheral windows (name, physical base, size), from the static MMU table
/// at MCUSW+0x5500 \[M\]. Names say what is known to live inside. The table's
/// 0x20040000 window is split around the semaphore block.
pub const PERIPHERALS: [(&str, u32, u32); 10] = [
    ("block-14000000", 0x1400_0000, 0x1000),
    ("block-20010000", 0x2001_0000, 0x1000),
    ("lcd (0x20022200)", 0x2002_0000, 0x3000),
    ("cbus/gpio/dsp-mailbox (0x20036704)", 0x2003_0000, 0x7000),
    ("timers", TIMERS_BASE, 0x200),
    ("rap-semaphores", 0x2004_0200, 0x20),
    ("timers", 0x2004_0220, 0x3DE0),
    ("block-20050000", 0x2005_0000, 0x3000),
    ("irq-ack", 0x2010_0000, 0x10_0000),
    ("intc", 0x4000_0000, 0x1000),
];

/// A flash record lies outside the 64 MB chip.
#[derive(Debug, thiserror::Error)]
#[error("flash record 0x{addr:08X}+0x{len:X} is outside the NOR chip")]
pub struct OutsideNor {
    pub addr: u32,
    pub len: usize,
}

/// Build the chip contents: erased (0xFF), then data records and certificates.
///
/// Each certificate exists once per root key; the copies differ in their
/// signature bytes and the last one wins.
pub fn nor_from_fpsx(img: &FpsxImage) -> Result<Rc<[u8]>, OutsideNor> {
    let mut nor = vec![0xFF; NOR_SIZE];
    let records = img.records.iter().map(|r| (r.flash_addr, &r.data));
    let certs = img.certificates.iter().map(|c| (c.flash_addr, &c.data));
    for (addr, data) in records.chain(certs) {
        let start = addr as usize;
        nor.get_mut(start..start.saturating_add(data.len()))
            .ok_or(OutsideNor { addr, len: data.len() })?
            .copy_from_slice(data);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    fn read(&mut self, offset: u32) -> u32 {
        self.record(offset, false, 0);
        0
    }
    fn write(&mut self, offset: u32, value: u32) {
        self.record(offset, true, value);
    }
    fn name(&self) -> &str {
        self.name
    }
}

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
    ready: &'static [(u32, u32)],
}

impl Component for ReadyRegs {
    fn read(&mut self, offset: u32) -> u32 {
        if let Some(&(_, bits)) = self.ready.iter().find(|r| r.0 == offset) {
            note(&self.log, self.base + offset, false, bits, self.name);
            return bits;
        }
        note(&self.log, self.base + offset, false, 0, self.name);
        0
    }
    fn write(&mut self, offset: u32, value: u32) {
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

/// The timer block at PA 0x20040000: the periodic timer that raises IRQ 44
/// (device PA 0x20040128, compare register \[M, lori47\]) plus the calibration
/// timer at PA 0x20040480 (counter `+0x10`, latch `+0x14` \[M\], modelled as
/// always-expired).
#[derive(Default)]
pub struct TimersState {
    /// Timer-44 counter, in timer cycles.
    pub counter: u32,
    /// Timer-44 compare; 0 = disarmed.
    pub compare: u32,
    /// Timer-44 interrupt output, held until reprogrammed.
    pub int_flag: bool,
    /// Instruction accumulator for [`TIMER_TICK_INSNS`].
    acc: u64,
}

impl TimersState {
    /// Advance guest time by `delta` retired instructions.
    fn tick(&mut self, delta: u64, intc: &mut IntcState) {
        self.acc += delta;
        let cycles = (self.acc / TIMER_TICK_INSNS) as u32;
        self.acc %= TIMER_TICK_INSNS;
        self.counter = self.counter.wrapping_add(cycles);
        if self.compare != 0 && self.counter >= self.compare {
            self.counter = 0; // periodic: reload and fire again
            self.int_flag = true;
        }
        intc.set_line(TIMER_IRQ, self.int_flag);
    }

    /// A firmware write to the timer-44 registers re-arms (and services) it.
    fn reprogram(&mut self, counter: Option<u32>, compare: Option<u32>) {
        if let Some(c) = counter {
            self.counter = c;
        }
        if let Some(c) = compare {
            self.compare = c;
        }
        self.int_flag = false;
    }
}

/// Register file of the timers block, or of a window into it.
pub struct RapTimers {
    /// Offset of this window from [`TIMERS_BASE`].
    start: u32,
    state: Arc<Mutex<TimersState>>,
    log: MmioLog,
}

impl RapTimers {
    fn new(start: u32, state: Arc<Mutex<TimersState>>, log: &MmioLog) -> Self {
        Self { start, state, log: log.clone() }
    }
}

impl Component for RapTimers {
    fn read(&mut self, offset: u32) -> u32 {
        let offset = self.start + offset;
        let s = self.state.lock().unwrap();
        match offset {
            // timer 44: compare [M, lori47 "compare PA 0x20040128"],
            // counter one word up [I]
            0x128 => s.compare,
            0x12C => s.counter,
            // calibration timer counter/latch, modelled as expired
            0x490 | 0x494 => u32::MAX,
            _ => {
                drop(s);
                note(&self.log, TIMERS_BASE + offset, false, 0, "timers");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32) {
        let offset = self.start + offset;
        match offset {
            0x128 | 0x12C => self.state.lock().unwrap().reprogram(
                if offset == 0x12C { Some(value) } else { None },
                if offset == 0x128 { Some(value) } else { None },
            ),
            0x490 | 0x494 => {}
            _ => note(&self.log, TIMERS_BASE + offset, true, value, "timers"),
        }
    }

    fn name(&self) -> &str {
        "timers"
    }
}

enum Backing {
    /// Read-only view of the chip from this flash offset.
    Nor(u32),
    Ram(Vec<u8>),
    /// Read-only bytes of our own, not the NOR chip (the vector page).
    Rom(Vec<u8>),
}

/// A directly served memory window and how often it was used.
pub struct Window {
    pub base: u32,
    pub size: u32,
    /// Loads, including instruction decode (decoded blocks are cached).
    pub loads: u64,
    pub stores: u64,
    backing: Backing,
}

impl Window {
    pub fn region(&self) -> Region {
        match self.backing {
            Backing::Nor(_) => Region::Flash,
            Backing::Ram(_) => Region::Ram,
            Backing::Rom(_) => Region::Rom,
        }
    }
}

/// Physical memory of a RAP phone. See the module doc.
pub struct PhysBus {
    nor: Rc<[u8]>,
    pub windows: Vec<Window>,
    regs: nemu_core::Bus,
    /// The most recent access nothing answered.
    pub last_fault: Option<Access>,
}

impl PhysBus {
    fn new(
        nor: Rc<[u8]>,
        log: &MmioLog,
        intc: &Arc<Mutex<IntcState>>,
        timers: &Arc<Mutex<TimersState>>,
    ) -> Self {
        let mut regs = nemu_core::Bus::new();
        for (name, base, size) in PERIPHERALS {
            let comp: Box<dyn Component> = match name {
                "intc" => Box::new(RapIntc::new(intc.clone(), log)),
                "irq-ack" => Box::new(RapIrqAck::new(intc.clone(), log)),
                "timers" => Box::new(RapTimers::new(base - TIMERS_BASE, timers.clone(), log)),
                // Hardware semaphores 0..5 at +4 + 4*n [I]. A take (0xF03D35BC)
                // only polls until the read is >= 1; the release (0xF03D35D4)
                // writes -1 [M, its code]. So a register that reads back
                // the last write would deadlock the second take. All 7 takers
                // release, and the ARM is the only bus master here, so every
                // read finds the semaphore free: constant 1, as lori47 does.
                // ponytail: needs real take-on-read once a DSP contends.
                "rap-semaphores" => Box::new(ReadyRegs {
                    log: log.clone(),
                    base,
                    name,
                    ready: &[(0x04, 1), (0x08, 1), (0x0C, 1), (0x10, 1), (0x14, 1), (0x18, 1)],
                }),
                // Clock control: bit 0 of 0x20032D80 = ready [M, lori47 models it]
                "cbus/gpio/dsp-mailbox (0x20036704)" => Box::new(ReadyRegs {
                    log: log.clone(),
                    base,
                    name,
                    ready: &[(0x2D80, 0x1)],
                }),
                // Unknown block: the boot polls bit 1 of 0x20050014 in a
                // bounded loop and dead-loops on timeout [M, observed];
                // identity of the block unproven [I]
                "block-20050000" => Box::new(ReadyRegs {
                    log: log.clone(),
                    base,
                    name,
                    ready: &[(0x14, 0x2)],
                }),
                _ => Box::new(MmioLogger { name, base, log: log.clone() }),
            };
            regs.attach(base, size, comp)
                .expect("PERIPHERALS do not overlap");
        }
        let nor_window = |base, size, offset| Window {
            base,
            size,
            loads: 0,
            stores: 0,
            backing: Backing::Nor(offset),
        };
        let mut windows = vec![
            nor_window(MCUSW_BASE, MCUSW_SIZE, MCUSW_FLASH),
            nor_window(NOR_BASE, NOR_SIZE as u32, 0),
            nor_window(NOR_PA_BASE, NOR_SIZE as u32, 0),
            nor_window(MCUSW_PA_BASE, MCUSW_SIZE, MCUSW_FLASH),
        ];
        // The vector page stand-in: read-only like the ROM it replaces.
        windows.push(Window {
            base: VECTOR_BASE,
            size: 0x1000,
            loads: 0,
            stores: 0,
            backing: Backing::Rom(vectors_content()),
        });
        PhysBus { nor, windows, regs, last_fault: None }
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
            let w = &mut self.windows[i];
            w.loads += 1;
            let o = (addr - w.base) as usize;
            let (mem, o) = match &w.backing {
                Backing::Nor(flash) => (&self.nor[..], o + *flash as usize),
                Backing::Ram(ram) => (&ram[..], o),
                Backing::Rom(rom) => (&rom[..], o),
            };
            return Ok(mem[o..o + N].try_into().unwrap());
        }
        match self.regs.read(addr) {
            Ok(v) => Ok(v.to_le_bytes()[..N].try_into().unwrap()),
            Err(_) => {
                self.last_fault = Some(Access { addr, size: N as u32, stored: None });
                Err(uc_error::READ_UNMAPPED)
            }
        }
    }

    /// Store `N` little-endian bytes. Stores to NOR fail: they are chip
    /// commands, which are not modelled.
    #[inline]
    pub fn store<const N: usize>(&mut self, addr: u32, bytes: [u8; N]) -> Result<(), uc_error> {
        let mut value = [0; 4];
        value[..N].copy_from_slice(&bytes);
        let value = u32::from_le_bytes(value);
        let ok = match self.window(addr) {
            Some(i) => {
                let w = &mut self.windows[i];
                w.stores += 1;
                match &mut w.backing {
                    Backing::Ram(ram) => {
                        let o = (addr - w.base) as usize;
                        ram[o..o + N].copy_from_slice(&bytes);
                        true
                    }
                    Backing::Nor(_) | Backing::Rom(_) => false,
                }
            }
            None => self.regs.write(addr, value).is_ok(),
        };
        if ok {
            return Ok(());
        }
        self.last_fault = Some(Access { addr, size: N as u32, stored: Some(value) });
        Err(uc_error::WRITE_UNMAPPED)
    }
}

/// The CPU's end of the bus; the machine keeps the other reference.
struct CpuPort(Rc<RefCell<PhysBus>>);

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
    /// Only memory is executable: a jump into registers is a fetch fault.
    fn mapped(&self, addr: u32) -> bool {
        self.0.borrow().window(addr).is_some()
    }
}

/// Distinct code blocks remembered for the transcript.
const TRAIL: usize = 16;

/// CPU, bus and bring-up diagnostics.
pub struct RapMachine {
    pub cpu: Cpu<'static>,
    pub mmio: MmioLog,
    /// Shared interrupt-controller state (also drives [`TIMER_IRQ`]).
    pub intc: Arc<Mutex<IntcState>>,
    /// Shared timer state; advanced by [`RapMachine::run`].
    pub timers: Arc<Mutex<TimersState>>,
    /// IRQ exception entries performed by [`RapMachine::run`].
    pub irq_count: u64,
    bus: Rc<RefCell<PhysBus>>,
    trail: Rc<RefCell<VecDeque<u32>>>,
}

impl RapMachine {
    /// A machine at reset with pc at [`ENTRY`]. `ram` lists (base, size).
    pub fn new(nor: Rc<[u8]>, ram: &[(u32, u32)]) -> Self {
        let mmio = MmioLog::default();
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let timers = Arc::new(Mutex::new(TimersState::default()));
        let mut phys = PhysBus::new(nor, &mmio, &intc, &timers);
        for &(base, size) in ram {
            let backing = Backing::Ram(vec![0; size as usize]);
            phys.windows.push(Window { base, size, loads: 0, stores: 0, backing });
        }
        let bus = Rc::new(RefCell::new(phys));
        let mut cpu = Cpu::new(Box::new(CpuPort(bus.clone())));

        let trail = Rc::new(RefCell::new(VecDeque::with_capacity(TRAIL)));
        let t = trail.clone();
        cpu.add_block_hook(1, 0, move |_, pc, _| {
            let mut t = t.borrow_mut();
            let pc = pc as u32;
            if let Some(i) = t.iter().position(|&p| p == pc) {
                t.remove(i);
            } else if t.len() == TRAIL {
                t.pop_front();
            }
            t.push_back(pc);
        })
        .unwrap();
        // Without a hook the CPU silently skips every undefined instruction,
        // so runaway execution would look like progress. Skip only CP14
        // (trace configuration, which the firmware expects to work [M]).
        // ponytail: reads the opcode at pc as a physical address; needs a CPU
        // translate API once the MMU maps code elsewhere.
        cpu.add_insn_invalid_hook(|cpu| {
            let pc = Self::pc_of(cpu);
            let thumb = Self::thumb_of(cpu);
            let cp14 = !thumb
                && cpu.bus_mut().read32(pc).is_ok_and(|i| i >> 28 != 0xF && i & 0x0F00_0F00 == 0x0E00_0E00);
            if cp14 {
                eprintln!("warning: skipped CP14 access at 0x{pc:08X}");
                cpu.set_pc(u64::from(pc.wrapping_add(4))).unwrap();
            }
            cp14
        })
        .unwrap();
        cpu.set_pc(ENTRY.into()).unwrap();
        RapMachine { cpu, mmio, intc, timers, irq_count: 0, bus, trail }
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

    /// Write bytes to a RAM window at `addr`. Panics if the address is not in a RAM window.
    pub fn write_ram(&mut self, addr: u32, data: &[u8]) {
        let mut bus = self.bus.borrow_mut();
        for (i, &byte) in data.iter().enumerate() {
            bus.store::<1>(addr + i as u32, [byte])
                .unwrap_or_else(|e| panic!("write_ram failed at 0x{:08X}: {e:?}", addr + i as u32));
        }
    }

    pub fn bus(&self) -> Ref<'_, PhysBus> {
        self.bus.borrow()
    }

    /// Most recent distinct block addresses of the last run, oldest first.
    pub fn trail(&self) -> Vec<u32> {
        self.trail.borrow().iter().copied().collect()
    }

    /// Continue from the current pc for up to `count` instructions. Guest time
    /// advances by the retired count and the timer lines are re-evaluated.
    pub fn run(&mut self, count: usize) -> Result<(), uc_error> {
        self.deliver_irq();
        self.trail.borrow_mut().clear();
        // `run` takes the Thumb state from bit 0 of the address
        let begin = self.pc() | self.thumb() as u32;
        let before = self.cpu.icount;
        let r = self.cpu.run(begin.into(), 0, 0, count);
        self.tick(self.cpu.icount.saturating_sub(before));
        r
    }

    /// Advance guest time and mirror the timer's line into the INTC and the
    /// CPU's interrupt line.
    fn tick(&mut self, delta: u64) {
        let mut timers = self.timers.lock().unwrap();
        let mut intc = self.intc.lock().unwrap();
        timers.tick(delta, &mut intc);
        let pending = intc.any_pending();
        drop((timers, intc));
        if pending {
            self.cpu.interrupt_assert(0);
        } else {
            self.cpu.interrupt_clear(0);
        }
    }

    /// Perform the architectural IRQ entry the CPU core does not do (the
    /// c3emu-derived core stops the run instead; see its module doc):
    /// SPSR_irq = CPSR, LR_irq = resume pc, CPSR = IRQ mode with I set,
    /// pc = the IRQ vector \[I\]. The handler returns with `movs pc, lr`
    /// (firmware 0xF0100C58) and the core stops that run at the unmask.
    fn deliver_irq(&mut self) {
        if !self.cpu.interrupt_pending() {
            return;
        }
        let cpsr = self.cpu.reg_read(RegisterARM::CPSR).unwrap() as u32;
        if cpsr & 0x80 != 0 {
            return; // masked: deliver as soon as the firmware unmasks
        }
        let resume = self.pc();
        let irq_mode = (cpsr & !(0x1F | 0x20)) | 0x12 | 0x80;
        self.cpu.reg_write(RegisterARM::CPSR, u64::from(irq_mode)).unwrap();
        self.cpu.reg_write(RegisterARM::SPSR, u64::from(cpsr)).unwrap();
        self.cpu.reg_write(RegisterARM::LR, u64::from(resume)).unwrap();
        self.cpu.set_pc(u64::from(VECTOR_BASE + 0x18)).unwrap();
        self.irq_count += 1;
    }
}
