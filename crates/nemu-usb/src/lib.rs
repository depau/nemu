//! The computer's end of a phone's USB cable.
//!
//! [`Port`] is the socket: it finds the phone, resets it, and turns transfers of any size into
//! packets. [`Remote`] lends the phone on it to another computer, with [`usbip`] or [`redir`].
//! Both are protocols only, bytes in and bytes out; [`net`] has TCP listeners for hosts that
//! want them.

pub mod net;
mod port;
pub mod redir;
mod remote;
pub mod usbip;

pub use port::{Finished, Port, Status, Transfer};
pub use remote::{Protocol, Remote, State};
