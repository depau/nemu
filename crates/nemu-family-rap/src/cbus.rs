//! CBUS, the serial bus to the power chips, and those chips' registers.
//!
//! Host registers at PA 0x20030700, from 0xF03D2B72 (write) and 0xF03D2BC6
//! (read) \[M\]:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x04` | 1 during a transaction, then 0 |
//! | `+0x08` | busy, polled until 0 |
//! | `+0x18` | start a read: device << 6 \| 0x20 \| register |
//! | `+0x1C` | start a write: device << 6 \| register |
//! | `+0x20` | data |
//! | `+0x2C` | always 15 |
//!
//! Device 1 is AVILMA, device 2 is BETTY. Their registers match Linux's drivers
//! for the older pair, Retu and Tahvo, as far as this boot uses them. Registers
//! that are not listed store what is written \[I\].
//!
//! | Register | Meaning |
//! |---|---|
//! | 0 of both | chip ID; bits 8 to 12 pick the type (table at 0xF0EC2A54) |
//! | 1 of both | interrupt status, write 1 to clear; the sources are AVILMA's bit 0, the power key went down or up, bit 3, a new minute, and bit 5, the alarm |
//! | AVILMA 2 | interrupt mask, 1 = off (0xF02A7A6A) |
//! | AVILMA 3 | clock: seconds in bits 0 to 5, days in bits 8 to 15 (0xF016E950); a write sets the days |
//! | AVILMA 4 | clock: minutes in bits 0 to 5, hours in bits 8 to 12 |
//! | AVILMA 5 | with bit 15: sets the clock, minutes and hours as in 4 (0xF016E9C6); without: the alarm, minute 61 = none (0xF016EA2C) |
//! | AVILMA 6 | calibration of the clock, as in Retu \[H\]; stored only (0xF016EA76) |
//! | AVILMA 8 | ADC: channel in bits 10 to 13, result in bits 0 to 9 (0xF03D2118) |
//! | BETTY 1, 2, 3 | bit 0 of each: the USB cable came or went, it is in (0xF01A66D4), and the interrupt's mask |
//! | AVILMA 0x0E, 0x18, 0x19, BETTY 7 | switches of the pin loops, see [`crate::gpio`] |
//! | AVILMA 0x16 | status: bit 5 = power key up (0xF017767C), bit 8 = battery present, bit 12 = charger present, bit 13 = SIM card detected |
//! | AVILMA 0x17 | watchdog in bits 0 to 5: 0x20 = kick (0xF03D298C), 0 = switch off (0xF029A27E) |

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{board::PowerChips, intc::IntcState, nor::Undo, note, Board, Hz, MmioLog, TimersState};

pub(crate) const BASE: u32 = 0x2003_0700;

pub(crate) const AVILMA: u32 = 1;
pub(crate) const BETTY: u32 = 2;

/// AVILMA status: battery present, no charger. With bit 8 clear the firmware
/// takes the battery as missing (0xF01655B6, 0xF0167F9A) and powers off \[M\].
///
/// Bit 13 is the SIM card's switch (0xF0421100) \[M\]. nemu has no card, but sets
/// the bit \[I\]: with it clear the reader's driver goes to sleep without a word
/// to the SIM server, and the boot waits forever. With it set the driver finds out
/// by itself that no card answers, and the phone asks to start without one.
const AVILMA_STATUS: u16 = 0x2100;
/// AVILMA status: the power key is up (0xF017767C) \[M\], as in Retu \[H\].
const POWER_KEY_UP: u16 = 1 << 5;
/// How long the power key that switched the phone on stays down, in seconds. The firmware looks
/// once, at 0.7 s (0xF0177788), and switches off if the key is up (0xF044BAA0) \[M\].
const POWER_ON_HOLD: u64 = 1;

