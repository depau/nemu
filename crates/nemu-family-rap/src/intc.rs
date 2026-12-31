//! RAP interrupt controller (PA 0x40000000).
//!
//! From the firmware (rm561 v09.98, its code \[M\]) and lori47's report:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x08` | number of a pending IRQ, 0xFFFFFFFF = none (dispatcher 0xF02A9584) |
//! | `+0x0C` | write n: enable line n (0xF02A9642) |
//! | `+0x10` | write n: disable line n (0xF02A9654); init writes 0xFFFFFFFF = all |
//! | `+0x20`, `+0x24` | select a line, set its type: 2 = IRQ, 6 = FIQ |
//! | `+0x40..` | the same bank for FIQ (`+0x48` = pending) |
//! | `+0x88`, `+0x8C` | write 1: mask all IRQs once more / once less |
//! | `+0x90` | how often they are masked; the scheduler writes 0 to unmask |
//! | `+0x94`, `+0x98`, `+0x9C` | the same three for FIQ (0xF03D353A, 0xF03D3532, 0xF03D3572); whether they count is unknown |
//!
//! **The masks count** \[M\], as Taurus found on the X3-00 too. The firmware nests them, up to 4
//! deep, and has no counter of its own: malloc (0xF04F01E6) masks, and what it calls masks and
//! unmasks again (0xF0451F94, 0xF0451FBA) before the list of free blocks is whole. With a single
//! bit, an interrupt came in between, and the next task found a block of size 0 and restarted
//! the phone with reason 0x16 \[H\]. `+0x8C` at 0 stays at 0: the firmware does that 52 times
//! on the way to a game, and would hang if it wrapped \[I\]. How far it counts is unknown.
//!
//! `+0x08` ignores the global mask \[I\]. The firmware does not tell: its IRQ
//! entry (0xF0DA01A0) returns at once if `+0x90` is set, so it only reads the
//! number while unmasked \[M\].
//!
//! No acknowledge register is known. The writes to 0x20101000 and 0x20100800
//! before each handler go to the trace port, so lines are level-triggered and
//! drop when the handler services the device \[I\].
//!
//! Line types and the FIQ bank are not modelled: every device that raises a line
//! here uses an IRQ.

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::MmioLog;

/// The firmware rejects line numbers from 226 up \[M\].
pub const LINES: usize = 226;

/// Lines and enables, as the bits of words: serde's own array limits stop at 32.
mod bool_lines {
    pub(super) fn serialize<S: serde::Serializer>(lines: &[bool; super::LINES], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&lines.iter().map(|&on| if on { '1' } else { '0' }).collect::<String>())
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[bool; super::LINES], D::Error> {
        struct Set;
        impl<'de> serde::de::Visitor<'de> for Set {
            type Value = [bool; super::LINES];
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("the lines, 226 bits")
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
                let mut lines = [false; super::LINES];
                let bytes = text.as_bytes();
                for (line, bit) in lines.iter_mut().zip(bytes) {
                    *line = *bit == b'1';
                }
                if bytes.len() != super::LINES || bytes.iter().any(|b| !matches!(b, b'0' | b'1')) {
                    return Err(E::custom("not the 226 bits of the lines"));
                }
                Ok(lines)
            }
        }
        d.deserialize_str(Set)
    }
}

/// Shared controller state: reached from the register file, from devices that
/// raise lines, and from the machine's run loop.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct IntcState {
    #[serde(with = "bool_lines")]
    lines: [bool; LINES],
    #[serde(with = "bool_lines")]
    enabled: [bool; LINES],
    /// How often all IRQs are masked, whatever the lines say.
    masked: u32,
}

impl Default for IntcState {
    fn default() -> Self {
        Self { lines: [false; LINES], enabled: [false; LINES], masked: 0 }
    }
}

impl IntcState {
    /// For a log.
    pub(crate) fn describe(&self) -> String {
        let list = |of: &[bool; LINES]| (0..LINES).filter(|&n| of[n]).collect::<Vec<_>>();
        format!("  lines {:?} enabled {:?} masked {}", list(&self.lines), list(&self.enabled), self.masked)
    }

    /// Assert or de-assert an IRQ input line.
    pub fn set_line(&mut self, line: u32, on: bool) {
        self.lines[line as usize] = on;
    }

