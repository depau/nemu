//! The functions of `Native.kt`, where they are documented. Nothing is decided here.
//!
//! No panic crosses the border: [`guard`] turns each failure into an exception.

// On Android, the app does all this.
#[cfg(not(any(target_os = "android", target_family = "wasm")))]
mod camera;
#[cfg(not(any(target_os = "android", target_family = "wasm")))]
mod microphone;
#[cfg(not(any(target_os = "android", target_family = "wasm")))]
mod pads;
#[cfg(not(target_os = "android"))]
#[cfg_attr(target_family = "wasm", path = "web_player.rs")]
mod player;
#[cfg(not(any(target_os = "android", target_family = "wasm")))]
mod sound;
#[cfg(target_family = "wasm")]
#[path = "web.rs"]
mod jni;

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::panic::{catch_unwind, AssertUnwindSafe, Location};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use jni::objects::{JByteBuffer, JIntArray, JLongArray, JObject, JObjectArray, JShortArray, JString};
use jni::sys::{jboolean, jint, jlong, jsize};
use jni::JNIEnv;
use nemu_host::{
    contact_request, contacts, copy_apps, known_firmware, list_apps, new_identity, reason, Cable, End, Identity, Key, Legacy,
    Oddity, Offer, Phone, Phones, Place, Plane, Progress, RangeProblem, Request, RestoreOutcome, SnapshotError,
    State, Stopped, Store,
};
use serde_json::{json, Map, Value};

/// Why a call failed.
enum Fault {
    /// Something went wrong that the user should know: an IOException.
    User(String),
    /// The caller is wrong: an IllegalStateException.
    Caller(&'static str),
    /// JNI itself; mostly there is an exception already.
    Java(jni::errors::Error),
}

impl From<jni::errors::Error> for Fault {
    fn from(e: jni::errors::Error) -> Self {
        Fault::Java(e)
    }
}

impl From<String> for Fault {
    fn from(text: String) -> Self {
        Fault::User(text)
    }
}

impl From<SnapshotError> for Fault {
    fn from(e: SnapshotError) -> Self {
        Fault::User(e.to_string())
    }
}

/// Run `work`. If it fails or panics, throw an exception and return nothing.
fn guard<'l, T: Default>(env: &mut JNIEnv<'l>, work: impl FnOnce(&mut JNIEnv<'l>) -> Result<T, Fault>) -> T {
    let (class, text) = match catch_unwind(AssertUnwindSafe(|| work(env))) {
        Ok(Ok(value)) => return value,
        Ok(Err(Fault::User(text))) => ("java/io/IOException", text),
        Ok(Err(Fault::Caller(text))) => ("java/lang/IllegalStateException", text.into()),
        Ok(Err(Fault::Java(e))) => ("java/lang/IllegalStateException", e.to_string()),
        Err(_) => ("java/lang/IllegalStateException", "a fault in Nemu itself".into()),
    };
    if !env.exception_check().unwrap_or(true) {
        let _ = env.throw_new(class, text);
    }
    T::default()
}

/// Functions of `Native`, with `env` as their first name.
macro_rules! native {
    ($l:lifetime $(fn $name:ident($env:ident $(, $arg:ident: $type:ty)* $(,)?) -> $result:ty $body:block)*) => {
        $(
            #[unsafe(export_name = concat!("Java_eu_depau_nemu_Native_", stringify!($name)))]
            #[allow(non_snake_case, unused_variables)]
            extern "system" fn $name<$l>(mut env: JNIEnv<$l>, _: JObject<$l> $(, $arg: $type)*) -> $result {
                #[allow(unused_variables)]
                guard(&mut env, |$env| $body)
            }
        )*
    };
}

#[cfg(not(target_family = "wasm"))]
mod real;

static PHONES: OnceLock<Phones> = OnceLock::new();

#[cfg(target_os = "linux")]
mod display;

/// The process is about to end, and Java's shutdown hooks will not run.
#[cfg(target_os = "linux")]
fn save_before_end() {
    let (saved, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Some(phones) = PHONES.get() {
            phones.save_all();
        }
        real::close_all();
        let _ = saved.send(());
    });
    let _ = wait.recv_timeout(Duration::from_secs(10));
}

fn list() -> Result<&'static Phones, Fault> {
    PHONES.get().ok_or(Fault::Caller("setUp comes first"))
}

fn open(handle: jlong) -> Result<Arc<Phone>, Fault> {
    list()?.phone(handle).ok_or(Fault::Caller("this phone is not open"))
}

fn text(env: &mut JNIEnv, string: &JString) -> Result<String, Fault> {
    Ok(env.get_string(string)?.into())
}

fn text_or_null(env: &mut JNIEnv, string: &JString) -> Result<Option<String>, Fault> {
    if string.is_null() {
        return Ok(None);
    }
    text(env, string).map(Some)
}

fn text_list(env: &mut JNIEnv, strings: &JObjectArray) -> Result<Vec<String>, Fault> {
    let mut texts = Vec::new();
    for i in 0..env.get_array_length(strings)? {
        let string = env.get_object_array_element(strings, i)?.into();
        texts.push(text(env, &string)?);
        env.delete_local_ref(string)?;
    }
    Ok(texts)
}

/// A file by its path, or "fd:87": one that the app has open. The app still closes its own.
fn open_file(path: &str) -> Result<File, Fault> {
    #[cfg(unix)]
    if let Some(number) = path.strip_prefix("fd:") {
        let number = number.parse().ok().filter(|&n| n >= 0).ok_or(Fault::Caller("this is no file descriptor"))?;
        // SAFETY: the app keeps it open during this call.
        let file = unsafe { std::os::fd::BorrowedFd::borrow_raw(number) };
        return Ok(File::from(file.try_clone_to_owned().map_err(|e| reason(&e))?));
    }
    Ok(File::open(path).map_err(|e| reason(&e))?)
}

fn place(env: &mut JNIEnv, card: jboolean, path: &JString) -> Result<Place, Fault> {
    let store = if card != 0 { Store::Card } else { Store::Memory };
    Ok(Place::new(store, text(env, path)?))
}

fn object(json: &str) -> Result<Map<String, Value>, Fault> {
    serde_json::from_str(json).map_err(|_| Fault::Caller("this is not a JSON object"))
}

fn milliseconds(time: jint) -> Duration {
    Duration::from_millis(time.max(0) as u64)
}

/// Work that takes long, in a thread of its own.
#[derive(Default)]
struct Job {
    progress: Progress,
    result: Mutex<Option<Result<String, Stopped>>>,
}

/// The number of the last one, and those that nobody has asked for the result.
static JOBS: Mutex<(jlong, BTreeMap<jlong, Arc<Job>>)> = Mutex::new((0, BTreeMap::new()));