/// ADC results. An input of `raw` is `1.3196 * raw` mV by the firmware's default calibration at
/// 0xF0E17084 \[M\]; 1023 is full scale. The profile has those of the battery:
///
/// * Voltage: `2581 + 1.9767 * input` mV. The boot needs
///   3300 mV, or 3400 mV with a charger (0xF015F7C4).
/// * Battery type: a resistor against 120 kOhm at 2500 mV, which the formula at 0xF0167FD0 turns
///   into the capacity. From 1413 up (0x585) there is no battery.
/// * Temperature: an NTC with B = 4000; the boot compares with 333 K (0xF015F850).
///
/// Other channels read 0: no charger voltage or current \[I\].
fn adc([kind, temperature, voltage]: [u16; 3], channel: u16) -> u16 {
    match channel {
        8 => voltage,
        1 => kind,
        2 => temperature,
        _ => 0,
    }
}

/// The USB cable came or went \[H\], as in Linux's driver for Tahvo.
const CABLE: u16 = 1 << 0;
/// The power key went down or up (0xF0177728) \[M\]. The firmware needs only the press;
/// that the chip reports both is \[I\], from Linux's driver for Retu.
const POWER_KEY: u16 = 1 << 0;
/// A new minute (0xF016EB2C) \[M\], as in Retu \[H\]. The clock on the display moves
/// with it.
const MINUTE: u16 = 1 << 3;
/// The clock has reached the time in register 5, as in Retu \[H\].
const ALARM: u16 = 1 << 5;

/// How long the flash may disagree with the clock after a write to registers 3, 5 and 6, in
/// seconds.
///
/// The firmware keeps the date twice, and the alarm, in flash. A program follows the
/// register by up to 340 ms. The second copy of the date comes 1.25 s after midnight, or
/// 2.25 s after a new time, then together with another write to register 5 \[H\]. A start
/// that finds the copies different, or another alarm than in register 5, takes the clock as
/// unset and asks for date and time (0xF016CE36, 0xF016CEDC) \[M\].
const SETTLE: u64 = 3;

/// Clock and flash as they were before the firmware began to change both.
struct Unsettled {
    until: u64,
    since: u64,
    /// The clock at `since`, and registers 5 and 6.
    seconds: u64,
    regs: [u16; 2],
    undo: Undo,
}

#[derive(Default)]
pub struct CbusState {
    hz: Hz,
    /// IDs, interrupt lines and the battery. Each interrupt comes in at a pin that has its line for
    /// itself; nemu skips the pin's own registers.
    chips: PowerChips,
    /// Last value written, by (device, register).
    regs: BTreeMap<(u32, u32), u16>,
    data: u32,
    /// Current time, in retired instructions.
    now: u64,
    /// The clock showed `clock_base` seconds at time `clock_set`.
    clock_base: u64,
    clock_set: u64,
    /// AVILMA's interrupt status.
    interrupts: u16,
    /// The same of BETTY.
    betty_interrupts: u16,
    /// A USB cable is in, with a computer that gives power.
    pub(crate) usb_power: bool,
    /// The power key, down at the start: it switched the phone on.
    power_key_up: bool,
    /// [`CbusState::set_power_key`] was used, so the key no longer goes up by itself.
    power_key_used: bool,
    /// The firmware has switched the phone off.
    pub(crate) powered_off: bool,
    unsettled: Option<Unsettled>,
    /// Seconds the clock is behind, which [`crate::RapMachine::advance_clock`] has not yet
    /// made up for. A saved phone has them.
    owed: u64,
    /// Transactions by (device, register, is-write): count and last value.
    pub log: BTreeMap<(u32, u32, bool), (u64, u16)>,
}

impl CbusState {
    /// See [`crate::RapMachine::set_battery`].
    pub(crate) fn set_battery(&mut self, percent: u8) {
        let levels = &self.chips.battery_levels;
        let level = (usize::from(percent.min(100)) * levels.len()).div_ceil(100).max(1) - 1;
        self.chips.battery[2] = levels[level];
    }

    pub(crate) fn new(board: &Board) -> Self {
        CbusState { hz: board.hz, chips: board.power.clone(), ..Default::default() }
    }

