//! When the display goes away, as at a logout or when the compositor crashes, GTK ends the process with `_exit`.
//! This gets the word before it does, on the same thread, so GTK waits until the phones are saved.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::null_mut;
use std::sync::Once;

use crate::save_before_end;

extern "C" {
    fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn _exit(code: c_int) -> !;
}

const RTLD_LAZY: c_int = 1;
/// Only if the program has it already.
const RTLD_NOLOAD: c_int = 4;
const G_LOG_LEVEL_MESSAGE: c_int = 1 << 5;

/// `GLogField`.
#[repr(C)]
struct Field {
    key: *const c_char,
    value: *const c_void,
    length: isize,
}

type Write = extern "C" fn(c_int, *const Field, usize, *mut c_void) -> c_int;
type Lost = extern "C" fn(*mut c_void) -> c_int;

/// Call it when GTK has started: it sets its own handler for X11 then. Without GTK, as in tests, nothing happens.
pub fn watch() {
    // SAFETY: the types are those of GLib's and Xlib's headers, and neither library is ever let go.
    unsafe {
        // GDK's messages do not reach a handler, only the writer.
        let set = find(c"libglib-2.0.so.0", c"g_log_set_writer_func");
        let default = find(c"libglib-2.0.so.0", c"g_log_writer_default");
        if !set.is_null() && !default.is_null() {
            let set: extern "C" fn(Write, *mut c_void, *mut c_void) = std::mem::transmute(set);
            set(on_message, default, null_mut());
        }
        let set = find(c"libX11.so.6", c"XSetIOErrorHandler");
        if !set.is_null() {
            let set: extern "C" fn(Lost) -> *mut c_void = std::mem::transmute(set);
            set(on_lost_x11);
        }
    }
}

unsafe fn find(library: &CStr, name: &CStr) -> *mut c_void {
    let library = dlopen(library.as_ptr(), RTLD_LAZY | RTLD_NOLOAD);
    if library.is_null() { null_mut() } else { dlsym(library, name.as_ptr()) }
}

/// On Wayland GDK says that the connection is lost, and ends the process. It has hardly any other messages, and a
/// phone goes on after it is saved.
extern "C" fn on_message(level: c_int, fields: *const Field, count: usize, default: *mut c_void) -> c_int {
    // SAFETY: GLib gives so many fields, and the domain is a string that ends with 0. `default` is
    // `g_log_writer_default`, see `watch`.
    unsafe {
        let gdk = std::slice::from_raw_parts(fields, count)
            .iter()
            .any(|f| CStr::from_ptr(f.key) == c"GLIB_DOMAIN" && CStr::from_ptr(f.value.cast()) == c"Gdk");
        let default: Write = std::mem::transmute(default);
        let result = default(level, fields, count, null_mut());
        if gdk && level & G_LOG_LEVEL_MESSAGE != 0 {
            save_before_end();
        }
        result
    }
}

/// GTK and Nucleus each have a connection, and a thread that notices. The second one waits here.
extern "C" fn on_lost_x11(_: *mut c_void) -> c_int {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        save_before_end();
        // SAFETY: as GTK's own handler does
        unsafe { _exit(1) }
    });
    0
}
