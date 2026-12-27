//! The registers of the MAD2, the chip with the CPU and the DSP: timers, interrupts, keypad,
//! buzzer, vibration and the serial line to the power chip and the display.
//!
//! All are bytes. From Blacksphere's list, MAME and MADos, which agree on what is here unless a
//! comment says otherwise \[M\]. A register that is not here keeps what was written to it.
//!
//! Interrupts 0 to 7 have a bit in the pending and mask registers; FIQ 8 has a register of its
//! own. FIQ 0 and IRQ 4 come from the DSP, FIQ 4 is the timer with a target, FIQ 5 the slow
//! timer, FIQ 6 the reader of the SIM card (`simi.rs`), IRQ 0 the keypad, IRQ 2 the power chip, IRQ 3 the end of a sleep.

use std::collections::VecDeque;

use nemu_core::{Event, Output, SAMPLE_RATE};

use crate::{board::Board, ccont::Ccont, dsp::Lines, lcd::Lcd, simi::Simi};

/// Cycles per second.
pub const CLOCK: u64 = 13_000_000;

/// Steps of the timer with a target, before its divider: 1/384 of the clock, but only 125 of
/// 128 \[M, djr-747; it gives the 33055 Hz that MAME found, within 0.02 %\].
const FAST: (u64, u64) = (125, 384 * 128);
/// The slow timer counts at 1/31 of the 32768 Hz crystal \[I, from the 1057 Hz that MAME has\].
const SLOW: (u64, u64) = (32_768, 31 * CLOCK);
/// It goes back to 0 here, with FIQ 5 \[M, MADos adds as much to its time\].
const SLOW_PERIOD: u64 = 0x7FFF;
/// FIQ 8. Nokia's firmware counts hundredths of a second with it \[M, bitplane\].
const PERIODIC: (u64, u64) = (100, CLOCK);

const FIQ_DSP: u8 = 1 << 0;
const FIQ_FAST: u8 = 1 << 4;
const FIQ_SLOW: u8 = 1 << 5;
const FIQ_SIM: u8 = 1 << 6;
const IRQ_KEYPAD: u8 = 1 << 0;
const IRQ_CCONT: u8 = 1 << 2;
const IRQ_AWAKE: u8 = 1 << 3;
const IRQ_DSP: u8 = 1 << 4;

/// Events kept for a host that does not take them.
const MAX_EVENTS: usize = 1024;

/// How often something happened until now.
fn count(now: u64, rate: (u64, u64)) -> u64 {
    (now as u128 * rate.0 as u128 / rate.1 as u128) as u64
}

pub(crate) struct Mad2 {
    regs: [u8; 0x100],
    fiq: u8,
    irq: u8,
    /// FIQ 8 is pending.
    periodic: bool,
    /// The fast timer had this count at this step.
    fast: (u64, u64),
    polled: u64,
    /// Lines of the keypad that are pulled low, by the row that is driven.
    pressed: Vec<u8>,
    row_lines: Vec<u32>,
    power_key: bool,
    /// It is held for the first second, or the phone would not be on.
    switched_on: bool,
    /// The line that the power key pulls low, whatever row is driven.
    power_line: u8,
    /// The lines of the keypad that were low.
    low: u8,
    /// The CPU's clock stands still until an interrupt that is not masked.
    pub(crate) asleep: bool,
    /// The firmware wants to start again.
    pub(crate) reboot: bool,
    pub(crate) ccont: Ccont,
    pub(crate) lcd: Lcd,
    pub(crate) simi: Simi,
    pub(crate) outputs: Option<VecDeque<Event>>,
    earpiece: (u16, [u16; 2]),
    tone: Output,
    vibra: Output,
}

impl Mad2 {
    pub(crate) fn new(board: &Board) -> Self {
        let mut mad2 = Mad2 {
            regs: [0; 0x100],
            fiq: 0,
            irq: 0,
            periodic: false,
            fast: (0, 0),
            polled: 0,
            pressed: vec![0; board.row_lines.len()],
            row_lines: board.row_lines.clone(),
            power_key: false,
            switched_on: true,
            power_line: 1 << board.column_lines[0],
            low: 0,
            asleep: false,
            reboot: false,
            ccont: Ccont::new(board),
            lcd: Lcd::default(),
            simi: Simi::new(),
            outputs: None,
            earpiece: (0, [0; 2]),
            tone: Output::Tone { level: 0, quarter_hz: [0; 4] },
            vibra: Output::Vibra { level: 0 },
        };
        mad2.regs[0x00] = board.version;
        mad2.reset();
        mad2
    }

