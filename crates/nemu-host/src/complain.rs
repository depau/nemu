//! What goes wrong without the user being asked: told on stderr, and to whoever reports it.

use std::fmt::Display;
use std::panic::Location;
use std::sync::OnceLock;

type Listener = fn(&str, &Location);
static LISTENER: OnceLock<Listener> = OnceLock::new();

/// Hear of everything that nobody else is told, with the place in the source. The texts can hold paths and
/// names of the user.
pub fn hear_complaints(listener: Listener) {
    let _ = LISTENER.set(listener);
}

#[track_caller]
pub(crate) fn complain(what: impl Display) {
    let what = what.to_string();
    eprintln!("{what}");
    if let Some(listener) = LISTENER.get() {
        listener(&what, Location::caller());
    }
}
