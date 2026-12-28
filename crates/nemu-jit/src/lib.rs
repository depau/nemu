//! The JIT described in docs/jit.md: which function the guest is in and what of it ran, and
//! with the feature `cranelift` or `wasm`, the translation of what is worth it.

#[cfg(any(
    all(feature = "wasm", not(feature = "cranelift"), not(target_arch = "wasm32")),
    all(feature = "cranelift", not(feature = "wasm"), target_arch = "wasm32")
))]
compile_error!("this target needs the other backend: `wasm` for wasm32, `cranelift` elsewhere, or simply both");

#[cfg(any(feature = "cranelift", feature = "wasm"))]
mod cache;
#[cfg(all(feature = "cranelift", not(target_arch = "wasm32")))]
#[path = "cranelift.rs"]
mod backend;
#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
#[path = "wasm/mod.rs"]
mod backend;
#[cfg(any(feature = "cranelift", feature = "wasm"))]
mod facts;
#[cfg(any(feature = "cranelift", feature = "wasm", test))]
mod function;
#[cfg(any(feature = "cranelift", feature = "wasm"))]
mod lift;
#[cfg(all(feature = "cranelift", not(target_arch = "wasm32")))]
mod pages;
mod profile;
#[cfg(any(feature = "cranelift", feature = "wasm"))]
mod stored;
#[cfg(any(feature = "cranelift", feature = "wasm", test))]
mod saved;

#[cfg(any(feature = "cranelift", feature = "wasm"))]
pub use cache::{Stats, Translator};
pub use profile::{Block, Function, Jump, Profile, Seen};
