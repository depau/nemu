//! What is special about one model of phone, from its profile. What all phones with this chipset
//! have, such as registers and interrupt lines, is in the code of each device.
//!
//! The profile can come from a user, so everything here is checked: sizes, so that no machine
//! takes too much memory, and addresses and pins, so that they fit into the machine.

use std::time::Duration;

use nemu_core::SAMPLE_RATE;
use nemu_profile::{Link, Profile, ProfileError, KEYS};

use crate::{bootinfo, converter, gpio, NOR_BASE, PERIPHERALS};

const MB: u32 = 1 << 20;
const PAGE: u32 = 0x1000;

/// The files of a firmware, in the order of [`nemu_firmware::Part::ALL`]: what each is for, and how its
/// name usually ends. `…` is different in each package. The ending is a hint for the user: what a
/// file is shows in its content.
pub const FIRMWARE_PARTS: [(&str, &str); 3] = [("Program", ".mcusw"), ("Languages", ".ppm_…"), ("Content", ".image_…")];

/// The components that a profile of this family can have.
const COMPONENTS: [&str; 22] = [
    "firmware", "cpu", "nor-flash", "sdram", "lcd", "keypad", "avilma", "betty", "battery", "i2c-chip", "stw5210", "tlv320dac33", "bcm2048", "fm-radio", "tea5760", "tea5761", "headset", "vibra",
    "usb", "card-slot", "slider", "camera",
];

/// The clock of the CPU, at one instruction for each cycle \[I\]. Guest time is counted in its
/// cycles.
///
/// 0 by default, which no machine runs with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Hz(pub u64);

impl Hz {
    pub const fn seconds(self, n: u64) -> u64 {
        self.0 * n
    }

    pub const fn millis(self, n: u64) -> u64 {
        self.0 * n / 1000
    }

    pub const fn micros(self, n: u64) -> u64 {
        self.0 * n / 1_000_000
    }

    /// How often something with this frequency has happened in this time.
    pub const fn count(self, cycles: u64, frequency: u64) -> u64 {
        (cycles as u128 * frequency as u128 / self.0 as u128) as u64
    }

    /// The sample clock: how many samples have gone by since the machine started. `now` is the
    /// guest's time in CPU cycles. All sound takes its time from here.
    pub const fn samples(self, now: u64) -> u64 {
        self.count(now, SAMPLE_RATE)
    }

    pub fn duration(self, cycles: u64) -> Duration {
        Duration::from_nanos(self.count(cycles, 1_000_000_000))
    }

    /// The period of the free-running counter, which is also that of the device polls. It runs
    /// at 32768 Hz: the firmware's clock (0xF0482BA8) computes milliseconds as
    /// `(ticks * 1000000 >> 15) / 1000` \[M\].
    pub const fn counter_tick(self) -> u64 {
        (self.0 + (1 << 14)) >> 15
    }

    /// Timer 44 runs at 8192 Hz: the OS converts its 5 ms units with a factor of 8.192 * 5 for
    /// this timer and 32.768 * 5 for the counter \[M, lori47\].
    pub const fn timer44_tick(self) -> u64 {
        4 * self.counter_tick()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Flash {
    pub size: u32,
    pub block: u32,
    /// Of the manufacturer and the device.
    pub ids: [u32; 2],
    /// Which command set its driver talks; see `nor.rs`. The profile text is
    /// "intel" or "amd".
    pub command_set: CommandSet,
}

/// The two drivers the phones' firmware brings. The variants are the profile's
/// names; nothing of them is saved in a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandSet {
    Intel,
    Amd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Panel {
    /// Width and height.
    pub size: [usize; 2],
    pub id: [u8; 3],
    /// How long a byte takes on its way there, in cycles.
    pub byte_cycles: u64,
    /// Its tearing signal, on GPIO bank 0.
    pub tearing_pin: Option<u32>,
}

/// The FM radio: its address, and its pin as a bit of GPIO bank 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TunerChip {
    pub address: u16,
    pub pin: u32,
}

/// The audio converter between the DSP and the headset, see `converter.rs`: its address, and its pin as a
/// bit of GPIO bank 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ConverterChip {
    pub kind: &'static str,
    pub address: u16,
    pub pin: u32,
}

