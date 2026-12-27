//! Address decode and component attachment.
//!
//! A phone's memory map is a list of (kind, base, size, component) windows.
//! Profiles supply the windows; components supply register behavior.

/// Size of a register access. FIFOs move as many bytes as the access has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    Byte,
    Half,
    Word,
}

/// Register-level device behavior, as seen by the bus.
///
/// One trait object per address window; the bus forwards reads/writes to it.
/// Families implement this for their silicon; profiles attach instances.
pub trait Component: Send {
    /// Read a register. `offset` is relative to the component's base.
    /// The caller drops the bits above `width`.
    fn read(&mut self, offset: u32, width: Width) -> u32;
    /// Write a register. `offset` is relative to the component's base; the bits of
    /// `value` above `width` are 0.
    fn write(&mut self, offset: u32, value: u32, width: Width);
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

    fn find(&mut self, addr: u32) -> Result<&mut Window, BusError> {
        self.windows
            .iter_mut()
            .find(|w| addr.wrapping_sub(w.base) < w.size)
            .ok_or(BusError::Unmapped(addr))
    }

    pub fn read(&mut self, addr: u32, width: Width) -> Result<u32, BusError> {
        let w = self.find(addr)?;
        Ok(w.comp.read(addr - w.base, width))
    }

    pub fn write(&mut self, addr: u32, value: u32, width: Width) -> Result<(), BusError> {
        let w = self.find(addr)?;
        w.comp.write(addr - w.base, value, width);
        Ok(())
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}
