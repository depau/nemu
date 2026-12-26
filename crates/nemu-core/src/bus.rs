//! Address decode and component attachment.
//!
//! A phone's memory map is a list of (kind, base, size, component) windows.
//! Profiles supply the windows; components supply register behavior.

/// Register-level device behavior, as seen by the bus.
///
/// One trait object per address window; the bus forwards reads/writes to it.
/// Families implement this for their silicon; profiles attach instances.
pub trait Component: Send {
    /// Read a register. `offset` is relative to the component's base.
    fn read(&mut self, offset: u32) -> u32;
    /// Write a register. `offset` is relative to the component's base.
    fn write(&mut self, offset: u32, value: u32);
    /// Component name as used in the profile (diagnostics).
    fn name(&self) -> &str;
}

/// Physical memory map: decoded windows plus RAM backing.
///
/// Windows do not overlap — validated at attach time, fail loud.
pub struct Bus {
    windows: Vec<Window>,
}

struct Window {
    base: u32,
    size: u32,
    comp: Box<dyn Component>,
}

#[derive(Debug, thiserror::Error)]
pub enum BusError {
    #[error("address 0x{0:08X} unmapped")]
    Unmapped(u32),
    #[error("window 0x{0:08X}+0x{1:X} ({2}) overlaps existing mapping")]
    Overlap(u32, u32, String),
}

impl Bus {
    pub fn new() -> Self {
        Self { windows: Vec::new() }
    }

    /// Attach a component at `[base, base+size)`. Rejects overlap.
    pub fn attach(
        &mut self,
        base: u32,
        size: u32,
        comp: Box<dyn Component>,
    ) -> Result<(), BusError> {
        let end = base.checked_add(size).expect("window overflows u32");
        for w in &self.windows {
            let wend = w.base + w.size;
            if base < wend && w.base < end {
                return Err(BusError::Overlap(base, size, comp.name().to_string()));
            }
        }
        self.windows.push(Window { base, size, comp });
        Ok(())
    }

    fn find(&self, addr: u32) -> Option<&Window> {
        self.windows
            .iter()
            .find(|w| addr >= w.base && addr - w.base < w.size)
    }

    pub fn read(&mut self, addr: u32) -> Result<u32, BusError> {
        let offset = match self.find(addr) {
            Some(w) => addr - w.base,
            None => return Err(BusError::Unmapped(addr)),
        };
        let idx = self.find_index(addr).expect("found above");
        Ok(self.windows[idx].comp.read(offset))
    }

    pub fn write(&mut self, addr: u32, value: u32) -> Result<(), BusError> {
        let offset = match self.find(addr) {
            Some(w) => addr - w.base,
            None => return Err(BusError::Unmapped(addr)),
        };
        let idx = self.find_index(addr).expect("found above");
        self.windows[idx].comp.write(offset, value);
        Ok(())
    }

    fn find_index(&self, addr: u32) -> Option<usize> {
        self.windows
            .iter()
            .position(|w| addr >= w.base && addr - w.base < w.size)
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}