/// The matrix, as bits of GPIO bank 1, and the switch of the card slot.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Matrix {
    pub rows: Vec<u32>,
    pub columns: Vec<u32>,
    pub card: Option<u32>,
}

/// AVILMA, BETTY, and the battery that AVILMA measures.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PowerChips {
    /// Register 0 of both.
    pub ids: [u16; 2],
    /// Their interrupt lines.
    pub irqs: [u32; 2],
    /// ADC results: type, temperature, voltage.
    pub battery: [u16; 3],
    /// The voltage from almost empty to full.
    pub battery_levels: Vec<u16>,
}

/// Pins as bits of GPIO bank 2.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BluetoothChip {
    pub manufacturer: u8,
    pub version: u8,
    pub reset: u32,
    /// This one in bank 0. 0 if the firmware does not let the chip sleep, or not in a way that Nemu knows.
    #[serde(skip)]
    pub wake: u32,
    pub host_wake: u32,
    pub cts: u32,
    pub cts_irq: u32,
}

/// The camera's sensor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CameraChip {
    /// Its tuning record is of version 20, see [`crate::camera::record`].
    pub old_record: bool,
    /// A chip between the sensor and the phone, see [`crate::d3300`].
    pub d3300: bool,
    pub address: u16,
    /// Width and height as it is mounted, lying.
    pub size: [u16; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct I2cChip {
    pub name: String,
    pub address: u16,
    /// Registers that are not 0 after a reset.
    pub registers: Vec<(u8, u8)>,
}

/// One model of phone, whatever version of its firmware it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    /// The maker's code, such as RM-561.
    pub model: String,
    pub name: String,
    /// Pages where a user can get its firmware.
    pub firmware_links: Vec<Link>,
    /// The firmware has a SIM card of its own, for [`crate::RapMachine::insert_fake_sim`].
    pub fake_sim: bool,
    /// The first screen is there by then, in cycles of the phone's time.
    pub started_after: u64,
    pub synthetic_drm_key: bool,
    /// The secure ROM answers as a phone without a SIM lock does, for firmware that asks at its start.
    pub lock_server: bool,
    /// 4 characters that a phone gets in the factory. Empty if unknown.
    pub(crate) hardware_version: String,
    /// Flash parts that the stand-in loader lists in the boot tag's image table on top
    /// of the standard set (PASUBTOC, PAPUBKEYS, the data parts, DSP0). The RM-146 audio
    /// stack looks its images up there by name [H].
    pub(crate) loader_images: Vec<String>,
    pub hz: Hz,
    pub usb: bool,
    pub vibra: bool,
    /// Two registers of the clock control, see [`crate::CLOCK_RATIO`].
    pub(crate) clock_ratio: [u32; 2],
    pub(crate) program_va: u32,
    pub(crate) flash: Flash,
    /// Address and size of the SDRAM.
    pub(crate) ram: (u32, u32),
    pub(crate) panel: Panel,
    pub(crate) matrix: Matrix,
    /// The switch of the card slot if it hangs on GPIO bank 0, as a bit of it. Otherwise it is in `matrix`.
    pub(crate) card_on_bank_0: Option<u32>,
    /// The pin that is high while a slide phone is open, as a bit of GPIO bank 1.
    pub(crate) slider: Option<u32>,
    /// The names of the keys in the matrix, by column, then row; empty where there is none.
    pub(crate) keys: Vec<String>,
    pub(crate) power_key: String,
    pub(crate) power: PowerChips,
    pub(crate) i2c: Vec<I2cChip>,
    pub(crate) tuner: Option<TunerChip>,
    /// The FM radio of CBUS.
    pub(crate) tea5761: bool,
    /// The same on I2C, with this address.
    pub(crate) tea5760: Option<u16>,
    pub(crate) converter: Option<ConverterChip>,
    /// The switch of the card slot is low only while a card goes in or out, see [`crate::RapMachine::insert_card`].
    pub(crate) card_rests_high: bool,
    /// It has a socket for a headset.
    pub headset: bool,
    /// The pin of the switch in that socket, as a bit of GPIO bank 1; 0 = not known, or on bank 0.
    pub(crate) headset_pin: u32,
    /// The same, as a bit of bank 0.
    pub(crate) plug: u32,
    pub(crate) bluetooth: Option<BluetoothChip>,
    pub(crate) camera: Option<CameraChip>,
}

