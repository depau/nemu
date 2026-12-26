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
//! the next event is raised by the clear, not by the data access.
//!
//! The only client so far is the LP5521 LED driver, which the firmware only
//! writes to. So a target is just an address that acknowledges: it takes any
//! write and reads as 0. Other addresses do not acknowledge.

use std::sync::{Arc, Mutex};

use nemu_core::Component;

use crate::{intc::IntcState, note, MmioLog, TimersState};

pub(crate) const BASE: u32 = 0x2003_2200;
/// Interrupt line \[M, registered at 0xF0480FC4\].
pub const IRQ: u32 = 123;
/// LED driver. The boot writes 0xAF to its registers 5 to 7, the reset value of
/// the LP5521's current registers, then resets, enables and configures it in the
/// order Linux's leds-lp5521 driver does \[M\].
pub const LP5521: u16 = 0x32;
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

/// Control: start and stop conditions; both clear themselves. The driver spins
/// on the stop bit.
const START: u32 = 0x01;
const STOP: u32 = 0x02;
const TRANSMIT: u32 = 0x200;
const ENABLE: u32 = 0x8000;

/// One transfer, from a start condition to the next stop or start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub icount: u64,
    pub target: u16,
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
        if let (LP5521, false, Some(reg)) = (self.target, self.read, self.bytes.first()) {
            let name = match reg {
                0x00 => "enable",
                0x01 => "operation mode",
                0x02..=0x04 => "PWM",
                0x05..=0x07 => "LED current",
                0x08 => "config",
                0x0D => "reset",
                _ => "unknown",
            };
            write!(f, " (LP5521 from register 0x{reg:02X}, {name})")?;
        }
        write!(f, ", icount {}", self.icount)
    }
}

#[derive(Default)]
pub struct I2cState {
    regs: [u32; 16],
    stat: u32,
    /// Bytes of the current transfer still to move.
    left: u32,
    /// Addresses that acknowledge.
    targets: Vec<u16>,
    /// Every transfer so far, in order.
    pub transfers: Vec<Transfer>,
}

impl I2cState {
    pub fn new(targets: Vec<u16>) -> Self {
        Self { targets, ..Self::default() }
    }

    fn irq(&self) -> bool {
        self.stat & self.regs[IE as usize / 4] & EVENTS != 0
    }

    fn start(&mut self, icount: u64, control: u32) {
        let target = self.regs[SA as usize / 4] as u16;
        let acked = self.targets.contains(&target);
        let read = control & TRANSMIT == 0;
        self.transfers.push(Transfer { icount, target, read, acked, bytes: Vec::new() });
        self.left = self.regs[CNT as usize / 4];
        self.stat |= BUSY;
        if acked {
            self.next();
        } else {
            self.stat |= NACK;
        }
    }

