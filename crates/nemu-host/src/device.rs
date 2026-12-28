//! The battery, the charger and the signal of the device that Nemu runs on. All phones show them, unless their user
//! has chosen something else, see [`Shown`].

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::machine::AnyMachine;

static BATTERY: AtomicU8 = AtomicU8::new(100);
static SIGNAL: AtomicU8 = AtomicU8::new(FULL.1);
static CHARGER: AtomicBool = AtomicBool::new(false);
/// Percent and bars, what a phone has at first.
const FULL: (u8, u8) = (100, 4);

/// The battery in percent and the signal from 0 to 4 bars, and whether it is plugged in. Negative: not known, which
/// counts as full.
pub fn set_device(battery: i32, signal: i32, charger: bool) {
    let known = |value: i32, most: u8| if value < 0 { most } else { value.min(most.into()) as u8 };
    BATTERY.store(known(battery, FULL.0), Ordering::Relaxed);
    SIGNAL.store(known(signal, FULL.1), Ordering::Relaxed);
    CHARGER.store(charger, Ordering::Relaxed);
}

/// What the user has chosen for a phone instead of what the device has. `None` = as the device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub percent: Option<u8>,
    /// Comes before `percent`.
    pub millivolts: Option<u16>,
    /// Without it, 25.
    pub celsius: Option<i8>,
    pub charger: Option<bool>,
    pub bars: Option<u8>,
    /// Comes before `bars`.
    pub dbm: Option<i8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Battery {
    Percent(u8),
    Millivolts(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Signal {
    Bars(u8),
    Dbm(i8),
}

/// So weak that the phone loses its network. It finds it again by itself.
const NO_SIGNAL: i8 = -113;

/// What a phone is told about its battery and its signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shown {
    battery: Battery,
    celsius: i8,
    pub charger: bool,
    signal: Signal,
}

impl Shown {
    /// What a new machine has.
    pub const NEW: Self = Shown { battery: Battery::Percent(FULL.0), celsius: 25, charger: false, signal: Signal::Bars(FULL.1) };

    /// Now, for a phone with these choices.
    pub fn now(chosen: &Chosen) -> Self {
        #[cfg(target_os = "linux")]
        laptop::watch();
        Shown {
            battery: match (chosen.millivolts, chosen.percent) {
                (Some(millivolts), _) => Battery::Millivolts(millivolts),
                (None, percent) => Battery::Percent(percent.unwrap_or_else(|| BATTERY.load(Ordering::Relaxed))),
            },
            celsius: chosen.celsius.unwrap_or(Self::NEW.celsius),
            charger: chosen.charger.unwrap_or_else(|| CHARGER.load(Ordering::Relaxed)),
            signal: match (chosen.dbm, chosen.bars) {
                (Some(dbm), _) => Signal::Dbm(dbm),
                (None, Some(0)) => Signal::Dbm(NO_SIGNAL),
                (None, bars) => Signal::Bars(bars.unwrap_or_else(|| SIGNAL.load(Ordering::Relaxed))),
            },
        }
    }

    pub fn tell(&self, machine: &mut AnyMachine) {
        match self.battery {
            Battery::Percent(percent) => machine.set_battery(percent),
            Battery::Millivolts(millivolts) => machine.set_battery_voltage(millivolts),
        }
        let Some(machine) = machine.rap_mut() else { return };
        machine.set_battery_temperature(self.celsius);
        machine.set_charger(self.charger);
        match self.signal {
            Signal::Bars(bars) => machine.set_signal(bars),
            Signal::Dbm(dbm) => machine.set_signal_level(dbm),
        }
    }
}

/// A laptop's battery. Android tells apps in its own way, see [`set_device`].
#[cfg(target_os = "linux")]
mod laptop {
    use std::path::Path;
    use std::sync::Once;
    use std::time::Duration;

    /// In percent, if there is one, and whether it is plugged in. Those of mice and headsets do not count.
    pub fn battery(folder: &Path) -> Option<(i32, bool)> {
        let mut batteries = std::fs::read_dir(folder).ok()?.flatten();
        batteries.find_map(|battery| {
            let read = |name| std::fs::read_to_string(battery.path().join(name)).unwrap_or_default();
            let its_own = read("type").trim() == "Battery" && read("scope").trim() != "Device";
            let charger = ["Charging", "Not charging", "Full"].contains(&read("status").trim());
            read("capacity").trim().parse().ok().filter(|_| its_own).map(|percent| (percent, charger))
        })
    }

    /// Some batteries answer slowly, so this has a thread of its own. None without a battery.
    pub fn watch() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let _ = std::thread::Builder::new().name("nemu-battery".into()).spawn(|| {
                while let Some((percent, charger)) = battery(Path::new("/sys/class/power_supply")) {
                    super::set_device(percent, -1, charger);
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
        });
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_laptop_counts_and_its_mouse_does_not() {
        let folder = std::env::temp_dir().join(format!("nemu-power-{}", std::process::id()));
        let add = |name: &str, files: &[(&str, &str)]| {
            fs::create_dir_all(folder.join(name)).unwrap();
            files.iter().for_each(|(file, text)| fs::write(folder.join(name).join(file), text).unwrap());
        };
        add("AC", &[("type", "Mains\n")]);
        add("hidpp_battery_0", &[("type", "Battery\n"), ("scope", "Device\n"), ("capacity", "15\n")]);
        assert_eq!(laptop::battery(&folder), None);
        add("BAT0", &[("type", "Battery\n"), ("capacity", "62\n"), ("status", "Discharging\n")]);
        assert_eq!(laptop::battery(&folder), Some((62, false)));
        add("BAT0", &[("status", "Not charging\n")]);
        assert_eq!(laptop::battery(&folder), Some((62, true)));
        fs::remove_dir_all(&folder).unwrap();
    }
}