fn error<T>(line: u32, reason: impl Into<String>) -> Result<T, ProfileError> {
    Err(ProfileError { line, reason: reason.into() })
}

impl Board {
    pub fn load(source: &str) -> Result<Self, ProfileError> {
        Self::new(Profile::load(source)?)
    }

    /// The Nokia 2700 classic.
    pub fn rm561() -> Self {
        Self::load(nemu_profile::RM561).expect("a test loads it")
    }

    pub fn new(mut p: Profile) -> Result<Self, ProfileError> {
        if p.family != "rap" {
            return error(p.line, format!("the family must be \"rap\", not \"{}\"", p.family));
        }
        p.check_kinds(&COMPONENTS)?;

        let mut c = p.take("cpu")?;
        // the timers need some cycles for each of their ticks
        let hz = Hz(c.number("clock-hz", 10_000_000..=1_000_000_000)?.into());
        let clock_ratio = if c.has("clock-ratio") { c.numbers("clock-ratio", 2..=2, 0..=0xFFFF)?.try_into().expect("2 values") } else { [0, 0] };
        c.finish()?;

        let mut f = p.take("firmware")?;
        let line = f.line_of("program-va");
        let program_va = f.number("program-va", NOR_BASE..=0xFFFF_F000)?;
        if program_va % PAGE != 0 {
            return error(line, format!("`program-va` must be a multiple of 0x{PAGE:X}"));
        }
        let fake_sim = f.flag("fake-sim")?;
        let started_after = hz.millis(f.number("started-after-ms", 0..=600_000)?.into());
        let synthetic_drm_key = f.flag("synthetic-drm-key")?;
        let lock_server = f.has("lock-server") && f.number("lock-server", 0..=1)? != 0;
        let line = f.line_of("hardware-version");
        let hardware_version = if f.has("hardware-version") { f.texts("hardware-version", 1..=1)?.remove(0) } else { String::new() };
        if ![0, 4].contains(&hardware_version.len()) || !hardware_version.is_ascii() {
            return error(line, "`hardware-version` must have 4 letters or digits");
        }
        let loader_images = if f.has("loader-images") { f.texts("loader-images", 1..=8)? } else { Vec::new() };
        f.finish()?;

        let mut c = p.take("nor-flash")?;
        let line = c.line_of("size");
        // the firmware's own window starts at 16 MB
        let size = c.number("size", 32 * MB..=128 * MB)?;
        let block = c.number("erase-block-size", PAGE..=MB)?;
        if !size.is_power_of_two() || !block.is_power_of_two() {
            return error(line, "`size` and `erase-block-size` must be powers of 2");
        }
        let command_set = match c.choice("command-set", &["intel", "amd"])?.as_str() {
            "intel" => CommandSet::Intel,
            "amd" => CommandSet::Amd,
            _ => unreachable!("the choice lists them"),
        };
        let ids = [c.number("manufacturer-id", 0..=0xFFFF)?, c.number("device-id", 0..=0xFFFF)?];
        c.finish()?;
        let flash = Flash { size, block, command_set, ids };

        let mut c = p.take("sdram")?;
        let line = c.line_of("base");
        // it holds the boot info and two areas of 1 MB
        let ram = (c.number("base", 0..=u32::MAX)?, c.number("size", 4 * MB..=128 * MB)?);
        c.finish()?;
        if (ram.0 | ram.1) % MB != 0 {
            return error(line, "`base` and `size` of the memory must be multiples of 1 MB");
        }
        let used = [("the flash", 0, size), ("the flash", NOR_BASE, size), ("the IRAM", bootinfo::IRAM.0, bootinfo::IRAM.1)];
        for (name, base, size) in used.into_iter().chain(PERIPHERALS).chain([("the vectors", 0xFFF0_0000, MB - 1)]) {
            if overlap(ram, (base, size)) {
                return error(line, format!("the memory at 0x{:08X} overlaps {name} at 0x{base:08X}", ram.0));
            }
        }

        let mut c = p.take("lcd")?;
        let size = [c.number("width", 16..=1024)?, c.number("height", 16..=1024)?].map(|n| n as usize);
        c.choice("controller", &["mipi-dcs"])?;
        let id = bytes(c.numbers("panel-id", 3..=3, 0..=0xFF)?).try_into().expect("3 values");
        let byte_time = u64::from(c.number("byte-time-ns", 1..=10_000)?);
        let tearing_pin = c.has("tearing-pin").then(|| c.number("tearing-pin", 0..=0x1F)).transpose()?;
        c.finish()?;
        let panel = Panel { size, id, byte_cycles: (hz.0 * byte_time / 1_000_000_000).max(1), tearing_pin };

        let mut c = p.take("keypad")?;
        let bank_1 = |pins: Vec<u32>| pins.into_iter().map(|pin| 1 << (pin - 0x20)).collect::<Vec<u32>>();
        let line = c.line_of("column-pins");
        let mut rows = bank_1(c.numbers("row-pins", 1..=8, 0x20..=0x3F)?);
        let mut columns = bank_1(c.numbers("column-pins", 1..=8, 0x20..=0x3F)?);
        let keys_line = c.line_of("keys");
        let mut keys = c.texts("keys", rows.len() * columns.len()..=rows.len() * columns.len())?;
        let mut pins = rows.iter().chain(&columns).copied().collect::<Vec<_>>();
        if c.has("direct-pins") {
            // Such a key connects its pin to the ground: a column of its own, and a row that is always low.
            let direct = bank_1(c.numbers("direct-pins", 1..=4, 0x20..=0x3F)?);
            let none = vec![String::new(); rows.len()];
            keys = keys.chunks(rows.len()).flat_map(|column| column.iter().cloned().chain([String::new()])).collect();
            for name in c.texts("direct-keys", direct.len()..=direct.len())? {
                keys.extend(none.iter().cloned().chain([name]));
            }
            rows.push(u32::MAX);
            columns.extend(&direct);
            pins.extend(direct);
        }
        let count = keys.len();
        c.finish()?;
        let mut card_rests_high = false;
        let (mut card, mut card_on_bank_0) = (None, None);
        if let Some(mut c) = p.find("card-slot") {
            let line = c.line_of("detect-pin");
            card_rests_high = c.has("rests-high") && c.flag("rests-high")?;
            let pin = c.number("detect-pin", 0..=0x3F)?;
            c.finish()?;
            if Some(pin) == tearing_pin {
                return error(line, "the card slot and the tearing signal must have different pins");
            }
            *if pin < 0x20 { &mut card_on_bank_0 } else { &mut card } = Some(1 << (pin % 0x20));
        }
        let slider = match p.find("slider") {
            Some(mut c) => {
                let pin = 1 << (c.number("switch-pin", 0x20..=0x3F)? - 0x20);
                c.finish()?;
                Some(pin)
            }
            None => None,
        };
        pins.extend(card.iter().chain(&slider));
        if pins.iter().fold(0u32, |all, pin| all | pin).count_ones() as usize != pins.len() {
            return error(line, "the pins of the rows, the columns, the card slot and the slider must all be different");
        }

        let mut c = p.take("avilma")?;
        let mut chip_ids = [c.number("chip-id", 0..=0xFFFF)? as u16, 0];
        let mut irqs = [gpio::line(c.number("irq-pin", 0x40..=0x4F)?), 0];
        let power_key = c.texts("power-key", 1..=1)?.remove(0);
        c.finish()?;
        for (i, key) in keys.iter().chain([&power_key]).enumerate() {
            if key.is_empty() && i < count {
                continue;
            }
            if !KEYS.contains(&&key[..]) {
                return error(keys_line, format!("Nemu does not know the key `{key}`. There are {}", KEYS.join(", ")));
            }
            if keys[..i].contains(key) {
                return error(keys_line, format!("there are two keys `{key}`"));
            }
        }

        let mut c = p.take("betty")?;
        chip_ids[1] = c.number("chip-id", 0..=0xFFFF)? as u16;
        irqs[1] = gpio::line(c.number("irq-pin", 0x40..=0x4F)?);
        c.finish()?;
        let mut c = p.take("battery")?;
        let mut adc = |name| c.number(name, 0..=0x3FF).map(|n| n as u16);
        let battery = [adc("type-adc")?, adc("temperature-adc")?, adc("voltage-adc")?];
        let mut battery_levels = Vec::new();
        if c.has("lower-voltage-adc") {
            battery_levels = c.numbers("lower-voltage-adc", 1..=9, 0..=0x3FF)?.into_iter().map(|n| n as u16).collect();
        }
        battery_levels.push(battery[2]);
        c.finish()?;

        let mut i2c = Vec::<I2cChip>::new();
        while let Some(mut c) = p.find("i2c-chip") {
            let address = c.number("address", 0..=0x3FF)? as u16;
            if i2c.iter().any(|other| other.address == address) {
                return error(c.line, format!("there are two I2C chips at the address 0x{address:X}"));
            }
            let line = c.line_of("reset-values");
            let values = if c.has("reset-values") { bytes(c.numbers("reset-values", 2..=64, 0..=0xFF)?) } else { Vec::new() };
            if values.len() % 2 != 0 {
                return error(line, "`reset-values` needs pairs of a register and its value");
            }
            let registers = values.chunks(2).map(|pair| (pair[0], pair[1])).collect();
            i2c.push(I2cChip { name: c.id.clone(), address, registers });
            c.finish()?;
        }

        let bluetooth = match p.find("bcm2048") {
            Some(mut c) => {
                let [manufacturer, version] = [c.number("manufacturer-id", 0..=0xFF)?, c.number("version-id", 0..=0xFF)?].map(|n| n as u8);
                let mut pin = |name| c.number(name, 0x40..=0x4F);
                let [reset, host_wake, cts] = [pin("reset-pin")?, pin("host-wake-pin")?, pin("cts-pin")?];
                let wake = if c.has("wake-pin") { 1 << c.number("wake-pin", 0..=0x1F)? } else { 0 };
                c.finish()?;
                let bit = |pin| 1u32 << (pin - 0x40);
                Some(BluetoothChip { manufacturer, version, reset: bit(reset), wake, host_wake: bit(host_wake), cts: bit(cts), cts_irq: gpio::line(cts) })
            }
            None => None,
        };
        let camera = match p.find("camera") {
            Some(mut c) => {
                let address = c.number("address", 0..=0x3FF)? as u16;
                // what the firmware's own sizes need, and what the lines before a picture can say
                let size = [c.number("width", 640..=4000)?, c.number("height", 480..=4000)?].map(|n| n as u16);
                if i2c.iter().any(|other| other.address == address) {
                    return error(c.line, format!("there are two I2C chips at the address 0x{address:X}"));
                }
                if size.iter().any(|n| n % 4 != 0) {
                    return error(c.line, "`width` and `height` of the camera must be multiples of 4");
                }
                let old_record = c.has("record-version") && c.number("record-version", 20..=20)? == 20;
                let d3300 = match c.has("processor").then(|| c.texts("processor", 1..=1)).transpose()?.as_deref() {
                    None => false,
                    Some([name]) if name == "d3300" => true,
                    _ => return error(c.line, "`processor` can only be \"d3300\""),
                };
                c.finish()?;
                Some(CameraChip { old_record, d3300, address, size })
            }
            None => None,
        };
        let tuner = match p.find("fm-radio") {
            Some(mut c) => {
                let (address, pin) = (c.number("address", 0..=0x3FF)? as u16, c.number("irq-pin", 0x20..=0x3F)?);
                if i2c.iter().any(|other| other.address == address) {
                    return error(c.line, format!("there are two I2C chips at the address 0x{address:X}"));
                }
                c.finish()?;
                Some(TunerChip { address, pin: 1 << (pin - 0x20) })
            }
            None => None,
        };
        let tea5760 = match p.find("tea5760") {
            Some(mut c) => {
                let address = c.number("address", 0..=0x3FF)? as u16;
                if i2c.iter().any(|other| other.address == address) {
                    return error(c.line, format!("there are two I2C chips at the address 0x{address:X}"));
                }
                c.finish()?;
                Some(address)
            }
            None => None,
        };
        let (mut headset, mut headset_pin, mut plug) = (false, 0, 0);
        if let Some(mut c) = p.find("headset") {
            let line = c.line;
            if c.has("detect-pin") {
                let pin = c.number("detect-pin", 0..=0x3F)?;
                *if pin < 0x20 { &mut plug } else { &mut headset_pin } = 1 << (pin % 0x20);
            }
            c.finish()?;
            if plug & (card_on_bank_0.unwrap_or(0) | tearing_pin.map_or(0, |pin| 1 << pin)) != 0 {
                return error(line, "the headset must have another pin than the card slot and the tearing signal");
            }
            headset = true;
        }
        let converter = match converter::KINDS.iter().find_map(|kind| Some((*kind, p.find(kind)?))) {
            Some((kind, mut c)) => {
                let (address, pin) = (c.number("address", 0..=0x3FF)? as u16, c.number("irq-pin", 0x20..=0x3F)?);
                if i2c.iter().any(|other| other.address == address) {
                    return error(c.line, format!("there are two I2C chips at the address 0x{address:X}"));
                }
                c.finish()?;
                Some(ConverterChip { kind, address, pin: 1 << (pin - 0x20) })
            }
            None => None,
        };
        let mut plain = |kind| p.find(kind).map(|c| c.finish()).transpose().map(|found| found.is_some());
        let (usb, vibra, tea5761) = (plain("usb")?, plain("vibra")?, plain("tea5761")?);

        let board = Board {
            model: p.model.clone(),
            name: p.name.clone(),
            firmware_links: std::mem::take(&mut p.firmware_links),
            fake_sim,
            started_after,
            synthetic_drm_key,
            lock_server,
            hardware_version,
            loader_images,
            hz,
            usb,
            vibra,
            clock_ratio,
            program_va,
            flash,
            ram,
            panel,
            matrix: Matrix { rows, columns, card },
            card_on_bank_0,
            slider,
            keys,
            power_key,
            power: PowerChips { ids: chip_ids, irqs, battery, battery_levels },
            i2c,
            tuner,
            tea5761,
            tea5760,
            converter,
            card_rests_high,
            headset,
            headset_pin,
            plug,
            bluetooth,
            camera,
        };
        p.finish()?;
        Ok(board)
    }

