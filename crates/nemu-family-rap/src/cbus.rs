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
//! that are not listed store what is written \[I\]. Device 3 can be a radio, see [`crate::tea5761`].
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
//! | BETTY 5 | display-light PWM, bits 0 to 6: 0 to 127 (0xF017106A) \[H\] |
//! | BETTY 9 | display-light enable, bit 0 (0xF01710C4); keypad-light enable, bit 7 (0xF0171024) \[H\] |
//! | AVILMA 0x0E, 0x18, 0x19, BETTY 7 | switches of the pin loops, see [`crate::gpio`] |
//! | AVILMA 0x16 | status: bit 5 = power key up (0xF017767C), bit 6 = key of the headset down, bit 7 = headset in (0xF02A5412), bit 8 = battery present, bit 12 = charger present, bit 13 = SIM card detected |
//! | AVILMA 0x17 | watchdog in bits 0 to 5: 0x20 = kick (0xF03D298C), 0 = switch off (0xF029A27E) |

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{board::PowerChips, intc::IntcState, nor::Undo, note, tea5761::{self, Tea5761}, Board, Hz, MmioLog, TimersState};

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
/// Channel 3 is the voltage of the charger, `12.98 * input - 90` mV \[M\]. Channel 5 is that of the headset's
/// microphone, see [`microphone_adc`]. The others read 0 \[I\].
fn adc([kind, temperature]: [u16; 2], voltage: u16, charger: u16, microphone: u16, channel: u16) -> u16 {
    match channel {
        3 => charger,
        5 => microphone,
        8 => voltage,
        1 => kind,
        2 => temperature,
        _ => 0,
    }
}

/// The key of a headset connects its microphone to ground. Up to 250 mV the phone takes it as down, and it measures
/// until that is over, to tell a short press from a long one (0xF01182BC, 0xF0118B7C) \[M\]. 790 mV with the key up and
/// full scale without a headset are \[I\].
fn microphone_adc(headset: u16) -> u16 {
    match (headset & HEADSET != 0, headset & HEADSET_KEY != 0) {
        (true, true) => 0,
        (true, false) => 600,
        _ => 1023,
    }
}

/// The result for a voltage of the battery in mV, see [`adc`]. It can be from 2.58 to 5.25 V.
fn voltage_adc(millivolts: u16) -> u16 {
    ((f64::from(millivolts) - 2581.0) / 1.9767 / 1.3196).round().clamp(0.0, 1023.0) as u16
}

/// The result for a temperature of the battery.
fn temperature_adc(celsius: i8) -> u16 {
    let resistance = (4000.0 / (273.0 + f64::from(celsius)) - 4000.0 / 298.0).exp();
    (1023.0 * resistance / (2.127 + resistance)).round() as u16
}

/// The USB cable came or went \[H\], as in Linux's driver for Tahvo.
const CABLE: u16 = 1 << 0;
/// A charger came or went (0xF01649F8) \[M\].
const CHARGER: u16 = 1 << 1;
/// The key of the headset and the headset itself, in the status and as interrupts when they change (0xF02A5494) \[M\].
const HEADSET_KEY: u16 = 1 << 6;
const HEADSET: u16 = 1 << 7;
/// AVILMA status: there is a charger (0xF016552A) \[M\].
const CHARGER_IN: u16 = 1 << 12;
/// BETTY has measured the current of the battery (0xF0165814) \[M\].
const CURRENT: u16 = 1 << 7;
/// BETTY register 8: it measures the current \[M\].
const MEASURES: u16 = 1 << 6;
/// The same: begin now \[M\].
const BEGIN: u16 = 1 << 7;
/// The voltage of a charger, 5.7 V, as an ADC result. The firmware takes 5.25 to 9.55 V without much ripple as a charger of
/// its maker (0xF016248C); below 4.6 V there is none, up to 5.25 V it is taken for USB, and all else is "not supported"
/// (0xF0162832) \[M\].
const CHARGER_VOLTAGE: u16 = 338;
/// What the charger gives, in mA: at first as much as the one that came with the phone can, and little when the battery is
/// full. Below 102 mA for 12 s, a tenth of its capacity, the firmware takes it as full (0xF0163980) \[M\].
const CHARGER_CURRENT: [i32; 2] = [350, 50];
/// A battery that is charged up, in mV. From 4.1 V on it takes little. Below 4.05 V the firmware charges it again
/// (0xF0163828) \[M\].
const CHARGED: u16 = 4150;
const NEARLY_CHARGED: u16 = 4100;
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

