//! What is special about a model of this family, from its profile.

use nemu_profile::{Link, Profile, ProfileError, KEYS};

const COMPONENTS: [&str; 9] = ["soc", "nor-flash", "settings", "sram", "lcd", "keypad", "ccont", "battery", "buzzer"];

/// Where the firmware keeps what other phones have in an EEPROM, as offsets in the flash.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Settings {
    pub(crate) start: usize,
    /// The part with the EEPROM's journal, and the size of the EEPROM.
    pub(crate) journal: usize,
    pub(crate) size: usize,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Board {
    pub model: String,
    pub name: String,
    pub firmware_links: Vec<Link>,
    /// What register 0 of the MAD2 says.
    pub(crate) version: u8,
    /// Read-only completion bits of the DSP reset request (register 2, bit 2).
    pub(crate) dsp_reset_ready: u8,
    pub(crate) dsp_ping_pong: bool,
    /// The version of the DSP's mask ROM, which a small program tells before the real one is loaded; 0 if nothing asks.
    pub(crate) dsp_rom: u8,
    pub(crate) flash: u32,
    /// Manufacturer and device.
    pub(crate) flash_ids: [u16; 2],
    /// Number and size of the blocks to erase, from the start of the chip.
    pub(crate) flash_blocks: Vec<(u32, u32)>,
    pub(crate) settings: Settings,
    pub(crate) ram: u32,
    /// Bits of register 0x28, and of 0x2A.
    pub(crate) row_lines: Vec<u32>,
    pub(crate) column_lines: Vec<u32>,
    /// The names of the keys in the matrix, by column, then row; empty where there is none.
    pub(crate) keys: Vec<String>,
    /// It pulls the first column low, whatever row is driven.
    pub(crate) power_key: String,
    /// What the ADC reads at its inputs.
    pub(crate) adc: [u16; 8],
    /// Red, green and blue of an empty pixel and of a dark one, first with light, then without.
    pub colours: [[[u8; 3]; 2]; 2],
    /// Width and height of the display, in pixels.
    pub(crate) lcd_width: u32,
    pub(crate) lcd_height: u32,
    /// Width and height of a pixel, in relation to each other.
    pub pixel_shape: [u32; 2],
    /// Empty pixels around the display, at each side and above and below.
    pub border: [usize; 2],
    /// The channel with the voltage of the battery.
    pub(crate) voltage_channel: usize,
    /// Frequencies in Hz, and by how many dB the buzzer is quieter there than at its loudest.
    pub(crate) buzzer: Vec<(u32, u32)>,
}

fn error<T>(line: u32, reason: impl Into<String>) -> Result<T, ProfileError> {
    Err(ProfileError { line, reason: reason.into() })
}

impl Board {
    pub fn load(source: &str) -> Result<Self, ProfileError> {
        Self::new(Profile::load(source)?)
    }

    /// The Nokia 3310.
    pub fn nhm5() -> Self {
        Self::load(nemu_profile::NHM5).expect("a test loads it")
    }

    /// The Nokia 3330.
    pub fn nhm6() -> Self {
        Self::load(nemu_profile::NHM6).expect("a test loads it")
    }

    /// The Nokia 3410.
    pub fn nhm2() -> Self {
        Self::load(nemu_profile::NHM2).expect("a test loads it")
    }

    /// The Nokia 8210.
    pub fn nsm3() -> Self {
        Self::load(nemu_profile::NSM3).expect("a test loads it")
    }

