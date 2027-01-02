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
//! Services also fill buffers: 0x18 and 0x1D store a word at `r2`; nemu writes
//! zero or, with [`Board::lock_server`], one there. [`SecureCall::at_r2`] records what
//! the buffer held before the call.
//!
//! # The synthetic DRM key
//!
//! Service 0x12 runs an application from PASUBTOC. The first two stack words are
//! the physical addresses of its command and its result, a status (1 = done), the
//! address of a buffer and a length (0xF0401BBE) \[M\]. The DRM database asks
//! PA_CRYPT for a key and resets the phone if it gets fewer than 16 bytes; every
//! error ends there (0xF0750830) \[M\]. With [`RapMachine::synthetic_drm_key`] set
//! nemu answers this one request with [`SYNTHETIC_DRM_KEY`]. It is off by default.
//!
//! # The phone's identity
//!
//! With a [`RapMachine::set_identity`] two more requests are answered:
//!
//! | Number | Request |
//! |---|---|
//! | IMEI | service 0x1B, item 1 in `r2`: 8 bytes to `r3` (0xF0401E1E) \[M\] |
//! | Bluetooth address | service 0x12, PA_ESN, operation 0x21, name "BT_ID": status 1, then 6 bytes, last one first (0xF040177C, 0xF03F47AA) \[M\] |
//!
//! Without one the firmware uses its defaults. For the IMEI it needs an error for that
//! (0xF03F4740) \[M\]; success would leave it with whatever its buffer held, and most values
//! lock the phone, see [`crate::identity`].
//!
//! # Random numbers
//!
//! Service 0x0A fills `r3` bytes at `r2` (0xF0401A5A) \[M\]; that they should be random follows
//! from the callers \[I\]. nemu takes them from a ChaCha20 stream, see
//! [`RapMachine::set_random_seed`]. Without a seed the call fails and the buffer stays as it
//! is. The first caller, which seeds `rand`, does not look at the result (0xF04CEED8) \[M\].
//!
//! # The SIM lock
//!
//! A phone in nemu never had a SIM lock. This is what the secure ROM answers about it; the 5300 asks at its start.

use crate::{RapMachine, Region};
use chacha20::rand_core::Rng;
use nemu_cpu_arm926::RegisterARM;

/// The Thumb entry, as the firmware stores it (bit 0 = Thumb).
pub const GATEWAY: u32 = 0xFFFF_0809;
/// First 12 bytes of every descriptor.
pub const UUID: [u8; 12] = [0xAB, 0x0F, 0xBD, 0x96, 0xAF, 0x2A, 0xC2, 0x71, 0xD2, 0x62, 0x64, 0xAF];

/// Made up by nemu \[I\], and readable as such. **It is no phone's key**: what a real
/// phone encrypted cannot be read with it, and what the firmware writes under it is
/// lost when it changes.
pub const SYNTHETIC_DRM_KEY: [u8; 16] = *b"nemu fake DRMkey";

/// Where the applications of the secure ROM are in the flash, from the table PASUBTOC.
pub(crate) struct Applications {
    pub crypt: u32,
    pub esn: u32,
    pub sl: u32,
}

