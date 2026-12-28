//! Plays the sound of open phones on a computer, and lets them hear its microphone.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nemu_host::{Phone, State};

use crate::microphone::Microphone;

// It moves here when nemu-desktop goes.
#[path = "../../nemu-desktop/src/sound.rs"]
mod sound;

/// After no device was found.
const RETRY: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Player {
    stop: AtomicBool,
    silent: AtomicBool,
    /// Its phone listens to its microphone.
    listens: AtomicBool,
}

/// The phone whose key was pressed last.
static USED: AtomicI64 = AtomicI64::new(0);

/// A key of this phone was pressed. Two phones that both listen, in a call with each other, have only one microphone:
/// this one hears it now.
pub fn use_phone(handle: i64) {
    USED.store(handle, Ordering::Relaxed);
}

static PLAYERS: LazyLock<Mutex<HashMap<i64, Arc<Player>>>> = LazyLock::new(Mutex::default);

/// Play the sound of this phone until it is closed, or stop that.
pub fn play(handle: i64, phone: Arc<Phone>, on: bool) {
    let mut players = PLAYERS.lock().unwrap();
    if !on {
        if let Some(player) = players.remove(&handle) {
            player.stop.store(true, Ordering::Relaxed);
            phone.wake();
        }
        return;
    }
    players.entry(handle).or_insert_with(|| {
        let player = Arc::new(Player::default());
        let its = player.clone();
        // A thread, because a stream must stay in one on some systems.
        thread::spawn(move || {
            run(handle, &its, &phone);
            PLAYERS.lock().unwrap().retain(|_, p| !Arc::ptr_eq(p, &its));
        });
        player
    });
}

/// It should play, but there is no device.
pub fn silent(handle: i64) -> bool {
    PLAYERS.lock().unwrap().get(&handle).is_some_and(|p| p.silent.load(Ordering::Relaxed))
}

fn run(handle: i64, player: &Player, phone: &Arc<Phone>) {
    // It has failed since the phone began to listen.
    let (mut microphone, mut deaf) = (None::<Microphone>, false);
    let (mut output, mut again, mut seen) = (None::<sound::Sound>, Instant::now(), 0);
    while !player.stop.load(Ordering::Relaxed) {
        if output.as_ref().is_none_or(|o| o.lost()) && Instant::now() >= again {
            again = Instant::now() + RETRY;
            output = sound::Sound::new(phone.mixer()).inspect_err(|e| eprintln!("sound: {e}")).ok();
            if player.silent.swap(output.is_none(), Ordering::Relaxed) != output.is_none() {
                phone.wake();
            }
        }
        if let Some(output) = &mut output {
            output.play(phone.with_status(|s| s.state.awake() || s.state == State::Starting));
        }
        // Only while the phone listens: the system shows its user that somebody does.
        let mut listens = phone.with_status(|s| s.wants_microphone);
        player.listens.store(listens, Ordering::Relaxed);
        let used = USED.load(Ordering::Relaxed);
        listens &= used == handle || !PLAYERS.lock().unwrap().get(&used).is_some_and(|p| p.listens.load(Ordering::Relaxed));
        deaf &= listens;
        if !listens || microphone.as_ref().is_some_and(Microphone::lost) {
            deaf |= listens;
            microphone = None;
        } else if microphone.is_none() && !deaf {
            microphone = Microphone::new(phone.clone()).inspect_err(|e| eprintln!("microphone: {e}")).ok();
            deaf = microphone.is_none();
        }
        match phone.wait_for_change(seen, Duration::from_secs(1)) {
            Some(count) => seen = count,
            None => return,
        }
    }
}