    pub fn new(mut p: Profile) -> Result<Self, ProfileError> {
        if p.family != "dct3" {
            return error(p.line, format!("the family must be \"dct3\", not \"{}\"", p.family));
        }
        p.check_kinds(&COMPONENTS)?;

        let mut c = p.take("soc")?;
        let version = c.number("version", 0..=0xFF)? as u8;
        let dsp_reset_ready = if c.has("dsp-reset-ready") { c.number("dsp-reset-ready", 0..=0xFF)? as u8 } else { 0 };
        let dsp_ping_pong = if c.has("dsp-ping-pong") { c.flag("dsp-ping-pong")? } else { false };
        let dsp_rom = if c.has("dsp-rom") { c.number("dsp-rom", 1..=0xFF)? as u8 } else { 0 };
        c.finish()?;

        let mut c = p.take("nor-flash")?;
        let line = c.line_of("size");
        let flash = c.number("size", 0x10_0000..=0x40_0000)?;
        let flash_ids = [c.number("manufacturer-id", 0..=0xFFFF)? as u16, c.number("device-id", 0..=0xFFFF)? as u16];
        let blocks_line = c.line_of("erase-blocks");
        let blocks = c.numbers("erase-blocks", 2..=8, 1..=0x10_0000)?;
        c.finish()?;
        if !flash.is_power_of_two() {
            return error(line, "`size` must be a power of 2");
        }
        let flash_blocks: Vec<_> = blocks.chunks_exact(2).map(|b| (b[0], b[1])).collect();
        let covered = flash_blocks.iter().map(|&(count, size)| u64::from(count) * u64::from(size)).sum::<u64>();
        if blocks.len() % 2 != 0 || covered != u64::from(flash) || flash_blocks.iter().any(|b| b.1 % 0x1000 != 0) {
            return error(blocks_line, "`erase-blocks` needs pairs of a number and a size, which make up the whole chip");
        }

        let mut c = p.take("settings")?;
        let line = c.line;
        let mut offset = |name, range| c.number(name, range).map(|n| n as usize);
        let settings = Settings {
            start: offset("offset", 0..=flash - 1)?,
            journal: offset("journal-offset", 0..=flash - 1)?,
            size: offset("eeprom-size", 0x1000..=0x8000)?,
        };
        c.finish()?;
        // the journal needs as much again for changes
        if settings.journal < settings.start || settings.journal + 2 * settings.size > flash as usize {
            return error(line, "the settings do not fit into the flash");
        }

        let mut c = p.take("sram")?;
        let line = c.line_of("size");
        let ram = c.number("size", 0x1_0000..=0x10_0000)?;
        c.finish()?;
        if !ram.is_power_of_two() {
            return error(line, "`size` must be a power of 2");
        }

        let mut c = p.take("lcd")?;
        let lcd_width = c.number("width", 1..=1024)?;
        let lcd_height = c.number("height", 8..=1024)?;
        c.choice("controller", &["pcd8544"])?;
        let mut two = |name, range| c.numbers(name, 2..=2, range).map(|two| [two[0], two[1]]);
        let (pixel_shape, border) = (two("pixel-shape", 1..=16)?, two("border", 0..=16)?.map(|n| n as usize));
        let mut colours = |name| {
            let two = c.numbers(name, 2..=2, 0..=0xFF_FFFF)?;
            Ok([two[0], two[1]].map(|rgb| [rgb >> 16, rgb >> 8, rgb].map(|part| part as u8)))
        };
        let colours = [colours("colours-lit")?, colours("colours-unlit")?];
        c.finish()?;

        let mut c = p.take("keypad")?;
        let mut lines = |name: &str| {
            let line = c.line_of(name);
            let lines = c.numbers(name, 1..=8, 0..=7)?;
            if lines.iter().fold(0u8, |all, l| all | 1 << l).count_ones() as usize != lines.len() {
                return error(line, format!("`{name}` must all be different"));
            }
            Ok(lines)
        };
        let (row_lines, column_lines) = (lines("row-lines")?, lines("column-lines")?);
        let count = row_lines.len() * column_lines.len();
        let keys_line = c.line_of("keys");
        let keys = c.texts("keys", count..=count)?;
        c.finish()?;

        let mut c = p.take("ccont")?;
        let power_key = c.texts("power-key", 1..=1)?.remove(0);
        let channels_line = c.line;
        let mut channel = |name| c.number(name, 0..=7).map(|n| n as usize);
        let channels = [channel("battery-voltage-channel")?, channel("battery-type-channel")?, channel("battery-temperature-channel")?];
        c.finish()?;
        if channels[0] == channels[1] || channels[0] == channels[2] || channels[1] == channels[2] {
            return error(channels_line, "the channels of the battery must be different");
        }
        // the power key may also sit in the matrix: one button can pull two lines, as the
        // red key of the 3410 does
        for (i, key) in keys.iter().enumerate() {
            if key.is_empty() {
                continue;
            }
            if !KEYS.contains(&&key[..]) {
                return error(keys_line, format!("Nemu does not know the key `{key}`. There are {}", KEYS.join(", ")));
            }
            if keys[..i].contains(key) {
                return error(keys_line, format!("there are two keys `{key}`"));
            }
        }
        if !KEYS.contains(&&power_key[..]) {
            return error(keys_line, format!("Nemu does not know the key `{power_key}`. There are {}", KEYS.join(", ")));
        }

        let mut c = p.take("battery")?;
        let mut adc = [0; 8];
        for (channel, name) in channels.into_iter().zip(["voltage-adc", "type-adc", "temperature-adc"]) {
            adc[channel] = c.number(name, 0..=0x3FF)? as u16;
        }
        c.finish()?;

        let mut c = p.take("buzzer")?;
        let line = c.line_of("response");
        let response = c.numbers("response", 4..=64, 0..=20_000)?;
        c.finish()?;
        let buzzer: Vec<_> = response.chunks_exact(2).map(|p| (p[0], p[1])).collect();
        if response.len() % 2 != 0 || buzzer[0].0 == 0 || !buzzer.is_sorted_by(|a, b| a.0 < b.0) || buzzer.iter().any(|p| p.1 > 200) {
            return error(line, "`response` needs pairs of a frequency, each higher than the last, and up to 200 dB");
        }

        let (model, name) = (p.model.clone(), p.name.clone());
        let firmware_links = std::mem::take(&mut p.firmware_links);
        p.finish()?;
        Ok(Board { model, name, firmware_links, version, dsp_reset_ready, dsp_ping_pong, dsp_rom, flash, flash_ids, flash_blocks, settings, ram, row_lines, column_lines, keys, power_key, adc, colours, pixel_shape, border, lcd_width, lcd_height, voltage_channel: channels[0], buzzer })
    }

