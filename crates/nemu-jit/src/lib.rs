//! The JIT described in docs/jit.md. So far: which function the guest is in, and what of
//! it ran.

mod profile;
pub use profile::{Block, Jump, Profile, Seen};