fn begin(work: impl FnOnce(&Progress) -> Result<String, Stopped> + Send + 'static) -> Result<jlong, Fault> {
    let job = Arc::new(Job::default());
    let its = job.clone();
    let run = move || {
        let result = catch_unwind(AssertUnwindSafe(|| work(&its.progress)));
        let result = result.unwrap_or_else(|_| Err(Stopped::Failed("A fault in Nemu itself.".into())));
        if result.is_ok() {
            // some jobs know only about how much there is to do
            let done = its.progress.done.load(Relaxed).max(its.progress.total.load(Relaxed));
            its.progress.total.store(done, Relaxed);
            its.progress.done.store(done, Relaxed);
        }
        *its.result.lock().unwrap() = Some(result);
    };
    std::thread::Builder::new().name("nemu-job".into()).spawn(run).map_err(|e| e.to_string())?;
    let mut jobs = JOBS.lock().unwrap();
    jobs.0 += 1;
    let number = jobs.0;
    jobs.1.insert(number, job);
    Ok(number)
}

fn find_job(number: jlong) -> Result<Arc<Job>, Fault> {
    JOBS.lock().unwrap().1.get(&number).cloned().ok_or(Fault::Caller("there is no such job"))
}

/// Bits in the flags of the status.
const SOUNDS: jint = 1;
const MUSIC: jint = 2;
const OFF_BY_ITSELF: jint = 4;
const NEEDS_RESTART: jint = 8;
const REFUSES_IMEI: jint = 16;
const NO_SOUND: jint = 32;
const CARD: jint = 64;
const BLUETOOTH: jint = 128;
const WAITS: jint = 256;
const LIT: jint = 512;
const LIGHT: jint = 1024;
const WANTS_CAMERA: jint = 2048;
const RESTS: jint = 4096;
const PAUSED_BY_USER: jint = 8192;
const WANTS_MICROPHONE: jint = 16384;
const COMPOSER: jint = 32768;
const KEY_LIGHT: jint = 65536;
const OPEN: jint = 131072;
const TURNS_OFF: jint = 262144;
const RESTARTS: jint = 524288;
/// Bits of `recordingState`: the recording runs, it is over with nothing more to take, and it
/// ended without a video that could be saved. The last says why, in `recordingFailed`.
const REC_RUNS: jint = 32768;
const REC_DRAINED: jint = 65536;
const REC_FAILED: jint = 131072;

/// Those bits of `bits` that are true.
fn flags(bits: &[(bool, jint)]) -> jint {
    bits.iter().filter(|b| b.0).map(|b| b.1).sum()
}

#[cfg(target_os = "android")]
fn silent(_: jlong) -> bool {
    false
}

#[cfg(not(target_os = "android"))]
fn silent(phone: jlong) -> bool {
    player::silent(phone)
}

native! { 'l

fn setUp(env, data: JString<'l>, cache: JString<'l>, bundled: JString<'l>, legacy: JString<'l>) -> () {
    static ONCE: Mutex<()> = Mutex::new(());
    let _once = ONCE.lock().unwrap_or_else(|e| e.into_inner());
    if PHONES.get().is_some() {
        return Ok(());
    }
    listen();
    let (data, cache, bundled) = (text(env, &data)?, text_or_null(env, &cache)?, text_or_null(env, &bundled)?);
    let old = text_or_null(env, &legacy)?.map(|json| object(&json)).transpose()?.unwrap_or_default();
    let is = |key| old.get(key) == Some(&Value::Bool(true));
    let skin = old.get("skin").and_then(Value::as_str).map(Into::into);
    let legacy = Legacy { skin, started: is("started"), failed: is("failed") };
    let phones = Phones::new(Path::new(&data), cache.as_deref().map(Path::new), bundled.as_deref().map(Path::new), legacy)?;
    let _ = PHONES.set(phones);
    #[cfg(windows)]
    sound::follow_headphones();
    #[cfg(target_os = "linux")]
    display::watch();
    Ok(())
}

fn waitForFault(env) -> JString<'l> {
    let faults = FAULTS.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut faults = FAULTS.1.wait_while(faults, |faults| faults.is_empty()).unwrap_or_else(|e| e.into_inner());
    let next = faults.pop_front().unwrap_or_default();
    drop(faults);
    Ok(env.new_string(next)?)
}

fn waitForPads(env, seen: jlong) -> jlong {
    #[cfg(any(target_os = "android", target_family = "wasm"))]
    return Ok(-1);
    #[cfg(not(any(target_os = "android", target_family = "wasm")))]
    Ok(pads::wait(seen))
}

fn setJit(env, on: jboolean) -> () {
    list()?.set_jit(on != 0);
    Ok(())
}

fn setQuickStart(env, on: jboolean) -> () {
    list()?.set_quick_start(on != 0);
    Ok(())
}

fn setDevice(env, battery: jint, signal: jint, charger: jboolean, headset: jboolean) -> () {
    nemu_host::set_device(battery, signal, charger != 0, Some(headset != 0));
    Ok(())
}

fn device(env, out: JIntArray<'l>) -> () {
    let (battery, signal, charger, headset) = nemu_host::device();
    let or_not = |known: Option<u8>| known.map_or(-1, jint::from);
    Ok(env.set_int_array_region(&out, 0, &[or_not(battery), or_not(signal), charger.into(), headset.map_or(-1, jint::from)])?)
}

fn openPhone(env, id: JString<'l>) -> jlong {
    let id = text(env, &id)?;
    Ok(list()?.open(&id)?)
}

fn closePhone(env, phone: jlong, save: jboolean) -> () {
    Ok(list()?.close(phone, save != 0)?)
}

fn waitForChange(env, phone: jlong, seen: jlong, millis: jint) -> jlong {
    // A closed one is no mistake here: it is how the thread that waits hears of it.
    let phone = list()?.phone(phone);
    let count = phone.and_then(|p| p.wait_for_change(seen as u64, milliseconds(millis)));
    Ok(count.map_or(-1, |c| c as jlong))
}

fn status(env, phone: jlong, out: JIntArray<'l>) -> () {
    let no_sound = silent(phone);
    let numbers = open(phone)?.with_status(|s| {
        let state = match s.state {
            State::Off => 0,
            State::Starting => 1,
            State::Running => 2,
            State::Sleeping => 3,
            State::Paused => 4,
            State::Saving => 5,
            State::Crashed => 6,
        };
        let flags = flags(&[
            (s.sounds, SOUNDS),
            (s.music, MUSIC),
            (s.off_by_itself, OFF_BY_ITSELF),
            (s.needs_restart, NEEDS_RESTART),
            (s.refuses_imei, REFUSES_IMEI),
            (no_sound, NO_SOUND),
            (s.card, CARD),
            (s.bluetooth, BLUETOOTH),
            (s.waiting.is_some(), WAITS),
            (s.lit, LIT),
            (s.light, LIGHT),
            (s.key_light, KEY_LIGHT),
            (s.open, OPEN),
            (s.wants_camera, WANTS_CAMERA),
            (s.wants_microphone, WANTS_MICROPHONE),
            (s.rests, RESTS),
            (s.paused_by_user, PAUSED_BY_USER),
            (s.composer, COMPOSER),
            (s.shuts_down == Some(false), TURNS_OFF),
            (s.shuts_down == Some(true), RESTARTS),
        ]);
        let cable = match s.cable {
            Cable::Unplugged => 0,
            Cable::Waiting(_) => 1,
            Cable::Connected(..) => 2,
            Cable::NoNetwork(_) => 3,
            Cable::Nemu(Offer::Nothing) => 4,
            Cable::Nemu(Offer::Files) => 5,
            Cable::Nemu(Offer::Storage) => 6,
            Cable::Nemu(Offer::Media) => 7,
            Cable::Nemu(Offer::Unknown) => 8,
        };
        let [speed, clock, target, megahertz] = [s.speed, s.clock, s.target, s.megahertz].map(|n| n as jint);
        let (picture, texts, not_saved) = (s.pictures as jint, s.texts as jint, s.failed_saves as jint);
        let monitor = s.net_monitor.map(|on| if on { 2 } else { 1 }).unwrap_or(0);
        [state, speed, clock, target, megahertz, s.vibra.into(), picture, texts, not_saved, flags, cable, s.results as jint, s.brightness.into(), monitor]
    });
    Ok(env.set_int_array_region(&out, 0, &numbers)?)
}