    /// What a read of this register returns.
    pub(crate) fn chip_read(&self, device: u32, register: u32) -> u16 {
        let stored = self.regs.get(&(device, register)).copied().unwrap_or(0);
        let seconds = self.seconds();
        match (device, register) {
            (AVILMA, 0) => self.chips.ids[0],
            (BETTY, 0) => self.chips.ids[1],
            (AVILMA, 1) => self.interrupts,
            (BETTY, 1) => self.betty_interrupts,
            (BETTY, 2) => stored & !CABLE | if self.usb_power { CABLE } else { 0 },
            (AVILMA, 3) => clock_registers(seconds)[0],
            (AVILMA, 4) => clock_registers(seconds)[1],
            (AVILMA, 8) => stored & !0x3FF | adc(self.chips.battery, stored >> 10 & 0xF),
            (AVILMA, 0x16) if self.power_key_up => AVILMA_STATUS | POWER_KEY_UP,
            (AVILMA, 0x16) => AVILMA_STATUS,
            _ => stored,
        }
    }

    /// AVILMA's clock block, registers 3 to 6. In a phone it runs on the battery while
    /// the phone is off \[I\]. The firmware relies on that: if the alarm or register 6 is
    /// not as it left them in flash, it asks for the date and time again (0xF016CE36) \[M\].
    ///
    /// This is the state that goes with [`CbusState::settle_flash`], see [`SETTLE`].
    pub(crate) fn rtc(&self) -> [u16; 4] {
        let (seconds, [alarm, calibration]) = match &self.unsettled {
            Some(u) => (u.seconds + (self.now - u.since) / self.hz.0, u.regs),
            None => (self.seconds() + self.owed, [5, 6].map(|register| self.chip_read(AVILMA, register))),
        };
        let [day_second, hour_minute] = clock_registers(seconds);
        [day_second, hour_minute, alarm, calibration]
    }

    /// Bring a copy of the flash to the state that goes with [`CbusState::rtc`]. The copy is
    /// made only if there is something to undo.
    pub(crate) fn settle_flash(&self, flash: &mut Rc<[u8]>) {
        for (at, old) in self.unsettled.iter().flat_map(|u| u.undo.iter().rev()) {
            Rc::make_mut(flash)[*at..at + old.len()].copy_from_slice(old);
        }
    }

    pub(crate) fn settling(&self) -> bool {
        self.unsettled.is_some()
    }

    /// Where a flash write puts what it replaces, if that may be needed.
    pub(crate) fn undo(&mut self) -> Option<&mut Undo> {
        self.unsettled.as_mut().map(|u| &mut u.undo)
    }

    /// The firmware is about to change the clock or the alarm.
    fn unsettle(&mut self) {
        let (since, seconds) = (self.now, self.seconds() + self.owed);
        let regs = [5, 6].map(|register| self.chip_read(AVILMA, register));
        let new = || Unsettled { until: 0, since, seconds, regs, undo: Undo::new() };
        self.unsettled.get_or_insert_with(new).until = since + self.hz.seconds(SETTLE);
    }

    pub(crate) fn owe(&mut self, seconds: u64) {
        self.owed += seconds;
        if let Some(u) = &mut self.unsettled {
            u.seconds += seconds;
        }
    }

    /// The firmware has agreed to move the clock, and does it just before or after this.
    pub(crate) fn paid(&mut self, seconds: u64) {
        self.unsettle();
        self.owed -= seconds;
    }

    /// Go on from an earlier [`crate::RapMachine::saved`]. The time in between is not added \[I\].
    pub fn set_rtc(&mut self, [day_second, hour_minute, alarm, calibration]: [u16; 4]) {
        let [day, second, hour, minute] =
            [day_second >> 8, day_second & 0x3F, hour_minute >> 8 & 0x1F, hour_minute & 0x3F].map(u64::from);
        self.clock_base = day * 86400 + hour * 3600 + minute * 60 + second;
        self.clock_set = self.now;
        self.regs.insert((AVILMA, 5), alarm);
        self.regs.insert((AVILMA, 6), calibration);
    }

    /// The clock. It starts at 0 with the machine, or where [`CbusState::set_rtc`] says.
    // ponytail: the firmware refuses day 255 and up, after 255 days of its time.
    fn seconds(&self) -> u64 {
        self.clock_base + (self.now - self.clock_set) / self.hz.0
    }