    /// Width and height of the display.
    pub fn display(&self) -> [usize; 2] {
        self.panel.size
    }

    /// The names of all keys, as in [`nemu_profile::KEYS`].
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.keys.iter().chain([&self.power_key]).map(|key| &key[..]).filter(|key| !key.is_empty())
    }

    /// The key that switches the phone on and off.
    pub fn power_key(&self) -> &str {
        &self.power_key
    }

    /// The size of the flash in bytes.
    pub fn flash_size(&self) -> usize {
        self.flash.size as usize
    }
    /// The size of the RAM in bytes.
    pub fn ram_size(&self) -> usize {
        self.ram.1 as usize
    }

    /// The size of one erase block of the flash, in bytes.
    pub fn erase_block(&self) -> usize {
        self.flash.block as usize
    }

    /// The switches on GPIO bank 0, as bits.
    pub(crate) fn switches(&self) -> u32 {
        self.card_on_bank_0.unwrap_or(0) | self.plug
    }

    pub fn slides(&self) -> bool {
        self.slider.is_some()
    }

    pub fn card_slot(&self) -> bool {
        self.matrix.card.or(self.card_on_bank_0).is_some()
    }

    pub fn bluetooth(&self) -> bool {
        self.bluetooth.is_some()
    }

    pub fn camera(&self) -> bool {
        self.camera.is_some()
    }
}

fn bytes(numbers: Vec<u32>) -> Vec<u8> {
    numbers.into_iter().map(|n| n as u8).collect()
}

/// Do these windows (address, size) share an address?
pub(crate) fn overlap(a: (u32, u32), b: (u32, u32)) -> bool {
    let end = |w: (u32, u32)| u64::from(w.0) + u64::from(w.1);
    u64::from(a.0) < end(b) && u64::from(b.0) < end(a)
}