    /// What a reset does to the registers. The values are MAME's.
    pub(crate) fn reset(&mut self) {
        self.simi.reset();
        self.fast = (0, count(self.polled, FAST).max(self.fast.1));
        self.regs[1..].fill(0);
        self.regs[0x01] = 0x01;
        self.regs[0x03] = 0xFF;
        self.regs[0x0C] = 0x0A;
        if self.reboot {
            // it says why it started
            self.regs[0x01] = 0x04;
        }
        (self.fiq, self.irq, self.periodic, self.reboot, self.asleep) = (0, 0, false, false, false);
        self.play(self.polled);
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.regs[at], self.regs[at + 1]])
    }

    /// The fast timer without its end at 16 bits.
    fn fast(&self, now: u64) -> u64 {
        self.fast.0 + (count(now, FAST) - self.fast.1) / (u64::from(self.regs[0x0F]) + 1)
    }

    pub(crate) fn read(&mut self, r: u8, now: u64) -> u8 {
        let slow = (count(now, SLOW) % SLOW_PERIOD) as u16;
        match r {
            0x04 => slow.to_be_bytes()[0],
            0x05 => slow.to_be_bytes()[1],
            0x08 => self.fiq,
            0x09 => self.irqs(),
            0x10 => (self.fast(now) >> 8) as u8,
            0x11 => self.fast(now) as u8,
            0x16 => self.regs[0x16] | (self.periodic as u8) << 1,
            // Seven lines, high while no key is pressed [H]: three changed firmwares wait for exactly 0x7F.
            0x2A => 0x7F & !self.columns(),
            0x36..=0x3F => self.simi.read(r),
            0x6C => self.ccont.answer(),
            // the line is never busy
            0x6D => 0x03 | (self.ccont.ready() as u8) << 2,
            _ => self.regs[usize::from(r)],
        }
    }

    pub(crate) fn write(&mut self, r: u8, value: u8, now: u64) {
        let mut keep = value;
        match r {
            0x00 => return,
            0x01 => self.reboot |= value & 4 != 0,
            0x08 => self.fiq &= !value,
            0x09 => self.irq &= !value,
            0x0F => self.fast = (self.fast(now), count(now, FAST)),
            0x16 => {
                self.periodic &= value & 2 == 0;
                keep = value & !2;
            }
            0x0D => {
                keep = value & !2;
                self.asleep = value & 2 != 0 && !self.wakes();
            }
            // the reset of the serial port ends by itself
            0x18 => keep = value & 0x7F,
            0x2C => self.ccont.write(value, now),
            0x2E => self.lcd.data(value),
            0x36..=0x3F => self.simi.write(r, value, now),
            0x6E => self.lcd.command(value),
            _ => {}
        }
        self.regs[usize::from(r)] = keep;
        if matches!(r, 0x15 | 0x1B..=0x1E) {
            self.play(now);
        }
        if r == 0x28 {
            self.scan();
        }
    }

    /// Let the time pass until now.
    pub(crate) fn poll(&mut self, now: u64) {
        let before = std::mem::replace(&mut self.polled, now);
        let steps = |rate| (count(before, rate), count(now, rate));
        // `polled` can be from before the last change of the divider
        let end = self.fast(now);
        let start = self.fast(before.max(self.since()));
        // steps until the target, 1 to 65536
        let target = u64::from(self.word(0x12).wrapping_sub(start as u16).wrapping_sub(1)) + 1;
        if end - start >= target {
            self.fiq |= FIQ_FAST;
        }
        let (start, end) = steps(SLOW);
        if start / SLOW_PERIOD != end / SLOW_PERIOD {
            self.fiq |= FIQ_SLOW;
        }
        let (start, end) = steps(PERIODIC);
        self.periodic |= start != end && self.regs[0x16] & 1 != 0;
        self.ccont.poll(now);
        if self.switched_on && now >= CLOCK {
            self.switched_on = false;
            self.scan();
        }
        self.fiq |= u8::from(self.simi.poll(now)) * FIQ_SIM;
        if self.asleep && self.wakes() {
            self.asleep = false;
            self.irq |= IRQ_AWAKE;
        }
    }

    /// The pending IRQs. That of the power chip stays as long as it has a reason.
    fn irqs(&self) -> u8 {
        self.irq | u8::from(self.ccont.irq()) * IRQ_CCONT
    }

    /// Is there an interrupt that is not masked? The switches for all of them do not count.
    fn wakes(&self) -> bool {
        self.fiq & !self.regs[0x0A] != 0
            || self.periodic && self.regs[0x16] & 4 == 0
            || self.irqs() & !self.regs[0x0B] != 0
    }

    /// The keypad's lines may have changed: those that count and are not masked by register 0x6B
    /// raise the interrupt, both ways \[M, bitplane\].
    fn scan(&mut self) {
        let low = self.columns();
        if (low ^ self.low) & !self.regs[0x6B] & 0x1F != 0 {
            self.irq |= IRQ_KEYPAD;
        }
        self.low = low;
    }

    pub(crate) fn raise(&mut self, dsp: Lines) {
        self.fiq |= u8::from(dsp.packet) * FIQ_DSP;
        self.irq |= u8::from(dsp.done) * IRQ_DSP;
    }

    /// The cycle at which the divider was changed last, or just after.
    fn since(&self) -> u64 {
        (self.fast.1 * FAST.1).div_ceil(FAST.0)
    }

    pub(crate) fn fiq(&self) -> bool {
        self.regs[0x0C] & 1 != 0 && (self.fiq & !self.regs[0x0A] != 0 || self.periodic && self.regs[0x16] & 4 == 0)
    }

    pub(crate) fn irq(&self) -> bool {
        self.regs[0x0C] & 4 != 0 && self.irqs() & !self.regs[0x0B] != 0
    }

    /// The lines of the keypad that are low.
    fn columns(&self) -> u8 {
        let driven = |line: u32| self.regs[0x28] >> line & 1 == 0;
        let keys = self.row_lines.iter().zip(&self.pressed).filter(|(&line, _)| driven(line));
        let power = if self.power_key || self.switched_on { self.power_line } else { 0 };
        keys.fold(power, |low, (_, &pressed)| low | pressed)
    }

    pub(crate) fn set_key(&mut self, board: &Board, name: &str, down: bool) -> bool {
        if name == board.power_key {
            self.power_key = down;
        } else if let Some(i) = board.keys.iter().position(|key| key == name && !name.is_empty()) {
            let (column, row) = (i / board.row_lines.len(), i % board.row_lines.len());
            let line = 1 << board.column_lines[column];
            self.pressed[row] = if down { self.pressed[row] | line } else { self.pressed[row] & !line };
        } else {
            return false;
        }
        self.scan();
        true
    }

    /// The light of the display. That of the keys is bit 3 of register 0x20, if the same bit in
    /// 0x24 makes it an output \[H, MADos' lights.c\]; 5.79 switches both together, off 30 s after
    /// the last key \[M\].
    pub(crate) fn lit(&self) -> bool {
        self.regs[0x33] & 2 != 0
    }

    /// What the DSP plays, see [`crate::dsp::Dsp::earpiece`].
    pub(crate) fn set_earpiece(&mut self, tone: (u16, [u16; 2]), now: u64) {
        self.earpiece = tone;
        self.play(now);
    }

    /// Tell the host if the buzzer or the motor do something else now.
    fn play(&mut self, now: u64) {
        let on = |bit| self.regs[0x15] & bit != 0;
        let (divider, volume) = (self.word(0x1C), self.regs[0x1E]);
        let (loudness, [low, high]) = self.earpiece;
        // For a rest it goes on far above what anybody hears.
        let heard = u64::from(divider) > CLOCK / 16_000;
        let tone = if on(0x20) && heard && volume != 0 {
            let quarter_hz = (4 * CLOCK / u64::from(divider)) as u16;
            // 5.79 uses 6 to 29
            Output::Tone { level: u16::from(volume.min(63)) << 9, quarter_hz: [quarter_hz, 0, 0, 0] }
        } else if loudness != 0 && (low, high) != (0, 0) {
            // [I] much quieter than the buzzer's loudest
            Output::Tone { level: loudness.min(0x7FFF) / 4, quarter_hz: [low, high, 0, 0] }
        } else {
            Output::Tone { level: 0, quarter_hz: [0; 4] }
        };
        // What the three modes and the frequency do to the motor is not known.
        let level = if on(0x10) && self.regs[0x1B] & 0x60 != 0 { 0x7FFF } else { 0 };
        let vibra = Output::Vibra { level };
        for (last, output) in [(&mut self.tone, tone), (&mut self.vibra, vibra)] {
            if *last == output {
                continue;
            }
            *last = output.clone();
            if let Some(events) = &mut self.outputs {
                if events.len() == MAX_EVENTS {
                    events.pop_front();
                }
                events.push_back(Event { at: count(now, (SAMPLE_RATE, CLOCK)), output });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mad2() -> Mad2 {
        Mad2::new(&Board::nhm5())
    }

    #[test]
    fn the_fast_timer_interrupts_at_its_target() {
        for divider in [0u8, 1, 4, 255] {
            let mut m = mad2();
            m.poll(5_000_000);
            m.write(0x0F, divider, 5_000_123);
            let start = u16::from_be_bytes([m.read(0x10, 5_000_123), m.read(0x11, 5_000_123)]);
            let target = start.wrapping_add(0x200);
            m.write(0x12, (target >> 8) as u8, 5_000_123);
            m.write(0x13, target as u8, 5_000_123);
            let mut now = 5_000_123;
            while m.fiq & FIQ_FAST == 0 {
                now += 100;
                m.poll(now);
            }
            let want = 0x200 as f64 * (f64::from(divider) + 1.0) * 384.0 * 128.0 / 125.0;
            let took = (now - 5_000_123) as f64;
            assert!((took - want).abs() < 400.0 * (f64::from(divider) + 1.0), "divider {divider}: {took}, not {want}");
            assert_eq!(u16::from_be_bytes([m.read(0x10, now), m.read(0x11, now)]), target);
            // not again before the timer went all the way round
            m.write(0x08, FIQ_FAST, now);
            m.poll(now + 1000);
            assert_eq!(m.fiq & FIQ_FAST, 0);
        }
    }

    #[test]
    fn keys_pull_their_line_low_while_their_row_is_driven() {
        let (mut m, board) = (mad2(), Board::nhm5());
        m.poll(CLOCK); // the power key is up
        assert!(m.set_key(&board, "5", true) && !m.set_key(&board, "call", true) && !m.set_key(&board, "", true));
        let mut scan = || [0u8, 1, 2, 3, 4].map(|row| {
            m.write(0x28, !(1 << row), 0);
            m.read(0x2A, 0)
        });
        assert_eq!(scan(), [0x7F, 0x7F, 0x77, 0x7F, 0x7F]);
        m.set_key(&board, "5", false);
        m.set_key(&board, "end", true);
        let mut scan = || [0u8, 1, 2, 3, 4].map(|row| {
            m.write(0x28, !(1 << row), 0);
            m.read(0x2A, 0)
        });
        assert_eq!(scan(), [0x7D; 5]);
    }

    #[test]
    fn the_buzzer_tells_its_frequency() {
        let mut m = mad2();
        m.outputs = Some(VecDeque::new());
        for (r, value) in [(0x1C, 0x32), (0x1D, 0xC8), (0x1E, 0x10), (0x15, 0x20), (0x1E, 0x10), (0x1E, 0)] {
            m.write(r, value, CLOCK);
        }
        // 13 MHz / 0x32C8 = 1000 Hz
        let events: Vec<_> = m.outputs.unwrap().into();
        let tone = |level, quarter_hz| Event { at: SAMPLE_RATE, output: Output::Tone { level, quarter_hz: [quarter_hz, 0, 0, 0] } };
        assert_eq!(events, [tone(0x2000, 4000), tone(0, 0)]);
    }
}
