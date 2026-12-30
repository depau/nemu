//! CCONT, the power chip: ADC, clock, watchdog, charger and the switch that turns the phone off.
//!
//! It hangs on a serial line. The first byte says which register (bits 3 to 7) and whether to
//! read it (bit 2); to write, the value follows \[M: MAME, MADos\]. What the registers do is
//! mostly from bitplane's ccont_subsystem.md \[M\].
//!
//! Not modelled: what a write to the seconds does. MADos takes it for setting the clock, bitplane saw that Nokia's firmware does something else with it.

use crate::{board::Board, mad2::CLOCK};

const ADC: u8 = 0x0;
/// How long the charger's current flows of each period, in 256ths.
const PULSES: u8 = 0x1;
const ADC_LOW: u8 = 0x2;
const ADC_HIGH: u8 = 0x3;
const WATCHDOG: u8 = 0x5;
/// The time. Bit 7 of the seconds says that the clock runs.
const SECONDS: u8 = 0x7;
const MINUTES: u8 = 0x8;
const HOURS: u8 = 0x9;
const DAYS: u8 = 0xA;
/// Time of the alarm; hour 30 is none. With bit 7 of the hours it sets the clock instead.
const ALARM_MINUTES: u8 = 0xB;
const ALARM_HOURS: u8 = 0xC;
/// Only kept. 0xFF once the clock was set.
const NOTE: u8 = 0xD;
/// Bit 0: ready, always. Bit 1: switched on with the power key. The others are interrupts.
/// Writing a 1 clears any but the first.
const STATUS: u8 = 0xE;
const MASK: u8 = 0xF;
/// A charger was put in or taken out.
const CHARGER: u8 = 1 << 3;
const EVERY_SECOND: u8 = 1 << 4;
const EVERY_MINUTE: u8 = 1 << 5;
const ALARM: u8 = 1 << 7;

/// These keep their values while the phone is off. The firmware has noted them in its settings and
/// compares at the start; if one differs, the chip was without power, and the clock "needs to be set
/// first" \[H, 5.79: 0x2CB8BC\].
const KEPT: [u8; 4] = [ALARM_MINUTES, ALARM_HOURS, NOTE, MASK];

/// Inputs of the ADC: the voltage of the charger, and its current. For the current bitplane has
/// another one, but the firmware reads this while it charges \[M\].
const CHARGER_VOLTAGE: usize = 5;
const CHARGER_CURRENT: usize = 7;
/// 8.4 V, bitplane's value for the 5510 \[M\], and 350 mA as an ACP-7 gives, in the scale of the
/// firmware's own calibration \[I\].
const ACP_7: [u16; 2] = [521, 212];
/// By how much this current raises the voltage of the battery, 90 mV: the firmware reckons with
/// 0.3 Ohm and takes it off again for the bars \[H, 5.79: 0x2A17AC\].
const RISE: u16 = 14;

const DAY: u64 = 86_400;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Ccont {
    regs: [u8; 0x10],
    /// The next byte is for this register.
    writing: Option<u8>,
    answer: Option<u8>,
    /// Values of the ADC's inputs, 10 bits.
    inputs: [u16; 8],
    /// The one with the voltage of the battery.
    voltage: usize,
    /// What the clock showed when the phone started, in seconds.
    clock: u64,
    now: u64,
    /// The clock at the last look, for its interrupts.
    seen: u64,
    status: u8,
    alarm: bool,
    /// The phone goes off at this cycle.
    deadline: u64,
    pub(crate) off: bool,
}

impl Ccont {
    pub(crate) fn new(board: &Board) -> Self {
        // ponytail: not running until the firmware sets it. The time that the chip starts with
        // is 32 s [M, MADos], but the boot ROM is not emulated either.
        Ccont {
            regs: [0; 0x10],
            writing: None,
            answer: None,
            inputs: board.adc,
            voltage: board.voltage_channel,
            clock: 0,
            now: 0,
            seen: 0,
            status: 0x03,
            alarm: false,
            deadline: u64::MAX,
            off: false,
        }
    }

    fn seconds(&self, now: u64) -> u64 {
        self.clock + now / CLOCK
    }

    pub(crate) fn set_battery(&mut self, percent: u8) {
        // 3.5 V to 4.1 V as MADos counts, (value + 22) * 6.25 mV: 5.79 shows 1 to 4 bars [M]
        self.inputs[self.voltage] = 538 + 96 * u16::from(percent.min(100)) / 100;
    }