fn texts(env, phone: jlong) -> JString<'l> {
    let texts = open(phone)?.with_status(|s| {
        let texts = [
            ("startError", &s.start_error),
            ("saveError", &s.save_error),
            ("cardError", &s.card_error),
            ("cableError", &s.cable_error),
            ("serialError", &s.serial_error),
            ("crash", &s.crash),
            ("notice", &s.notice),
        ];
        let said = texts.into_iter().filter_map(|(key, text)| Some((key.into(), text.clone()?.into())));
        let mut texts: Map<String, Value> = said.collect();
        if s.saved_at != 0 {
            texts.insert("savedAt".into(), s.saved_at.into());
        }
        if let Some(serial) = &s.serial {
            texts.insert("serial".into(), serial.clone().into());
        }
        if let Some(rings) = s.alarm {
            texts.insert("rings".into(), rings.into());
        }
        let ports = match s.cable {
            Cable::Unplugged | Cable::Nemu(_) => None,
            Cable::Waiting(ports) | Cable::NoNetwork(ports) => Some((ports, None)),
            Cable::Connected(ports, computer) => Some((ports, Some(computer.to_string()))),
        };
        if let Some((ports, computer)) = ports {
            let address = ports.address.to_string();
            let shown = json!({"address": address, "usbip": ports.usbip, "usbredir": ports.redir, "computer": computer});
            texts.insert("cable".into(), shown);
        }
        if let Some(w) = &s.waiting {
            texts.insert("waitsFor".into(), json!({"phone": w.phone, "device": w.device, "paused": w.paused}));
        }
        if let Some(problem) = &s.range_problem {
            let shown = match problem {
                RangeProblem::Full => json!({"kind": "full"}),
                RangeProblem::SameAddress { phone } => json!({"kind": "sameAddress", "phone": phone}),
                RangeProblem::SameAddressElsewhere { phone, device } => {
                    json!({"kind": "sameAddressElsewhere", "phone": phone, "device": device})
                }
            };
            texts.insert("rangeProblem".into(), shown);
        }
        if let Some(adapter) = &s.adapter {
            let problem = adapter.problem.as_ref().map(|p| p.show());
            texts.insert("adapter".into(), json!({"links": adapter.links, "problem": problem}));
        }
        if !s.bluetooth_name.is_empty() {
            texts.insert("bluetoothName".into(), s.bluetooth_name.as_str().into());
        }
        if !s.in_range.is_empty() {
            let phones = s.in_range.iter().map(|p| {
                json!({
                    "id": format!("{:016x}", p.id), "phone": p.phone, "model": p.model, "device": p.device,
                    "here": p.here, "paused": p.paused, "connected": p.connected,
                })
            });
            texts.insert("inRange".into(), phones.collect());
        }
        Value::from(texts).to_string()
    });
    Ok(env.new_string(texts)?)
}

fn dismissNotice(env, phone: jlong) -> () {
    open(phone)?.dismiss_notice();
    Ok(())
}

fn picture(env, phone: jlong, out: JByteBuffer<'l>, seen: jint) -> jint {
    let phone = open(phone)?;
    let (at, size) = (env.get_direct_buffer_address(&out)?, env.get_direct_buffer_capacity(&out)?);
    let frame = phone.frame();
    let needed = frame.size[0] * frame.size[1] * 4;
    if size < needed {
        return Err(Fault::Caller("the buffer is too small"));
    }
    let serial = frame.serial as jint;
    if serial != seen {
        // SAFETY: the buffer has this size, and Java keeps it until the call returns.
        let out = unsafe { std::slice::from_raw_parts_mut(at, needed) };
        for (to, from) in out.chunks_exact_mut(4).zip(frame.pixels.chunks_exact(3)) {
            to.copy_from_slice(&[from[0], from[1], from[2], 0xFF]);
        }
    }
    Ok(serial)
}

fn cameraFrame(
    env, phone: jlong, y: JByteBuffer<'l>, u: JByteBuffer<'l>, v: JByteBuffer<'l>, width: jint, height: jint,
    yStride: jint, uvStride: jint, uvPixelStride: jint, rotation: jint,
) -> () {
    // It comes from the camera's thread, which hears late that a phone is closed.
    let Some(phone) = list()?.phone(phone) else { return Ok(()) };
    let plane = |buffer, row: jint, step: jint| -> Result<Plane, Fault> {
        let (at, size) = (env.get_direct_buffer_address(buffer)?, env.get_direct_buffer_capacity(buffer)?);
        // SAFETY: the buffer has this size, and Java keeps it until the call returns.
        let data = unsafe { std::slice::from_raw_parts(at, size) };
        Ok(Plane { data, row: row.max(0) as usize, step: step.max(0) as usize })
    };
    let planes = [plane(&y, yStride, 1)?, plane(&u, uvStride, uvPixelStride)?, plane(&v, uvStride, uvPixelStride)?];
    if phone.camera_frame([width, height].map(|n| n.max(0) as usize), rotation.max(0) as u32, planes) {
        Ok(())
    } else {
        Err(Fault::Caller("the planes do not fit the size of the picture"))
    }
}

fn hear(env, phone: jlong, samples: JShortArray<'l>, count: jint) -> () {
    // As with the camera, it comes from a thread of its own.
    let Some(phone) = list()?.phone(phone) else { return Ok(()) };
    let mut heard = [0; 800];
    let length = env.get_array_length(&samples)?.min(count);
    for start in (0..length).step_by(heard.len()) {
        let part = &mut heard[..(length - start).min(800) as usize];
        env.get_short_array_region(&samples, start as jsize, part)?;
        phone.hear(part);
    }
    Ok(())
}

