//! I2C controller at PA 0x20032200 (IRQ 123).
//!
//! Register map from the firmware's driver, 0xF0480EA8..0xF0481868 \[M\]. The
//! layout is that of TI's OMAP I2C block, which names the bits; every use below
//! was checked against the driver.
//!
//! | Offset | Name | Driver |
//! |---|---|---|
//! | `+0x00` | revision | low byte must be 0x21, 0x22, 0x31, 0x32, 0x36 or 0x38 |
//! | `+0x04` | interrupt enable | init writes 0x3F |
//! | `+0x08` | status, write 1 to clear | handler table at 0xF0ED812C |
//! | `+0x10` | bit 0 = reset done | polled at 0xF0480F42 after a reset and enable |
//! | `+0x18` | byte count | |
//! | `+0x1C` | data, two bytes per access, first byte low | 0xF048151E, 0xF0481594 |
//! | `+0x20` | bit 1 = soft reset | written before the poll |
//! | `+0x24` | control | see the constants |
//! | `+0x28` | own address | init writes 0x1F8 |
//! | `+0x2C` | target address | |
//! | `+0x30`, `+0x34`, `+0x38` | clock divider, SCL low and high time | no effect here |
//!
//! Transfers are interrupt-driven. The handler (0xF0481814) reads the status
//! once, then for each bit runs its routine and *afterwards* clears the bit. So
//! the next event is raised by the clear, not by the data access. The routine for
//! a missing acknowledge (0xF0481762) starts the retry itself, before that clear.
//! So the acknowledge must take its time on the bus: an instant one is cleared
//! with the first, and the driver waits for it forever.
//!
//! The 5300's 07.20 writes start and stop together (0xF0AFA06C) \[M\]. Then the stop comes by itself after the last byte,
//! as in TI's block, and its bit stays set until then \[H\].
//!
//! A target is a file of byte registers. The first byte of a write selects a
//! register, and the pointer moves on with every byte after it, in both
//! directions. Other addresses do not acknowledge. The sensor of the camera has numbers of two bytes
//! for its registers, see [`crate::camera`].

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{camera::Sensor, cbus::CbusState, converter, tuner::Tuner, intc::IntcState, note, Board, MmioLog, TimersState};

pub(crate) const BASE: u32 = 0x2003_2200;
/// Interrupt line \[M, registered at 0xF0480FC4\].
pub const IRQ: u32 = 123;
/// One of the revisions the driver accepts; the real value is unknown \[I\].
const REVISION: u32 = 0x32;

const IE: u32 = 0x04;
const STAT: u32 = 0x08;
const SYSS: u32 = 0x10;
const CNT: u32 = 0x18;
const DATA: u32 = 0x1C;
const SYSC: u32 = 0x20;
const CON: u32 = 0x24;
const SA: u32 = 0x2C;
/// Registers the driver does not use.
const UNKNOWN: [u32; 3] = [0x0C, 0x14, 0x3C];

/// Status: target did not acknowledge (driver: stop, retry once, error 5).
const NACK: u32 = 0x02;
/// Status: all bytes moved (driver: stop or repeated start, then callback).
const DONE: u32 = 0x04;
/// Status: received data waits.
const RX: u32 = 0x08;
/// Status: transmit data wanted.
const TX: u32 = 0x10;
/// Status: from start to stop. The driver refuses a transfer with "busy" if
/// this or any of the event bits is set (mask 0x103F).
const BUSY: u32 = 0x1000;
/// Status: the waiting receive data is a single byte (0xF04815D6).
const SINGLE: u32 = 0x8000;
const EVENTS: u32 = 0x3F;
/// From a start to a missing acknowledge: 9 bits at 100 kHz, in microseconds
/// \[I\]. The driver also has a faster mode (0xF0481026).
const NACK_TIME: u64 = 90;

/// Control: start and stop conditions; both clear themselves. The driver spins
/// on the stop bit.
const START: u32 = 0x01;
const STOP: u32 = 0x02;
const TRANSMIT: u32 = 0x200;
const ENABLE: u32 = 0x8000;

