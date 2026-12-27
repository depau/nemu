//! The JIT described in docs/jit.md: which function the guest is in and what of it ran, and
//! with the feature `cranelift`, the translation of what is worth it.

#[cfg(feature = "cranelift")]
mod cache;
#[cfg(feature = "cranelift")]
mod cranelift;
#[cfg(feature = "cranelift")]
mod facts;
#[cfg(any(feature = "cranelift", test))]
mod function;
#[cfg(feature = "cranelift")]
mod lift;
mod profile;
#[cfg(feature = "cranelift")]
mod stored;
#[cfg(any(feature = "cranelift", test))]
mod saved;

#[cfg(feature = "cranelift")]
pub use cache::{Stats, Translator};
pub use profile::{Block, Function, Jump, Profile, Seen};