    /// Raise the event for the next data access, or for the end.
    fn next(&mut self) {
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
        if let Some(t) = self.transfers.last_mut() {
            t.bytes.extend_from_slice(&value.to_le_bytes()[..n as usize]);
        }
        value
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

    fn write(&mut self, offset: u32, value: u32, icount: u64) {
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
                (self.regs, self.stat, self.left) = Default::default();
            }
            CON => {
                self.regs[CON as usize / 4] = value & !(START | STOP);
                if value & STOP != 0 {
                    self.stat &= !BUSY;
                }
                if value & START != 0 {
                    self.start(icount, value);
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
    pub log: MmioLog,
}

impl Component for RapI2c {
    fn read(&mut self, offset: u32) -> u32 {
        let v = self.state.lock().unwrap().read(offset);
        if UNKNOWN.contains(&offset) {
            note(&self.log, BASE + offset, false, v, "i2c");
        }
        v
    }

    fn write(&mut self, offset: u32, value: u32) {
        if UNKNOWN.contains(&offset) {
            note(&self.log, BASE + offset, true, value, "i2c");
        }
        let mut s = self.state.lock().unwrap();
        s.write(offset, value, self.timers.lock().unwrap().now);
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

    fn controller() -> (RapI2c, Arc<Mutex<IntcState>>) {
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let c = RapI2c {
            state: Arc::new(Mutex::new(I2cState::new(vec![LP5521]))),
            timers: Default::default(),
            intc: intc.clone(),
            log: Default::default(),
        };
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, IRQ); // enable the line
        (c, intc)
    }

    fn init(c: &mut RapI2c) {
        c.write(SYSC, 2);
        assert_eq!(c.read(SYSS) & 1, 0);
        c.write(CON, ENABLE);
        assert_eq!(c.read(SYSS) & 1, 1);
        c.write(STAT, EVENTS);
        c.write(IE, EVENTS);
    }

    fn begin(c: &mut RapI2c, target: u16, count: u32, control: u32) {
        c.write(SA, target.into());
        c.write(CNT, count);
        let con = c.read(CON);
        c.write(CON, con | control);
    }

    /// The driver's interrupt handler: act on each bit, then clear it.
    fn service(c: &mut RapI2c, intc: &Mutex<IntcState>, tx: &mut Vec<u8>) -> u32 {
        assert!(intc.lock().unwrap().irq_level());
        let stat = c.read(STAT) & 0x603F;
        if stat & TX != 0 {
            let n = tx.len().min(2);
            let word = tx.drain(..n).enumerate().map(|(i, b)| u32::from(b) << (8 * i)).sum();
            c.write(DATA, word);
            c.write(STAT, TX);
        }
        if stat & RX != 0 {
            c.read(DATA);
            c.write(STAT, RX);
        }
        stat
    }

    #[test]
    fn write_moves_two_bytes_per_interrupt_then_completes() {
        let (mut c, intc) = controller();
        init(&mut c);
        assert!(!intc.lock().unwrap().irq_level());
        begin(&mut c, LP5521, 3, 0x601);
        assert_eq!(c.read(CON) & START, 0, "the start bit clears itself");
        assert_ne!(c.read(STAT) & 0x103F, 0, "the driver must see it busy");

        let mut tx = vec![0x0D, 0x12, 0x34];
        assert_eq!(service(&mut c, &intc, &mut tx), TX);
        assert_eq!(service(&mut c, &intc, &mut tx), TX);
        assert_eq!(service(&mut c, &intc, &mut tx), DONE);
        let con = c.read(CON);
        c.write(CON, con | STOP);
        assert_eq!(c.read(CON) & STOP, 0, "the driver spins on the stop bit");
        c.write(STAT, DONE);

        assert_eq!(c.read(STAT) & 0x103F, 0, "idle again");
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
        assert_eq!(c.read(STAT) & EVENTS, DONE);
        // 0xF0481474: read 3 bytes, started before DONE is cleared
        let con = c.read(CON);
        c.write(CON, con & !TRANSMIT);
        begin(&mut c, LP5521, 3, 0x401);
        c.write(STAT, DONE);

        assert_eq!(service(&mut c, &intc, &mut vec![]), RX);
        assert_eq!(c.read(STAT) & (SINGLE | RX), SINGLE | RX, "one odd byte left");
        service(&mut c, &intc, &mut vec![]);
        assert_eq!(c.read(STAT) & (SINGLE | EVENTS), DONE);
        assert_eq!(c.state.lock().unwrap().transfers[1].bytes.len(), 3);
    }

    #[test]
    fn absent_target_is_not_acknowledged() {
        let (mut c, intc) = controller();
        init(&mut c);
        begin(&mut c, 0x10, 2, 0x601);
        assert_eq!(service(&mut c, &intc, &mut vec![]), NACK);
        let con = c.read(CON);
        c.write(CON, con | STOP);
        c.write(STAT, NACK);
        assert!(!intc.lock().unwrap().irq_level());
        assert!(!c.state.lock().unwrap().transfers[0].acked);
    }
}
