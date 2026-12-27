//! The JIT described in docs/jit.md: which function the guest is in and what of it ran, and
//! with the feature `cranelift` or `wasm`, the translation of what is worth it.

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
mod profile;
#[cfg(any(feature = "cranelift", feature = "wasm"))]
mod stored;
#[cfg(any(feature = "cranelift", feature = "wasm", test))]
mod saved;

#[cfg(any(feature = "cranelift", feature = "wasm"))]
pub use cache::{Stats, Translator};
pub use profile::{Block, Function, Jump, Profile, Seen};
