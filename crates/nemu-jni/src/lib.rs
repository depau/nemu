//! The functions of `Native.kt`, where they are documented. Nothing is decided here.
//!
//! No panic crosses the border: [`guard`] turns each failure into an exception.

#[cfg(not(target_os = "android"))]
mod player;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use jni::objects::{JByteBuffer, JIntArray, JObject, JObjectArray, JShortArray, JString};
use jni::sys::{jboolean, jint, jlong, jsize};
use jni::JNIEnv;
use nemu_host::{new_identity, Identity, Key, Legacy, Oddity, Phone, Phones, State, SCREEN};
use serde_json::{Map, Value};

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
            #[allow(non_snake_case)]
            extern "system" fn $name<$l>(mut env: JNIEnv<$l>, _: JObject<$l> $(, $arg: $type)*) -> $result {
                #[allow(unused_variables)]
                guard(&mut env, |$env| $body)
            }
        )*
    };
}

static PHONES: OnceLock<Phones> = OnceLock::new();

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

fn object(json: &str) -> Result<Map<String, Value>, Fault> {
    serde_json::from_str(json).map_err(|_| Fault::Caller("this is not a JSON object"))
}

fn milliseconds(time: jint) -> Duration {
    Duration::from_millis(time.max(0) as u64)
}

const KEYS: [Key; 11] = [
    Key::Star,
    Key::Hash,
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Centre,
    Key::SoftLeft,
    Key::SoftRight,
    Key::Call,
    Key::End,
];

/// Bits in the flags of the status.
const SOUNDS: jint = 1;
const MUSIC: jint = 2;
const OFF_BY_ITSELF: jint = 4;
const NEEDS_RESTART: jint = 8;
const REFUSES_IMEI: jint = 16;
const NO_SOUND: jint = 32;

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

fn setUp(env, data: JString<'l>, bundled: JString<'l>, legacy: JString<'l>) -> () {
    static ONCE: Mutex<()> = Mutex::new(());
    let _once = ONCE.lock().unwrap_or_else(|e| e.into_inner());
    if PHONES.get().is_some() {
        return Ok(());
    }
    #[cfg(target_os = "android")]
    log_panics();
    let (data, bundled) = (text(env, &data)?, text_or_null(env, &bundled)?);
    let old = text_or_null(env, &legacy)?.map(|json| object(&json)).transpose()?.unwrap_or_default();
    let is = |key| old.get(key) == Some(&Value::Bool(true));
    let skin = old.get("skin").and_then(Value::as_str).map(Into::into);
    let legacy = Legacy { skin, started: is("started"), failed: is("failed") };
    let phones = Phones::new(Path::new(&data), bundled.as_deref().map(Path::new), legacy)?;
    let _ = PHONES.set(phones);
    Ok(())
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
        ]);
        let [speed, clock, target, megahertz] = [s.speed, s.clock, s.target, s.megahertz].map(|n| n as jint);
        let (picture, texts, not_saved) = (s.pictures as jint, s.texts as jint, s.failed_saves as jint);
        [state, speed, clock, target, megahertz, s.vibra.into(), picture, texts, not_saved, flags]
    });
    Ok(env.set_int_array_region(&out, 0, &numbers)?)
}