/// A chip whose registers are with those of CBUS. What is here are only the bytes of a transfer.
const TEA5760: &str = "tea5760";

/// One transfer, from a start condition to the next stop or start.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename = "BusTransfer")]
pub struct Transfer {
    /// Guest time.
    pub time: u64,
    pub target: u16,
    /// What the profile calls the chip there.
    pub chip: Option<Arc<str>>,
    pub read: bool,
    pub acked: bool,
    pub bytes: Vec<u8>,
}

impl std::fmt::Display for Transfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let dir = if self.read { "read" } else { "write" };
        write!(f, "0x{:02X} {dir}", self.target)?;
        if !self.acked {
            write!(f, " not acknowledged")?;
        }
        for b in &self.bytes {
            write!(f, " {b:02X}")?;
        }
        if let Some(chip) = &self.chip {
            write!(f, " ({chip})")?;
        }
        if let (Some("lp5521"), false, Some(reg)) = (self.chip.as_deref(), self.read, self.bytes.first()) {
            let name = match reg {
                0x00 => "enable",
                0x01 => "operation mode",
                0x02..=0x04 => "PWM",
                0x05..=0x07 => "LED current",
                0x08 => "config",
                0x0D => "reset",
                _ => "unknown",
            };
            write!(f, " (from register 0x{reg:02X}, {name})")?;
        }
        write!(f, ", time {}", self.time)
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Chip {
    Small {
        pointer: u8,
        #[serde(with = "nemu_core::serde_array")]
        regs: [u8; 256],
    },
    Sensor(Sensor),
    Tuner(Box<Tuner>),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Target {
    name: Arc<str>,
    address: u16,
    chip: Chip,
}

impl Target {
    fn read(&mut self) -> u8 {
        match &mut self.chip {
            Chip::Small { pointer, regs } => {
                *pointer = pointer.wrapping_add(1);
                regs[usize::from(pointer.wrapping_sub(1))]
            }
            Chip::Sensor(s) => s.read(),
            Chip::Tuner(t) => t.read(),
        }
    }

    /// Byte `n` of a transfer.
    fn write(&mut self, n: usize, byte: u8) {
        match &mut self.chip {
            Chip::Small { regs, .. } if *self.name == *TEA5760 => regs[n % 256] = byte,
            Chip::Small { pointer, .. } if n == 0 => *pointer = byte,
            Chip::Small { pointer, regs } => {
                regs[usize::from(*pointer)] = byte;
                *pointer = pointer.wrapping_add(1);
            }
            Chip::Sensor(s) => s.write(n, byte),
            Chip::Tuner(t) if n == 0 => t.select(byte),
            Chip::Tuner(t) => t.write(byte),
        }
    }
}

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Sensor>().unwrap();
    tracer.trace_simple_type::<Tuner>().unwrap();
    tracer.trace_simple_type::<Chip>().unwrap();
    tracer.trace_simple_type::<Target>().unwrap();
    tracer.trace_simple_type::<Transfer>().unwrap();
    tracer.trace_simple_type::<I2cState>().unwrap();
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct I2cState {
    regs: [u32; 16],
    stat: u32,
    /// Bytes of the current transfer still to move.
    left: u32,
    /// When the target will have failed to acknowledge.
    nack_at: Option<u64>,
    nack_time: u64,
    targets: Vec<Target>,
    /// Keep all of [`I2cState::transfers`].
    pub(crate) log: bool,
    /// Every transfer so far, in order, if `log` is set, else only the last.
    pub transfers: Vec<Transfer>,
}

impl I2cState {
    pub(crate) fn new(board: &Board) -> Self {
        let targets = board.i2c.iter().map(|chip| {
            let mut regs = [0; 256];
            for &(register, value) in &chip.registers {
                regs[usize::from(register)] = value;
            }
            Target { name: chip.name[..].into(), address: chip.address, chip: Chip::Small { pointer: 0, regs } }
        });
        let sensor = board.camera.iter().map(|c| Target { name: "camera".into(), address: c.address, chip: Chip::Sensor(if c.d3300 { Sensor::behind_d3300(c.size) } else { Sensor::new(c.size) }) });
        let tuner = board.tuner.iter().map(|t| Target { name: "tuner".into(), address: t.address, chip: Chip::Tuner(Tuner::new(board.hz).into()) });
        let converter = board.converter.iter().map(|c| Target { name: c.kind.into(), address: c.address, chip: Chip::Small { pointer: 0, regs: [0; 256] } });
        let radio = board.tea5760.iter().map(|&address| Target { name: TEA5760.into(), address, chip: Chip::Small { pointer: 0, regs: [0; 256] } });
        Self { targets: targets.chain(sensor).chain(tuner).chain(converter).chain(radio).collect(), nack_time: board.hz.micros(NACK_TIME), ..Self::default() }
    }

    pub(crate) fn sensor(&self) -> Option<&Sensor> {
        self.targets.iter().find_map(|t| if let Chip::Sensor(s) = &t.chip { Some(s) } else { None })
    }

    pub(crate) fn tuner(&mut self) -> Option<&mut Tuner> {
        self.targets.iter_mut().find_map(|t| if let Chip::Tuner(t) = &mut t.chip { Some(&mut **t) } else { None })
    }

    /// The registers of the audio converter.
    pub(crate) fn converter(&self) -> Option<&[u8; 256]> {
        self.targets.iter().find_map(|t| match &t.chip {
            Chip::Small { regs, .. } if converter::KINDS.contains(&&*t.name) => Some(regs),
            _ => None,
        })
    }

    /// Between the bytes of the TEA5760 and its registers: before the first one that is read, and after the last one that
    /// is written.
    fn exchange(&mut self, offset: u32, value: u32, cbus: &Mutex<CbusState>) {
        let Some(target) = self.targets.iter_mut().find(|t| *t.name == *TEA5760) else { return };
        let Chip::Small { pointer, regs } = &mut target.chip else { return };
        if offset == CON && value & (START | TRANSMIT) == START && self.regs[SA as usize / 4] as u16 == target.address {
            *pointer = 0;
            regs[..16].copy_from_slice(&cbus.lock().unwrap().read_tea5760());
        } else if offset == DATA && self.left == 0 && self.transfers.last().is_some_and(|t| !t.read && t.target == target.address && t.bytes.len() == 7) {
            cbus.lock().unwrap().write_tea5760(regs[..7].try_into().unwrap());
        }
    }

    fn irq(&self) -> bool {
        self.stat & self.regs[IE as usize / 4] & EVENTS != 0
    }

    fn start(&mut self, now: u64, control: u32) {
        let target = self.regs[SA as usize / 4] as u16;
        let chip = self.targets.iter().find(|t| t.address == target).map(|t| t.name.clone());
        let acked = chip.is_some();
        let read = control & TRANSMIT == 0;
        if !self.log {
            self.transfers.clear();
        }
        self.transfers.push(Transfer { time: now, target, chip, read, acked, bytes: Vec::new() });
        self.left = self.regs[CNT as usize / 4];
        self.stat |= BUSY;
        if acked {
            self.next();
        } else {
            self.nack_at = Some(now + self.nack_time);
        }
    }

    /// Raise a missing acknowledge when it is due.
    pub(crate) fn poll(&mut self, now: u64, intc: &mut IntcState) {
        if self.nack_at.take_if(|t| *t <= now).is_some() {
            self.stat |= NACK;
            intc.set_line(IRQ, self.irq());
        }
    }

    /// Raise the event for the next data access, or for the end.
    fn next(&mut self) {
        let control = &mut self.regs[CON as usize / 4];
        if self.left == 0 && *control & STOP != 0 {
            *control &= !STOP;
            self.stat &= !BUSY;
        }
        self.stat |= match (self.left, self.transfers.last()) {
            (0, _) => DONE,
            (1, Some(t)) if t.read => RX | SINGLE,
            (_, Some(t)) if t.read => RX,
            _ => TX,
        };
    }

    /// The bytes one access to the data register moves; ignored outside a
    /// transfer.
    fn data(&mut self, value: u32) -> u32 {
        let n = self.left.min(2);
        self.left -= n;
        let mut bytes = value.to_le_bytes();
        let Some(t) = self.transfers.last_mut() else { return value };
        let Some(chip) = self.targets.iter_mut().find(|c| c.address == t.target) else { return value };
        for b in &mut bytes[..n as usize] {
            if t.read {
                *b = chip.read();
            } else {
                chip.write(t.bytes.len(), *b);
            }
            t.bytes.push(*b);
        }
        u32::from_le_bytes(bytes)
    }

    fn read(&mut self, offset: u32) -> u32 {
        match offset {
            0 => REVISION,
            STAT => self.stat,
            // Held in reset until the block is enabled [I]; the driver
            // enables it before it polls.
            SYSS => (self.regs[CON as usize / 4] & ENABLE != 0).into(),
            DATA if self.stat & RX != 0 => self.data(0),
            DATA => 0,
            _ => self.regs[offset as usize / 4],
        }
    }

    fn write(&mut self, offset: u32, value: u32, now: u64) {
        match offset {
            STAT => {
                let cleared = self.stat & value;
                self.stat &= !(value & EVENTS);
                if cleared & RX != 0 {
                    self.stat &= !SINGLE;
                }
                if cleared & (RX | TX) != 0 {
                    self.next();
                }
            }
            DATA if self.stat & TX != 0 => {
                self.data(value);
            }
            SYSC if value & 2 != 0 => {
                (self.regs, self.stat, self.left, self.nack_at) = Default::default();
            }
            CON => {
                let both = value & (START | STOP) == START | STOP;
                self.regs[CON as usize / 4] = value & !(START | STOP) | if both { STOP } else { 0 };
                if value & STOP != 0 {
                    self.stat &= !BUSY;
                    self.nack_at = None;
                }
                if value & START != 0 {
                    self.start(now, value);
                }
            }
            0 | SYSS | DATA => {}
            _ => self.regs[offset as usize / 4] = value,
        }
    }
}

/// Register file of the controller.
pub(crate) struct RapI2c {
    pub state: Arc<Mutex<I2cState>>,
    pub timers: Arc<Mutex<TimersState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub cbus: Arc<Mutex<CbusState>>,
    pub log: MmioLog,
}

impl Component for RapI2c {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let v = self.state.lock().unwrap().read(offset);
        if UNKNOWN.contains(&offset) {
            note(&self.log, BASE + offset, false, v, "i2c");
        }
        v
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        if UNKNOWN.contains(&offset) {
            note(&self.log, BASE + offset, true, value, "i2c");
        }
        let mut s = self.state.lock().unwrap();
        s.write(offset, value, self.timers.lock().unwrap().now);
        s.exchange(offset, value, &self.cbus);
        self.intc.lock().unwrap().set_line(IRQ, s.irq());
    }

    fn name(&self) -> &str {
        "i2c"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intc::RapIntc;

    const LP5521: u16 = 0x32;
    const TPA6130A2: u16 = 0x60;
    const NACK_INSNS: u64 = 21_150;

    fn controller() -> (RapI2c, Arc<Mutex<IntcState>>) {
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let c = RapI2c {
            state: Arc::new(Mutex::new(I2cState::new(&Board::rm561()))),
            timers: Default::default(),
            intc: intc.clone(),
            cbus: Default::default(),
            log: Default::default(),
        };
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, IRQ, Width::Word); // enable the line
        c.state.lock().unwrap().log = true;
        (c, intc)
    }

    fn init(c: &mut RapI2c) {
        c.write(SYSC, 2, Width::Word);
        assert_eq!(c.read(SYSS, Width::Word) & 1, 0);
        c.write(CON, ENABLE, Width::Word);
        assert_eq!(c.read(SYSS, Width::Word) & 1, 1);
        c.write(STAT, EVENTS, Width::Word);
        c.write(IE, EVENTS, Width::Word);
    }

    fn begin(c: &mut RapI2c, target: u16, count: u32, control: u32) {
        c.write(SA, target.into(), Width::Word);
        c.write(CNT, count, Width::Word);
        let con = c.read(CON, Width::Word);
        c.write(CON, con | control, Width::Word);
    }

    /// The driver's interrupt handler: act on each bit, then clear it.
    fn service(c: &mut RapI2c, intc: &Mutex<IntcState>, tx: &mut Vec<u8>) -> u32 {
        assert!(intc.lock().unwrap().irq_level());
        let stat = c.read(STAT, Width::Word) & 0x603F;
        if stat & TX != 0 {
            let n = tx.len().min(2);
            let word = tx.drain(..n).enumerate().map(|(i, b)| u32::from(b) << (8 * i)).sum();
            c.write(DATA, word, Width::Word);
            c.write(STAT, TX, Width::Word);
        }
        if stat & RX != 0 {
            c.read(DATA, Width::Word);
            c.write(STAT, RX, Width::Word);
        }
        stat
    }

    /// As the 5300's 07.20 does it (0xF0AFA06C).
    #[test]
    fn a_stop_written_with_the_start_comes_after_the_last_byte() {
        let (mut c, intc) = controller();
        init(&mut c);
        begin(&mut c, LP5521, 3, TRANSMIT | START | STOP);
        let mut tx = vec![0x00, 0x40, 0x3F];
        for left in [1, 0] {
            assert_eq!((c.read(STAT, Width::Word) & BUSY, c.read(CON, Width::Word) & STOP), (BUSY, STOP));
            service(&mut c, &intc, &mut tx);
            assert_eq!(tx.len(), left);
        }
        assert_eq!((c.read(STAT, Width::Word) & (BUSY | DONE), c.read(CON, Width::Word) & STOP), (DONE, 0));
    }

    /// As the 6300's 07.30 does it: 7 bytes to write, 16 to read.
    #[test]
    fn a_tea5760_is_the_radio_of_cbus_in_another_order() {
        let (mut c, intc) = controller();
        let board = Board { tea5760: Some(0x11), ..Board::rm561() };
        c.cbus = Arc::new(Mutex::new(CbusState::new(&board)));
        *c.state.lock().unwrap() = I2cState { log: true, ..I2cState::new(&board) };
        init(&mut c);
        let mut transfer = |control: u32, mut tx: Vec<u8>, count: u32| {
            c.write(CON, ENABLE, Width::Word);
            begin(&mut c, 0x11, count, control | START);
            while service(&mut c, &intc, &mut tx) & DONE == 0 {}
            let con = c.read(CON, Width::Word);
            c.write(CON, con | STOP, Width::Word);
            c.write(STAT, DONE, Width::Word);
            (c.state.lock().unwrap().transfers.last().unwrap().bytes.clone(), c.cbus.lock().unwrap().plays())
        };
        assert_eq!(transfer(0, vec![], 16).0[12..], [0x10, 0x2B, 0x57, 0x60]);
        // on, and 89.3 MHz with the oscillator below it
        let divider = ((89_300 - 225) * 1000 / 8192u32) as u16;
        let [high, low] = divider.to_be_bytes();
        transfer(TRANSMIT, vec![0, high, low, 0x40, 0, 0, 0], 7);
        let (bytes, plays) = transfer(0, vec![], 16);
        assert_eq!((&bytes[2..6], plays.is_some()), (&[high, low, 0x40, 0][..], true));
    }

    #[test]
    fn write_moves_two_bytes_per_interrupt_then_completes() {
        let (mut c, intc) = controller();
        init(&mut c);
        assert!(!intc.lock().unwrap().irq_level());
        begin(&mut c, LP5521, 3, 0x601);
        assert_eq!(c.read(CON, Width::Word) & START, 0, "the start bit clears itself");
        assert_ne!(c.read(STAT, Width::Word) & 0x103F, 0, "the driver must see it busy");

        let mut tx = vec![0x0D, 0x12, 0x34];
        assert_eq!(service(&mut c, &intc, &mut tx), TX);
        assert_eq!(service(&mut c, &intc, &mut tx), TX);
        assert_eq!(service(&mut c, &intc, &mut tx), DONE);
        let con = c.read(CON, Width::Word);
        c.write(CON, con | STOP, Width::Word);
        assert_eq!(c.read(CON, Width::Word) & STOP, 0, "the driver spins on the stop bit");
        c.write(STAT, DONE, Width::Word);

        assert_eq!(c.read(STAT, Width::Word) & 0x103F, 0, "idle again");
        assert!(!intc.lock().unwrap().irq_level());
        let t = c.state.lock().unwrap().transfers.clone();
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].target, t[0].read, &t[0].bytes[..]), (LP5521, false, &[0x0D, 0x12, 0x34][..]));
    }

    #[test]
    fn repeated_start_from_the_completion_handler_survives_its_clear() {
        let (mut c, intc) = controller();
        init(&mut c);
        begin(&mut c, LP5521, 1, 0x601);
        service(&mut c, &intc, &mut vec![0x0C]);
        assert_eq!(c.read(STAT, Width::Word) & EVENTS, DONE);
        // 0xF0481474: read 3 bytes, started before DONE is cleared
        let con = c.read(CON, Width::Word);
        c.write(CON, con & !TRANSMIT, Width::Word);
        begin(&mut c, LP5521, 3, 0x401);
        c.write(STAT, DONE, Width::Word);

        assert_eq!(service(&mut c, &intc, &mut vec![]), RX);
        assert_eq!(c.read(STAT, Width::Word) & (SINGLE | RX), SINGLE | RX, "one odd byte left");
        service(&mut c, &intc, &mut vec![]);
        assert_eq!(c.read(STAT, Width::Word) & (SINGLE | EVENTS), DONE);
        assert_eq!(c.state.lock().unwrap().transfers[1].bytes.len(), 3);
    }

    /// The two ways the amplifier's driver reads its version register: five bytes
    /// without choosing a register (0xF011CBBC), and one after writing its number.
    #[test]
    fn amplifier_registers_read_from_the_pointer_and_keep_writes() {
        let (mut c, intc) = controller();
        init(&mut c);
        let mut transfer = |count, control, mut tx: Vec<u8>| {
            begin(&mut c, TPA6130A2, count, control | START);
            while service(&mut c, &intc, &mut tx) != DONE {}
            c.write(CON, ENABLE | STOP, Width::Word);
            c.write(STAT, DONE, Width::Word);
            c.write(CON, ENABLE, Width::Word);
            c.state.lock().unwrap().transfers.last().unwrap().bytes.clone()
        };
        assert_eq!(transfer(5, 0x400, vec![]), [0, 0, 0, 0, 2]);
        transfer(2, 0x600, vec![2, 0xC0]);
        transfer(1, 0x600, vec![2]);
        assert_eq!(transfer(3, 0x400, vec![]), [0xC0, 0, 2]);
    }

    #[test]
    fn missing_acknowledge_of_a_retry_survives_the_clear_of_the_first() {
        let (mut c, intc) = controller();
        init(&mut c);
        let wait = |c: &RapI2c, now| c.state.lock().unwrap().poll(now, &mut intc.lock().unwrap());
        begin(&mut c, 0x11, 2, 0x601);
        assert!(!intc.lock().unwrap().irq_level(), "the address takes time");
        wait(&c, NACK_INSNS);
        assert_eq!(service(&mut c, &intc, &mut vec![]), NACK);
        // 0xF0481762: stop, clear, start again; then the handler clears once more
        let con = c.read(CON, Width::Word);
        c.write(CON, con | STOP, Width::Word);
        c.write(STAT, NACK, Width::Word);
        c.write(CON, con | 0x601, Width::Word);
        c.write(STAT, NACK, Width::Word);
        assert!(!intc.lock().unwrap().irq_level());
        wait(&c, 2 * NACK_INSNS);
        assert_eq!(service(&mut c, &intc, &mut vec![]), NACK);

        c.write(CON, con | STOP, Width::Word);
        c.write(STAT, NACK, Width::Word);
        assert_eq!(c.read(STAT, Width::Word) & 0x103F, 0, "idle again");
        assert!(!intc.lock().unwrap().irq_level());
        let t = c.state.lock().unwrap().transfers.clone();
        assert_eq!(t.iter().map(|t| t.acked).collect::<Vec<_>>(), [false, false]);
    }
}
