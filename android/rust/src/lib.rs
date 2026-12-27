//! JNI surface of nemu for Android. One native thread owns the machine; the
//! activity sends key events and drive ticks over a channel and reads the
//! frame through a shared buffer.
//!
//! The firmware files are embedded in the APK as assets (see `build.sh`); the
//! saved phone state (flash + clock) lives in the app's data dir and survives
//! restarts, like `target/rm561__09.98-state-*` on the host; [`save`] says how
//! it is written. The boot opts in
//! to nemu's synthetic DRM key, exactly as the host example does; those files
//! ship inside the APK and are never sent anywhere.

use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use jni::objects::{JClass, JPrimitiveArray, ReleaseMode, JString};
use jni::sys::{jboolean, jint, jlong, jbyte, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use nemu_family_rap::{
    bootinfo::{rm561_boot_info, RM561_TAGS},
    keypad::Key,
    nor_from_fpsx, RapMachine, NOR_SIZE,
};
use nemu_cpu_arm926::{uc_error, RegisterARM};
use nemu_firmware::load_fpsx;

/// IRAM (tag 5) and SDRAM (tag 4), as the host example has them.
const RAM: [(u32, u32); 2] = [(0x0800_0000, 0x10_0000), (0x1800_0000, 0x0200_0000)];
const FRAME_BYTES: usize = nemu_family_rap::lcd::WIDTH * nemu_family_rap::lcd::HEIGHT * 3;

/// What the panel shows, for `Nemu.display`: no picture yet, a picture, or nothing
/// because the firmware switched it off to save power.
const DARK: u8 = 0;
const LIT: u8 = 1;
const ASLEEP: u8 = 2;

/// Where mcusw 09.98 sends a command (r0) to the panel \[M\].
// ponytail: an address of this one firmware, like the boot info and OFF_LOOP; belongs into
// LcdState and the machine's events once the core reports both.
const LCD_COMMAND: u64 = 0xF021_FA9C;
const DISPLAY_OFF: u64 = 0x28;
const DISPLAY_ON: u64 = 0x29;

/// The two instructions the firmware loops in after it has switched the power off; r4 is 1
/// in the variant that waits for the power key (docs/research/2026-12-27-rm561-endkey.md).
const OFF_LOOP: [u32; 2] = [0xF029_A288, 0xF029_A28A];

/// What `Nemu.drive` returns instead of the icount.
const NO_MACHINE: jlong = -1;
const CRASHED: jlong = -2;
const POWERED_OFF: jlong = -3;

/// What the machine thread does. It ends when the last sender is gone.
enum Order {
    Key(i32, bool),
    /// Run this many instructions, then post the frame back.
    Slice(jlong, Sender<jlong>),
    /// Save the phone and go on.
    Save(Sender<Result<(), String>>),
}

struct Thread {
    tx: Sender<Order>,
    /// The display the machine last finished drawing.
    frame: Arc<Mutex<Vec<u8>>>,
    /// [`DARK`], [`LIT`] or [`ASLEEP`].
    display: Arc<AtomicU8>,
    handle: JoinHandle<()>,
}

static THREAD: Mutex<Option<Thread>> = Mutex::new(None);

/// The keypad in the order the activity numbers its buttons: soft-left, call,
/// the digits with up/down/left/right among them, soft-right, centre, then
/// *, 2 and #. That is the whole matrix; the end key is not in it.
const KEYS: [Key; 20] = [
    Key::SOFT_LEFT, Key::SEND, Key::digit(1), Key::UP, Key::digit(3),
    Key::LEFT, Key::digit(4), Key::digit(5), Key::digit(6), Key::RIGHT,
    Key::SOFT_RIGHT, Key::CENTRE, Key::digit(0), Key::digit(7), Key::digit(8),
    Key::DOWN, Key::digit(9),
    Key(17), Key::digit(2), Key(19),
];

/// The shortest press, 100 ms of the phone's time as in the host example. A tap
/// is over sooner than that when the machine runs slower than the phone.
const KEY_HOLD: u64 = 23_500_000;

/// Flash erase blocks, the unit of change detection.
const BLOCK: usize = 0x2_0000;

/// One hash for each block of the flash. Another hash function in a later build only
/// costs one save that was not needed.
fn block_hashes(flash: &[u8]) -> Vec<u8> {
    flash
        .chunks(BLOCK)
        .flat_map(|block| {
            let mut h = DefaultHasher::new();
            block.hash(&mut h);
            h.finish().to_le_bytes()
        })
        .collect()
}

/// Write the files into a new directory, move the old one aside, put the new one in its
/// place. Every step leaves one complete save; `Storage.recover` in the app finishes what a
/// kill interrupted. `nor.hashes` tells the next save whether the flash has changed. If it
/// has not, only the clock is written, or the phone's clock would go back at the next start.
fn save(flash: &[u8], rtc: [u16; 4], dir: &Path) -> io::Result<()> {
    let write = |path: &Path, bytes: &[u8]| {
        let mut file = File::create(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    };
    let (hashes, rtc) = (block_hashes(flash), rtc.map(u16::to_le_bytes));
    if fs::read(dir.join("nor.hashes")).is_ok_and(|saved| saved == hashes) {
        let part = dir.join("rtc.part");
        write(&part, rtc.as_flattened())?;
        return fs::rename(part, dir.join("rtc.bin"));
    }
    let (new, old) = (dir.with_extension("new"), dir.with_extension("old"));
    let _ = fs::remove_dir_all(&new);
    let written = (|| {
        fs::create_dir(&new)?;
        for (name, bytes) in [("nor.bin", flash), ("rtc.bin", rtc.as_flattened()), ("nor.hashes", &hashes)] {
            write(&new.join(name), bytes)?;
        }
        File::open(&new)?.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_dir_all(&new); // gives the space back
        return Err(e);
    }
    if dir.exists() {
        let _ = fs::remove_dir_all(&old);
        fs::rename(dir, &old)?;
    }
    if let Err(e) = fs::rename(&new, dir) {
        let _ = fs::rename(&old, dir);
        return Err(e);
    }
    if let Some(parent) = dir.parent() {
        File::open(parent)?.sync_all()?;
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

/// The reason in words that fit behind "Could not save: ".
fn reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "not enough space on this device".into(),
        io::ErrorKind::PermissionDenied => "nemu may not write to its storage".into(),
        _ => e.to_string(),
    }
}

/// The flash of a first boot, from the firmware files.
fn first_flash(dir: &Path) -> Result<Rc<[u8]>, String> {
    let mut images = Vec::new();
    for name in ["rm561__09.98.mcusw", "rm561__09.98.ppm_mh", "rm561__09.98.image_mh_blac"] {
        let p = dir.join(name);
        let bytes = fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        images.push(load_fpsx(&bytes).map_err(|e| format!("{}: {e}", p.display()))?);
    }
    nor_from_fpsx(&images).map_err(|e| e.to_string())
}

fn start_machine(dir: PathBuf, state: PathBuf) -> Result<Thread, String> {
    // A saved flash wins; a first boot starts from the pristine image.
    let nor = match fs::read(state.join("nor.bin")) {
        Ok(saved) if saved.len() == NOR_SIZE => saved.into(),
        _ => first_flash(&dir)?,
    };

    let mut machine = RapMachine::new(nor, &RAM);
    if let Ok(b) = fs::read(state.join("rtc.bin")) {
        if b.len() == 8 {
            machine.cbus.lock().unwrap().set_rtc(std::array::from_fn(|i| {
                u16::from_le_bytes([b[2 * i], b[2 * i + 1]])
            }));
        }
    }
    // As the host example: the boot needs a DRM key in group 24; nemu's own
    // synthetic one, opt-in there and the only one this app knows.
    machine.synthetic_drm_key = true;
    machine.cpu.idle_skip = true;
    let display = Arc::new(AtomicU8::new(DARK));
    // The first LIT comes from `machine_loop`: the panel is on long before there is a picture.
    let panel = display.clone();
    machine
        .cpu
        .add_code_hook(LCD_COMMAND, LCD_COMMAND, move |cpu, _, _| {
            let next = match cpu.reg_read(RegisterARM::R0) {
                Ok(DISPLAY_ON) => LIT,
                Ok(DISPLAY_OFF) => ASLEEP,
                _ => return,
            };
            if panel.load(Ordering::Relaxed) != DARK {
                panel.store(next, Ordering::Relaxed);
            }
        })
        .map_err(|e| format!("{e:?}"))?;
    for (addr, data) in rm561_boot_info() {
        machine.write_ram(addr, &data);
    }
    let _ = machine.reg_write(68, RM561_TAGS);

    let (tx, rx) = mpsc::channel::<Order>();
    let frame = Arc::new(Mutex::new(vec![0; FRAME_BYTES]));
    let (frame_out, panel) = (frame.clone(), display.clone());
    let machine = SendMachine(machine);
    let handle = std::thread::spawn(move || {
        machine_loop(machine, state, rx, frame_out, panel)
    });

    Ok(Thread { tx, frame, display, handle })
}

/// The machine's guts are Rc/RefCell, so RapMachine is not Send. It moves
/// into the spawned thread exactly once, never crosses a thread again (every
/// other access travels through the channel), and is dropped on its own
/// thread when that ends. That makes the forced Send sound.
struct SendMachine(RapMachine);
unsafe impl Send for SendMachine {}

/// The phone has started by then, 9 s of its time, whatever it shows.
const STARTED_BY: u64 = 2_100_000_000;

/// While it starts, the firmware shows a logo for a moment and then white for 4 s. The first
/// screen after that, the question about the SIM card, is mostly grey.
fn is_picture(frame: &[u8]) -> bool {
    frame.iter().filter(|&&b| b != 0 && b != 0xFF).count() > frame.len() / 4
}

/// The CPU takes a count of 0 for "no limit", which would move a paused phone.
fn run(machine: &mut RapMachine, count: u64) -> Result<(), uc_error> {
    if count == 0 {
        return Ok(());
    }
    machine.run(count as usize)
}

fn machine_loop(
    machine: SendMachine,
    state: PathBuf,
    rx: std::sync::mpsc::Receiver<Order>,
    frame_out: Arc<Mutex<Vec<u8>>>,
    display: Arc<AtomicU8>,
) {
    let mut machine = machine.0;
    let mut pressed = [0; KEYS.len()];
    loop {
        let Ok(order) = rx.recv() else { return };
        match order {
            Order::Key(code, down) => {
                let Some(i) = usize::try_from(code).ok().filter(|&i| i < KEYS.len()) else { continue };
                if down {
                    pressed[i] = machine.cpu.icount;
                } else {
                    let left = (pressed[i] + KEY_HOLD).saturating_sub(machine.cpu.icount);
                    // an error here comes back in the next slice
                    let _ = run(&mut machine, left);
                }
                machine.set_key(KEYS[i], down);
            }
            Order::Slice(count, reply) => {
                let result = if let Err(e) = run(&mut machine, count.max(0) as u64) {
                    rust_log(&format!("the machine stopped: {e:?} at pc 0x{:08X}", machine.pc()));
                    CRASHED
                } else if OFF_LOOP.contains(&machine.pc()) && machine.cpu.reg_read(RegisterARM::R4) != Ok(1) {
                    POWERED_OFF
                } else {
                    let lcd = machine.lcd.lock().unwrap();
                    if display.load(Ordering::Relaxed) == DARK
                        && (machine.cpu.icount > STARTED_BY || is_picture(&lcd.frame))
                    {
                        display.store(LIT, Ordering::Relaxed);
                    }
                    frame_out.lock().unwrap().copy_from_slice(&lcd.frame);
                    machine.cpu.icount as jlong
                };
                let _ = reply.send(result);
            }
            Order::Save(reply) => {
                let rtc = machine.cbus.lock().unwrap().rtc();
                let _ = reply.send(save(&machine.flash(), rtc, &state).map_err(|e| {
                    rust_log(&format!("save: {e}"));
                    reason(&e)
                }));
            }
        }
    }
}

/// The error for Java, or null.
fn error_string(env: &JNIEnv, result: Result<(), String>) -> jstring {
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(e) => env.new_string(e).map_or(std::ptr::null_mut(), |s| s.into_raw()),
    }
}

/// An order for the machine thread, without holding THREAD while it runs: the UI thread
/// needs that for keys and frames. `None` if there is no machine or its thread died.
fn ask<T>(order: impl FnOnce(Sender<T>) -> Order) -> Option<T> {
    let orders = THREAD.lock().unwrap().as_ref()?.tx.clone();
    let (tx, rx) = mpsc::channel();
    orders.send(order(tx)).ok()?;
    rx.recv().ok()
}

/// Load the firmware or the saved phone and start the machine thread. Returns the error, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_start(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    state_dir: JString,
) -> jstring {
    if THREAD.lock().unwrap().is_some() {
        return std::ptr::null_mut();
    }
    let files: String = env.get_string(&files_dir).unwrap().into();
    let state: String = env.get_string(&state_dir).unwrap().into();
    let started = start_machine(PathBuf::from(files), PathBuf::from(state)).map(|t| {
        *THREAD.lock().unwrap() = Some(t);
    });
    error_string(&env, started)
}

/// Is this file firmware? Returns what is wrong with it, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_check(mut env: JNIEnv, _class: JClass, path: JString) -> jstring {
    let path: String = env.get_string(&path).unwrap().into();
    let checked = fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| load_fpsx(&bytes).map(|_| ()).map_err(|e| e.to_string()));
    error_string(&env, checked)
}

