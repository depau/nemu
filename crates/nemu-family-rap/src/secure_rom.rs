//! HLE of the secure-ROM gateway. The mask ROM is in no firmware package, so
//! this is a placeholder: every service reports success and does nothing else.
//!
//! Calling convention, from the 45 call sites in mcusw 09.98
//! (0xF0401514..0xF04028BE) \[M\]:
//!
//! * `r0`: physical address of a 16-byte descriptor: a 12-byte UUID, a zero
//!   halfword and the service number. Taurus found the same on the X3-00.
//! * `r1`: 0x1F at 44 sites, 0 for service 0x1B. It is not the service number.
//! * `r2`, `r3`, then the stack: service arguments; pointers are physical.
//! * Result in `r0`. The callers compare it with 1 = success. Their own errors
//!   are negative.
//!
//! Services also fill buffers: 0x18 and 0x1D store a word at `r2`. What the
//! ROM puts there is unknown, so the buffers are left alone and the firmware
//! reads whatever they held. [`SecureCall::at_r2`] records it.
//!
//! # The synthetic DRM key
//!
//! Service 0x12 runs an application from PASUBTOC. The first two stack words are
//! the physical addresses of its command and its result, a status (1 = done), the
//! address of a buffer and a length (0xF0401BBE) \[M\]. The DRM database asks
//! PA_CRYPT for a key and resets the phone if it gets fewer than 16 bytes; every
//! error ends there (0xF0750830) \[M\]. With [`RapMachine::synthetic_drm_key`] set
//! nemu answers this one request with [`SYNTHETIC_DRM_KEY`]. It is off by default.

use crate::{RapMachine, Region};
use nemu_cpu_arm926::RegisterARM;

/// The Thumb entry, as the firmware stores it (bit 0 = Thumb).
pub const GATEWAY: u32 = 0xFFFF_0809;
/// First 12 bytes of every descriptor.
pub const UUID: [u8; 12] = [0xAB, 0x0F, 0xBD, 0x96, 0xAF, 0x2A, 0xC2, 0x71, 0xD2, 0x62, 0x64, 0xAF];

/// Made up by nemu \[I\], and readable as such. **It is no phone's key**: what a real
/// phone encrypted cannot be read with it, and what the firmware writes under it is
/// lost when it changes.
pub const SYNTHETIC_DRM_KEY: [u8; 16] = *b"nemu fake DRMkey";

/// PA_CRYPT in the flash: PASUBTOC at 0x492C0, offset 0x6F10 \[H\].
const PA_CRYPT: u32 = 0x0005_01D0;
/// The command for the DRM key: operation 12 (byte 2), item 15 (`+4`), variant 1
/// (`+8`) and 16 bytes of input (`+0x10`) (0xF0750824, 0xF0401BEC) \[M\].
const DRM_KEY_COMMAND: [u32; 4] = [12, 15, 1, 16];

/// One call through the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecureCall {
    pub icount: u64,
    /// `None` if `r0` does not point to a descriptor.
    pub service: Option<u16>,
    /// `r0` to `r3`.
    pub args: [u32; 4],
    /// The word `r2` points to, if that is RAM. The HLE does not change it.
    pub at_r2: Option<u32>,
    pub ret: u32,
    /// Return address (bit 0 = Thumb).
    pub caller: u32,
}

impl std::fmt::Display for SecureCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.service {
            Some(s) => write!(f, "service 0x{s:02X}")?,
            None => write!(f, "no descriptor")?,
        }
        let [r0, r1, r2, r3] = self.args;
        write!(f, " r0={r0:08X} r1={r1:X} r2={r2:08X} r3={r3:X}")?;
        if let Some(v) = self.at_r2 {
            write!(f, " [r2]={v:08X}")?;
        }
        write!(f, " -> {} to {:08X}, icount {}", self.ret, self.caller, self.icount)
    }
}

impl RapMachine {
    /// Answer the call the CPU just made to [`GATEWAY`] and return from it.
    pub(crate) fn secure_rom_call(&mut self) {
        let reg = |r| self.cpu.reg_read(r).unwrap() as u32;
        let args = [RegisterARM::R0, RegisterARM::R1, RegisterARM::R2, RegisterARM::R3].map(reg);
        let caller = reg(RegisterARM::LR);
        let mut bus = self.bus.borrow_mut();
        // checked first: a peripheral read would have side effects
        let mut word = |addr: u32| match bus.classify(addr) {
            Region::Ram | Region::Flash if addr & 3 == 0 => bus.load(addr).ok(),
            _ => None,
        };
        let descriptor: Option<Vec<[u8; 4]>> = (0..4).map(|i| word(args[0].wrapping_add(4 * i))).collect();
        let service = descriptor.map(|d| d.concat()).filter(|d| d[..12] == UUID).map(|d| u16::from_le_bytes([d[14], d[15]]));
        let at_r2 = word(args[2]).map(u32::from_le_bytes);
        drop(bus);
        if self.synthetic_drm_key && service == Some(0x12) && args[2] == PA_CRYPT {
            self.answer_drm_key();
        }

        // ponytail: success for every service; replace per service once the
        // call log shows a caller that needs real output.
        let call = SecureCall { icount: self.cpu.icount, service, args, at_r2, ret: 1, caller };
        self.secure_calls.push(call);
        self.cpu.reg_write(RegisterARM::R0, call.ret.into()).unwrap();
        self.cpu.set_pc(caller.into()).unwrap();
    }

    /// Give out [`SYNTHETIC_DRM_KEY`] if PA_CRYPT is asked for the DRM key.
    fn answer_drm_key(&mut self) -> Option<()> {
        let sp = self.cpu.reg_read(RegisterARM::SP).unwrap() as u32;
        let stack = self.cpu.physical(sp)?;
        let mut bus = self.bus.borrow_mut();
        let mut word = |addr: u32| match bus.classify(addr) {
            Region::Ram => bus.load(addr).ok().map(u32::from_le_bytes),
            _ => None,
        };
        let (command, result) = (word(stack)?, word(stack + 4)?);
        let asked = [word(command)? >> 16 & 0xFF, word(command + 4)?, word(command + 8)?, word(command + 16)?];
        if asked != DRM_KEY_COMMAND {
            return None;
        }
        let buffer = word(result + 4)?;
        drop(bus);
        self.write_ram(buffer, &SYNTHETIC_DRM_KEY);
        self.write_ram(result, &1u32.to_le_bytes());
        self.write_ram(result + 8, &(SYNTHETIC_DRM_KEY.len() as u32).to_le_bytes());
        eprintln!("warning: gave the firmware nemu's synthetic DRM key");
        Some(())
    }
}
