//! The registers of the MAD2, the chip with the CPU and the DSP: timers, interrupts, keypad,
//! buzzer, vibration and the serial line to the power chip and the display.
//!
//! All are bytes. From Blacksphere's list, MAME and MADos, which agree on what is here unless a
//! comment says otherwise \[M\]. A register that is not here keeps what was written to it.
//!
//! Interrupts 0 to 7 have a bit in the pending and mask registers; FIQ 8 has a register of its
//! own. FIQ 0 and IRQ 4 come from the DSP, FIQ 4 is the timer with a target, FIQ 5 the slow
//! timer, FIQ 6 the reader of the SIM card (`simi.rs`), IRQ 0 the keypad, IRQ 2 the power chip, IRQ 3 the end of a sleep.

use std::{collections::VecDeque, f64::consts::PI, sync::Arc};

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

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Mad2 {
    #[serde(with = "nemu_core::serde_array")]
    regs: [u8; 0x100],
    /// Board wiring, not saved state. Reapplied on restore.
    #[serde(skip)]
    dsp_reset_ready: u8,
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
    #[serde(with = "ccont_part")]
    pub(crate) ccont: Ccont,
    #[serde(with = "crate::lcd::saved")]
    pub(crate) lcd: Lcd,
    #[serde(with = "sim_part")]
    pub(crate) simi: Simi,
    pub(crate) outputs: Option<VecDeque<Event>>,
    earpiece: (u16, [u16; 2]),
    /// How the buzzer sounds, see [`Board::buzzer`], and what it played last: divider, width, sound.
    buzzer: Vec<(u32, u32)>,
    buzz: (u16, u8, Arc<[i16]>),
    tone: Output,
    vibra: Output,
}

nemu_core::snapshot_part!(ccont_part, Ccont, "PowerPart", 1);
nemu_core::snapshot_part!(sim_part, Simi, "SimPart", 1);

/// One period of what the 3310's buzzer makes of pulses that are on for `width` / 256 of the
/// time, as it comes through the case, from the measurements in `buzzer`. It has only the
/// harmonics that the buzzer plays well, so no rate of a sound card can distort it.
///
/// The app's own tunes go through [`crate::tune_pcm`] and so sound like the emulated phone.
pub(crate) fn buzz(table: &[(u32, u32)], hz: f64, width: u8) -> Arc<[i16]> {
    /// The loudest notes of 5.79 just fit.
    const LOUDNESS: f64 = 24_000.0;
    const SAMPLES: usize = 1024;
    let quieter = |hz: f64| {
        let next = table.partition_point(|p| f64::from(p.0) < hz).clamp(1, table.len() - 1);
        let [(x0, y0), (x1, y1)] = [next - 1, next].map(|i| (f64::from(table[i].0).ln(), f64::from(table[i].1)));
        y0 + (y1 - y0) * (hz.ln() - x0) / (x1 - x0)
    };
    let highest = f64::from(table[table.len() - 1].0);
    let harmonics: Vec<f64> = (1..=(highest / hz) as usize).map(|k| {
        let pulse = (PI * k as f64 * f64::from(width) / 256.0).sin() / k as f64;
        LOUDNESS * pulse * 10f64.powf(-quieter(k as f64 * hz) / 20.0)
    }).collect();
    (0..SAMPLES).map(|i| {
        let at = 2.0 * PI * i as f64 / SAMPLES as f64;
        harmonics.iter().enumerate().map(|(k, a)| a * ((k + 1) as f64 * at).sin()).sum::<f64>() as i16
    }).collect()
}

impl Mad2 {
    pub(crate) fn new(board: &Board) -> Self {
        let mut mad2 = Mad2 {
            regs: [0; 0x100],
            dsp_reset_ready: board.dsp_reset_ready,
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
            lcd: Lcd::new(board),
            simi: Simi::new(),
            outputs: None,
            earpiece: (0, [0; 2]),
            buzzer: board.buzzer.clone(),
            buzz: (0, 0, Arc::default()),
            tone: Output::Tone { level: 0, quarter_hz: [0; 4] },
            vibra: Output::Vibra { level: 0 },
        };
        mad2.regs[0x00] = board.version;
        mad2.reset();
        mad2
    }

