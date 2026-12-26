//! RAP interrupt controller (PA 0x40000000) and its ack block (PA 0x20100000).
//!
//! Evidence, all from the firmware (rm561 v09.98, its code) and the lori47
//! report (docs/research/2026-12-26-c3emu-core-porting-inventory.md §2.2):
//!
//! * The IRQ dispatcher at 0xF02A9584 loops: read pending at `+0x08`
//!   (VA alias 0xFFC00008); `0xFFFFFFFF` means none [M]. For each pending
//!   number it writes the number to the ack register 0x20101000, writes byte
//!   3 to the byte-ack 0x20100800, then calls the handler from the table at
//!   0xD80A8EE4 and re-reads pending [M].
//! * Global mask registers at `+0x88/+0x8C/+0x90` [M, lori47]; the report
//!   warns wrong semantics hang the firmware. Line-to-bit mapping and
//!   polarity are not documented there: bit `n % 32` of `+0x88 + n/32` gates
//!   line `n`, set = enabled, reset value 0 = all masked [I, adjusted against
//!   the boot trace].
//! * Ack semantics are not documented anywhere: the ack is taken *before* the
//!   handler runs, so it cannot be what clears the device; the pending
//!   register follows the device lines, and devices de-assert when the
//!   handler services them [I]. The ack value is latched as in-service.

use std::sync::{Arc, Mutex};

use nemu_core::Component;

use crate::MmioLog;

/// Highest IRQ line the firmware registers (217 observed, lori47) [M].
pub const LINES: usize = 224;

/// Shared controller state: reached from the register components, from
/// devices that raise lines, and from the machine's tick.
#[derive(Debug)]
pub struct IntcState {
    lines: [bool; LINES],
    masks: [u32; 3],
    in_service: Option<u32>,
}

impl Default for IntcState {
    fn default() -> Self {
        Self { lines: [false; LINES], masks: [0; 3], in_service: None }
    }
}

impl IntcState {
    /// Assert or de-assert an IRQ input line.
    pub fn set_line(&mut self, line: u32, on: bool) {
        if let Some(l) = self.lines.get_mut(line as usize) {
            *l = on;
        }
    }

    /// The pending IRQ number: the lowest asserted line whose global-mask bit
    /// is set. `None` = 0xFFFFFFFF = nothing pending.
    pub fn pending(&self) -> Option<u32> {
        for (n, &on) in self.lines.iter().enumerate() {
            if on && self.masks[n / 32] & (1 << (n % 32)) != 0 {
                return Some(n as u32);
            }
        }
        None
    }

    /// Any line that would reach the CPU right now.
    pub fn any_pending(&self) -> bool {
        self.pending().is_some()
    }

    /// Write to the ack register (0x20101000): latch the serviced line [I].
    pub fn ack(&mut self, line: u32) {
        self.in_service = Some(line);
    }

    /// Write to the byte-ack register (0x20100800): end of service [I].
    pub fn byte_ack(&mut self, _byte: u32) {
        self.in_service = None;
    }

    /// Global mask register `i` (0 = `+0x88`, 1 = `+0x8C`, 2 = `+0x90`).
    pub fn set_mask(&mut self, i: usize, value: u32) {
        self.masks[i] = value;
    }
}

/// Register file of the interrupt controller at PA 0x40000000 (+0x1000).
pub struct RapIntc {
    state: Arc<Mutex<IntcState>>,
    log: MmioLog,
}

impl RapIntc {
    pub fn new(state: Arc<Mutex<IntcState>>, log: &MmioLog) -> Self {
        Self { state, log: log.clone() }
    }

    fn record(&self, offset: u32, write: bool, value: u32) {
        let addr = 0x4000_0000 + offset;
        let mut log = self.log.lock().unwrap();
        let e = log.entry((addr, write)).or_insert_with(|| {
            let what = if write { format!("write 0x{value:X}") } else { "read".into() };
            eprintln!("warning: rap-intc 0x{addr:08X}: {what}");
            (0, 0)
        });
        *e = (e.0 + 1, value);
    }
}

impl Component for RapIntc {
    fn read(&mut self, offset: u32) -> u32 {
        let v = if offset == 0x08 {
            self.state.lock().unwrap().pending().unwrap_or(u32::MAX)
        } else {
            0
        };
        self.record(offset, false, v);
        v
    }

    fn write(&mut self, offset: u32, value: u32) {
        self.record(offset, true, value);
        if (0x88..=0x90).contains(&offset) && offset.is_multiple_of(4) {
            self.state.lock().unwrap().set_mask(((offset - 0x88) / 4) as usize, value);
        }
    }