    /// The firmware writes this with 0 in its seconds (0xF016E88A) \[M\]. That the
    /// chip restarts them, and keeps the day, is \[I\].
    ///
    /// The time comes in three writes: bit 15, the minutes, the hours. Until the second one the
    /// minute is still that of the alarm, and 61 if there is none. With hour 23, that would be
    /// the next day.
    fn set_clock(&mut self, value: u16) {
        let (hours, minutes) = (u64::from(value >> 8 & 0x1F), u64::from(value & 0x3F));
        if minutes > 59 {
            return;
        }
        self.clock_base = self.seconds() / 86400 * 86400 + hours * 3600 + minutes * 60;
        self.clock_set = self.now;
    }

    /// The firmware moves the days into the date in its flash and writes 0 here, at the
    /// start and at midnight (0xF016EA9C); it checks that they are gone (0xF016D91E) \[M\].
    fn set_day(&mut self, value: u16) {
        let seconds = self.seconds();
        self.clock_set += self.hz.seconds(seconds - self.clock_base);
        self.clock_base = u64::from(value >> 8) * 86400 + seconds % 86400;
    }

    /// Press or release the power key.
    pub(crate) fn set_power_key(&mut self, down: bool, intc: &mut IntcState) {
        self.power_key_used = true;
        if self.power_key_up == down {
            self.power_key_up = !down;
            self.interrupts |= POWER_KEY;
            self.update_irq(intc);
        }
    }

    /// Put the USB cable in or take it out.
    pub(crate) fn set_usb_power(&mut self, on: bool, intc: &mut IntcState) {
        if self.usb_power != on {
            self.usb_power = on;
            self.betty_interrupts |= CABLE;
            self.update_irq(intc);
        }
    }

    fn update_irq(&self, intc: &mut IntcState) {
        intc.set_line(self.chips.irqs[0], self.interrupts & !self.chip_read(AVILMA, 2) != 0);
        intc.set_line(self.chips.irqs[1], self.betty_interrupts & !self.chip_read(BETTY, 3) != 0);
    }

    /// Bring the clock up to `now`, and let go of the key that switched the phone on.
    pub(crate) fn poll(&mut self, now: u64, intc: &mut IntcState) {
        let minute = self.seconds() / 60;
        self.now = now;
        self.unsettled.take_if(|u| u.until <= now);
        if self.seconds() / 60 != minute {
            self.interrupts |= MINUTE;
            // hours, minutes and bit 15, which would make it a time to set
            let alarm = self.regs.get(&(AVILMA, 5)).is_some_and(|v| v & 0x9F3F == self.chip_read(AVILMA, 4));
            self.interrupts |= if alarm { ALARM } else { 0 };
        }
        if !self.power_key_used && now >= self.hz.seconds(POWER_ON_HOLD) {
            self.set_power_key(false, intc);
        }
        self.update_irq(intc);
    }

    /// Run the transaction that a write to `+0x18` or `+0x1C` starts.
    fn transfer(&mut self, command: u32, write: bool) {
        let (device, register) = (command >> 6 & 7, command & 0x1F);
        if write && (device, register) == (AVILMA, 1) {
            self.interrupts &= !(self.data as u16);
        } else if write && (device, register) == (BETTY, 1) {
            self.betty_interrupts &= !(self.data as u16);
        } else if write {
            if device == AVILMA && [3, 5, 6].contains(&register) {
                self.unsettle();
            }
            self.regs.insert((device, register), self.data as u16);
            if (device, register) == (AVILMA, 3) {
                self.set_day(self.data as u16);
            }
            if (device, register) == (AVILMA, 5) && self.data & 0x8000 != 0 {
                self.set_clock(self.data as u16);
            }
            if (device, register) == (AVILMA, 0x17) && self.data & 0x3F == 0 {
                self.powered_off = true;
                // it waits for its writes first (0xF016CFFE) [M]
                self.unsettled = None;
            }
        } else {
            self.data = self.chip_read(device, register).into();
        }
        let e = self.log.entry((device, register, write)).or_default();
        *e = (e.0 + 1, self.data as u16);
    }
}

/// Registers 3 and 4.
fn clock_registers(seconds: u64) -> [u16; 2] {
    [((seconds / 86400) << 8) | (seconds % 60), ((seconds / 3600 % 24) << 8) | (seconds / 60 % 60)].map(|r| r as u16)
}