/// JSON has only texts as the keys of a map.
mod pairs {
    use super::BTreeMap;
    use serde::{Deserialize, Deserializer, Serializer};

    type Registers = BTreeMap<(u32, u32), u16>;

    pub fn serialize<S: Serializer>(map: &Registers, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(map)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Registers, D::Error> {
        Ok(Vec::deserialize(from)?.into_iter().collect())
    }
}

/// Clock and flash as they were before the firmware began to change both.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Unsettled {
    until: u64,
    since: u64,
    /// The clock at `since`, and registers 5 and 6.
    seconds: u64,
    regs: [u16; 2],
    undo: Undo,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CbusState {
    hz: Hz,
    /// IDs, interrupt lines and the battery. Each interrupt comes in at a pin that has its line for
    /// itself; nemu skips the pin's own registers.
    chips: PowerChips,
    /// Last value written, by (device, register).
    #[serde(with = "pairs")]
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
    /// The battery is full, or was while the charger has been in.
    full: bool,
    /// The voltage of the battery in mV, if it does not follow from how full it is.
    millivolts: Option<u16>,
    /// A charger is in.
    charger: bool,
    /// [`HEADSET`] and [`HEADSET_KEY`], as far as they are true.
    headset: u16,
    /// When BETTY will have measured the current.
    measured_at: Option<u64>,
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
    sim_timer: Option<u64>,
    /// Enable the reader's waiting-time timer only for Nemu's card.
    pub(crate) sim_reader: bool,
    #[serde(skip)]
    pub(crate) radio: Tea5761,
    /// Transactions by (device, register, is-write): count and last value.
    #[serde(skip)]
    pub log: BTreeMap<(u32, u32, bool), (u64, u16)>,
}

impl CbusState {
    /// The display's backlight, from 0 to 100. The panel's own on/off state is separate.
    /// The firmware scales its 0..10000 level to 0..127, then switches BETTY 9 bit 0
    /// according to whether the PWM is zero (0xF017106A..0xF01710C8) \[H\].
    pub fn brightness(&self) -> u8 {
        if self.chip_read(BETTY, 9) & 1 == 0 {
            return 0;
        }
        (((self.chip_read(BETTY, 5) & 0x7F) * 100 + 63) / 127) as u8
    }

    /// The keypad's light. Its driver uses BETTY 9 bit 7 independently of the display
    /// (0xF0171024 and the scripts at 0xF0E17720) \[H\].
    pub fn key_light(&self) -> bool {
        self.chip_read(BETTY, 9) & 0x80 != 0
    }

    /// See [`crate::RapMachine::set_battery`].
    pub(crate) fn set_battery(&mut self, percent: u8) {
        let levels = &self.chips.battery_levels;
        let level = (usize::from(percent.min(100)) * levels.len()).div_ceil(100).max(1) - 1;
        self.chips.battery[2] = levels[level];
        // A device that stays plugged in lets its battery sink a little now and then. The phone would charge again each time.
        self.full = percent >= 100 || self.full && self.charger && percent >= 95;
        self.millivolts = None;
    }

    /// See [`crate::RapMachine::set_battery_voltage`].
    pub(crate) fn set_battery_voltage(&mut self, millivolts: u16) {
        self.millivolts = Some(millivolts);
    }

    /// See [`crate::RapMachine::set_battery_temperature`].
    pub(crate) fn set_battery_temperature(&mut self, celsius: i8) {
        self.chips.battery[1] = temperature_adc(celsius);
    }

    fn voltage(&self) -> u16 {
        match self.millivolts {
            Some(millivolts) => voltage_adc(millivolts),
            None if self.charger && self.full => voltage_adc(CHARGED),
            None => self.chips.battery[2],
        }
    }

