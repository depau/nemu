//! nemu-core — what the machines of all families share.
//!
//! Family-agnostic: address windows, components on a bus, storage and cables, and what a phone
//! does to the outside. Knows nothing about
//! Nokia; families (`nemu-family-rap`, `nemu-family-dct3`, …) provide the
//! silicon behaviors, profiles (see nemu-profile) provide the facts.

pub mod block;
pub mod bus;
pub mod camera;
pub mod event;
pub mod fat;
pub mod serde_array;
mod snapshot_part;
pub mod usb;

pub use block::BlockDevice;
pub use bus::{Bus, Component, Width};
pub use camera::{CameraFrame, Plane};
pub use event::{Event, Output, SAMPLE_RATE};