    pub(crate) fn set_battery_voltage(&mut self, millivolts: u16) {
        self.inputs[self.voltage] = (f64::from(millivolts) / 6.25 - 22.0).round().clamp(0.0, 1023.0) as u16;
    }

    pub(crate) fn set_charger(&mut self, on: bool) {
        let voltage = if on { ACP_7[0] } else { 0 };
        if std::mem::replace(&mut self.inputs[CHARGER_VOLTAGE], voltage) != voltage {
            self.status |= CHARGER;
        }
    }

    /// The clock in seconds, from the start of its day 0.
    pub(crate) fn time(&self) -> u64 {
        self.seconds(self.now)
    }

    /// The phone was off or stood still for so long. An alarm in this time rings now.
    pub(crate) fn advance(&mut self, seconds: u64) {
        self.clock += seconds;
    }

    /// IRQ 2, as long as there is a reason.
    pub(crate) fn irq(&self) -> bool {
        self.status & !self.regs[usize::from(MASK)] & 0xF8 != 0
    }

    pub(crate) fn write(&mut self, byte: u8, now: u64) {
        self.now = now;
        if let Some(register) = self.writing.take() {
            self.set(register, byte);
        } else if byte & 4 != 0 {
            self.answer = Some(self.get(byte >> 3 & 0xF));
        } else {
            self.writing = Some(byte >> 3 & 0xF);
        }
    }

    /// Is there an answer that was not read?
    pub(crate) fn ready(&self) -> bool {
        self.answer.is_some()
    }

    pub(crate) fn answer(&mut self) -> u8 {
        self.answer.take().unwrap_or(0xFF)
    }

    fn get(&self, register: u8) -> u8 {
        let charges = self.inputs[CHARGER_VOLTAGE] > 0 && self.regs[usize::from(PULSES)] > 0;
        let input = match usize::from(self.regs[usize::from(ADC)] >> 4 & 7) {
            CHARGER_CURRENT if charges => ACP_7[1],
            input if charges && input == self.voltage => (self.inputs[input] + RISE).min(0x3FF),
            input => self.inputs[input],
        };
        let time = self.seconds(self.now);
        match register {
            ADC_LOW => input as u8,
            // the other bits are always these [M, MAME]
            ADC_HIGH => 0xB0 | (input >> 8) as u8,
            SECONDS => 0x80 | (time % 60) as u8,
            MINUTES => (time / 60 % 60) as u8,
            HOURS => (time / 3600 % 24) as u8,
            DAYS => (time / DAY) as u8, // it goes round after 256
            STATUS => self.status,
            _ => self.regs[usize::from(register)],
        }
    }

    fn set(&mut self, register: u8, value: u8) {
        self.regs[usize::from(register)] = value;
        match register {
            // Seconds; 0 is now.
            WATCHDOG => self.deadline = self.now + u64::from(value) * CLOCK,
            DAYS => self.set_time(self.seconds(self.now) % DAY + u64::from(value) * DAY),
            ALARM_HOURS if value & 0x80 != 0 => {
                let minutes = u64::from(value & 0x1F) * 60 + u64::from(self.regs[usize::from(ALARM_MINUTES)] & 0x3F);
                self.regs[usize::from(ALARM_HOURS)] = value & 0x7F;
                self.set_time(self.seconds(self.now) / DAY * DAY + minutes * 60);
            }
            ALARM_HOURS => self.alarm = value < 24,
            STATUS => self.status &= !value | 1,
            _ => {}
        }
    }

    pub(crate) fn set_time(&mut self, seconds: u64) {
        // before its start the phone was off, so that no time of day needs a negative number
        self.clock = (seconds + 256 * DAY - self.now / CLOCK % (256 * DAY)) % (256 * DAY);
        self.seen = self.time();
    }

    /// What the chip keeps while the phone is off: the time in seconds in the lower 32 bits, then
    /// [`KEPT`].
    pub(crate) fn saved(&self) -> u64 {
        let kept = KEPT.iter().rev().fold(0, |all, &r| all << 8 | u64::from(self.regs[usize::from(r)]));
        self.time() | kept << 32
    }