fn sound(env, phone: jlong, out: JShortArray<'l>) -> jint {
    let mixer = open(phone)?.mixer();
    let mut mixer = mixer.lock().unwrap();
    let mut samples = [0; 960];
    let length = env.get_array_length(&out)?;
    for start in (0..length).step_by(samples.len()) {
        let part = &mut samples[..(length - start).min(960) as usize];
        mixer.render(part, 48_000.0);
        env.set_short_array_region(&out, start as jsize, part)?;
    }
    let (sounds, music) = mixer.heard();
    Ok(flags(&[(sounds, SOUNDS), (music, MUSIC)]))
}

// The samples of an app's own tune, as the 3310's buzzer plays it, at 24 kHz. `tune` tells
// each note as "hz millis", one after another, 0 Hz for a rest; `out` takes the samples.
fn tunePcm(env, tune: JString<'l>, out: JShortArray<'l>) -> jint {
    let words = text(env, &tune)?;
    let mut notes = Vec::new();
    let mut words = words.split_whitespace();
    while let (Some(hz), Some(millis)) = (words.next(), words.next()) {
        match (hz.parse::<f64>(), millis.parse::<u32>()) {
            (Ok(hz), Ok(millis)) => notes.push((hz, millis)),
            _ => return Err(Fault::Caller("the tune is not hz-millis pairs")),
        }
    }
    let made = nemu_family_dct3::tune_pcm(&notes, 24_000);
    env.set_short_array_region(&out, 0, &made)?;
    Ok(made.len() as jint)
}

fn playSound(env, phone: jlong, on: jboolean) -> () {
    let (_its, _on) = (open(phone)?, on != 0);
    #[cfg(not(target_os = "android"))]
    player::play(phone, _its, _on);
    Ok(())
}

fn lookThroughCamera(env, phone: jlong, on: jboolean) -> () {
    let (its, on) = (open(phone)?, on != 0);
    #[cfg(not(any(target_os = "android", target_family = "wasm")))]
    camera::look(phone, its, on);
    #[cfg(any(target_os = "android", target_family = "wasm"))]
    let _ = (phone, its, on);
    Ok(())
}

fn cameraNotice(env, phone: jlong) -> JString<'l> {
    // Why the camera cannot be used, when nothing else has changed: `waitForChange` wakes for it,
    // and this says each sentence once. On a computer the app asks this while the phone looks.
    let _ = open(phone)?;
    #[cfg(not(any(target_os = "android", target_family = "wasm")))]
    if let Some(said) = camera::said(phone) {
        return Ok(env.new_string(said)?);
    }
    Ok(JString::from(JObject::null()))
}

fn start(env, phone: jlong) -> () {
    open(phone)?.start();
    Ok(())
}

fn pause(env, phone: jlong, on: jboolean) -> () {
    open(phone)?.pause(on != 0);
    Ok(())
}

// Record or stop, as the user with the button. The one that saves the video takes the
// pictures and the sound while it runs, and after it ends, until there is none.
fn record(env, phone: jlong, on: jboolean) -> () {
    open(phone)?.record(on != 0);
    Ok(())
}

fn discardRecording(env, phone: jlong) -> () {
    let phone = open(phone)?;
    *phone.recording() = Default::default();
    Ok(())
}

// How long the recording has come, in milliseconds of the phone's clock, or 0 if it is not
// running. The count follows the display's and so it tells the user how long the video is.
fn recordingAt(env, phone: jlong) -> jlong {
    let phone = open(phone)?;
    let at = phone.recording().millis();
    Ok(at as jlong)
}

// The size of the video and of one pixel of the display, as [width, height, pixelW, pixelH],
// so that the caller can make its buffers before it takes anything.
fn recordingShape(env, phone: jlong) -> JIntArray<'l> {
    let phone = open(phone)?;
    let ([wide, high], [dotw, doth]) = phone.recording().shape();
    let numbers: [jint; 4] = [wide as jint, high as jint, dotw as jint, doth as jint];
    let out = env.new_int_array(numbers.len() as jsize)?;
    env.set_int_array_region(&out, 0, &numbers)?;
    Ok(out)
}

// Take one picture of the video into `out`, a direct buffer of the size that `recordingShape`
// said. The time, in microseconds of the recording, goes into at[0]. Returns how many bytes
// fit, or 0 if there is none to take now. When this returns 0 for the last picture, the
// recording is over and drained: the next call, and recordingState, say so.
fn takeRecording(env, phone: jlong, out: JByteBuffer<'l>, at: JLongArray<'l>) -> jint {
    let phone = open(phone)?;
    let (into, size) = (env.get_direct_buffer_address(&out)?, env.get_direct_buffer_capacity(&out)?);
    // SAFETY: the buffer has this size, and Java keeps it until the call returns.
    let into = unsafe { std::slice::from_raw_parts_mut(into, size) };
    let taken = phone.recording().take(into);
    match taken {
        Some((time, bytes)) => {
            env.set_long_array_region(&at, 0, &[time as jlong])?;
            Ok(bytes as jint)
        }
        None => Ok(0),
    }
}

// Take the next piece of sound into `out`, in samples of 48 kHz, left and right in turn. The
// time of it, in microseconds of the recording, goes into at[0]. Returns how many samples
// were taken, or 0 if there is none to take now. The caller takes all that it can, until it
// gets 0 from this and from takeRecording. The sound ends where the phone has played to.
fn takeRecordingSound(env, phone: jlong, out: JShortArray<'l>, at: JLongArray<'l>) -> jint {
    let phone = open(phone)?;
    let into = env.get_array_length(&out)?.min(9600) as usize;
    let mut part = vec![0i16; into];
    let taken = match phone.recording().listen(&mut part) {
        Some((time, made)) => {
            env.set_long_array_region(&at, 0, &[time as jlong])?;
            env.set_short_array_region(&out, 0, &part[..made])?;
            made
        }
        None => 0,
    };
    Ok(taken as jint)
}

// Where the recording is: the bits REC_RUNS, REC_DRAINED and REC_FAILED. Nothing to take,
// and drained and not failed, is the video saved: the one who writes it may stop.
fn recordingState(env, phone: jlong) -> jint {
    let phone = open(phone)?;
    let recording = phone.recording();
    let ended = recording.ended();
    Ok(flags(&[
        (recording.runs(), REC_RUNS),
        (ended.is_some() && !recording.more(), REC_DRAINED),
        (ended.is_some_and(|failed| failed.is_some()), REC_FAILED),
    ]))
}

// Why the recording was ended without a video: "it could not be written fast enough", or
// "the size of the display changed", or null if the video is saved.
fn recordingFailed(env, phone: jlong) -> JString<'l> {
    let phone = open(phone)?;
    let failed = phone.recording().ended().flatten();
    match failed {
        Some(reason) => Ok(env.new_string(reason)?),
        None => Ok(JString::from(JObject::null())),
    }
}

fn rest(env, phone: jlong, on: jboolean) -> () {
    open(phone)?.rest(on != 0);
    Ok(())
}

fn continueAlone(env, phone: jlong) -> () {
    open(phone)?.continue_alone();
    Ok(())
}

