//! GPIO bank 2 (pins 0x40 up), and what its pins are wired to.
//!
//! Registers, from the driver's table at 0xF0EC2DAC, the interrupt code at
//! 0xF03D38F0 and the self-tests at 0xF0479694 (mcusw 09.98 \[M\]):
//!
//! | PA | Meaning |
//! |---|---|
//! | `0x20031CA0` | bit n: pin 0x4F + n follows the output register, not its own function \[I\] |
//! | `0x20031CD4`, `0x20031CD8` | set, clear outputs; the first reads back the outputs \[I\] |
//! | `0x20031DC8` | input levels |
//! | `0x20031DD0`, `0x20031DD4` | enable, disable pin interrupts |
//! | `0x20031DF4`, `0x20031DF8` | interrupt on high, on low |
//!
//! Bits 0 to 15 can go to the Bluetooth chip ([`crate::bluetooth`]). Outputs 0x4F to
//! 0x54 and the inputs at bits 16 to 18 belong to AVILMA and BETTY: speaker data,
//! the SIM card and the sleep signal. An input is not the read-back of the output
//! with the same number: the tests fail if it follows while the loop is open.
//!
//! For testing, the power chips can connect some of these outputs to an input.
//! Each row is what a self-test sets up, and with "closed by" cleared it wants the
//! input to stay still \[M\]:
//!
//! | Test | Output | Input bit | Closed by | Also needs |
//! |---|---|---|---|---|
//! | EAR_DATA, first half (0xF04797A0) | 0x50 | 16 | AVILMA 0x19 bit 13 | AVILMA 0x18 bits 5 to 7 = 0 |
//! | EAR_DATA, second half (0xF0479862) | 0x4F | 16 | same | the same bits = 4 |
//! | SIM_CLK, SIM_IO_CTRL (0xF047990C, 0xF04799B0) | 0x51 | 17 | AVILMA 0x0E bit 13 | output 0x52 high |
//! | SLEEP_X (0xF0479A46) | 0x54 | 18 | AVILMA 0x0E bit 13 \[I\] | BETTY 7 bit 4 \[I\] |
//!
//! SLEEP_X has no such counter-check, so its two switches are read from the setup
//! only. The firmware uses BETTY 7 bit 2 instead of bit 4 with other chips than
//! this AVILMA (0xF0479A7A).
//!
//! The tests also set AVILMA 0x18 bit 4 and 0x1A bits 12 and 13 and clear 0x1C bit
//! 3. They never check what these do, so the model ignores them \[I\]. An open
//! input reads low \[I\].

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{
    bluetooth::BtState,
    cbus::{CbusState, AVILMA, BETTY},
    intc::IntcState,
    note, MmioLog, TimersState,
};

pub(crate) const FUNCTION: u32 = 0x2003_1CA0;
pub(crate) const OUTPUT_BASE: u32 = 0x2003_1CD0;
const SET: u32 = OUTPUT_BASE + 0x04;
const CLEAR: u32 = OUTPUT_BASE + 0x08;
pub(crate) const INPUT_BASE: u32 = 0x2003_1DC0;
const LEVEL: u32 = INPUT_BASE + 0x08;
const IRQ_ENABLE: u32 = INPUT_BASE + 0x10;
const IRQ_DISABLE: u32 = INPUT_BASE + 0x14;
const IRQ_ON_HIGH: u32 = INPUT_BASE + 0x34;
const IRQ_ON_LOW: u32 = INPUT_BASE + 0x38;

/// The interrupt line of a pin, from the table at 0xF0EC35B8 \[M\]. Most pins share
/// the line of their bank.
pub(crate) const fn line(pin: u32) -> u32 {
    match pin {
        0x00..=0x0F => 210,
        0x17 => 198,
        0x1F => 199,
        0x10..=0x16 => 211,
        0x18..=0x1E => 212,
        0x2E => 204,
        0x2F => 205,
        0x32 => 203,
        0x3E => 206,
        0x20..=0x2F => 200,
        0x30..=0x37 => 213,
        0x38..=0x3F => 214,
        0x45 => 207,
        0x48 | 0x49 => 201,
        0x4A | 0x4E => 216,
        0x4B | 0x4F => 217,
        0x4C => 218,
        0x4D => 208,
        _ => 215,
    }
}

/// Bit of the first pin that [`FUNCTION`] switches.
const FUNCTION_SHIFT: u32 = 15;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct GpioState {
    outputs: u32,
    function: u32,
}

impl GpioState {
    /// The inputs that a power chip connects to an output.
    fn loops(&self, chips: &CbusState) -> u32 {
        let on = |pin: u32| self.outputs & self.function << FUNCTION_SHIFT & 1 << (pin - 0x40) != 0;
        let switch = |device, register, bit: u32| chips.chip_read(device, register) & 1 << bit != 0;
        let ear = switch(AVILMA, 0x19, 13)
            && match chips.chip_read(AVILMA, 0x18) >> 5 & 7 {
                0 => on(0x50),
                4 => on(0x4F),
                _ => false,
            };
        let sim = switch(AVILMA, 0x0E, 13) && on(0x52) && on(0x51);
        let sleep = switch(AVILMA, 0x0E, 13) && switch(BETTY, 7, 4) && on(0x54);
        u32::from(ear) << 16 | u32::from(sim) << 17 | u32::from(sleep) << 18
    }
}

