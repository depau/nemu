//! Memory for generated code, which each system gives in its own way.

pub use system::{map, page_size, protect, unmap};

#[cfg(unix)]
mod system {
    use std::ptr::null_mut;

    /// Readable and executable memory, or None if the system refuses.
    pub fn map(size: usize) -> Option<*mut u8> {
        // macOS wants to know what it is for. On its ARM computers the rights then never change, and
        // each thread has a switch that takes away either writing or running.
        #[cfg(target_os = "macos")]
        let jit = libc::MAP_JIT;
        #[cfg(not(target_os = "macos"))]
        let jit = 0;
        let write = if SWITCH { libc::PROT_WRITE } else { 0 };
        let rights = libc::PROT_READ | libc::PROT_EXEC | write;
        // SAFETY: a new mapping
        let base = unsafe { libc::mmap(null_mut(), size, rights, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | jit, -1, 0) };
        (base != libc::MAP_FAILED).then_some(base.cast())
    }

    /// Android and macOS have pages of 4 or 16 KB.
    pub fn page_size() -> usize {
        // SAFETY: no memory is involved
        unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize }
    }

    const SWITCH: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

    /// Make whole pages writable, or executable again. False if the system refuses.
    ///
    /// # Safety
    /// They must come from [`map`], and no code in them may run while they are writable.
    pub unsafe fn protect(start: *mut u8, size: usize, writable: bool) -> bool {
        // A thread begins with the switch at 1. The Java VM, which has code of its own in this process,
        // leaves it like that too when it calls us, and we end with 1.
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let _ = (start, size);
            libc::pthread_jit_write_protect_np(i32::from(!writable));
            true
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            let right = if writable { libc::PROT_WRITE } else { libc::PROT_EXEC };
            libc::mprotect(start.cast(), size, libc::PROT_READ | right) == 0
        }
    }

    /// # Safety
    /// It must come from [`map`], and nothing may use it any more.
    pub unsafe fn unmap(base: *mut u8, size: usize) {
        libc::munmap(base.cast(), size);
    }
}

#[cfg(windows)]
mod system {
    use std::ptr::null;
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualFree, VirtualProtect, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};

    /// Readable and executable memory, or None if the system refuses.
    pub fn map(size: usize) -> Option<*mut u8> {
        // SAFETY: new memory
        let base = unsafe { VirtualAlloc(null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READ) };
        (!base.is_null()).then_some(base.cast())
    }

    pub fn page_size() -> usize {
        let mut system = SYSTEM_INFO::default();
        // SAFETY: it only fills the struct
        unsafe { GetSystemInfo(&mut system) };
        system.dwPageSize as usize
    }

    /// Make whole pages writable, or executable again. False if the system refuses.
    ///
    /// # Safety
    /// They must come from [`map`], and no code in them may run while they are writable.
    pub unsafe fn protect(start: *mut u8, size: usize, writable: bool) -> bool {
        let mut before = 0;
        VirtualProtect(start.cast(), size, if writable { PAGE_READWRITE } else { PAGE_EXECUTE_READ }, &mut before) != 0
    }

    /// # Safety
    /// It must come from [`map`], and nothing may use it any more.
    pub unsafe fn unmap(base: *mut u8, _size: usize) {
        VirtualFree(base.cast(), 0, MEM_RELEASE);
    }
}

/// Make the processor see new instructions. x86-64 does that by itself.
///
/// Only this thread runs the code. If the system moves it to another core, that core starts
/// with a clean pipeline.
///
/// # Safety
/// The memory must be mapped.
pub unsafe fn flush(_start: *const u8, _size: usize) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::{Diagnostics::Debug::FlushInstructionCache, Threading::GetCurrentProcess};
        FlushInstructionCache(GetCurrentProcess(), _start.cast(), _size);
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        extern "C" {
            fn sys_icache_invalidate(start: *const u8, size: usize);
        }
        sys_icache_invalidate(_start, _size);
    }
    #[cfg(all(target_arch = "aarch64", any(target_os = "linux", target_os = "android")))]
    {
        use std::arch::asm;
        let (from, to) = (_start as usize, _start as usize + _size);
        let types: usize;
        asm!("mrs {}, ctr_el0", out(reg) types, options(nomem, nostack, preserves_flags));
        // log2 of the words in the smallest line of each cache
        let line = |shift: usize| 4usize << (types >> shift & 15);
        for at in (from & !(line(16) - 1)..to).step_by(line(16)) {
            asm!("dc cvau, {}", in(reg) at, options(nostack, preserves_flags));
        }
        asm!("dsb ish", options(nostack, preserves_flags));
        for at in (from & !(line(0) - 1)..to).step_by(line(0)) {
            asm!("ic ivau, {}", in(reg) at, options(nostack, preserves_flags));
        }
        asm!("dsb ish", "isb", options(nostack, preserves_flags));
    }
}
