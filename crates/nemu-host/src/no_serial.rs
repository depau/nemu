//! No serial port here, which is everywhere but Linux and macOS.

pub(crate) struct Serial;

impl Serial {
    pub(crate) fn new() -> Result<Self, String> {
        Err("no serial port on this system".into())
    }

    pub(crate) fn place(&self) -> String {
        String::new()
    }

    pub(crate) fn read(&mut self, _: u64) -> Option<Vec<u8>> {
        None
    }

    pub(crate) fn write(&mut self, _: &[u8], _: u64) {}
}
