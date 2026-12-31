//! nemu: physical memory behind a small trait, adapted from c3emu's owned
//! RAM page store (`crates/c3emu/src/cpu/mod.rs` commit
//! 9b0d3ae2da326e109428f64d8760ea823ee1b648). The Cpu owns a `Box<dyn Bus>`
//! and routes every physical access to it; `RamBus` reproduces the original
//! lazily-allocated 4 KB sparse-page behaviour for tests and simple machines.
//! Device fan-out belongs to nemu-core's own bus implementation; there is
//! deliberately no MMIO-window glue here.
//!
//! Design note (documented per the nemu contract): `Read/Write {8,16,32}` —
//! handlers only ever load or store 1/2/4 bytes. Accesses that would cross a
//! 4 KB page are first split by the CPU into bytewise accesses, so an
//! implementation may assume an access never crosses a page boundary. Reads of
//! unmapped addresses return `READ_UNMAPPED` (c3emu's hooks live in the CPU;
//! the bus only reports mappedness).

use std::ops::Range;

use crate::uc_error;

pub(crate) const PAGE_BITS: u32 = 12;
pub(crate) const PAGES: usize = 1 << (32 - PAGE_BITS);

/// Physical memory as the CPU core sees it. All addresses are 32-bit
/// physical.
pub trait Bus {
    /// Physical address lines decoded by this bus. The CPU reads this once at construction
    /// and applies it when translating an address, never to guest registers or on a TLB hit.
    fn address_mask(&self) -> u32 {
        u32::MAX
    }

    fn read8(&mut self, addr: u32) -> Result<u8, uc_error>;
    fn read16(&mut self, addr: u32) -> Result<u16, uc_error>;
    fn read32(&mut self, addr: u32) -> Result<u32, uc_error>;
    fn write8(&mut self, addr: u32, v: u8) -> Result<(), uc_error>;
    fn write16(&mut self, addr: u32, v: u16) -> Result<(), uc_error>;
    fn write32(&mut self, addr: u32, v: u32) -> Result<(), uc_error>;

    /// Is `addr` mapped memory? Unmapped accesses raise the CPU's memory
    /// hooks (which may map the page and retry) before failing the run.
    fn mapped(&self, _addr: u32) -> bool {
        true
    }

    /// Memory that changed other than by the bytes the CPU stored: a flash erase,
    /// another address of the same chip, a device's own writes. The CPU asks after
    /// every store it makes through the bus and after the block hooks, and drops the
    /// code it decoded from these ranges.
    fn take_code_changes(&mut self) -> Vec<Range<u32>> {
        Vec::new()
    }

    /// Where the 4 KB page at `pa` lies in host memory, for loads or for stores, or
    /// null if accesses must come here. The CPU then uses the pointer without asking
    /// again until [`Bus::take_remap`].
    fn host_page(&mut self, _pa: u32, _write: bool) -> *mut u8 {
        std::ptr::null_mut()
    }

    /// The same for `size` bytes from the page at `pa` on: null unless all of it lies in one
    /// piece in host memory.
    fn host_range(&mut self, pa: u32, size: u32, write: bool) -> *mut u8 {
        let first = self.host_page(pa, write);
        let follows = |at: u32| self.host_page(pa + at, write) as usize == first as usize + at as usize;
        if !first.is_null() && (0..size).step_by(1 << PAGE_BITS).all(follows) { first } else { std::ptr::null_mut() }
    }

    /// Did pages move since the last call, or change whether they may be accessed
    /// directly? The CPU asks when it asks for the code changes.
    fn take_remap(&mut self) -> bool {
        false
    }

    /// The time, in retired instructions, for the accesses that follow: how many ran
    /// before the instruction that makes them.
    fn set_time(&mut self, _icount: u64) {}

    /// Bulk read/write for loaders (defaults are bytewise).
    fn read_block(&mut self, mut addr: u32, buf: &mut [u8]) -> Result<(), uc_error> {
        for b in buf.iter_mut() {
            *b = self.read8(addr)?;
            addr = addr.wrapping_add(1);
        }
        Ok(())
    }

    fn write_block(&mut self, mut addr: u32, bytes: &[u8]) -> Result<(), uc_error> {
        for &b in bytes {
            self.write8(addr, b)?;
            addr = addr.wrapping_add(1);
        }
        Ok(())
    }
}

/// The c3emu physical memory model as a `Bus`: a sparse array of lazily
/// allocated 4 KB pages, mapped via `map(base, size)`; unmapped pages are
/// absent (reads fail). Map MMIO windows with `map_fallback` (a callback
/// catches their accesses) until nemu-core's own bus takes over.
pub struct RamBus {
    mapped: Vec<bool>,
    pages: Vec<Option<Box<[u8; 4096]>>>,
}

