//! nemu-profile — load phone hardware facts from KDL files.
//!
//! A profile is pure data: components by name, their address windows and
//! static parameters, each fact carrying an evidence tag where the value
//! is still research-derived. Assembly into a `Machine` happens in the
//! family layer, which owns the component registry.

mod parse;

pub use parse::{load, CertificateSpec, ComponentSpec, Fact, Profile, ProfileError};
