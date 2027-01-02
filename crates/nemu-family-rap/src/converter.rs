//! The audio converter between the DSP and the headset: STW5210 in the 5130, which Nokia's manual calls STDAC,
//! and TLV320DAC33 in the 5310. The sound itself is that of [`crate::dsp`], this is only what the firmware sees of the chip.
//!
//! Each is a file of registers on I2C \[H\]. The driver of the STW5210 (0xF011CCD8 to 0xF011D1A0 in the 5130's 07.97) reads
//! each one before it changes it, and never asks for a version.
//!
//! A buffer in it holds up to 85 ms \[M, service manual\], so that the rest of the phone can sleep while it
//! plays. When it runs empty it pulls its pin low \[H, pin: service schematics\]. The handler (0xF011CCE2)
//! only wakes the mixer, which then hands 8 blocks, 40 ms, to the DSP. Without the pin the mixer waits for
//! 5 s and the firmware resets the phone: "EAP not responding" \[H, run\].
//!
//! | Register | Bit | What the driver does |
//! |---|---|---|
//! | 0x06 | 7 | on last when music for the headset begins, off first when it ends \[M\] |
//! | 0x12 | 6 | on just before that, off just after \[M\] |
//!
//! Which of the two switches the buffer on and which the pin is unknown; both must be on. How empty the
//! buffer is when the pin falls is unknown, too: here it falls when the DSP has played the blocks that it was
//! asked for \[I\]. The mixer is always 8 blocks ahead of that, so there is no gap.
//!
//! The TLV320DAC33 works in the same way \[H, run\]. Its registers are public, in the header of Linux's driver
//! (`tlv320dac33.h`, facts only):
//!
//! | Register | Bit | What it is |
//! |---|---|---|
//! | 0x01 | 4 | the chip is on |
//! | 0x15 | 1 | the buffer is bypassed |
//! | 0x29 | any | which events of the buffer pull the pin; the 5310's 10.10 chooses "below a threshold" (0x04) |

/// What the profile and a transfer call them.
pub(crate) const KINDS: [&str; 2] = ["stw5210", "tlv320dac33"];

/// Is the chip set up to ask for more music?
pub(crate) fn asks(kind: &str, registers: &[u8; 256]) -> bool {
    if kind == KINDS[1] {
        return registers[0x01] & 0x10 != 0 && registers[0x15] & 2 == 0 && registers[0x29] != 0;
    }
    registers[0x06] & 0x80 != 0 && registers[0x12] & 0x40 != 0
}