    pub(crate) fn new(board: &Board) -> Self {
        let mut regs = BTreeMap::new();
        if board.tea5761 || board.tea5760.is_some() {
            Tea5761::install(&mut regs, if board.tea5761 { 0x5761 } else { 0x5760 });
        }
        CbusState { hz: board.hz, chips: board.power.clone(), full: true, regs, ..Default::default() }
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
            (AVILMA, 8) => {
                let [kind, temperature, _] = self.chips.battery;
                let charger = if self.charger { CHARGER_VOLTAGE } else { 0 };
                stored & !0x3FF | adc([kind, temperature], self.voltage(), charger, microphone_adc(self.headset), stored >> 10 & 0xF)
            }
            (AVILMA, 0x16) => {
                AVILMA_STATUS | if self.power_key_up { POWER_KEY_UP } else { 0 } | if self.charger { CHARGER_IN } else { 0 } | self.headset
            }
            (BETTY, 0xD) => self.current(),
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
    pub(crate) fn settle_flash(&self, flash: &mut std::sync::Arc<[u8]>) {
        for (at, old) in self.unsettled.iter().flat_map(|u| u.undo.iter().rev()) {
            Arc::make_mut(flash)[*at..at + old.len()].copy_from_slice(old);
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

    pub(crate) fn has_usb_power(&self) -> bool {
        self.usb_power
    }

    /// Put the USB cable in or take it out.
    pub(crate) fn set_usb_power(&mut self, on: bool, intc: &mut IntcState) {
        if self.usb_power != on {
            self.usb_power = on;
            self.betty_interrupts |= CABLE;
            self.update_irq(intc);
        }
    }

    /// Plug a charger in or pull it out.
    pub(crate) fn set_charger(&mut self, on: bool, intc: &mut IntcState) {
        if self.charger != on {
            self.charger = on;
            self.interrupts |= CHARGER;
            self.measure();
            self.update_irq(intc);
        }
    }

    pub(crate) fn has_headset(&self) -> bool {
        self.headset & HEADSET != 0
    }

    /// Plug a headset in or pull it out, and press its key.
    pub(crate) fn set_headset(&mut self, on: bool, key: bool, intc: &mut IntcState) {
        let headset = if on { HEADSET | if key { HEADSET_KEY } else { 0 } } else { 0 };
        self.interrupts |= self.headset ^ headset;
        self.headset = headset;
        self.update_irq(intc);
    }

    pub(crate) fn has_headset_key(&self) -> bool {
        self.headset & HEADSET_KEY != 0
    }

    /// What the TEA5760 sends on I2C, see [`tea5761`].
    pub(crate) fn read_tea5760(&mut self) -> [u8; 16] {
        let mut bytes = [0; 16];
        for (to, register) in bytes.chunks_exact_mut(2).zip([2, 3, 4, 5, 6, 7, 0, 1]) {
            to.copy_from_slice(&self.radio.read(&mut self.regs, register).to_be_bytes());
        }
        bytes
    }

    /// The TEA5760 has got all its bytes on I2C.
    pub(crate) fn write_tea5760(&mut self, [mask, rest @ ..]: [u8; 7]) {
        // the control register first: it says on which side of the station the divider is
        for (register, value) in [(2, [0, mask]), (4, [rest[2], rest[3]]), (3, [rest[0], rest[1]]), (7, [rest[4], rest[5]])] {
            self.radio.write(&mut self.regs, register, u16::from_be_bytes(value), self.now, self.hz);
        }
    }

    /// See [`crate::RapMachine::radio`].
    pub(crate) fn plays(&self) -> Option<(u32, bool)> {
        self.radio.plays(&self.regs)
    }

    fn betty(&self, register: u32) -> u16 {
        self.regs.get(&(BETTY, register)).copied().unwrap_or(0)
    }

    /// Quarters of a second in which BETTY measures the current.
    fn quarters(&self) -> u16 {
        (self.betty(0xC) & 0xFF).max(1)
    }

    /// Into the battery: steps of 0.803 mA for each quarter (0xF01659D0) \[M\]. The charger gives as much as the pulses in register 4
    /// let through.
    fn current(&self) -> u16 {
        let most = CHARGER_CURRENT[usize::from(self.voltage() >= voltage_adc(NEARLY_CHARGED))];
        let flows = if self.charger { most * i32::from(self.betty(4) & 0xFF) / 0xFF } else { 0 };
        (flows * i32::from(self.quarters()) * 1000 / 803) as i16 as u16
    }

    fn update_irq(&self, intc: &mut IntcState) {
        intc.set_line(self.chips.irqs[0], self.interrupts & !self.chip_read(AVILMA, 2) != 0);
        intc.set_line(self.chips.irqs[1], self.betty_interrupts & !self.chip_read(BETTY, 3) != 0);
    }

    /// Bring the clock up to `now`, and let go of the key that switched the phone on.
    pub(crate) fn poll(&mut self, now: u64, intc: &mut IntcState) {
        let minute = self.seconds() / 60;
        self.now = now;
        if self.sim_timer.is_some_and(|at| now >= at) {
            self.sim_timer = None;
            self.interrupts |= 0x400;
        }
        self.unsettled.take_if(|u| u.until <= now);
        self.radio.poll(&mut self.regs, now);
        if self.seconds() / 60 != minute {
            self.interrupts |= MINUTE;
            // hours, minutes and bit 15, which would make it a time to set
            let alarm = self.regs.get(&(AVILMA, 5)).is_some_and(|v| v & 0x9F3F == self.chip_read(AVILMA, 4));
            self.interrupts |= if alarm { ALARM } else { 0 };
        }
        if self.measured_at.take_if(|at| *at <= now).is_some() {
            self.betty_interrupts |= CURRENT;
            self.measure();
        }
        if !self.power_key_used && now >= self.hz.seconds(POWER_ON_HOLD) {
            self.set_power_key(false, intc);
        }
        self.update_irq(intc);
    }

    /// Begin to measure the current, if that is on. Only with a charger: without one the real chip does so, too, but the firmware
    /// does not wait for it.
    fn measure(&mut self) {
        self.measured_at = (self.charger && self.betty(8) & MEASURES != 0).then(|| self.now + self.hz.millis(250) * u64::from(self.quarters()));
    }

    /// Run the transaction that a write to `+0x18` or `+0x1C` starts.
    fn transfer(&mut self, command: u32, write: bool) {
        let (device, register) = (command >> 6 & 7, command & 0x1F);
        if write && (device, register) == (AVILMA, 1) {
            self.interrupts &= !(self.data as u16);
        } else if write && (device, register) == (BETTY, 1) {
            self.betty_interrupts &= !(self.data as u16);
        } else if device == tea5761::DEVICE && Tea5761::is_in(&self.regs) {
            if write {
                self.radio.write(&mut self.regs, register, self.data as u16, self.now, self.hz);
            } else {
                self.data = self.radio.read(&mut self.regs, register).into();
            }
        } else if write {
            if device == AVILMA && [3, 5, 6].contains(&register) {
                self.unsettle();
            }
            let before = self.regs.insert((device, register), self.data as u16).unwrap_or(0);
            if (device, register) == (BETTY, 8) && (self.data as u16 & BEGIN != 0 || (before ^ self.data as u16) & MEASURES != 0) {
                self.measure();
            }
            // The firmware converts microseconds to 32.768 kHz ticks (FE001620).
            // Control bits 0 and 3 start it; its interrupt is bit 10 (handler index 5).
            if device == AVILMA && (register == 0x1C || register == 0x1D) && self.sim_reader {
                let on = self.chip_read(AVILMA, 0x1C) & 9 == 9;
                self.sim_timer = on.then(|| self.now + u64::from(self.chip_read(AVILMA, 0x1D)) * self.hz.0 / 32768);
            }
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
    fn sim_waiting_time_expires_and_stops_without_changing_the_empty_reader() {
        let mut s = CbusState::new(&Board::rm561());
        let mut intc = IntcState::default();
        for emulated in [false, true] {
            s.sim_reader = emulated;
            s.data = 32;
            s.transfer(AVILMA << 6 | 0x1D, true);
            s.data = 0x8D;
            s.transfer(AVILMA << 6 | 0x1C, true);
            let due = s.now + HZ / 1024;
            s.poll(due - 1, &mut intc);
            assert_eq!(s.interrupts & 0x400, 0);
            s.poll(due, &mut intc);
            assert_eq!(s.interrupts & 0x400, if emulated { 0x400 } else { 0 });
            s.data = 0x400;
            s.transfer(AVILMA << 6 | 1, true);
        }
        s.data = 0x8D;
        s.transfer(AVILMA << 6 | 0x1C, true);
        s.data = 0x88;
        s.transfer(AVILMA << 6 | 0x1C, true);
        s.poll(s.now + HZ / 1024, &mut intc);
        assert_eq!(s.interrupts & 0x400, 0);
    }

    #[test]
    fn display_brightness_and_keypad_light_are_independent() {
        let mut c = Cbus { state: state(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        for (pwm, enable, brightness, keys) in [
            (127, 0x81, 100, true),
            (50, 1, 39, false),
            (0, 0x80, 0, true),
            (127, 0, 0, false),
            (0xFF, 1, 100, false),
        ] {
            write(&mut c, BETTY, 5, pwm);
            write(&mut c, BETTY, 9, enable);
            let s = c.state.lock().unwrap();
            assert_eq!((s.brightness(), s.key_light()), (brightness, keys));
        }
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

    /// The formulas are those of the firmware, at 0xF0166280 and 0xF01659D0.
    #[test]
    fn a_headset_and_its_key() {
        let mut c = Cbus { state: state(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        let (state, intc) = (c.state.clone(), c.intc.clone());
        let set = |on, key| state.lock().unwrap().set_headset(on, key, &mut intc.lock().unwrap());
        for (on, key, status, changed) in [(true, false, 0x80, 0x80), (true, true, 0xC0, 0x40), (true, false, 0x80, 0x40), (true, true, 0xC0, 0x40), (false, true, 0, 0xC0)] {
            set(on, key);
            assert_eq!(convert(&mut c, 5) <= 250.0, on && key, "the phone takes up to 250 mV as the key");
            assert_eq!((read(&mut c, AVILMA, 0x16) & 0xC0, read(&mut c, AVILMA, 1) & 0xC0), (status, changed));
            write(&mut c, AVILMA, 1, 0xC0);
        }
    }

    #[test]
    fn a_charger_gives_a_current_that_the_firmware_can_measure() {
        let mut c = Cbus { state: state(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        let (state, timers, intc) = (c.state.clone(), c.timers.clone(), c.intc.clone());
        let volts = |c: &mut Cbus, channel, factor, offset| (offset + factor * convert(c, channel)) / 1000.0;
        assert!(volts(&mut c, 3, 12.98, -90.0) < 0.0);
        state.lock().unwrap().set_battery(60);
        state.lock().unwrap().set_charger(true, &mut intc.lock().unwrap());
        assert_eq!((read(&mut c, AVILMA, 0x16) & 0x1000, read(&mut c, AVILMA, 1) & 2), (0x1000, 2));
        assert!((5.25..9.55).contains(&volts(&mut c, 3, 12.98, -90.0)));

        // over a second, with the pulses all on, then half on
        for (register, value) in [(3, 0), (0xC, 4), (4, 0xFF), (8, 0x40)] {
            write(&mut c, BETTY, register, value);
        }
        let milliamperes = |c: &mut Cbus| f64::from(read(c, BETTY, 0xD) as i16) / 4.0 * 0.803;
        assert_eq!(read(&mut c, BETTY, 1), 0);
        timers.lock().unwrap().now = HZ;
        assert_eq!(read(&mut c, BETTY, 1), 0x80);
        assert!((milliamperes(&mut c) - 350.0).abs() < 1.0);
        write(&mut c, BETTY, 4, 0x80);
        assert!((milliamperes(&mut c) - 175.0).abs() < 2.0);

        // full: little current, and it stays full when the host's battery sinks a bit
        write(&mut c, BETTY, 4, 0xFF);
        for (percent, full) in [(100, true), (97, true), (94, false)] {
            state.lock().unwrap().set_battery(percent);
            assert_eq!((volts(&mut c, 8, 1.9767, 2581.0) > 4.1, milliamperes(&mut c) < 102.0), (full, full), "{percent}");
        }
        state.lock().unwrap().set_battery_voltage(3200);
        assert!((volts(&mut c, 8, 1.9767, 2581.0) - 3.2).abs() < 0.002);
        state.lock().unwrap().set_battery_temperature(60);
        let v = convert(&mut c, 2);
        let kelvin = 1.0 / ((2.127 * v / (1.3196 * 1023.0 - v)).ln() / 4000.0 + 1.0 / 298.0);
        assert!((kelvin - 333.0).abs() < 1.0, "{kelvin}");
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