impl Default for RamBus {
    fn default() -> Self {
        Self::new()
    }
}

impl RamBus {
    pub fn new() -> Self {
        RamBus {
            mapped: vec![false; PAGES],
            pages: (0..PAGES).map(|_| None).collect(),
        }
    }

    /// Map `base..base+size` as RAM (4 KB aligned/ sized, as c3emu mem_map).
    pub fn map(&mut self, base: u64, size: u64) -> Result<(), uc_error> {
        if base & 0xFFF != 0 || size & 0xFFF != 0 || base + size > 1 << 32 {
            return Err(uc_error::ARG);
        }
        for p in (base >> PAGE_BITS)..((base + size) >> PAGE_BITS) {
            self.mapped[p as usize] = true;
        }
        Ok(())
    }


    #[inline]
    fn page(&mut self, addr: u32) -> Option<&mut Box<[u8; 4096]>> {
        let p = (addr >> PAGE_BITS) as usize;
        if self.mapped[p] {
            Some(self.pages[p].get_or_insert_with(|| Box::new([0; 4096])))
        } else {
            None
        }
    }
}

impl Bus for RamBus {
    #[inline]
    fn read8(&mut self, addr: u32) -> Result<u8, uc_error> {
        match self.page(addr) {
            Some(pg) => Ok(pg[(addr & 0xFFF) as usize]),
            None => Err(uc_error::READ_UNMAPPED),
        }
    }

    #[inline]
    fn read16(&mut self, addr: u32) -> Result<u16, uc_error> {
        match self.page(addr) {
            Some(pg) => {
                let o = (addr & 0xFFF) as usize;
                Ok(u16::from_le_bytes([pg[o], pg[o + 1]]))
            }
            None => Err(uc_error::READ_UNMAPPED),
        }
    }

    #[inline]
    fn read32(&mut self, addr: u32) -> Result<u32, uc_error> {
        match self.page(addr) {
            Some(pg) => {
                let o = (addr & 0xFFF) as usize;
                Ok(u32::from_le_bytes([pg[o], pg[o + 1], pg[o + 2], pg[o + 3]]))
            }
            None => Err(uc_error::READ_UNMAPPED),
        }
    }

    #[inline]
    fn write8(&mut self, addr: u32, v: u8) -> Result<(), uc_error> {
        match self.page(addr) {
            Some(pg) => {
                pg[(addr & 0xFFF) as usize] = v;
                Ok(())
            }
            None => Err(uc_error::WRITE_UNMAPPED),
        }
    }

    #[inline]
    fn write16(&mut self, addr: u32, v: u16) -> Result<(), uc_error> {
        match self.page(addr) {
            Some(pg) => {
                let o = (addr & 0xFFF) as usize;
                pg[o..o + 2].copy_from_slice(&v.to_le_bytes());
                Ok(())
            }
            None => Err(uc_error::WRITE_UNMAPPED),
        }
    }

    #[inline]
    fn write32(&mut self, addr: u32, v: u32) -> Result<(), uc_error> {
        match self.page(addr) {
            Some(pg) => {
                let o = (addr & 0xFFF) as usize;
                pg[o..o + 4].copy_from_slice(&v.to_le_bytes());
                Ok(())
            }
            None => Err(uc_error::WRITE_UNMAPPED),
        }
    }

    fn read_block(&mut self, mut addr: u32, buf: &mut [u8]) -> Result<(), uc_error> {
        let mut done = 0;
        while done < buf.len() {
            let off = (addr & 0xFFF) as usize;
            let n = (4096 - off).min(buf.len() - done);
            match self.page(addr) {
                Some(pg) => buf[done..done + n].copy_from_slice(&pg[off..off + n]),
                None => return Err(uc_error::READ_UNMAPPED),
            }
            done += n;
            addr = addr.wrapping_add(n as u32);
        }
        Ok(())
    }

    fn write_block(&mut self, mut addr: u32, bytes: &[u8]) -> Result<(), uc_error> {
        let mut done = 0;
        while done < bytes.len() {
            let off = (addr & 0xFFF) as usize;
            let n = (4096 - off).min(bytes.len() - done);
            match self.page(addr) {
                Some(pg) => pg[off..off + n].copy_from_slice(&bytes[done..done + n]),
                None => return Err(uc_error::WRITE_UNMAPPED),
            }
            done += n;
            addr = addr.wrapping_add(n as u32);
        }
        Ok(())
    }

    fn host_page(&mut self, pa: u32, _write: bool) -> *mut u8 {
        self.page(pa).map_or(std::ptr::null_mut(), |p| p.as_mut_ptr())
    }

    fn mapped(&self, addr: u32) -> bool {
        self.mapped[(addr >> PAGE_BITS) as usize]
    }
}