    /// The lowest asserted and enabled line \[I: the priority order\].
    pub fn pending(&self) -> Option<u32> {
        (0..LINES).find(|&n| self.lines[n] && self.enabled[n]).map(|n| n as u32)
    }

    /// The IRQ input of the CPU.
    pub fn irq_level(&self) -> bool {
        self.masked == 0 && self.pending().is_some()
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
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let v = match offset {
            0x08 => self.state.lock().unwrap().pending().unwrap_or(u32::MAX),
            0x90 => self.state.lock().unwrap().masked,
            _ => 0,
        };
        self.record(offset, false, v);
        v
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        self.record(offset, true, value);
        let mut s = self.state.lock().unwrap();
        match offset {
            0x0C | 0x10 if (value as usize) < LINES => s.enabled[value as usize] = offset == 0x0C,
            0x10 if value == u32::MAX => s.enabled = [false; LINES],
            0x88 if value & 1 != 0 => s.masked += 1,
            0x8C if value & 1 != 0 => s.masked = s.masked.saturating_sub(1),
            0x90 => s.masked = value,
            _ => {}
        }
    }

    fn name(&self) -> &str {
        "rap-intc"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intc() -> (Arc<Mutex<IntcState>>, RapIntc) {
        let s = Arc::new(Mutex::new(IntcState::default()));
        let c = RapIntc::new(s.clone(), &MmioLog::default());
        (s, c)
    }

    #[test]
    fn a_line_is_pending_only_while_asserted_and_enabled() {
        let (s, mut c) = intc();
        s.lock().unwrap().set_line(44, true);
        assert_eq!(c.read(0x08, Width::Word), u32::MAX, "lines are disabled at reset");
        c.write(0x0C, 44, Width::Word);
        assert_eq!(c.read(0x08, Width::Word), 44);
        c.write(0x10, 44, Width::Word);
        assert_eq!(c.read(0x08, Width::Word), u32::MAX);
        c.write(0x0C, 44, Width::Word);
        s.lock().unwrap().set_line(44, false);
        assert_eq!(c.read(0x08, Width::Word), u32::MAX);
    }

    #[test]
    fn disable_all_and_priority() {
        let (s, mut c) = intc();
        for n in [153, 44] {
            c.write(0x0C, n, Width::Word);
            s.lock().unwrap().set_line(n, true);
        }
        assert_eq!(c.read(0x08, Width::Word), 44, "lowest line first");
        c.write(0x10, u32::MAX, Width::Word);
        assert_eq!(c.read(0x08, Width::Word), u32::MAX);
    }

    #[test]
    fn global_mask_strobes_gate_the_cpu_but_not_the_pending_number() {
        let (s, mut c) = intc();
        c.write(0x0C, 44, Width::Word);
        s.lock().unwrap().set_line(44, true);
        assert!(s.lock().unwrap().irq_level());

        c.write(0x88, 0, Width::Word); // strobes act on 1 only
        assert_eq!(c.read(0x90, Width::Word), 0);
        c.write(0x88, 1, Width::Word);
        assert_eq!(c.read(0x90, Width::Word), 1);
        assert!(!s.lock().unwrap().irq_level());
        assert_eq!(c.read(0x08, Width::Word), 44);

        c.write(0x8C, 0, Width::Word);
        assert_eq!(c.read(0x90, Width::Word), 1);
        c.write(0x8C, 1, Width::Word);
        assert!(s.lock().unwrap().irq_level());

        for _ in 0..2 {
            c.write(0x88, 1, Width::Word);
        }
        c.write(0x8C, 1, Width::Word);
        assert!(!s.lock().unwrap().irq_level(), "masked twice, unmasked once");

        c.write(0x88, 1, Width::Word);
        c.write(0x90, 0, Width::Word); // the scheduler's way out
        assert!(s.lock().unwrap().irq_level());
    }

    #[test]
    fn fiq_mask_strobe_leaves_irqs_alone() {
        let (s, mut c) = intc();
        c.write(0x0C, 44, Width::Word);
        s.lock().unwrap().set_line(44, true);
        c.write(0x94, 1, Width::Word);
        assert!(s.lock().unwrap().irq_level());
    }
}