/// Host side of the bus.
pub(crate) struct Cbus {
    pub state: Arc<Mutex<CbusState>>,
    pub timers: Arc<Mutex<TimersState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

impl Component for Cbus {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        match offset {
            0x20 => self.state.lock().unwrap().data,
            // transactions finish at once, so it is never busy
            0x04 | 0x08 => 0,
            _ => {
                note(&self.log, BASE + offset, false, 0, "cbus");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let mut s = self.state.lock().unwrap();
        let now = self.timers.lock().unwrap().now;
        s.poll(now, &mut self.intc.lock().unwrap());
        match offset {
            0x18 => s.transfer(value, false),
            0x1C => {
                s.transfer(value, true);
                s.poll(now, &mut self.intc.lock().unwrap());
            }
            0x20 => s.data = value,
            0x04 | 0x2C => {}
            _ => note(&self.log, BASE + offset, true, value, "cbus"),
        }
    }

    fn name(&self) -> &str {
        "cbus"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: u64 = 235_000_000;
    const IRQ: u32 = 216;

    fn state() -> Arc<Mutex<CbusState>> {
        Arc::new(Mutex::new(CbusState::new(&Board::rm561())))
    }

    fn read(c: &mut Cbus, device: u32, register: u32) -> u32 {
        c.write(0x18, device << 6 | 0x20 | register, Width::Word);
        c.read(0x20, Width::Word)
    }

    fn write(c: &mut Cbus, device: u32, register: u32, value: u32) {
        c.write(0x20, value, Width::Word);
        c.write(0x1C, device << 6 | register, Width::Word);
    }

    /// As 0xF03D2118 does it: change the channel bits only, read the result.
    fn convert(c: &mut Cbus, channel: u32) -> f64 {
        let old = read(c, AVILMA, 8);
        write(c, AVILMA, 8, old & !0x3C00 | channel << 10);
        let v = read(c, AVILMA, 8);
        assert_eq!(v >> 10 & 0xF, channel);
        1.3196 * f64::from(v & 0x3FF)
    }

    #[test]
    fn battery_passes_the_startup_checks() {
        let mut c = Cbus { state: state(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        assert_eq!(read(&mut c, AVILMA, 0x16) & 0x1100, 0x100, "battery, no charger");
        let mv = 2581.0 + 1.9767 * convert(&mut c, 8);
        assert!((3890.0..3910.0).contains(&mv), "{mv}");

        let v = convert(&mut c, 1);
        let r = 1200.0 / (2500.0 / v - 1.0); // in 100 Ohm
        let mah = (4338.0 * r - 1_800_000.0) / (r + 1000.0);
        assert!((1015.0..1025.0).contains(&mah), "{mah}");

        let v = convert(&mut c, 2);
        let kelvin = 1.0 / ((2.127 * v / (1.3196 * 1023.0 - v)).ln() / 4000.0 + 1.0 / 298.0);
        assert!((297.0..299.0).contains(&kelvin), "{kelvin}");
    }

    #[test]
    fn a_low_battery_never_gets_to_the_warning() {
        let mut c = Cbus { state: state(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        let full = convert(&mut c, 8);
        let mut last = 0.0;
        for (percent, adc) in [(0, 440.0), (25, 440.0), (26, 451.0), (75, 471.0), (76, 506.0), (255, 506.0)] {
            c.state.lock().unwrap().set_battery(percent);
            last = convert(&mut c, 8);
            assert!((last / 1.3196 - adc).abs() < 0.1, "{percent} %: {last}");
        }
        assert_eq!(last, full, "as in a new machine");
    }

    #[test]
    fn the_clock_can_be_set_and_reports_each_minute() {
        let mut c = Cbus {
            state: state(),
            timers: Default::default(),
            intc: Default::default(),
            log: Default::default(),
        };
        let (timers, intc) = (c.timers.clone(), c.intc.clone());
        crate::intc::RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, IRQ, Width::Word);
        let pending = || intc.lock().unwrap().pending() == Some(IRQ);
        let at = |c: &mut Cbus, seconds: u64| {
            timers.lock().unwrap().now = seconds * HZ;
            (read(c, AVILMA, 3), read(c, AVILMA, 4))
        };
        write(&mut c, AVILMA, 2, 0xFFFF);
        assert_eq!(at(&mut c, 86400 + 3600 + 61), (0x101, 0x101));
        assert!(!pending(), "masked");
        write(&mut c, AVILMA, 1, 0xFFFF);

        // as 0xF016E9C6: the switch, the minutes, then the hours
        write(&mut c, AVILMA, 2, 0xF754);
        for value in [0x803D, 0x801E, 0x891E] {
            write(&mut c, AVILMA, 5, value);
        }
        write(&mut c, AVILMA, 5, 0x093D); // the alarm does not move it
        assert_eq!(at(&mut c, 86400 + 3600 + 61 + 59), (0x13B, 0x91E));
        assert!(!pending());
        assert_eq!(at(&mut c, 86400 + 3600 + 61 + 60), (0x100, 0x91F));
        assert!(pending());
        write(&mut c, AVILMA, 1, 8);
        assert!(!pending());

        // the hour of the last alarm is still there when the clock is set to 00:30
        for value in [0x897D, 0x977D, 0x975E, 0x805E] {
            write(&mut c, AVILMA, 5, value);
        }
        assert_eq!(at(&mut c, 86400 + 3600 + 61 + 60), (0x100, 0x1E), "the same day");
        for value in [0x805F, 0x895F] {
            write(&mut c, AVILMA, 5, value);
        }

        // 09:33, with bit 6 as the firmware writes it
        write(&mut c, AVILMA, 5, 0x0961);
        at(&mut c, 86400 + 3600 + 61 + 120);
        assert_eq!(read(&mut c, AVILMA, 1), 0x08);
        at(&mut c, 86400 + 3600 + 61 + 180);
        assert_eq!(read(&mut c, AVILMA, 1), 0x28);
        write(&mut c, AVILMA, 5, 0x093D);
        write(&mut c, AVILMA, 1, 0x28);

        // the days go back to 0, the time goes on
        write(&mut c, AVILMA, 3, 0);
        assert_eq!(at(&mut c, 86400 + 3600 + 61 + 241), (1, 0x922));

        // another machine goes on from there
        write(&mut c, AVILMA, 6, 0x12);
        at(&mut c, 86400 + 3600 + 61 + 245);
        let mut next = CbusState::new(&Board::rm561());
        next.set_rtc(c.state.lock().unwrap().rtc());
        assert_eq!(next.rtc(), [5, 0x922, 0x093D, 0x12]);
    }

    #[test]
    fn the_power_key_interrupts_at_both_edges_and_starts_down() {
        let mut c = Cbus { state: state(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        let (state, timers, intc) = (c.state.clone(), c.timers.clone(), c.intc.clone());
        crate::intc::RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, IRQ, Width::Word);
        let pending = || intc.lock().unwrap().pending() == Some(IRQ);
        let press = |down| state.lock().unwrap().set_power_key(down, &mut intc.lock().unwrap());
        let up = |c: &mut Cbus| read(c, AVILMA, 0x16) & 0x20 != 0;

        timers.lock().unwrap().now = HZ - 1;
        assert!(!up(&mut c));
        assert!(!pending());
        timers.lock().unwrap().now = HZ;
        assert!(up(&mut c));
        assert!(pending());
        write(&mut c, AVILMA, 1, 1);
        assert!(!pending());

        write(&mut c, AVILMA, 2, 1);
        press(true);
        assert!(!up(&mut c), "stays down, though the hold is over");
        assert!(!pending(), "masked");
        write(&mut c, AVILMA, 2, 0);
        assert!(pending());
        write(&mut c, AVILMA, 1, 1);
        press(true);
        assert!(!pending(), "no change");
        press(false);
        assert!(up(&mut c));
        assert!(pending());
    }

    #[test]
    fn registers_are_per_device_and_interrupt_status_does_not_store() {
        let mut c = Cbus { state: state(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        write(&mut c, AVILMA, 5, 0x7D);
        assert_eq!(read(&mut c, AVILMA, 5), 0x7D);
        assert_eq!(read(&mut c, BETTY, 5), 0);
        write(&mut c, BETTY, 1, 2);
        assert_eq!(read(&mut c, BETTY, 1), 0);
    }
}
