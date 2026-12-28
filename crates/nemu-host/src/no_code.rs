//! Without compiled code of earlier sessions. Who can change that file can run code in Nemu, and only
//! on Unix does Nemu know how to see whose file it is. The phone learns again at each start.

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