fn shutDown(env, phone: jlong, again: jboolean) -> () {
    open(phone)?.shut_down(again != 0);
    Ok(())
}

fn restart(env, phone: jlong) -> () {
    open(phone)?.restart();
    Ok(())
}

fn turnOff(env, phone: jlong) -> () {
    open(phone)?.turn_off();
    Ok(())
}

fn sendSettings(env, phone: JString<'l>) -> () {
    let phone = text(env, &phone)?;
    Ok(list()?.send_settings(&phone)?)
}

fn save(env, phone: jlong) -> () {
    Ok(open(phone)?.save()?)
}

fn setTarget(env, phone: jlong, percent: jint) -> () {
    open(phone)?.set_target(percent.max(1) as u32);
    Ok(())
}

fn key(env, phone: jlong, key: jint, down: jboolean) -> () {
    let key = usize::try_from(key).ok().and_then(|i| Key::ALL.get(i)).ok_or(Fault::Caller("there is no such key"))?;
    open(phone)?.key(*key, down != 0);
    #[cfg(not(target_os = "android"))]
    player::use_phone(phone);
    Ok(())
}

fn slide(env, phone: jlong, open_it: jboolean) -> () {
    open(phone)?.slide(open_it != 0);
    Ok(())
}

fn switchSerial(env, phone: jlong, on: jboolean) -> () {
    open(phone)?.switch_serial(on != 0);
    Ok(())
}

fn addresses(env) -> JString<'l> {
    Ok(env.new_string(nemu_host::addresses().to_string())?)
}

fn plugCable(env, phone: jlong, end: jint, address: JString<'l>) -> () {
    let end = match end {
        0 => End::Nothing,
        1 => match text_or_null(env, &address)? {
            None => End::THIS_COMPUTER,
            Some(text) => End::Computer(text.parse().map_err(|_| Fault::Caller("this is not an address"))?),
        },
        2 => End::Nemu,
        _ => return Err(Fault::Caller("the cable has no such end")),
    };
    open(phone)?.plug_cable(end);
    Ok(())
}

fn adapters(env) -> JString<'l> {
    Ok(env.new_string(list()?.adapters().to_string())?)
}

fn adapterPlugged(env, device: JString<'l>, name: JString<'l>, vendor: jint, product: jint, file: jint) -> () {
    let (_device, _name) = (text(env, &device)?, text_or_null(env, &name)?);
    let (_kind, _file) = ([vendor as u16, product as u16], file);
    #[cfg(target_os = "android")]
    {
        use std::os::fd::BorrowedFd;
        // SAFETY: the app closes the connection only after this call.
        let file = (_file >= 0).then(|| unsafe { BorrowedFd::borrow_raw(_file) });
        nemu_host::adapter_plugged(&_device, _name.as_deref(), _kind, file)?;
    }
    Ok(())
}

fn adapterUnplugged(env, device: JString<'l>) -> () {
    let _device = text(env, &device)?;
    #[cfg(target_os = "android")]
    nemu_host::adapter_unplugged(&_device);
    Ok(())
}

fn deviceName(env, name: JString<'l>) -> () {
    let name = text(env, &name)?;
    list()?.sharing().set_system_name(&name);
    Ok(())
}

fn range(env) -> JString<'l> {
    Ok(env.new_string(list()?.sharing().list()?.to_string())?)
}

fn giveNetworks(env, networks: JString<'l>) -> () {
    let wrong = || Fault::Caller("this is not a list of networks");
    let given: Vec<Value> = serde_json::from_str(&text(env, &networks)?).map_err(|_| wrong())?;
    let network = |n: &Value| {
        let text = |key: &str| Some(n.get(key)?.as_str()?.to_owned());
        Some((text("id")?, text("name")?, text("kind")?, text("address")?.parse().ok()?))
    };
    list()?.sharing().give_networks(given.iter().map(network).collect::<Option<_>>().ok_or_else(wrong)?);
    Ok(())
}

fn allowNetwork(env, network: JString<'l>, yes: jboolean) -> () {
    let network = text(env, &network)?;
    Ok(list()?.sharing().allow(&network, yes != 0)?)
}

fn forgetNetwork(env, id: JString<'l>) -> () {
    let id = text(env, &id)?;
    Ok(list()?.sharing().forget(&id)?)
}

fn setDeviceName(env, name: JString<'l>) -> () {
    let name = text(env, &name)?;
    Ok(list()?.sharing().set_name(&name)?)
}

fn setRangeOn(env, on: jboolean) -> () {
    Ok(list()?.sharing().set_on(on != 0)?)
}

fn enterAddress(env, address: JString<'l>) -> () {
    let address = text(env, &address)?;
    Ok(list()?.sharing().enter(&address)?)
}

fn leaveRange(env) -> () {
    Ok(list()?.sharing().leave()?)
}

fn showCode(env) -> () {
    Ok(list()?.sharing().show_code()?)
}

fn useCode(env, link: JString<'l>) -> jboolean {
    let link = text(env, &link)?;
    Ok(list()?.sharing().use_code(&link)?.into())
}

fn exchange(env) -> JString<'l> {
    let state = list()?.sharing().exchange_state().map_or_else(String::new, |s| s.to_string());
    Ok(env.new_string(state)?)
}

fn answerExchange(env, yes: jboolean) -> () {
    list()?.sharing().answer(yes != 0);
    Ok(())
}

fn endExchange(env) -> () {
    list()?.sharing().end_exchange();
    Ok(())
}

fn listFiles(env, phone: jlong, card: jboolean, path: JString<'l>) -> jlong {
    let place = place(env, card, &path)?;
    Ok(open(phone)?.request(Request::List(place)) as jlong)
}

fn listApps(env, phone: jlong) -> jlong {
    let phone = open(phone)?;
    begin(move |progress| list_apps(&phone, progress).map(|apps| apps.to_string()))
}

fn copyApps(env, source: jlong, target: jlong, ids: JObjectArray<'l>, card: jboolean, overwrite: jboolean) -> jlong {
    let (source, target) = (open(source)?, open(target)?);
    let ids = text_list(env, &ids)?;
    begin(move |progress| copy_apps(&source, &target, &ids, card != 0, overwrite != 0, progress).map(|result| result.to_string()))
}

fn copyFromPhone(env, phone: jlong, card: jboolean, path: JString<'l>, to: JString<'l>) -> jlong {
    let (place, to) = (place(env, card, &path)?, text(env, &to)?);
    Ok(open(phone)?.copy_from(Some(place), Path::new(&to))? as jlong)
}

fn copyToPhone(env, phone: jlong, from: JString<'l>, card: jboolean, path: JString<'l>) -> jlong {
    let (from, place) = (text(env, &from)?, place(env, card, &path)?);
    Ok(open(phone)?.copy_to(Path::new(&from), place)? as jlong)
}

fn makeFolder(env, phone: jlong, card: jboolean, path: JString<'l>) -> jlong {
    let place = place(env, card, &path)?;
    Ok(open(phone)?.request(Request::MakeFolder(place)) as jlong)
}

