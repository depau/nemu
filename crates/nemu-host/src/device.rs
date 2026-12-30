//! The battery, the charger and the signal of the device that Nemu runs on. All phones show them, unless their user
//! has chosen something else, see [`Shown`].

use std::sync::atomic::{AtomicBool, AtomicI8, Ordering};

use crate::machine::AnyMachine;

#[cfg(target_os = "linux")]
mod headphones;

/// Both -1 while it is not known.
static BATTERY: AtomicI8 = AtomicI8::new(-1);
static SIGNAL: AtomicI8 = AtomicI8::new(-1);
static CHARGER: AtomicBool = AtomicBool::new(false);
/// -1 when the system cannot tell.
static HEADSET: AtomicI8 = AtomicI8::new(-1);
/// Percent and bars, what a phone has at first.
const FULL: (u8, u8) = (100, 4);

/// The battery in percent and the signal from 0 to 4 bars, and whether it is plugged in. Negative: not known, which
/// counts as full.
pub fn set_device(battery: i32, signal: i32, charger: bool, headset: Option<bool>) {
    BATTERY.store(battery.clamp(-1, FULL.0.into()) as i8, Ordering::Relaxed);
    SIGNAL.store(signal.clamp(-1, FULL.1.into()) as i8, Ordering::Relaxed);
    CHARGER.store(charger, Ordering::Relaxed);
    set_device_headset(headset);
}

/// Whether this device plays through headphones. `None` when the system cannot tell.
pub fn set_device_headset(headset: Option<bool>) {
    HEADSET.store(headset.map_or(-1, i8::from), Ordering::Relaxed);
}

/// What this device has now, as [`set_device`] takes it. `None` = not known.
pub fn device() -> (Option<u8>, Option<u8>, bool, Option<bool>) {
    #[cfg(target_os = "linux")]
    {
        laptop::watch();
        headphones::watch();
    }
    let known = |value: &AtomicI8| value.load(Ordering::Relaxed).try_into().ok();
    let headset = match HEADSET.load(Ordering::Relaxed) {
        -1 => None,
        value => Some(value != 0),
    };
    (known(&BATTERY), known(&SIGNAL), CHARGER.load(Ordering::Relaxed), headset)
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
    /// A headset is in the phone. `None` follows this device.
    pub headset: Option<bool>,
    pub bars: Option<u8>,
    /// Comes before `bars`.
    pub dbm: Option<i8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Battery {
    Percent(u8),
    Millivolts(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Signal {
    Bars(u8),
    Dbm(i8),
}

/// So weak that the phone loses its network. It finds it again by itself.
const NO_SIGNAL: i8 = -113;

/// What a phone is told about its battery and its signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Shown {
    battery: Battery,
    celsius: i8,
    pub charger: bool,
    headset: bool,
    signal: Signal,
}

#[cfg(test)]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Battery>().unwrap();
    tracer.trace_simple_type::<Signal>().unwrap();
}

impl Shown {
    /// What a new machine has.
    pub const NEW: Self = Shown { battery: Battery::Percent(FULL.0), celsius: 25, charger: false, headset: false, signal: Signal::Bars(FULL.1) };

    /// Now, for a phone with these choices.
    pub fn now(chosen: &Chosen) -> Self {
        Self::with_device(chosen, device())
    }

    fn with_device(chosen: &Chosen, (percent, bars, charger, headset): (Option<u8>, Option<u8>, bool, Option<bool>)) -> Self {
        Shown {
            battery: match (chosen.millivolts, chosen.percent) {
                (Some(millivolts), _) => Battery::Millivolts(millivolts),
                (None, chosen) => Battery::Percent(chosen.or(percent).unwrap_or(FULL.0)),
            },
            celsius: chosen.celsius.unwrap_or(Self::NEW.celsius),
            charger: chosen.charger.unwrap_or(charger),
            headset: chosen.headset.or(headset).unwrap_or(false),
            signal: match (chosen.dbm, chosen.bars) {
                (Some(dbm), _) => Signal::Dbm(dbm),
                (None, Some(0)) => Signal::Dbm(NO_SIGNAL),
                (None, chosen) => Signal::Bars(chosen.or(bars).unwrap_or(FULL.1)),
            },
        }
    }

    pub fn tell(&self, machine: &mut AnyMachine) {
        match self.battery {
            Battery::Percent(percent) => machine.set_battery(percent),
            Battery::Millivolts(millivolts) => machine.set_battery_voltage(millivolts),
        }
        machine.set_charger(self.charger);
        let Some(machine) = machine.rap_mut() else { return };
        machine.set_battery_temperature(self.celsius);
        machine.set_headset(self.headset, false);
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
                    super::BATTERY.store(percent.clamp(-1, 100) as i8, super::Ordering::Relaxed);
                    super::CHARGER.store(charger, super::Ordering::Relaxed);
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
        });
    }
}

#[cfg(test)]
mod headset_tests {
    use super::*;

    #[test]
    fn only_a_following_phone_changes_when_the_device_changes() {
        let auto = Chosen::default();
        let plugged = Chosen { headset: Some(true), ..auto };
        let unplugged = Chosen { headset: Some(false), ..auto };
        let shown = |chosen: &Chosen, headset| Shown::with_device(chosen, (None, None, false, headset));
        let before = shown(&auto, Some(false));
        let after = shown(&auto, Some(true));
        assert!(!before.headset && after.headset);
        assert_ne!(before, after); // The running phone sends every changed Shown to its machine.
        for device in [None, Some(false), Some(true)] {
            assert!(shown(&plugged, device).headset);
            assert!(!shown(&unplugged, device).headset);
        }
        assert!(!shown(&auto, None).headset);
        assert_eq!(before, shown(&auto, Some(false)));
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
