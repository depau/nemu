//! How fast the phone's processor runs. Its clock should stay true, so on a device that
//! cannot keep up the processor gets slower instead, down to [`LEAST`]. With [`NO_LIMIT`]
//! it runs as fast as the device can.

use std::time::Duration;

use nemu_family_rap::CPU_HZ;

/// In percent of a real phone. Slower than this, the clock has to lag: the phone's
/// watchdog may not wait that long.
const LEAST: f64 = 50.0;
/// A target from here on is no limit.
pub const NO_LIMIT: u32 = 1000;
/// The target while the phone starts: 100 %, and nobody waits, so the clock may lag.
/// Slowed down in the first second of its first start, the phone hangs for good.
pub const STARTING: u32 = 0;

/// Decides once in this much time.
const WINDOW: Duration = Duration::from_millis(200);
/// The part of the time that the machine should take at most, and how far off is all right.
const AIM: f64 = 0.97;
const BAND: f64 = 0.05;

pub struct Governor {
    pub percent: u32,
    /// What this device can do, in percent; the average over about 100 ms of work.
    able: f64,
    /// In this window: the time that the machine took, and the phone's time.
    took: Duration,
    covered: Duration,
}

/// The phone's cycles as time.
fn time(cycles: u64) -> Duration {
    Duration::from_nanos((u128::from(cycles) * 1_000_000_000 / CPU_HZ) as u64)
}

impl Governor {
    pub fn new() -> Self {
        Self { percent: 100, able: 100.0, took: Duration::ZERO, covered: Duration::ZERO }
    }

    /// A slice of `cycles` has executed `work` instructions, without those that were skipped
    /// while the phone waited, and took `took`. True if `percent` has changed.
    pub fn slice(&mut self, cycles: u64, work: u64, took: Duration, target: u32) -> bool {
        // A slice that mostly waited says nothing about the device.
        if work > cycles / 10 {
            let able = time(work).as_secs_f64() / took.as_secs_f64().max(1e-9) * 100.0;
            self.able += (able - self.able) * (took.as_secs_f64() / 0.1).min(1.0);
        }
        if target == STARTING {
            (self.took, self.covered) = (Duration::ZERO, Duration::ZERO);
            return std::mem::replace(&mut self.percent, 100) != 100;
        }
        self.took += took;
        self.covered += time(cycles);
        let most = if target >= NO_LIMIT { self.able.clamp(100.0, f64::from(NO_LIMIT)) } else { f64::from(target) };
        let mut percent = f64::from(self.percent).min(most);
        if self.took.max(self.covered) >= WINDOW {
            let load = self.took.as_secs_f64() / self.covered.as_secs_f64().max(1e-9);
            (self.took, self.covered) = (Duration::ZERO, Duration::ZERO);
            if (load - AIM).abs() > BAND {
                percent = (percent * AIM / load.max(0.01)).clamp(LEAST.min(most), most);
            }
        }
        let percent = percent.round() as u32;
        std::mem::replace(&mut self.percent, percent) != percent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a phone that is busy for the part `busy` of its time on a device that can do
    /// `able` percent, for 3 s. Returns the speeds in the last second.
    fn run(governor: &mut Governor, target: u32, able: f64, busy: f64) -> Vec<u32> {
        let cycles = 768_000;
        (0..900)
            .map(|_| {
                let work = (cycles as f64 * f64::from(governor.percent) / 100.0 * busy) as u64;
                governor.slice(cycles, work, time(work).mul_f64(100.0 / able), target);
                governor.percent
            })
            .skip(600)
            .collect()
    }

    #[test]
    fn the_processor_follows_the_target_and_the_device() {
        // (target, what the device can do, how busy the phone is, expected)
        for (target, able, busy, expected) in [
            (100, 400.0, 1.0, 100..=100),
            (50, 400.0, 1.0, 50..=50),
            (200, 400.0, 1.0, 200..=200),
            (100, 60.0, 1.0, 55..=61),
            (100, 60.0, 0.1, 100..=100),
            (100, 30.0, 1.0, 50..=50),
            (NO_LIMIT, 300.0, 1.0, 275..=305),
            (NO_LIMIT, 60.0, 1.0, 55..=61),
            (STARTING, 60.0, 1.0, 100..=100),
        ] {
            let speeds = run(&mut Governor::new(), target, able, busy);
            assert!(speeds.iter().all(|s| expected.contains(s)), "{target} {able} {busy}: {speeds:?}");
        }
    }

    #[test]
    fn it_recovers_after_a_heavy_phase() {
        let mut governor = Governor::new();
        run(&mut governor, 100, 60.0, 1.0);
        assert_eq!(run(&mut governor, 100, 200.0, 1.0)[0], 100);
        run(&mut governor, NO_LIMIT, 200.0, 0.0);
        assert!(governor.percent <= 210, "waiting says nothing about the device: {}", governor.percent);
    }
}
