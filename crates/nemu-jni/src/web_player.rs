//! Plays the sound of a phone in a web page: a thread fills a ring in shared memory, and `web/sound.js` empties it.

use std::sync::atomic::{AtomicI16, AtomicI64, AtomicU32, Ordering::Relaxed, Ordering::Acquire, Ordering::Release};
use std::sync::Arc;
use std::time::Duration;

use nemu_host::Phone;

/// Pairs of samples at 48 kHz, a power of two.
const SIZE: usize = 8192;
/// So many wait there, 40 ms: the page takes 128 at a time, and a thread may be late.
const FULL: u32 = 1920;

#[repr(C)]
struct Ring {
    /// How many pairs have come and gone in all. They wrap around.
    put: AtomicU32,
    taken: AtomicU32,
    samples: [AtomicI16; 2 * SIZE],
}

static RING: Ring = Ring { put: AtomicU32::new(0), taken: AtomicU32::new(0), samples: [const { AtomicI16::new(0) }; 2 * SIZE] };

/// The phone that is heard, or 0.
static PLAYS: AtomicI64 = AtomicI64::new(0);

#[unsafe(no_mangle)]
extern "C" fn nemu_ring() -> *const Ring {
    &RING
}

pub fn use_phone(_: i64) {}

pub fn silent(_: i64) -> bool {
    false
}

/// Play the sound of this phone, instead of that of another, until it is closed, or stop that.
pub fn play(handle: i64, phone: Arc<Phone>, on: bool) {
    let before = if on { PLAYS.swap(handle, Relaxed) } else { PLAYS.compare_exchange(handle, 0, Relaxed, Relaxed).unwrap_or(0) };
    if !on || before == handle {
        return;
    }
    std::thread::spawn(move || {
        let (mut samples, mut seen) = ([0; 480], 0);
        while PLAYS.load(Relaxed) == handle {
            let put = RING.put.load(Relaxed);
            if put.wrapping_sub(RING.taken.load(Acquire)) >= FULL {
                std::thread::sleep(Duration::from_millis(4));
                // It says when the phone is closed.
                match phone.wait_for_change(seen, Duration::ZERO) {
                    Some(count) => seen = count,
                    None => break,
                }
                continue;
            }
            phone.mixer().lock().unwrap().render(&mut samples, 48_000.0);
            for (i, sample) in samples.iter().enumerate() {
                RING.samples[(2 * put as usize + i) % (2 * SIZE)].store(*sample, Relaxed);
            }
            RING.put.store(put.wrapping_add(samples.len() as u32 / 2), Release);
        }
    });
}
