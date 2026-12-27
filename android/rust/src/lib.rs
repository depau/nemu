//! JNI surface of nemu for Android. One native thread owns the machine; the
//! activity sends key events and drive ticks over a channel and reads the
//! frame through a shared buffer.
//!
//! The firmware files are embedded in the APK as assets (see `build.sh`); the
//! saved phone state (flash + clock) lives in the app's data dir and survives
//! restarts, like `target/rm561__09.98-state-*` on the host. The boot opts in
//! to nemu's synthetic DRM key, exactly as the host example does; those files
//! ship inside the APK and are never sent anywhere.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use jni::objects::{JClass, JPrimitiveArray, ReleaseMode, JString};
use jni::sys::{jboolean, jint, jlong, jbyte, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use nemu_family_rap::{
    bootinfo::{rm561_boot_info, RM561_TAGS},
    keypad::Key,
    nor_from_fpsx, RapMachine, NOR_SIZE,
};
use nemu_firmware::load_fpsx;

/// IRAM (tag 5) and SDRAM (tag 4), as the host example has them.
const RAM: [(u32, u32); 2] = [(0x0800_0000, 0x10_0000), (0x1800_0000, 0x0200_0000)];
const FRAME_BYTES: usize = nemu_family_rap::lcd::WIDTH * nemu_family_rap::lcd::HEIGHT * 3;

/// What the machine thread does.
enum Order {
    Key(i32, bool),
    /// Run this many instructions, then post the frame back.
    Slice(jlong, Sender<jlong>),
    Save,
}

struct Thread {
    tx: Sender<Order>,
    /// The display the machine last finished drawing.
    frame: Arc<Mutex<Vec<u8>>>,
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

/// Save the phone's state. The directory is replaced as a whole, as the host
/// example does, so a killed save cannot leave half a state behind.
fn save(machine: &RapMachine, dir: &Path) {
    let new = dir.with_extension("new");
    let _ = std::fs::create_dir_all(&new);
    let rtc: Vec<u8> = machine
        .cbus
        .lock()
        .unwrap()
        .rtc()
        .iter()
        .flat_map(|r| r.to_le_bytes())
        .collect();
    let _ = std::fs::write(new.join("nor.bin"), &*machine.flash());
    let _ = std::fs::write(new.join("rtc.bin"), rtc);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::rename(&new, dir);
}

fn start_machine(dir: PathBuf, state: PathBuf) -> Result<Thread, String> {
    let files = [
        dir.join("rm561__09.98.mcusw"),
        dir.join("rm561__09.98.ppm_mh"),
        dir.join("rm561__09.98.image_mh_blac"),
    ];
    let mut images = Vec::with_capacity(files.len());
    for p in &files {
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        images.push(load_fpsx(&bytes).map_err(|e| format!("{}: {e}", p.display()))?);
    }
    let nor = nor_from_fpsx(&images).map_err(|e| e.to_string())?;
    // A saved flash wins; a first boot starts from the pristine image.
    let nor = std::fs::read(state.join("nor.bin"))
        .ok()
        .filter(|n| n.len() == NOR_SIZE)
        .map_or(nor, std::rc::Rc::from);

    let mut machine = RapMachine::new(nor, &RAM);
    if let Ok(b) = std::fs::read(state.join("rtc.bin")) {
        if b.len() == 8 {
            machine.cbus.lock().unwrap().set_rtc(std::array::from_fn(|i| {
                u16::from_le_bytes([b[2 * i], b[2 * i + 1]])
            }));
        }
    }
    // As the host example: the boot needs a DRM key in group 24; nemu's own
    // synthetic one, opt-in there and the only one this app knows.
    machine.synthetic_drm_key = true;
    for (addr, data) in rm561_boot_info() {
        machine.write_ram(addr, &data);
    }
    let _ = machine.reg_write(68, RM561_TAGS);

    let (tx, rx) = mpsc::channel::<Order>();
    let frame = Arc::new(Mutex::new(vec![0; FRAME_BYTES]));
    let frame_out = frame.clone();
    let machine = SendMachine(machine);
    let handle = std::thread::spawn(move || {
        machine_loop(machine, state, rx, frame_out)
    });

    Ok(Thread { tx, frame, handle })
}

/// The machine's guts are Rc/RefCell, so RapMachine is not Send. It moves
/// into the spawned thread exactly once, never crosses a thread again (every
/// other access travels through the channel), and is dropped on its own
/// thread when Order::Save ends it. That makes the forced Send sound.
struct SendMachine(RapMachine);
unsafe impl Send for SendMachine {}

fn machine_loop(
    machine: SendMachine,
    state: PathBuf,
    rx: std::sync::mpsc::Receiver<Order>,
    frame_out: Arc<Mutex<Vec<u8>>>,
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
                    let _ = machine.run(left as usize);
                }
                machine.set_key(KEYS[i], down);
            }
            Order::Slice(count, reply) => {
                if machine.run(count.max(0) as usize).is_ok() {
                    *frame_out.lock().unwrap() = machine.lcd.lock().unwrap().frame.clone();
                    let _ = reply.send(machine.cpu.icount as jlong);
                } else {
                    let _ = reply.send(-2);
                }
            }
            Order::Save => {
                save(&machine, &state);
                return;
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_start(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    state_dir: JString,
) {
    if THREAD.lock().unwrap().is_some() {
        return;
    }
    let files: String = env.get_string(&files_dir).unwrap().into();
    let state: String = env.get_string(&state_dir).unwrap().into();
    match start_machine(PathBuf::from(files), PathBuf::from(state)) {
        Ok(t) => *THREAD.lock().unwrap() = Some(t),
        Err(e) => rust_log(&e),
    }
}

/// Android drops stderr, so this goes to logcat, tag "nemu".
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

/// Run `count` instructions, then publish the frame. Returns the icount.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_drive(_env: JNIEnv, _class: JClass, count: jlong) -> jlong {
    // Unlock before the slice runs: the UI thread needs THREAD for keys and frames.
    let Some(orders) = THREAD.lock().unwrap().as_ref().map(|t| t.tx.clone()) else {
        return -1;
    };
    let (tx, rx) = mpsc::channel();
    let _ = orders.send(Order::Slice(count, tx));
    drop(orders);
    rx.recv().unwrap_or(-1)
}

/// Copy the latest frame into `out` (240*320*3 bytes). True when it did.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_frame(
    mut env: JNIEnv,
    _class: JClass,
    out: JPrimitiveArray<jbyte>,
) -> jboolean {
    let Some(t) = &*THREAD.lock().unwrap() else {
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

/// Save the phone's state and stop the machine thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_eu_depau_nemu_Nemu_stop(_env: JNIEnv, _class: JClass) {
    if let Some(t) = THREAD.lock().unwrap().take() {
        let _ = t.tx.send(Order::Save);
        let _ = t.handle.join();
    }
}
