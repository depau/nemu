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
//! * NOR: the whole chip at `0xC0000000 + flash offset`, and the MCUSW
//!   partition (flash `0x140000`) at its link address `0xF0100000` \[M\].
//!   These are *virtual* addresses of the running system. The boot loader that
//!   sets up the real physical layout is not emulated, so they are mapped on
//!   the bus directly.
//! * Peripheral windows: physical bases from the firmware's static MMU table
//!   \[M\]. `0xFFDxxxxx` addresses (such as the DSP mailbox `0xFFD36600`) are
//!   the virtual aliases of `0x200xxxxx` and are therefore not mapped here.
//! * RAM: nothing by default, so its first use is reported as a fault.
//! * Secure ROM `0xFFFF0000`: not mapped; a call into it is a fetch fault.

pub mod bootinfo;

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nemu_core::Component;
use nemu_cpu_arm926::{uc_error, Cpu, RegisterARM};
use nemu_firmware::FpsxImage;

/// 64 MB Intel NOR \[H\].
pub const NOR_SIZE: usize = 0x0400_0000;
/// NOR window: flash offset 0 \[M\].
pub const NOR_BASE: u32 = 0xC000_0000;
/// MCUSW link address \[M\], flash offset and length (checked on 09.98 \[H\]).
pub const MCUSW_BASE: u32 = 0xF010_0000;
pub const MCUSW_FLASH: u32 = 0x0014_0000;
/// Length 0x1151B00 rounded up to a 4 KB page.
pub const MCUSW_SIZE: u32 = 0x0115_2000;
/// MCUSW entry point \[M\].
pub const ENTRY: u32 = 0xF010_03D0;

/// Peripheral windows (name, physical base, size), from the static MMU table
/// at MCUSW+0x5500 \[M\]. Names say what is known to live inside.
pub const PERIPHERALS: [(&str, u32, u32); 8] = [
    ("block-14000000", 0x1400_0000, 0x1000),
    ("block-20010000", 0x2001_0000, 0x1000),
    ("lcd (0x20022200)", 0x2002_0000, 0x3000),
    ("cbus/gpio/dsp-mailbox (0x20036704)", 0x2003_0000, 0x7000),
    ("timers", 0x2004_0000, 0x4000),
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

/// Minimal timer model for the calibration timer at PA 0x20040480.
///
/// Evidence: porting inventory notes "calibration timer VA 0xFFD40480 / PA 0x20040480,
/// counter +0x10, latch +0x14". The boot code accesses this timer; we model it as
/// always-ready to avoid blocking boot on unmodelled timer IRQs.
struct CalibrationTimer {
    base: u32,
    log: MmioLog,
    /// Timer value - returns non-zero to indicate "expired" state
    value: u32,
}

impl CalibrationTimer {
    fn new(base: u32, log: &MmioLog) -> Self {
        Self {
            base,
            log: log.clone(),
            value: 0xFFFF_FFFF, // Non-zero = timer expired/ready
        }
    }

    fn record(&self, offset: u32, write: bool, value: u32) {
        let addr = self.base + offset;
        let mut log = self.log.lock().unwrap();
        let e = log.entry((addr, write)).or_insert_with(|| {
            let what = if write { format!("write 0x{value:X}") } else { "read, returning 0".into() };
            eprintln!("warning: unmodelled register 0x{addr:08X} [calibration-timer]: {what}");
            (0, 0)
        });
        *e = (e.0 + 1, value);
    }
}

impl Component for CalibrationTimer {
    fn read(&mut self, offset: u32) -> u32 {
        // Calibration timer is at PA 0x20040480, which is offset 0x480 from the timers base
        // Counter is at +0x10 from calibration timer base = offset 0x490 from timers base
        // Latch is at +0x14 from calibration timer base = offset 0x494 from timers base
        match offset {
            0x490 | 0x494 => self.value, // Counter and latch return non-zero
            _ => {
                self.record(offset, false, 0);
                0
            }
        }
    }
    fn write(&mut self, offset: u32, value: u32) {
        match offset {
            0x490 | 0x494 => self.value = value, // Allow writing to counter/latch
            _ => self.record(offset, true, value),
        }
    }
    fn name(&self) -> &str {
        "calibration-timer"
    }
}

enum Backing {
    /// Read-only view of the chip from this flash offset.
    Nor(u32),
    Ram(Vec<u8>),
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
    fn new(nor: Rc<[u8]>, log: &MmioLog) -> Self {
        let mut regs = nemu_core::Bus::new();
        for (name, base, size) in PERIPHERALS {
            // Use CalibrationTimer model for the calibration timer at 0x20040480
            // Evidence: porting inventory notes this timer is polled during boot
            let comp: Box<dyn Component> = if name.contains("timers") {
                Box::new(CalibrationTimer::new(base, log))
            } else {
                Box::new(MmioLogger { name, base, log: log.clone() })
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
        let windows = vec![
            nor_window(MCUSW_BASE, MCUSW_SIZE, MCUSW_FLASH),
            nor_window(NOR_BASE, NOR_SIZE as u32, 0),
        ];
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
                    Backing::Nor(_) => false,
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
    bus: Rc<RefCell<PhysBus>>,
    trail: Rc<RefCell<VecDeque<u32>>>,
}

impl RapMachine {
    /// A machine at reset with pc at [`ENTRY`]. `ram` lists (base, size).
    pub fn new(nor: Rc<[u8]>, ram: &[(u32, u32)]) -> Self {
        let mmio = MmioLog::default();
        let mut phys = PhysBus::new(nor, &mmio);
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
        RapMachine { cpu, mmio, bus, trail }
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

    /// Continue from the current pc for up to `count` instructions.
    pub fn run(&mut self, count: usize) -> Result<(), uc_error> {
        self.trail.borrow_mut().clear();
        // `run` takes the Thumb state from bit 0 of the address
        let begin = self.pc() | self.thumb() as u32;
        self.cpu.run(begin.into(), 0, 0, count)
    }
}