fn deleteFile(env, phone: jlong, card: jboolean, path: JString<'l>) -> jlong {
    let place = place(env, card, &path)?;
    Ok(open(phone)?.request(Request::Delete(place)) as jlong)
}

fn deleteFolder(env, phone: jlong, card: jboolean, path: JString<'l>) -> jlong {
    let place = place(env, card, &path)?;
    Ok(open(phone)?.request(Request::DeleteFolder(place)) as jlong)
}

fn phonePicture(env, phone: jlong, to: JString<'l>) -> jlong {
    let to = text(env, &to)?;
    Ok(open(phone)?.copy_from(None, Path::new(&to))? as jlong)
}

fn listContacts(env, phone: jlong) -> jlong {
    Ok(open(phone)?.request(Request::Contacts(contacts::Request::List)) as jlong)
}

fn writeContact(env, phone: jlong, old: JString<'l>, new: JString<'l>) -> jlong {
    let old = text_or_null(env, &old)?.map(|json| object(&json)).transpose()?;
    let new = text_or_null(env, &new)?.map(|json| object(&json)).transpose()?;
    let request = contact_request(old.as_ref(), new.as_ref()).ok_or(Fault::Caller("this is not a contact"))?;
    Ok(open(phone)?.request(request) as jlong)
}

fn cancelRequest(env, phone: jlong, request: jlong) -> () {
    open(phone)?.cancel(request as u64);
    Ok(())
}

fn progress(env, phone: jlong, out: JLongArray<'l>) -> () {
    let (request, amount) = open(phone)?.with_status(|s| s.progress).unwrap_or_default();
    Ok(env.set_long_array_region(&out, 0, &[request as jlong, amount as jlong])?)
}

fn results(env, phone: jlong) -> JString<'l> {
    Ok(env.new_string(Value::from(open(phone)?.results()).to_string())?)
}

fn importCard(env, id: JString<'l>, from: JString<'l>) -> jlong {
    let (phones, id, from) = (list()?, text(env, &id)?, text(env, &from)?);
    begin(move |progress| phones.import_card(&id, Path::new(&from), progress).map(|()| String::new()))
}

fn saveCard(env, id: JString<'l>, to: JString<'l>) -> jlong {
    let (phones, id, to) = (list()?, text(env, &id)?, text(env, &to)?);
    begin(move |progress| phones.save_card(&id, Path::new(&to), progress).map(|()| String::new()))
}

fn cardSpace(env, id: JString<'l>, out: JLongArray<'l>) -> () {
    let id = text(env, &id)?;
    let (size, free) = list()?.card_space(&id)?.unwrap_or((0, Some(0)));
    Ok(env.set_long_array_region(&out, 0, &[size as jlong, free.map_or(-1, |f| f as jlong)])?)
}
fn saveSnapshot(env, phone: jlong) -> () {
    open(phone)?.save_snapshot()?;
    Ok(())
}

fn snapshots(env, id: JString<'l>) -> JString<'l> {
    let id = text(env, &id)?;
    let shown: Vec<Value> = list()?.snapshots(&id)?.iter().map(|s| {
        // A 2700's picture would be huge in the list; halve it, both ways, until each side fits 160 dots.
        let mut step = 1u32;
        let mut size = s.display;
        while size[0].max(size[1]) > 160 { step *= 2; size = size.map(|side| side / 2); }
        json!({
            "id": s.id, "at": s.at, "width": size[0], "height": size[1],
            "picture": (0..size[1]).flat_map(|row| (0..size[0]).flat_map(move |column|
                s.picture[row * step as usize * s.display[0] as usize * 3 + column * step as usize * 3..][..3]
                    .iter().map(|b| format!("{b:02x}")))).collect::<String>(),
            "automatic": s.automatic, "damaged": s.unavailable.is_some(),
        })
    }).collect();
    Ok(env.new_string(Value::from(shown).to_string())?)
}

fn goBack(env, phone: jlong, id: JString<'l>, keepAutomatic: jboolean) -> jboolean {
    let id = text(env, &id)?;
    let restarted = matches!(open(phone)?.restore_snapshot_file(&id, keepAutomatic != 0)?, RestoreOutcome::Restarted);
    Ok(restarted.into())
}

fn deleteSnapshot(env, id: JString<'l>, snapshot: JString<'l>) -> () {
    let (id, snapshot) = (text(env, &id)?, text(env, &snapshot)?);
    Ok(list()?.delete_snapshot(&id, &snapshot)?)
}

fn apps(env, id: JString<'l>) -> JString<'l> {
    let id = text(env, &id)?;
    let apps = list()?.apps(&id)?;
    Ok(env.new_string(json!({ "names": apps.names, "free": apps.free }).to_string())?)
}

fn addApp(env, id: JString<'l>, paths: JObjectArray<'l>) -> JString<'l> {
    let (id, paths) = (text(env, &id)?, text_list(env, &paths)?);
    let names = list()?.add_app(&id, &paths.iter().map(PathBuf::from).collect::<Vec<_>>())?;
    Ok(env.new_string(Value::from(names).to_string())?)
}

fn deleteApp(env, id: JString<'l>, name: JString<'l>) -> () {
    let (id, name) = (text(env, &id)?, text(env, &name)?);
    Ok(list()?.delete_app(&id, &name)?)
}

fn waitForPhones(env, seen: jlong, millis: jint) -> jlong {
    Ok(list()?.wait(seen as u64, milliseconds(millis)) as jlong)
}

fn phones(env) -> JString<'l> {
    Ok(env.new_string(list()?.list().to_string())?)
}

fn add(env, model: JString<'l>, hardware: JString<'l>, firmware: JString<'l>, name: JString<'l>, skin: JString<'l>) -> JString<'l> {
    let (model, name, skin) = (text(env, &model)?, text(env, &name)?, text(env, &skin)?);
    let (hardware, firmware) = (text_or_null(env, &hardware)?, text_or_null(env, &firmware)?);
    Ok(env.new_string(list()?.add(&model, hardware.as_deref(), firmware.as_deref(), &name, &skin)?)?)
}

fn change(env, id: JString<'l>, fields: JString<'l>) -> () {
    let (id, fields) = (text(env, &id)?, text(env, &fields)?);
    Ok(list()?.change(&id, &object(&fields)?)?)
}

fn duplicate(env, id: JString<'l>, name: JString<'l>) -> JString<'l> {
    let (id, name) = (text(env, &id)?, text(env, &name)?);
    let (id, without_card) = list()?.duplicate(&id, &name)?;
    Ok(env.new_string(json!({"id": id, "withoutCard": without_card}).to_string())?)
}

fn erase(env, id: JString<'l>) -> () {
    let id = text(env, &id)?;
    Ok(list()?.erase(&id)?)
}

fn delete(env, id: JString<'l>) -> () {
    let id = text(env, &id)?;
    Ok(list()?.delete(&id)?)
}