    /// The size of the flash in bytes.
    pub fn flash_size(&self) -> usize {
        self.flash as usize
    }

    /// The size of the RAM in bytes.
    pub fn ram_size(&self) -> usize {
        self.ram as usize
    }

    /// It keeps MIDlet suites for its Applications menu, as the 3410 does.
    pub fn java(&self) -> bool {
        self.settings.size == 0x1390
    }

    /// It has a browser for WAP, which reaches its gateway by a call of data.
    pub fn wap(&self) -> bool {
        matches!(self.settings.size, 0x1390 | crate::settings::NHM6)
    }

    /// It can take the settings for that from a message. The 3330 ignores it \[H, 4.50\].
    pub fn takes_settings(&self) -> bool {
        self.settings.size == 0x1390
    }

    /// It has an editor for ringing tones. The 8210 has none; it takes them only in messages \[H, 5.31\].
    pub fn composer(&self) -> bool {
        self.settings.size != crate::settings::NSM3
    }

    /// How much of the flash belongs to the firmware. After it come the settings of the user.
    pub fn firmware_size(&self) -> usize {
        self.settings.start
    }

    /// Width and height of the display.
    pub fn display(&self) -> [usize; 2] {
        [self.lcd_width as usize, self.lcd_height as usize]
    }

    /// The key that switches the phone on and off.
    pub fn power_key(&self) -> &str {
        &self.power_key
    }

    /// The names of all keys, as in [`nemu_profile::KEYS`].
    pub fn key_names(&self) -> impl Iterator<Item = &str> {
        // The power key can also have its place among the others, as in the 3410.
        let power = (!self.keys.contains(&self.power_key)).then_some(&self.power_key);
        self.keys.iter().chain(power).map(String::as_str).filter(|name| !name.is_empty())
    }
}
