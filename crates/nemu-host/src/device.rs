//! The battery and the signal of the device that Nemu runs on. All phones show them.

use std::sync::atomic::{AtomicU8, Ordering};

static BATTERY: AtomicU8 = AtomicU8::new(100);
static SIGNAL: AtomicU8 = AtomicU8::new(FULL.1);
/// Percent and bars, what a phone has at first.
pub(crate) const FULL: (u8, u8) = (100, 4);

/// The battery in percent and the signal from 0 to 4 bars. Negative: not known, which counts as
/// full.
pub fn set_device(battery: i32, signal: i32) {
    let known = |value: i32, most: u8| if value < 0 { most } else { value.min(most.into()) as u8 };
    BATTERY.store(known(battery, FULL.0), Ordering::Relaxed);
    SIGNAL.store(known(signal, FULL.1), Ordering::Relaxed);
}

pub(crate) fn levels() -> (u8, u8) {
    #[cfg(target_os = "linux")]
    laptop::watch();
    (BATTERY.load(Ordering::Relaxed), SIGNAL.load(Ordering::Relaxed))
}

/// A laptop's battery. Android tells apps in its own way, see [`set_device`].
#[cfg(target_os = "linux")]
mod laptop {
    use std::path::Path;
    use std::sync::Once;
    use std::time::Duration;

    /// In percent, if there is one. Those of mice and headsets do not count.
    pub fn battery(folder: &Path) -> Option<i32> {
        let mut batteries = std::fs::read_dir(folder).ok()?.flatten();
        batteries.find_map(|battery| {
            let read = |name| std::fs::read_to_string(battery.path().join(name)).unwrap_or_default();
            let its_own = read("type").trim() == "Battery" && read("scope").trim() != "Device";
            read("capacity").trim().parse().ok().filter(|_| its_own)
        })
    }

    /// Some batteries answer slowly, so this has a thread of its own. None without a battery.
    pub fn watch() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let _ = std::thread::Builder::new().name("nemu-battery".into()).spawn(|| {
                while let Some(percent) = battery(Path::new("/sys/class/power_supply")) {
                    super::set_device(percent, -1);
                    std::thread::sleep(Duration::from_secs(60));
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
        add("BAT0", &[("type", "Battery\n"), ("capacity", "62\n")]);
        assert_eq!(laptop::battery(&folder), Some(62));
        fs::remove_dir_all(&folder).unwrap();
    }
}
