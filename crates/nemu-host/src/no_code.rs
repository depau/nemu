//! There is no JIT here, and so no compiled code to keep.

use std::path::Path;
use std::sync::Arc;

pub(crate) enum Cache {}

#[derive(Clone)]
pub(crate) enum Place {}

impl Cache {
    pub fn new(_: &Path) -> Option<Self> {
        None
    }

    pub fn tidy(&self, _: &[String]) {
        match *self {}
    }
}

impl Place {
    pub fn new(cache: &Arc<Cache>, _: &str) -> Option<Self> {
        match **cache {}
    }

    pub fn delete(&self) {
        match *self {}
    }

    pub fn take(&self) -> Option<Vec<u8>> {
        match *self {}
    }

    pub fn write(&self, _: &[u8]) {
        match *self {}
    }
}