/// The tests run on the host.
#[cfg(not(target_os = "android"))]
fn rust_log(message: &str) {
    eprintln!("{message}");
}

/// Android drops stderr, so this goes to logcat, tag "nemu".
#[cfg(target_os = "android")]
fn rust_log(message: &str) {
    use std::ffi::{c_char, c_int, CString};
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    const ERROR: c_int = 6;
    let text = CString::new(message).unwrap_or_default();
    unsafe { __android_log_write(ERROR, c"nemu".as_ptr(), text.as_ptr()) };
}

/// Press or release key `code`; the activity decides how long it stays down.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_key(_env: JNIEnv, _class: JClass, code: jint, down: jboolean) {
    if let Some(t) = &*THREAD.lock().unwrap() {
        let _ = t.tx.send(Order::Key(code, down == JNI_TRUE));
    }
}

/// Run `count` instructions, then publish the frame. Returns the icount, or a negative
/// number: [`NO_MACHINE`], [`CRASHED`], [`POWERED_OFF`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_drive(_env: JNIEnv, _class: JClass, count: jlong) -> jlong {
    ask(|reply| Order::Slice(count, reply)).unwrap_or(NO_MACHINE)
}

/// [`DARK`], [`LIT`] or [`ASLEEP`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_display(_env: JNIEnv, _class: JClass) -> jint {
    THREAD.lock().unwrap().as_ref().map_or(DARK, |t| t.display.load(Ordering::Relaxed)).into()
}