    pub(crate) fn configure(&mut self, board: &Board) {
        self.dsp_reset_ready = board.dsp_reset_ready;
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
            // [H] NHM-2 v5.06c, 0x3CB6BA: request bit 2, completion bit 4.
            // This is CTSI status, not a RAM flag or DSP interrupt. [I] No reset delay.
            0x02 => (self.regs[2] & !self.dsp_reset_ready)
                | if self.regs[2] & 4 != 0 { self.dsp_reset_ready } else { 0 },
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
        let mut found = false;
        if name == board.power_key {
            self.power_key = down;
            found = true;
        }
        let matrix = if let Some(i) = board.keys.iter().position(|key| key == name && !name.is_empty()) {
            found = true;
            Some(i)
        } else {
            None
        };
        if !found {
            return false;
        }
        if let Some(i) = matrix {
            let (column, row) = (i / board.row_lines.len(), i % board.row_lines.len());
            let line = 1 << board.column_lines[column];
            self.pressed[row] = if down { self.pressed[row] | line } else { self.pressed[row] & !line };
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

    /// One period of what the buzzer makes of pulses that are on for `width` / 256 of the time.
    /// It has only the harmonics that it plays well, so no rate of a sound card can distort it.
    fn buzz(&self, hz: f64, width: u8) -> Arc<[i16]> {
        buzz(&self.buzzer, hz, width)
    }

    /// Tell the host if the buzzer or the motor do something else now.
    fn play(&mut self, now: u64) {
        let on = |bit| self.regs[0x15] & bit != 0;
        let (divider, volume) = (self.word(0x1C), self.regs[0x1E]);
        let (loudness, [low, high]) = self.earpiece;
        // For a rest it goes on far above what anybody hears.
        let heard = u64::from(divider) > CLOCK / 16_000;
        let tone = if on(0x20) && heard && volume != 0 {
            // The "volume" is the width of the pulses: MADos plays samples of 8 bits with it, at
            // 25 kHz \[H\]. 5.79 has five widths for every note, one for each volume, which make up
            // for the buzzer's response, so that all notes are as loud (table at 0x32C9F8) \[M\].
            if (self.buzz.0, self.buzz.1) != (divider, volume) {
                self.buzz = (divider, volume, self.buzz(CLOCK as f64 / f64::from(divider), volume));
            }
            Output::Wave { quarter_hz: (4 * CLOCK / u64::from(divider)) as u16, wave: self.buzz.2.clone() }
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
    #[test]
    fn dsp_reset_ready_is_board_selected_and_cannot_be_written() {
        let mut mad = super::Mad2::new(&crate::Board::nhm2());
        mad.write(2, 0x40, 0);
        assert_eq!(mad.read(2, 0), 0x40);
        mad.write(2, 0x44, 0);
        assert_eq!(mad.read(2, 0) & 0x10, 0x10);
        mad.write(2, 0x50, 0);
        assert_eq!(mad.read(2, 0) & 0x10, 0, "a copied ready bit does not release reset");
        mad.configure(&crate::Board::nhm5());
        assert_eq!(mad.read(2, 0), 0x50, "the 3310 keeps its original register behavior");
    }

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
        let events: Vec<_> = m.outputs.unwrap().into_iter().map(|event| event.output).collect();
        let [Output::Wave { quarter_hz: 4000, wave }, Output::Tone { level: 0, .. }] = &events[..] else { panic!("{events:?}") };
        // As in recordings of real phones: the note itself is much quieter than its harmonics.
        let harmonic = |k: usize| {
            let part = |turn: f64| wave.iter().enumerate().map(|(i, &s)| f64::from(s) * (2.0 * PI * (k * i) as f64 / wave.len() as f64 + turn).sin()).sum::<f64>();
            part(0.0).hypot(part(PI / 2.0))
        };
        assert!(harmonic(3) > 10.0 * harmonic(1) && harmonic(5) > 10.0 * harmonic(1) && harmonic(3) > 4.0 * harmonic(9));
        assert_eq!(wave[0], 0);
    }
}