fn texts(env, phone: jlong) -> JString<'l> {
    let texts = open(phone)?.with_status(|s| {
        let texts = [("startError", &s.start_error), ("saveError", &s.save_error), ("crash", &s.crash), ("notice", &s.notice)];
        let said = texts.into_iter().filter_map(|(key, text)| Some((key.into(), text.clone()?.into())));
        let mut texts: Map<String, Value> = said.collect();
        if s.saved_at != 0 {
            texts.insert("savedAt".into(), s.saved_at.into());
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
    if size < SCREEN[0] * SCREEN[1] * 4 {
        return Err(Fault::Caller("the buffer is too small"));
    }
    let frame = phone.frame();
    let serial = frame.serial as jint;
    if serial != seen {
        // SAFETY: the buffer has this size, and Java keeps it until the call returns.
        let out = unsafe { std::slice::from_raw_parts_mut(at, SCREEN[0] * SCREEN[1] * 4) };
        for (to, from) in out.chunks_exact_mut(4).zip(frame.pixels.chunks_exact(3)) {
            to.copy_from_slice(&[from[0], from[1], from[2], 0xFF]);
        }
    }
    Ok(serial)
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
    Ok(flags(&[(mixer.sounds(), SOUNDS), (mixer.streams(), MUSIC)]))
}

fn playSound(env, phone: jlong, on: jboolean) -> () {
    let (_its, _on) = (open(phone)?, on != 0);
    #[cfg(not(target_os = "android"))]
    player::play(phone, _its, _on);
    Ok(())
}

fn start(env, phone: jlong) -> () {
    open(phone)?.start();
    Ok(())
}

fn pause(env, phone: jlong, on: jboolean) -> () {
    open(phone)?.pause(on != 0);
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

fn save(env, phone: jlong) -> () {
    Ok(open(phone)?.save()?)
}

fn setTarget(env, phone: jlong, percent: jint) -> () {
    open(phone)?.set_target(percent.max(1) as u32);
    Ok(())
}

fn key(env, phone: jlong, key: jint, down: jboolean) -> () {
    let key = match key {
        0..=9 => Key::Digit(key as u8),
        _ => *usize::try_from(key - 10).ok().and_then(|i| KEYS.get(i)).ok_or(Fault::Caller("there is no such key"))?,
    };
    open(phone)?.key(key, down != 0);
    Ok(())
}

fn waitForPhones(env, seen: jlong, millis: jint) -> jlong {
    Ok(list()?.wait(seen as u64, milliseconds(millis)) as jlong)
}

fn phones(env) -> JString<'l> {
    Ok(env.new_string(list()?.list().to_string())?)
}

fn add(env, name: JString<'l>, skin: JString<'l>) -> JString<'l> {
    let (name, skin) = (text(env, &name)?, text(env, &skin)?);
    Ok(env.new_string(list()?.add(&name, &skin)?)?)
}

fn change(env, id: JString<'l>, fields: JString<'l>) -> () {
    let (id, fields) = (text(env, &id)?, text(env, &fields)?);
    Ok(list()?.change(&id, &object(&fields)?)?)
}

fn duplicate(env, id: JString<'l>, name: JString<'l>) -> JString<'l> {
    let (id, name) = (text(env, &id)?, text(env, &name)?);
    Ok(env.new_string(list()?.duplicate(&id, &name)?)?)
}

fn erase(env, id: JString<'l>) -> () {
    let id = text(env, &id)?;
    Ok(list()?.erase(&id)?)
}

fn delete(env, id: JString<'l>) -> () {
    let id = text(env, &id)?;
    Ok(list()?.delete(&id)?)
}

fn freeName(env, wanted: JString<'l>) -> JString<'l> {
    let wanted = text(env, &wanted)?;
    Ok(env.new_string(list()?.free_name(&wanted))?)
}

fn newIdentity(env) -> JObjectArray<'l> {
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

fn firmware(env) -> JString<'l> {
    Ok(env.new_string(list()?.firmware().to_string())?)
}

fn installFirmware(env, paths: JObjectArray<'l>, replace: jboolean) -> JString<'l> {
    let mut files = Vec::new();
    for i in 0..env.get_array_length(&paths)? {
        let path = env.get_object_array_element(&paths, i)?.into();
        files.push(PathBuf::from(text(env, &path)?));
        env.delete_local_ref(path)?;
    }
    Ok(env.new_string(list()?.install_firmware(&files, replace != 0)?)?)
}

}

/// Android drops what goes to stderr.
#[cfg(target_os = "android")]
fn log_panics() {
    use std::ffi::{c_char, c_int, CString};
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    const ERROR: c_int = 6;
    std::panic::set_hook(Box::new(|panic| {
        let text = CString::new(panic.to_string()).unwrap_or_default();
        // SAFETY: both texts end with 0 and live until the call returns.
        unsafe { __android_log_write(ERROR, c"nemu".as_ptr(), text.as_ptr()) };
    }));
}
