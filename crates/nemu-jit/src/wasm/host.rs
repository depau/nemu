//! What the backend needs from JavaScript: the functions of `js/nemu_jit.js`, which says
//! how a page provides them.
//!
//! The emulator has to be linked with `-C link-arg=--export-table -C link-arg=--growable-table`,
//! since generated code lies in its function table.

use std::time::Duration;

#[link(wasm_import_module = "nemu_jit")]
extern "C" {
    /// Milliseconds since any moment.
    fn now() -> f64;
    /// Add empty slots to the function table. Returns the first, or -1.
    fn table_grow(slots: u32) -> i32;
    fn table_clear(slot: u32);
    /// Compile a module and run its element section, which puts its functions into the table.
    /// Returns 0 if the engine refuses.
    fn instantiate(module: *const u8, bytes: usize) -> u32;
}

pub fn grow(slots: u32) -> Option<u32> {
    // SAFETY: new slots change nothing
    u32::try_from(unsafe { table_grow(slots) }).ok()
}

/// # Safety
/// Nothing may call the function in `slot` any more.
pub unsafe fn clear(slot: u32) {
    table_clear(slot);
}

/// # Safety
/// The module must only do what is right for this program: it has its memory and its table.
pub unsafe fn load(module: &[u8]) -> bool {
    instantiate(module.as_ptr(), module.len()) != 0
}

/// `std::time::Instant` panics on this target.
#[derive(Clone, Copy)]
pub struct Instant(f64);

impl Instant {
    pub fn now() -> Self {
        // SAFETY: it only reads a clock
        Instant(unsafe { now() })
    }

    pub fn elapsed(self) -> Duration {
        Duration::from_secs_f64((Self::now().0 - self.0).max(0.0) / 1e3)
    }
}
