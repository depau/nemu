//! What the functions of `lib.rs` use of the crate `jni`, for a web page: the same names, but the objects are Rust's own,
//! and JavaScript makes and reads them with the functions at the end. See `web/thread.js`.

use std::marker::PhantomData;

pub mod sys {
    #![allow(non_camel_case_types)]
    pub type jboolean = u8;
    pub type jint = i32;
    pub type jlong = i64;
    pub type jsize = i32;
}

pub mod errors {
    #[derive(Debug)]
    pub struct Error(pub &'static str);

    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }
}

use errors::Error;

/// The numbers are little endian, as JavaScript has them here.
enum Object {
    Bytes(Vec<u8>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
    Shorts(Vec<i16>),
    Texts(Vec<*mut Object>),
}

/// One call: what it threw, 'i' for an IOException and 's' for others, and then the message.
#[derive(Default)]
pub struct Call(Option<String>);

macro_rules! objects {
    ($($name:ident)*) => { pub mod objects { $(
        #[repr(transparent)]
        pub struct $name<'l>(pub(super) *mut super::Object, pub(super) super::PhantomData<&'l ()>);

        impl $name<'_> {
            #[allow(dead_code)]
            pub fn is_null(&self) -> bool {
                self.0.is_null()
            }
        }

        impl Default for $name<'_> {
            fn default() -> Self {
                $name(std::ptr::null_mut(), super::PhantomData)
            }
        }

        impl<'l> AsRef<$name<'l>> for $name<'l> {
            fn as_ref(&self) -> &Self {
                self
            }
        }
    )* } };
}

objects!(JObject JString JByteBuffer JIntArray JLongArray JShortArray JObjectArray);
use objects::*;

impl JObject<'_> {
    pub fn null() -> Self {
        Self::default()
    }
}

impl<'l> From<JObject<'l>> for JString<'l> {
    fn from(object: JObject<'l>) -> Self {
        JString(object.0, PhantomData)
    }
}

#[repr(transparent)]
pub struct JNIEnv<'l>(*mut Call, PhantomData<&'l ()>);

type Result<T> = std::result::Result<T, Error>;

fn made(object: Object) -> *mut Object {
    Box::into_raw(Box::new(object))
}

macro_rules! inside {
    ($object:expr, $kind:ident) => {
        // SAFETY: JavaScript gives only what `nemu_make` made, and drops it after the call.
        match unsafe { $object.0.as_mut() } {
            Some(Object::$kind(all)) => all,
            _ => return Err(Error("another object was expected")),
        }
    };
}

fn put<T: Copy>(all: &mut [T], start: i32, from: &[T]) -> Result<()> {
    let to = all.get_mut(start as usize..start as usize + from.len()).ok_or(Error("the array is too short"))?;
    to.copy_from_slice(from);
    Ok(())
}

impl<'l> JNIEnv<'l> {
    pub fn exception_check(&self) -> Result<bool> {
        // SAFETY: it lives as long as the call
        Ok(unsafe { &*self.0 }.0.is_some())
    }

    pub fn throw_new(&mut self, class: &str, text: String) -> Result<()> {
        // SAFETY: it lives as long as the call
        unsafe { &mut *self.0 }.0 = Some(format!("{}{text}", if class.ends_with("IOException") { 'i' } else { 's' }));
        Ok(())
    }

    pub fn get_string(&mut self, string: &JString) -> Result<String> {
        Ok(String::from_utf8_lossy(inside!(string, Bytes)).into_owned())
    }