fn exportPhone(env, id: JString<'l>, to: JString<'l>, card: jboolean) -> jlong {
    let (phones, id, to) = (list()?, text(env, &id)?, text(env, &to)?);
    begin(move |progress| phones.export(&id, Path::new(&to), card != 0, progress).map(|()| String::new()))
}

fn lookIntoPhone(env, from: JString<'l>) -> JString<'l> {
    let from = text(env, &from)?;
    Ok(env.new_string(list()?.look_into(Path::new(&from)).to_string())?)
}

fn importPhone(env, from: JString<'l>, name: JString<'l>, new_identity: jboolean, replaces: JString<'l>, replace_hardware: jboolean) -> jlong {
    let (phones, from, name) = (list()?, text(env, &from)?, text(env, &name)?);
    let replaces = text_or_null(env, &replaces)?;
    begin(move |progress| phones.import(Path::new(&from), &name, new_identity != 0, replaces.as_deref(), replace_hardware != 0, progress))
}

fn job(env, job: jlong, out: JLongArray<'l>) -> jint {
    let job = find_job(job)?;
    // first, so that a job that is done has all its bytes
    let state = match &*job.result.lock().unwrap() {
        None => 0,
        Some(Ok(_)) => 1,
        Some(Err(Stopped::Failed(_))) => 2,
        Some(Err(Stopped::Cancelled)) => 3,
    };
    let bytes = [&job.progress.done, &job.progress.total].map(|n| n.load(Relaxed) as jlong);
    env.set_long_array_region(&out, 0, &bytes)?;
    Ok(state)
}

fn cancelJob(env, job: jlong) -> () {
    find_job(job)?.progress.cancelled.store(true, Relaxed);
    Ok(())
}

fn jobResult(env, job: jlong) -> JString<'l> {
    let result = find_job(job)?.result.lock().unwrap().take().ok_or(Fault::Caller("the job is not over"))?;
    JOBS.lock().unwrap().1.remove(&job);
    match result {
        Ok(text) => Ok(env.new_string(text)?),
        Err(Stopped::Failed(why)) => Err(Fault::User(why)),
        Err(Stopped::Cancelled) => Err(Fault::User("Cancelled.".into())),
    }
}