/// The command for the DRM key: operation 12 (byte 2), item 15 (`+4`), variant 1
/// (`+8`) and 16 bytes of input (`+0x10`) (0xF0750824, 0xF0401BEC) \[M\].
const DRM_KEY_COMMAND: [u32; 4] = [12, 15, 1, 16];
/// The command for the Bluetooth address: operation 0x21 (byte 2), then the name at `+4`, up to its
/// zero: the 5300 leaves what was in the memory behind it (0xF0A54780) \[M\].
const BT_ID_COMMAND: [u32; 3] = [0x21, u32::from_le_bytes(*b"BT_I"), b'D' as u32];
/// What PA_SL answers for a phone that never had a SIM lock.
const SL_UNLOCKED: [u8; 0x30] = {
    let mut r = [0; 0x30];
    r[0x10] = 0;
    r[0x11] = 0x14;
    r[0x12] = 1;
    r[0x14] = 0;
    r[0x15] = 0x1C;
    r[0x18] = 1;
    r[0x1C + 0x13] = 2;
    r
};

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
        if self.synthetic_drm_key && service == Some(0x12) && args[2] == self.applications.crypt {
            self.answer_drm_key();
        }
        if service == Some(0x12) && args[2] == self.applications.esn {
            self.answer_bluetooth_address();
        }
        if self.lock_server && service == Some(0x12) && args[2] == self.applications.sl {
            self.answer_sim_lock();
        }
        let done = match service {
            Some(0x0A) => self.answer_random(args[2], args[3]),
            Some(0x1B) if args[2] == 1 => self.answer_imei(args[3]),
            Some(0x18) | Some(0x1D) => {
                let word = if self.lock_server { 1u32 } else { 0u32 };
                self.write_ram_else(args[2], word.to_le_bytes())
            }
            // an application, answered above
            Some(0x12) => true,
            _ => {
                eprintln!(
                    "warning: no answer for gateway service {:?} (r0={:08X} r1={:X} r2={:08X}), returning success without one",
                    service, args[0], args[1], args[2]
                );
                true
            }
        };

        let call = SecureCall { icount: self.cpu.icount, service, args, at_r2, ret: done.into(), caller };
        self.secure_calls.push(call);
        self.cpu.reg_write(RegisterARM::R0, call.ret.into()).unwrap();
        self.cpu.set_pc(caller.into()).unwrap();
    }

    /// A word of RAM.
    fn ram_word(&self, addr: u32) -> Option<u32> {
        let mut bus = self.bus.borrow_mut();
        match bus.classify(addr) {
            Region::Ram => bus.load(addr).ok().map(u32::from_le_bytes),
            _ => None,
        }
    }

    /// The address this word names, a pointer when it points into RAM. Some callers of
    /// the gateway keep their command and result as packed handles instead (0xF0102BFE:
    /// the address with its high half flipped through `^ 0xC010_0000`), so a word that
    /// is not RAM itself is tried unpacked.
    fn ram_ptr(&self, word: u32) -> Option<u32> {
        [word, word ^ 0xC010_0000].into_iter().find(|&at| self.is_ram(at, 4))
    }

    /// Where the command and the result of a call to service 0x12 are.
    fn application_call(&mut self) -> Option<(u32, u32)> {
        let sp = self.cpu.reg_read(RegisterARM::SP).unwrap() as u32;
        let stack = self.cpu.physical(sp)?;
        let at = |offset: u32| self.ram_word(stack + offset).and_then(|word| self.ram_ptr(word));
        at(0).zip(at(4))
    }

    /// Is all of this RAM? The firmware gives the address, so it can be anything.
    fn is_ram(&self, at: u32, size: u32) -> bool {
        self.bus.borrow().windows.iter().any(|w| {
            w.region() == Region::Ram && at >= w.base && u64::from(at - w.base) + u64::from(size) <= w.size.into()
        })
    }

    /// Write this many random bytes there. False if there is no seed, or no memory.
    fn answer_random(&mut self, at: u32, count: u32) -> bool {
        if !self.is_ram(at, count) {
            return false;
        }
        let Some(random) = &mut self.random else {
            eprintln!("warning: the firmware asked for {count} random bytes, but the host gave no seed");
            return false;
        };
        let mut bytes = vec![0; count as usize];
        random.fill_bytes(&mut bytes);
        self.write_ram(at, &bytes);
        true
    }

    /// Write these bytes at this address if it is RAM.
    fn write_ram_else(&mut self, at: u32, bytes: [u8; 4]) -> bool {
        if !self.is_ram(at, bytes.len() as u32) {
            return false;
        }
        self.write_ram(at, &bytes);
        true
    }

    /// Write the IMEI there. False if there is none.
    fn answer_imei(&mut self, at: u32) -> bool {
        let Some(imei) = self.identity.imei.map(|i| i.packed()) else { return false };
        if !self.is_ram(at, imei.len() as u32) {
            return false;
        }
        self.write_ram(at, &imei);
        true
    }

    /// Give out the Bluetooth address if PA_ESN is asked for it.
    fn answer_bluetooth_address(&mut self) -> Option<()> {
        let mut address = self.identity.bluetooth?.0;
        let (command, result) = self.application_call()?;
        let asked = [self.ram_word(command)? >> 16 & 0xFF, self.ram_word(command + 4)?, self.ram_word(command + 8)? & 0xFFFF];
        if asked != BT_ID_COMMAND {
            return None;
        }
        if !self.is_ram(result, 10) {
            return None;
        }
        address.reverse();
        self.write_ram(result + 4, &address);
        self.write_ram(result, &1u32.to_le_bytes());
        Some(())
    }

    /// Answer what the firmware asks PA_SL about the SIM lock.
    fn answer_sim_lock(&mut self) -> Option<()> {
        let (command, result) = self.application_call()?;
        let head = self.ram_word(command)?;
        if head >> 16 & 0xFF == 3 {
            if !self.is_ram(result, 0xC) {
                return None;
            }
            self.write_ram(result, &0xBu32.to_le_bytes());
            self.write_ram(result.wrapping_add(4), &SL_UNLOCKED[..8]);
        } else if head >> 16 & 0xFF == 1 {
            if !self.is_ram(result, 0x2C) {
                return None;
            }
            let flags = self.ram_word(command.wrapping_add(4))?;
            if flags & 6 == 0 {
                return None;
            }
            let length = u16::try_from(SL_UNLOCKED.len()).ok()?.to_le_bytes();
            self.write_ram(result, &1u32.to_le_bytes());
            self.write_ram(result.wrapping_add(0x26), &length);
            if flags & 4 != 0 {
                let buffer = self.ram_word(result.wrapping_add(0x28))?;
                if !self.is_ram(buffer, SL_UNLOCKED.len() as u32) {
                    return None;
                }
                self.write_ram(buffer, &SL_UNLOCKED);
            }
        } else {
            return None;
        }
        Some(())
    }

    /// Give out [`SYNTHETIC_DRM_KEY`] if PA_CRYPT is asked for the DRM key.
    fn answer_drm_key(&mut self) -> Option<()> {
        let (command, result) = self.application_call()?;
        let word = |addr| self.ram_word(addr);
        let asked = [word(command)? >> 16 & 0xFF, word(command + 4)?, word(command + 8)?, word(command + 16)?];
        if asked != DRM_KEY_COMMAND {
            return None;
        }
        let buffer = word(result + 4)?;
        if !self.is_ram(buffer, SYNTHETIC_DRM_KEY.len() as u32) || !self.is_ram(result, 12) {
            return None;
        }
        self.write_ram(buffer, &SYNTHETIC_DRM_KEY);
        self.write_ram(result, &1u32.to_le_bytes());
        self.write_ram(result + 8, &(SYNTHETIC_DRM_KEY.len() as u32).to_le_bytes());
        eprintln!("warning: gave the firmware nemu's synthetic DRM key");
        Some(())
    }
}
