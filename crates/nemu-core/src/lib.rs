//! nemu-core — machine assembly for phone emulation.
//!
//! Family-agnostic: knows about address windows, components sitting on a bus,
//! a scheduler drumbeat and an outbound event stream. Knows nothing about
//! Nokia; families (`nemu-family-rap`, `nemu-family-dct3`, …) provide the
//! silicon behaviors, profiles (see nemu-profile) provide the facts.

pub mod block;
pub mod bus;
pub mod event;
pub mod fat;
pub mod machine;
pub mod usb;

pub use block::BlockDevice;
pub use bus::{Bus, Component, Width};
pub use event::Event;
pub use machine::Machine;