    /// The same back. What was saved before there were registers in it has a clock that is not set.
    pub(crate) fn restore(&mut self, saved: u64) {
        self.set_time(saved & 0xFFFF_FFFF);
        for (register, value) in KEPT.into_iter().zip(((saved >> 32) as u32).to_le_bytes()) {
            self.regs[usize::from(register)] = value;
        }
        self.alarm = saved >> 32 != 0 && self.regs[usize::from(ALARM_HOURS)] < 24;
    }

    /// As the firmware leaves it when the user has set this time: on day 0, without an alarm. It
    /// fits to what [`crate::settings::set_date`] writes.
    pub(crate) fn set_first(&mut self, time_of_day: u64) {
        self.restore(time_of_day | u64::from(u32::from_le_bytes([0, 30, 0xFF, 0x50])) << 32);
    }

    pub(crate) fn poll(&mut self, now: u64) {
        self.now = now;
        let time = self.time();
        let before = std::mem::replace(&mut self.seen, time);
        if time != before {
            self.status |= EVERY_SECOND;
            if time / 60 != before / 60 {
                self.status |= EVERY_MINUTE;
                let alarm = [ALARM_HOURS, ALARM_MINUTES].map(|r| u64::from(self.regs[usize::from(r)]));
                // the next time that it is so late, after the last look
                let minutes = before / 60 + 1;
                let next = minutes + (alarm[0] * 60 + alarm[1] + 24 * 60 - minutes % (24 * 60)) % (24 * 60);
                if self.alarm && next <= time / 60 {
                    self.alarm = false;
                    self.status |= ALARM;
                }
            }
        }
        self.off |= now >= self.deadline;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_alarm_and_watchdog() {
        let mut c = Ccont::new(&Board::nhm5());
        let mut now = 5 * DAY * CLOCK;
        c.poll(now);
        let write = |c: &mut Ccont, now, register: u8, value| {
            c.write(register << 3, now);
            c.write(value, now);
        };
        let read = |c: &mut Ccont, now, register: u8| {
            c.write(register << 3 | 4, now);
            assert!(c.ready());
            c.answer()
        };
        // the time is 23:59 on day 4, the alarm at 0:01
        for (register, value) in [(ALARM_MINUTES, 59), (ALARM_HOURS, 0x80 | 23), (DAYS, 4), (ALARM_MINUTES, 1), (ALARM_HOURS, 0)] {
            write(&mut c, now, register, value);
        }
        write(&mut c, now, STATUS, 0xFF);
        write(&mut c, now, MASK, !ALARM);
        now += 59 * CLOCK;
        c.poll(now);
        assert_eq!([SECONDS, MINUTES, HOURS, DAYS, STATUS].map(|r| read(&mut c, now, r)), [0x80 | 59, 59, 23, 4, 0x11]);
        now += CLOCK;
        c.poll(now);
        assert_eq!([SECONDS, MINUTES, HOURS, DAYS, STATUS].map(|r| read(&mut c, now, r)), [0x80, 0, 0, 5, 0x31]);
        assert!(!c.irq());
        now += 60 * CLOCK;
        c.poll(now);
        assert!(c.irq());
        write(&mut c, now, STATUS, ALARM);
        assert!(!c.irq());

        // an alarm while the phone was off for two days, at the next look
        write(&mut c, now, ALARM_HOURS, 12);
        c.advance(2 * DAY);
        c.poll(now + 1);
        assert_eq!([DAYS, HOURS, MINUTES].map(|r| read(&mut c, now, r)), [7, 0, 1]);
        assert!(c.irq());
        write(&mut c, now, STATUS, ALARM);

        // the same over a restart, and then without an alarm, which is hour 30
        write(&mut c, now, NOTE, 0xFF);
        for (hour, rings) in [(12, true), (30, false)] {
            write(&mut c, now, ALARM_HOURS, hour);
            let mut next = Ccont::new(&Board::nhm5());
            next.restore(c.saved());
            next.advance(DAY);
            next.poll(1);
            assert_eq!([DAYS, HOURS, MINUTES, ALARM_HOURS, NOTE, MASK].map(|r| read(&mut next, 1, r)), [8, 0, 1, hour, 0xFF, !ALARM]);
            assert_eq!(next.irq(), rings);
        }

        write(&mut c, now, WATCHDOG, 0x20);
        c.poll(now + 32 * CLOCK - 1);
        assert!(!c.off);
        c.poll(now + 32 * CLOCK);
        assert!(c.off);
    }
}