    fn name(&self) -> &str {
        "rap-intc"
    }
}

/// The ack block around PA 0x20101000: ack at +0x1000, byte-ack at +0x800.
/// The rest of the window (0x201E/Fxxxx debug trace port) is unmodelled and
/// logged.
pub struct RapIrqAck {
    state: Arc<Mutex<IntcState>>,
    log: MmioLog,
}

impl RapIrqAck {
    pub fn new(state: Arc<Mutex<IntcState>>, log: &MmioLog) -> Self {
        Self { state, log: log.clone() }
    }

    fn record(&self, offset: u32, write: bool, value: u32) {
        let addr = 0x2010_0000 + offset;
        let mut log = self.log.lock().unwrap();
        let e = log.entry((addr, write)).or_insert_with(|| {
            let what = if write { format!("write 0x{value:X}") } else { "read".into() };
            eprintln!("warning: rap-irq-ack 0x{addr:08X}: {what}");
            (0, 0)
        });
        *e = (e.0 + 1, value);
    }
}

impl Component for RapIrqAck {
    fn read(&mut self, offset: u32) -> u32 {
        self.record(offset, false, 0);
        0
    }

    fn write(&mut self, offset: u32, value: u32) {
        self.record(offset, true, value);
        match offset {
            0x1000 => self.state.lock().unwrap().ack(value),
            0x800 => self.state.lock().unwrap().byte_ack(value),
            _ => {}
        }
    }

    fn name(&self) -> &str {
        "rap-irq-ack"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> Arc<Mutex<IntcState>> {
        Arc::new(Mutex::new(IntcState::default()))
    }

    fn intc(s: &Arc<Mutex<IntcState>>) -> RapIntc {
        RapIntc::new(s.clone(), &Arc::new(Mutex::new(Default::default())))
    }

    #[test]
    fn pending_reads_none_then_the_line_number() {
        let s = state();
        let mut c = intc(&s);
        // No line asserted: 0xFFFFFFFF [M]
        assert_eq!(c.read(0x08), u32::MAX);
        s.lock().unwrap().set_mask(1, 1 << 12); // enable line 44
        s.lock().unwrap().set_line(44, true);
        // The dispatcher reads the pending IRQ number [M]
        assert_eq!(c.read(0x08), 44);
    }

    #[test]
    fn masks_gate_the_pending_read() {
        let s = state();
        let mut c = intc(&s);
        s.lock().unwrap().set_line(44, true);
        // Reset masks are 0: nothing is delivered until the firmware enables
        assert_eq!(c.read(0x08), u32::MAX);
        // +0x8C covers lines 32..63; the dispatcher's ack uses the number.
        c.write(0x8C, 1 << 12);
        assert_eq!(c.read(0x08), 44);
        c.write(0x8C, 0);
        assert_eq!(c.read(0x08), u32::MAX);
    }

    #[test]
    fn lowest_enabled_line_wins() {
        let s = state();
        let mut c = intc(&s);
        {
            let mut s = s.lock().unwrap();
            s.set_mask(0, u32::MAX);
            s.set_mask(1, u32::MAX);
            s.set_mask(2, u32::MAX);
            s.set_line(153, true);
            s.set_line(44, true);
        }
        assert_eq!(c.read(0x08), 44);
    }

    #[test]
    fn ack_latches_and_byte_ack_ends_service() {
        let s = state();
        let log = Arc::new(Mutex::new(Default::default()));
        s.lock().unwrap().set_mask(1, 1 << 12); // enable line 44
        let mut ack = RapIrqAck::new(s.clone(), &log);
        ack.write(0x1000, 44);
        assert_eq!(s.lock().unwrap().in_service, Some(44));
        // The dispatcher writes byte 3 to 0x20100800 [M]
        ack.write(0x800, 3);
        assert_eq!(s.lock().unwrap().in_service, None);
        // Ack does not clear the line: the handler services the device [I]
        s.lock().unwrap().set_line(44, true);
        ack.write(0x1000, 44);
        assert!(s.lock().unwrap().pending().is_some());
    }

    #[test]
    fn intc_accesses_are_logged() {
        let s = state();
        let log = Arc::new(Mutex::new(Default::default()));
        let mut c = RapIntc::new(s.clone(), &log);
        c.write(0x88, 0x1234);
        assert_eq!(c.read(0x08), u32::MAX); // nothing pending [M]
        assert_eq!(c.read(0x08), u32::MAX);
        let log = log.lock().unwrap();
        assert_eq!(log[&(0x4000_0088, true)], (1, 0x1234));
        assert_eq!(log[&(0x4000_0008, false)], (2, u32::MAX));
    }
}