fn freeName(env, wanted: JString<'l>) -> JString<'l> {
    let wanted = text(env, &wanted)?;
    Ok(env.new_string(list()?.free_name(&wanted))?)
}

fn newIdentity(env, _model: JString<'l>) -> JObjectArray<'l> {
    let Identity { imei, bluetooth, serial, long_serial } = new_identity()?;
    let texts = [
        imei.map(|v| v.to_string()),
        bluetooth.map(|v| v.to_string()),
        serial.map(|v| v.to_string()),
        long_serial.map(|v| v.to_string()),
    ];
    let array = env.new_object_array(4, "java/lang/String", JObject::null())?;
    for (i, text) in texts.into_iter().enumerate() {
        let text = env.new_string(text.unwrap_or_default())?;
        env.set_object_array_element(&array, i as jsize, text)?;
    }
    Ok(array)
}

fn oddities(env, imei: JString<'l>, bluetooth: JString<'l>, serial: JString<'l>, long_serial: JString<'l>) -> jint {
    let identity = Identity {
        imei: text(env, &imei)?.parse().ok(),
        bluetooth: text(env, &bluetooth)?.parse().ok(),
        serial: text(env, &serial)?.parse().ok(),
        long_serial: text(env, &long_serial)?.parse().ok(),
    };
    let unfit = flags(&[
        (identity.imei.is_none(), 16),
        (identity.bluetooth.is_none(), 32),
        (identity.serial.is_none(), 64),
        (identity.long_serial.is_none(), 128),
    ]);
    Ok(identity.oddities().into_iter().fold(unfit, |bits, oddity| {
        bits | match oddity {
            Oddity::ImeiLocks => 1,
            Oddity::NoImei | Oddity::NoBluetooth => 0, // unfit
            Oddity::ImeiNotDigits | Oddity::ImeiCheckDigit => 2,
            Oddity::BluetoothGroup | Oddity::BluetoothManufacturer | Oddity::BluetoothInquiry => 4,
            Oddity::SerialCharacters => 8,
        }
    }))
}

fn models(env) -> JString<'l> {
    Ok(env.new_string(list()?.models().to_string())?)
}

fn addFirmware(env, paths: JObjectArray<'l>) -> JString<'l> {
    let files: Vec<_> = text_list(env, &paths)?.into_iter().map(PathBuf::from).collect();
    Ok(env.new_string(list()?.add_firmware(&files)?.to_json().to_string())?)
}

fn openPackage(env, path: JString<'l>, name: JString<'l>) -> jlong {
    let (phones, path, name) = (list()?, text(env, &path)?, text(env, &name)?);
    let file = open_file(&path)?;
    begin(move |progress| Ok(phones.open_package(file, &name, progress)?.to_string()))
}

fn openInstaller(env, package: jlong, name: JString<'l>) -> jlong {
    let (phones, name) = (list()?, text(env, &name)?);
    begin(move |progress| Ok(phones.open_installer(package, &name, progress)?.to_string()))
}

fn addFromPackage(env, package: jlong, ids: JObjectArray<'l>) -> jlong {
    let (phones, ids) = (list()?, text_list(env, &ids)?);
    begin(move |progress| Ok(phones.add_from_package(package, &ids, progress)?.to_json().to_string()))
}

fn closePackage(_env, package: jlong) -> () {
    list()?.close_package(package);
    Ok(())
}

fn knownFirmware(env, model: JString<'l>) -> JString<'l> {
    let model = text(env, &model)?;
    Ok(env.new_string(known_firmware(&model).to_string())?)
}

fn removeFirmware(env, model: JString<'l>, id: JString<'l>) -> () {
    let (model, id) = (text(env, &model)?, text(env, &id)?);
    Ok(list()?.remove_firmware(&model, &id)?)
}

fn addModelFile(env, path: JString<'l>, replace: jboolean) -> JString<'l> {
    let path = text(env, &path)?;
    Ok(env.new_string(list()?.add_model_file(Path::new(&path), replace != 0)?.to_string())?)
}

fn removeModelFile(env, model: JString<'l>, name: JString<'l>) -> () {
    let (model, name) = (text(env, &model)?, text(env, &name)?);
    Ok(list()?.remove_model_file(&model, &name)?)
}

fn modelFile(env, model: JString<'l>, name: JString<'l>) -> JString<'l> {
    let (model, name) = (text(env, &model)?, text_or_null(env, &name)?);
    Ok(env.new_string(list()?.model_file(&model, name.as_deref())?)?)
}

fn setHardware(env, id: JString<'l>, name: JString<'l>) -> () {
    let (id, name) = (text(env, &id)?, text_or_null(env, &name)?);
    Ok(list()?.set_hardware(&id, name.as_deref())?)
}

fn phoneLog(env, id: JString<'l>) -> JString<'l> {
    let id = text(env, &id)?;
    Ok(env.new_string(list()?.log(&id)?.to_string())?)
}

fn clearLog(env, id: JString<'l>) -> () {
    let id = text(env, &id)?;
    Ok(list()?.clear_log(&id)?)
}

fn messages(env) -> JString<'l> {
    Ok(env.new_string(list()?.messages().to_string())?)
}

fn stationsList(env) -> JString<'l> {
    Ok(env.new_string(list()?.stations().to_string())?)
}

fn stationsPut(env, stations: JString<'l>) -> () {
    let stations = text(env, &stations)?;
    Ok(list()?.set_stations(&stations)?)
}

fn stationsOwn(env) -> () {
    Ok(list()?.own_stations()?)
}

fn tryStation(env, stream: JString<'l>) -> JString<'l> {
    let stream = text(env, &stream)?;
    Ok(env.new_string(list()?.try_station(&stream))?)
}

fn message(env, id: JString<'l>) -> JString<'l> {
    let id = text(env, &id)?;
    Ok(env.new_string(list()?.message(&id)?.to_string())?)
}

fn deleteMessage(env, id: JString<'l>) -> () {
    let id = text(env, &id)?;
    Ok(list()?.delete_message(&id)?)
}

fn forwardMessage(env, id: JString<'l>, phone: JString<'l>) -> () {
    let (id, phone) = (text(env, &id)?, text(env, &phone)?);
    Ok(list()?.forward_message(&id, &phone)?)
}

fn sendFile(env, phone: JString<'l>, from: JString<'l>, name: JString<'l>, kind: JString<'l>) -> jlong {
    let [phone, from, name, kind] = [text(env, &phone)?, text(env, &from)?, text(env, &name)?, text(env, &kind)?];
    let work = list()?.send_file(&phone, Path::new(&from), &name, &kind)?;
    begin(move |progress| work(progress).map(|()| String::new()))
}

fn sendPhoto(env, phone: JString<'l>, from: JString<'l>, content: JString<'l>) -> () {
    let [phone, from, content] = [text(env, &phone)?, text(env, &from)?, text(env, &content)?];
    Ok(list()?.send_photo(&phone, Path::new(&from), &content)?)
}

fn sendText(env, phone: JString<'l>, content: JString<'l>) -> () {
    let (phone, content) = (text(env, &phone)?, text(env, &content)?);
    Ok(list()?.send_text(&phone, &content)?)
}

fn sendTune(env, phone: JString<'l>, tune: JString<'l>) -> () {
    let (phone, tune) = (text(env, &phone)?, text(env, &tune)?);
    Ok(list()?.send_tune(&phone, &tune)?)
}

fn realTexts(env) -> JString<'l> {
    Ok(env.new_string(list()?.real_send_list().to_string())?)
}

fn realTextTake(env, id: JString<'l>, send: jboolean) -> () {
    let id = text(env, &id)?;
    Ok(list()?.real_take(&id, send != 0)?)
}

fn realTextFailed(env, phone: JString<'l>, to: JString<'l>) -> () {
    let (phone, to) = (text(env, &phone)?, text(env, &to)?);
    Ok(list()?.real_failed(&phone, &to)?)
}

fn realTextCame(env, phone: JString<'l>, pdu: JString<'l>) -> () {
    let (phone, pdu) = (text(env, &phone)?, text(env, &pdu)?);
    Ok(list()?.real_receive(&phone, &pdu)?)
}

fn sendPicture(env, phone: JString<'l>, width: jint, height: jint, dots: JString<'l>, content: JString<'l>) -> () {
    let (phone, dots, content) = (text(env, &phone)?, text(env, &dots)?, text(env, &content)?);
    // 0 is refused
    let size = [width, height].map(|side| u8::try_from(side).unwrap_or(0));
    Ok(list()?.send_picture(&phone, size, &dots, &content)?)
}

fn setFirmware(env, id: JString<'l>, firmware: JString<'l>) -> () {
    let (id, firmware) = (text(env, &id)?, text(env, &firmware)?);
    Ok(list()?.set_firmware(&id, &firmware)?)
}

}

/// The faults of the native side that the app has not fetched yet.
static FAULTS: (Mutex<VecDeque<String>>, Condvar) = (Mutex::new(VecDeque::new()), Condvar::new());

fn fault(kind: &str, text: &str, place: Option<&Location>) {
    #[cfg(target_os = "android")]
    log(&place.map_or(text.into(), |place| format!("{text} ({place})")));
    let thread = std::thread::current();
    let place = place.map(|place| (place.file(), place.line())).unzip();
    let json = json!({ "kind": kind, "text": text, "file": place.0, "line": place.1, "thread": thread.name() });
    // No panic in here: it may be told about one already.
    let mut faults = FAULTS.0.lock().unwrap_or_else(|e| e.into_inner());
    if faults.len() < 20 {
        faults.push_back(json.to_string());
        FAULTS.1.notify_one();
    }
}

/// Hear of all panics, in whatever thread, and of what goes wrong where nobody waits for the answer.
fn listen() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        before(panic);
        let text = panic.payload_as_str().unwrap_or("not a text");
        fault("panic", text, panic.location());
    }));
    nemu_host::hear_complaints(|text, place| fault("complaint", text, Some(place)));
}

/// Android drops what goes to stderr.
#[cfg(target_os = "android")]
fn log(text: &str) {
    use std::ffi::{c_char, c_int, CString};
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    const ERROR: c_int = 6;
    let text = CString::new(text).unwrap_or_default();
    // SAFETY: both texts end with 0 and live until the call returns.
    unsafe { __android_log_write(ERROR, c"nemu".as_ptr(), text.as_ptr()) };
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::Read;
    use std::os::fd::AsRawFd;

    use super::*;

    #[test]
    fn a_panic_is_told_with_its_place_and_thread() {
        listen();
        let line = line!() + 1;
        let work = || drop([0; 3][std::hint::black_box(4)..].to_vec());
        let _ = std::thread::Builder::new().name("nemu-job".into()).spawn(work).unwrap().join();
        let faults: Vec<Value> = FAULTS.0.lock().unwrap().iter().map(|json| serde_json::from_str(json).unwrap()).collect();
        let told = faults.iter().find(|fault| fault["thread"] == "nemu-job").unwrap();
        assert_eq!((&told["kind"], &told["file"], &told["line"]), (&json!("panic"), &json!(file!()), &json!(line)), "{told}");
    }

    #[test]
    fn a_file_that_the_app_has_open_stays_open() {
        let own = File::open(file!().rsplit('/').next().map(|name| Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name)).unwrap()).unwrap();
        let mut start = [0; 3];
        let Ok(mut file) = open_file(&format!("fd:{}", own.as_raw_fd())) else { panic!("it is open") };
        file.read_exact(&mut start).unwrap();
        drop(file);
        assert_eq!((&start, own.metadata().is_ok()), (b"//!", true));
        assert!(["fd:-1", "fd:x", "/nothing/here"].iter().all(|path| open_file(path).is_err()));
    }
}