/// Copy the latest frame into `out` (240*320*3 bytes). False if the display is dark.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_frame(
    mut env: JNIEnv,
    _class: JClass,
    out: JPrimitiveArray<jbyte>,
) -> jboolean {
    let thread = THREAD.lock().unwrap();
    let Some(t) = thread.as_ref().filter(|t| t.display.load(Ordering::Relaxed) == LIT) else {
        return JNI_FALSE;
    };
    let frame = t.frame.lock().unwrap().clone();
    let Ok(elements) = (unsafe {
        env.get_array_elements(&out, ReleaseMode::CopyBack)
    }) else {
        return JNI_FALSE;
    };
    let n = frame.len().min(elements.len());
    unsafe { std::ptr::copy_nonoverlapping(frame.as_ptr(), elements.as_ptr() as *mut u8, n) };
    JNI_TRUE
}

/// Save the phone and let it go on. Returns the error, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_save(env: JNIEnv, _class: JClass) -> jstring {
    error_string(&env, save_running())
}

fn save_running() -> Result<(), String> {
    ask(Order::Save).unwrap_or_else(|| Err("the phone has crashed".into()))
}

/// End the machine, after saving it if `keep`. If that fails, the machine stays and the
/// error is returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_stop(env: JNIEnv, _class: JClass, keep: jboolean) -> jstring {
    if keep == JNI_TRUE {
        if let Err(e) = save_running() {
            return error_string(&env, Err(e));
        }
    }
    let thread = THREAD.lock().unwrap().take();
    if let Some(Thread { tx, handle, .. }) = thread {
        drop(tx);
        let _ = handle.join();
    }
    std::ptr::null_mut()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_replaces_the_old_one_or_leaves_it() {
        let root = std::env::temp_dir().join(format!("nemu-save-{}", std::process::id()));
        let dir = root.join("app_state");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("nor.bin"), b"from the app").unwrap();
        let mut flash = vec![0xFF; 2 * BLOCK];

        save(&flash, [1, 2, 3, 4], &dir).unwrap();
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap(), flash);
        assert_eq!(fs::read(dir.join("rtc.bin")).unwrap(), [1, 0, 2, 0, 3, 0, 4, 0]);

        // The same flash: only the clock is written.
        fs::write(dir.join("nor.bin"), b"untouched").unwrap();
        save(&flash, [9; 4], &dir).unwrap();
        assert_eq!(fs::read(dir.join("rtc.bin")).unwrap()[0], 9);
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap(), b"untouched");

        // The new directory cannot be made: the old save stays.
        flash[BLOCK] = 0;
        fs::write(dir.with_extension("new"), b"in the way").unwrap();
        assert!(save(&flash, [9; 4], &dir).is_err());
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap(), b"untouched");

        fs::remove_file(dir.with_extension("new")).unwrap();
        save(&flash, [9; 4], &dir).unwrap();
        assert_eq!(fs::read(dir.join("nor.bin")).unwrap()[BLOCK], 0);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "a leftover");
        fs::remove_dir_all(root).unwrap();
    }
}
