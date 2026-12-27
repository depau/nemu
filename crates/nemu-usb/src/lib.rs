//! The computer's end of a phone's USB cable.
//!
//! [`Port`] is the socket: it finds the phone, resets it, and turns transfers of any size into
//! packets. What uses the phone on it:
//!
//! - [`Computer`]: Nemu itself. [`files`] reaches the phone's files and [`contacts`] over
//!   [`phonet`].
//! - [`Remote`]: another computer, over [`usbip`] or [`redir`]. Both are protocols only, bytes in
//!   and bytes out; [`net`] has TCP listeners for hosts that want them.

mod computer;
pub mod contacts;
pub mod files;
mod log;
pub mod net;
pub mod phonet;
mod port;
pub mod redir;
mod remote;
pub mod usbip;

pub use computer::{Computer, Offer};
pub use port::{Finished, Link, Port, Status, Transfer};
pub use remote::{Protocol, Remote, State};
