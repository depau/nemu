//! Real phones at a USB socket of this device.

use super::*;

use jni::objects::JByteArray;
use nemu_host::{real_phones, RealPhone};

/// Those that are open, by their handles.
static OPEN: Mutex<(jlong, BTreeMap<jlong, Arc<RealPhone>>)> = Mutex::new((0, BTreeMap::new()));

/// Give them back to the system before the process ends.
pub(super) fn close_all() {
    let open = std::mem::take(&mut OPEN.lock().unwrap_or_else(|e| e.into_inner()).1);
    drop(open);
}

fn open(handle: jlong) -> Result<Arc<RealPhone>, Fault> {
    OPEN.lock().unwrap().1.get(&handle).cloned().ok_or(Fault::Caller("this phone is not open"))
}

native! { 'l

fn realPhones(env) -> JString<'l> {
    let found: Value = real_phones().iter().map(|p| p.show()).collect();
    Ok(env.new_string(found.to_string())?)
}

fn openReal(env, id: JString<'l>) -> jlong {
    let id = text(env, &id)?;
    let found = real_phones().into_iter().find(|p| p.id == id).ok_or_else(|| "The phone is not connected.".to_string())?;
    let phone = RealPhone::open(&found).map_err(|p| p.to_string())?;
    let mut open = OPEN.lock().unwrap();
    open.0 += 1;
    let handle = open.0;
    open.1.insert(handle, Arc::new(phone));
    Ok(handle)
}

fn closeReal(env, phone: jlong) -> () {
    let phone = OPEN.lock().unwrap().1.remove(&phone);
    drop(phone); // may take a moment, so without the lock
    Ok(())
}

fn closeReals(env) -> () {
    close_all();
    Ok(())
}

fn listReal(env, phone: jlong, card: jboolean, path: JString<'l>) -> jlong {
    let place = place(env, card, &path)?;
    Ok(open(phone)?.list(place) as jlong)
}

fn copyFromReal(env, phone: jlong, card: jboolean, path: JString<'l>, to: JString<'l>) -> jlong {
    let (place, to) = (place(env, card, &path)?, text(env, &to)?);
    Ok(open(phone)?.copy_from(Some(place), Path::new(&to))? as jlong)
}

fn contactsOfReal(env, phone: jlong) -> jlong {
    Ok(open(phone)?.contacts() as jlong)
}

fn cancelReal(env, phone: jlong, request: jlong) -> () {
    open(phone)?.cancel(request as u64);
    Ok(())
}

fn resultsOfReal(env, phone: jlong) -> JString<'l> {
    Ok(env.new_string(Value::from(open(phone)?.results()).to_string())?)
}

fn progressOfReal(env, phone: jlong, out: JLongArray<'l>) -> () {
    let (request, amount) = open(phone)?.progress().unwrap_or_default();
    Ok(env.set_long_array_region(&out, 0, &[request as jlong, amount as jlong])?)
}

fn realIsGone(env, phone: jlong) -> jboolean {
    Ok(open(phone)?.end().is_some().into())
}

fn realPlugged(env, device: JString<'l>, name: JString<'l>, classes: JByteArray<'l>, file: jint) -> () {
    let (_device, _name) = (text(env, &device)?, text_or_null(env, &name)?);
    let (_classes, _file) = (env.convert_byte_array(&classes)?, file);
    #[cfg(target_os = "android")]
    {
        use std::os::fd::BorrowedFd;
        // SAFETY: the app closes the connection only after this call.
        let file = (_file >= 0).then(|| unsafe { BorrowedFd::borrow_raw(_file) });
        nemu_host::real_phone_plugged(&_device, _name.as_deref(), &_classes, file)?;
    }
    Ok(())
}

fn realUnplugged(env, device: JString<'l>) -> () {
    let _device = text(env, &device)?;
    #[cfg(target_os = "android")]
    nemu_host::real_phone_unplugged(&_device);
    Ok(())
}

}