/// Registers of the bank, in three windows.
pub(crate) struct Gpio {
    pub base: u32,
    pub state: Arc<Mutex<GpioState>>,
    pub bluetooth: Arc<Mutex<BtState>>,
    pub cbus: Arc<Mutex<CbusState>>,
    pub timers: Arc<Mutex<TimersState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

impl Component for Gpio {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let addr = self.base + offset;
        let s = self.state.lock().unwrap();
        match addr {
            FUNCTION => s.function,
            SET => s.outputs,
            LEVEL => self.bluetooth.lock().unwrap().pins() | s.loops(&self.cbus.lock().unwrap()),
            _ => {
                note(&self.log, addr, false, 0, "gpio-2");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let addr = self.base + offset;
        let mut s = self.state.lock().unwrap();
        let mut bt = self.bluetooth.lock().unwrap();
        let before = s.outputs;
        match addr {
            FUNCTION => s.function = value,
            SET => s.outputs |= value,
            CLEAR => s.outputs &= !value,
            IRQ_ENABLE => bt.irq_enabled |= value,
            IRQ_DISABLE => bt.irq_enabled &= !value,
            IRQ_ON_HIGH => bt.irq_on_high |= value,
            IRQ_ON_LOW => bt.irq_on_high &= !value,
            _ => note(&self.log, addr, true, value, "gpio-2"),
        }
        let reset = bt.reset();
        if (before ^ s.outputs) & reset != 0 {
            bt.reset_pin(s.outputs & reset != 0, self.timers.lock().unwrap().now);
        }
        bt.update_irq(&mut self.intc.lock().unwrap());
    }

    fn name(&self) -> &str {
        "gpio-2"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cbus::Cbus, Board as Model};

    const RESET: u32 = 1;

    struct Board {
        gpio: Gpio,
        cbus: Cbus,
    }

    impl Board {
        fn new() -> Self {
            let model = Model::rm561();
            let chips = Arc::new(Mutex::new(CbusState::new(&model)));
            let gpio = Gpio {
                base: 0,
                state: Default::default(),
                bluetooth: Arc::new(Mutex::new(BtState::new(&model))),
                cbus: chips.clone(),
                timers: Default::default(),
                intc: Default::default(),
                log: Default::default(),
            };
            Board { gpio, cbus: Cbus { state: chips, timers: Default::default(), intc: Default::default(), log: Default::default() } }
        }

        fn chip(&mut self, device: u32, register: u32, value: u32) {
            self.cbus.write(0x20, value, Width::Word);
            self.cbus.write(0x1C, device << 6 | register, Width::Word);
        }

        /// As 0xF04796F2: does the input go high and low with the output?
        fn follows(&mut self, output: u32, input: u32) -> bool {
            let old = self.gpio.read(SET, Width::Word);
            self.gpio.write(SET, old | output, Width::Word);
            let high = self.gpio.read(LEVEL, Width::Word) & input != 0;
            self.gpio.write(CLEAR, output, Width::Word);
            high && self.gpio.read(LEVEL, Width::Word) & input == 0
        }
    }

    #[test]
    fn ear_data_loop_connects_the_selected_output_only_while_closed() {
        let mut b = Board::new();
        b.gpio.write(FUNCTION, 0x3, Width::Word);
        for (route, closed, other) in [(0, 0x10000, 0x8000), (4, 0x8000, 0x10000)] {
            b.chip(AVILMA, 0x18, route << 5 | 0x10);
            b.chip(AVILMA, 0x19, 0x2000);
            assert!(b.follows(closed, 0x10000));
            assert!(!b.follows(other, 0x10000));
            b.chip(AVILMA, 0x19, 0);
            assert!(!b.follows(closed, 0x10000));
        }
    }

    #[test]
    fn sim_loop_needs_the_switch_and_the_direction_pin() {
        let mut b = Board::new();
        b.gpio.write(FUNCTION, 0xC, Width::Word);
        b.gpio.write(SET, 0x40000, Width::Word);
        assert!(!b.follows(0x20000, 0x20000), "an open loop is no read-back");
        b.chip(AVILMA, 0x0E, 0x2000);
        assert!(b.follows(0x20000, 0x20000));
        b.gpio.write(CLEAR, 0x40000, Width::Word);
        assert!(!b.follows(0x20000, 0x20000));
    }

    #[test]
    fn sleep_loop_needs_both_chips_and_the_pin_function() {
        let mut b = Board::new();
        b.chip(AVILMA, 0x0E, 0x2000);
        b.gpio.write(FUNCTION, 0x20, Width::Word);
        assert!(!b.follows(0x100000, 0x40000));
        b.chip(BETTY, 7, 0x10);
        assert!(b.follows(0x100000, 0x40000));
        b.gpio.write(FUNCTION, 0, Width::Word);
        assert!(!b.follows(0x100000, 0x40000));
    }

    #[test]
    fn setting_other_pins_does_not_restart_the_bluetooth_chip() {
        let mut b = Board::new();
        b.gpio.write(SET, RESET, Width::Word);
        assert_eq!(b.gpio.read(LEVEL, Width::Word) & 0x28, 0x28, "awake, not yet clear to send");
        b.gpio.write(CLEAR, 0x8000, Width::Word);
        assert_eq!(b.gpio.read(LEVEL, Width::Word) & 0x8, 0x8);
        b.gpio.write(CLEAR, RESET, Width::Word);
        assert_eq!(b.gpio.read(LEVEL, Width::Word) & 0x8, 0);
    }
}