    pub fn new_string(&mut self, text: impl AsRef<str>) -> Result<JString<'l>> {
        Ok(JString(made(Object::Bytes(text.as_ref().into())), PhantomData))
    }

    pub fn get_array_length(&mut self, array: &impl Array) -> Result<i32> {
        array.length()
    }

    pub fn get_object_array_element(&mut self, array: &JObjectArray, at: i32) -> Result<JObject<'l>> {
        let text = JString(*inside!(array, Texts).get(at as usize).ok_or(Error("no such element"))?, PhantomData);
        Ok(JObject(made(Object::Bytes(inside!(text, Bytes).clone())), PhantomData))
    }

    pub fn delete_local_ref(&mut self, string: JString) -> Result<()> {
        // SAFETY: it was made in the call, and nothing else has it
        unsafe { nemu_drop(string.0) };
        Ok(())
    }

    pub fn new_object_array(&mut self, length: i32, _: &str, _: JObject) -> Result<JObjectArray<'l>> {
        Ok(JObjectArray(nemu_make(4, length as usize), PhantomData))
    }

    pub fn set_object_array_element(&mut self, array: &JObjectArray, at: i32, text: JString) -> Result<()> {
        *inside!(array, Texts).get_mut(at as usize).ok_or(Error("no such element"))? = text.0;
        Ok(())
    }

    pub fn new_int_array(&mut self, length: i32) -> Result<JIntArray<'l>> {
        Ok(JIntArray(nemu_make(1, length as usize), PhantomData))
    }

    pub fn set_int_array_region(&mut self, array: &JIntArray, start: i32, from: &[i32]) -> Result<()> {
        put(inside!(array, Ints), start, from)
    }

    pub fn set_long_array_region(&mut self, array: &JLongArray, start: i32, from: &[i64]) -> Result<()> {
        put(inside!(array, Longs), start, from)
    }

    pub fn set_short_array_region(&mut self, array: &JShortArray, start: i32, from: &[i16]) -> Result<()> {
        put(inside!(array, Shorts), start, from)
    }

    pub fn get_short_array_region(&mut self, array: &JShortArray, start: i32, to: &mut [i16]) -> Result<()> {
        let all = inside!(array, Shorts);
        to.copy_from_slice(all.get(start as usize..start as usize + to.len()).ok_or(Error("the array is too short"))?);
        Ok(())
    }

    pub fn get_direct_buffer_address(&self, buffer: &JByteBuffer) -> Result<*mut u8> {
        Ok(inside!(buffer, Bytes).as_mut_ptr())
    }

    pub fn get_direct_buffer_capacity(&self, buffer: &JByteBuffer) -> Result<usize> {
        Ok(inside!(buffer, Bytes).len())
    }
}

pub trait Array {
    fn length(&self) -> Result<i32>;
}

impl Array for JShortArray<'_> {
    fn length(&self) -> Result<i32> {
        Ok(inside!(self, Shorts).len() as i32)
    }
}

impl Array for JObjectArray<'_> {
    fn length(&self) -> Result<i32> {
        Ok(inside!(self, Texts).len() as i32)
    }
}

// ---- For JavaScript ----

/// An object of zeros: 0 bytes or a text in UTF-8, 1 ints, 2 longs, 3 shorts, 4 texts.
#[unsafe(no_mangle)]
extern "C" fn nemu_make(kind: u32, length: usize) -> *mut Object {
    made(match kind {
        0 => Object::Bytes(vec![0; length]),
        1 => Object::Ints(vec![0; length]),
        2 => Object::Longs(vec![0; length]),
        3 => Object::Shorts(vec![0; length]),
        _ => Object::Texts(vec![std::ptr::null_mut(); length]),
    })
}

/// Where its contents are. Those of texts are other objects, which it drops with itself.
#[unsafe(no_mangle)]
unsafe extern "C" fn nemu_data(object: *mut Object) -> *mut u8 {
    match &mut *object {
        Object::Bytes(all) => all.as_mut_ptr(),
        Object::Ints(all) => all.as_mut_ptr().cast(),
        Object::Longs(all) => all.as_mut_ptr().cast(),
        Object::Shorts(all) => all.as_mut_ptr().cast(),
        Object::Texts(all) => all.as_mut_ptr().cast(),
    }
}

/// How many elements it has.
#[unsafe(no_mangle)]
unsafe extern "C" fn nemu_length(object: *mut Object) -> usize {
    match &*object {
        Object::Bytes(all) => all.len(),
        Object::Ints(all) => all.len(),
        Object::Longs(all) => all.len(),
        Object::Shorts(all) => all.len(),
        Object::Texts(all) => all.len(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn nemu_drop(object: *mut Object) {
    if object.is_null() {
        return;
    }
    if let Object::Texts(all) = *Box::from_raw(object) {
        all.into_iter().for_each(|text| nemu_drop(text));
    }
}

/// The first argument of all functions of `Native`.
#[unsafe(no_mangle)]
extern "C" fn nemu_begin() -> *mut Call {
    Box::into_raw(Box::default())
}

/// What was thrown, as a text, or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn nemu_end(call: *mut Call) -> *mut Object {
    Box::from_raw(call).0.map_or(std::ptr::null_mut(), |text| made(Object::Bytes(text.into())))
}

/// Start a thread that calls functions for the page: `serve` throws in JavaScript, so that the thread's worker goes on
/// without it, with the thread's own stack.
#[unsafe(no_mangle)]
extern "C" fn nemu_serve() {
    #[link(wasm_import_module = "nemu")]
    extern "C" {
        fn serve();
    }
    // SAFETY: nothing on this stack has to be dropped
    std::thread::spawn(|| unsafe { serve() });
}
