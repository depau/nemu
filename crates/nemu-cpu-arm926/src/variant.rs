//! Which ARM core a [`Cpu`](crate::Cpu) is. All of it is fixed at compile time, so that no
//! variant pays for the others.

mod sealed {
    pub trait Sealed {}
}

pub trait Variant: sealed::Sealed + 'static {
    /// ARMv5TE, else ARMv4T.
    const ARMV5: bool;
    /// Has the system control coprocessor. Without it the MMU stays off.
    const CP15: bool;
    /// Word-invariant big endian (BE32). The bus and host memory hold every word as the CPU
    /// sees it, so words need no work, and the CPU swaps the lanes in the addresses of bytes
    /// and halfwords. Whoever else accesses bytes must do the same: byte `a` of the guest is
    /// at `a ^ 3`.
    const BE32: bool;
}

/// ARM926EJ-S, little endian.
pub enum Arm926 {}

impl sealed::Sealed for Arm926 {}
impl Variant for Arm926 {
    const ARMV5: bool = true;
    const CP15: bool = true;
    const BE32: bool = false;
}

/// ARM7TDMI, big endian.
pub enum Arm7tdmiBe {}

impl sealed::Sealed for Arm7tdmiBe {}
impl Variant for Arm7tdmiBe {
    const ARMV5: bool = false;
    const CP15: bool = false;
    const BE32: bool = true;
}

/// Where the bus has the `size` bytes at `addr`, which is a multiple of `size` for BE32.
#[inline(always)]
pub(crate) fn lane<V: Variant>(addr: u32, size: usize) -> u32 {
    if V::BE32 { addr ^ ((4 - size as u32) & 3) } else { addr }
}
