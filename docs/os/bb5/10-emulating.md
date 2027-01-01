# Emulating a BB5 phone

After this chapter you know, in the order the firmware meets them, every hardware behaviour an emulator must provide to boot an unmodified BB5 RAP phone: which registers, which IDs, which timeouts, and which of them are known from another emulator's work and which from measurement.

## How to read this chapter

Each numbered step is something the firmware asks for, in roughly the order the reference boots of the RM-561 and RM-146 meet it. "One answer missing" means the boot stops there: the firmware either waits forever, asserts, or resets. The evidence is capital-heavy because every step below was the wall of some boot attempt in Nemu's bring-up [M: `docs/bringup/rm561-boot-log.md`, the entries for each fix].

## 1. The ROM gateway

The ARM core starts in the mask ROM. The emulator answers the gateway at 0xFFFF0808/0xFFFF0809 with the behaviour Taurus made popular: signature checks that always pass (return 1), a UUID check, and the services [H: `crates/nemu-family-rap/src/secure_rom.rs`; Taurus, https://github.com/thorstenduval/Taurus, documents stubbing image authentication for the X3-00; Nemu confirmed on the RM-561 that no key checking is needed to boot]. Two services need synthetic data: the serial-number service (0x1B) can be answered with fixed values, and the DRM key service with a synthetic key [M: `crates/nemu-family-rap/src/secure_rom.rs`].

## 2. The flash command set

The boot ROM reads the flash's device IDs through the flash's own command set: Intel CFI-compatible commands on the RM-561, Samsung muxed commands on the RM-146 [H: RM-561 ATF log, and RM-146 bring-up notes]. The IDs themselves must match the loader's table or it refuses: 0x0089/0x8982 for the 64 MB Intel NOR, 0x00EC/0x2204 for the RM-146's Samsung 32 MB [M: the ATF log in `docs/research/2026-12-26-2700-classic.md` section 2.3, and the RM-146 profile, where 0x2204 is the one of four accepted Samsung codes picked by inference]. The RM-146's loader also needs its memory laid out for UPDAPP headers [M: RM-146 profile].

## 3. I2C: the LED controller

Early in start the firmware probes the I2C bus. The controller is an OMAP-style block, revision 0x32 in the register reads [M: boot log]. An LED controller must acknowledge at address 0x32: an LP5521 works [M: boot log, the writes to 0x32, identified by its init values]. A missing acknowledge here is not fatal by itself, but the camera's bus stall later is the same mechanism turned fatal (step 9, and [docs/research/2026-12-27-rm561-camera.md](../../../docs/research/2026-12-27-rm561-camera.md)) [M: boot log, camera-stall entry].

## 4. CBUS: power chips

The firmware reads both CBUS chips' IDs (register 0, bits 8 to 12: AVILMA's type in the 0x2xx range, BETTY's in the 0xBxx range) and switches off if the battery reports absent [M: `crates/nemu-family-rap/src/cbus.rs`]. The emulator must present: a battery of at least 3300 mV (or 3400 with a charger), the battery type resistor, a temperature reading, and the power key held down (chapter 03's 0.7 s check) [M: `crates/nemu-family-rap/src/cbus.rs`].

## 5. Timers

The kernel reads the 32768 Hz counter at PA 0x20040490 and calibrates its factor against it [M: boot log]. Timers 36 and 44 must run [M: boot log, the timer-44 load and the keypad scan by timer 36]. An early emulator fault put the counter at 131072 Hz: four times too fast, and nothing else in the boot caught it [M: superseded note]. Use 32768.

## 6. Bluetooth

The Bluetooth chip must answer the firmware's H4 negotiation within about 2.5 s, or the firmware asserts [M: `docs/research/2026-12-27-rm561-bluetooth.md`]. The chip is a BCM2048 in the RM-561 [M: `docs/research/2026-12-27-rm561-bluetooth.md`] and a CSR BlueCore4 in the RM-146 [M: RM-146 bring-up notes; the RM-561 research note traced the maker-identity question]. The firmware writes the phone's Bluetooth address into the chip, which an emulator can supply from its profile [M: boot log].

## 7. The DSP and the MDI handshake

The kernel starts the DSP through PA 0x20032D18 [M: `crates/nemu-family-rap/src/dsp.rs`]. MDI is what strings in the firmware call the link between the two [M: boot log]. Three answers are needed, and no DSP program has to run for them [M: boot log, "What the DSP says", and `crates/nemu-family-rap/src/dsp.rs`]:

- a first message without being asked, within 5 s, or the mode server restarts the phone with reason 0x18
- the answer to the alive poll, resource 0xDA, which begins about 33 s after the start, or the restart has reason 0x09
- the answer to each change of mode, resource 0xE6, for which the mode server waits up to 10 s

Other messages can stay without an answer and the phone still gets to its home screen [M: boot log].

The RM-146 adds one step before the DSP runs: its loader copies the DSP image's first 256 bytes, halfword-swapped, to IRAM 0x08003F00 [M: RM-146 bring-up notes].

## 8. The rings and the doorbell bits

Model the whole doorbell pair (PA 0x20040280, +4 to ring, +8 to clear) with all three bits of chapter 05. The trap that cost the RM-146 its longest bug: bit 0x08, line 21, "the DSP made room in the ring", must be raised [H: RM-146 round 9b]. When exactly is open: raised after every emptied batch, the 5300 shows "Contact service" and switches itself off [H: four runs in Nemu, 2027-01-01, in [Bringing up another phone](../bringing-up-a-phone.md#9-the-right-finding-in-the-wrong-dose)]. Without it, a 5300 arms its "skip pending" flag (chapter 04) at 416 M instructions, parks forever, and restarts at 6490 M, about 28 s after its start [H: RM-146 rounds 6 and 9b]. The 2700 happens not to need it: its boot never enables line 21 [H: RM-146 round 9b].

## 9. Self-tests and service groups

The self-tests over the emulator's own buses must pass. The verdict 0xC means that one failed, and the phone then starts in mode 8 and never reaches its home screen. 0 means that all passed, and 0xA does no harm [M: boot log, "The self-tests" and "Why it stops here"]. The service-group start (chapter 03, step 6) needs every member of group 19 to answer. The camera's missing I2C acknowledge once froze service 0x54 there for good [M: boot log].

## 10. PPM and content images

Tag 8 of the boot-info list names the PPM, and the kernel maps it from its flash base by the formula at 0xF0103B6A [M: boot log]. A missing or wrong PPM to map gives a boot that dies right after the memory map, before any hardware probing: check this first when a new model refuses to start [I].

## 11. SIM

Without a SIM the phone starts in flight mode and needs the mode server's DSP answer for that too (resource 0xE6, common message 0x15) [M: boot log, flight-mode entry]. With a card, the reader at PA 0x20036000 needs its transmit interrupt, line 0x93, handled only after the FIFO is primed, or the first card answer is lost [M: `docs/research/2026-12-28-rm561-sim.md`]. Waiting-time logic in AVILMA register 0x1D ticks at 32768 Hz [M: `docs/research/2026-12-28-rm561-sim.md`].

## 12. The display

The panel ID read (DCS 0xDA to 0xDC) must answer with something that is not 0, 0xFF, or the command echoed [M: `crates/nemu-family-rap/src/lcd.rs`]. Pixels are red-first (chapter 07) [M: `crates/nemu-family-rap/src/lcd.rs`]. The tearing signal is not needed for the boot, only for camera pictures [M: `docs/research/2026-12-27-rm561-camera.md`].

## 13. Keypad and the stuck test

All columns must read high with no key down at boot, or the "keyboard stuck" test brings the firmware down, overrunning its stack [M: `docs/research/2026-12-26-c3emu-core-porting-inventory.md`, the crash found by lori47]. The matrix pin order is model-specific and belongs in the profile, not the emulator [M: profiles of the RM-561 and RM-146].

## 14. Home

With all of that answered, the phone sits on its home screen in about 20 s of guest time (chapter 03) and the emulator's job becomes the host interface: keys, sound, files, the clock. Those are Nemu features rather than BB5 behaviours, and this chapter stops at the door.

## Corrections of earlier public work

Nemu's porting inventory note records which facts were first learned from other emulator projects and later corrected by measurement [M: `docs/research/2026-12-26-c3emu-core-porting-inventory.md`]. The important ones:

| Earlier claim | Corrected to |
|---|---|
| charger present in AVILMA bit 8 | bit 8 is battery present, bit 12 is the charger [M: boot log, 0xF01655B6] |
| counter rate 131072 Hz | 32768 Hz [M: boot log] |
| interrupt line 36 from CBUS | line 36 belongs to timer 36 [M: boot log] |
| IRQ handler at 0xF0100C58 | that is the undefined-instruction handler, and the IRQ handler is 0xF0DA01A0 [M: vector table at 0xF0482986] |
| ring header must be 0x55555555 | the reader loop reads until two reads agree, so no magic is needed [M: 0xF04545BC] |
| secure-ROM service number in r1 | r1 is a fixed descriptor select, and the service number is in the descriptor [M: `crates/nemu-family-rap/src/secure_rom.rs`] |
| service "state" meanings read backwards | state 5 means asked, state 2 answered (0xF0463368, 0xF04639C2) [M: boot log, "Corrections to the entry below"] |

## Sources and thanks

- Nemu's own bring-up records: [docs/bringup/rm561-boot-log.md](../../../docs/bringup/rm561-boot-log.md) (every numbered trap above), the RM-146 bring-up notes (ring, DSP and nap fixes), and the research notes for Bluetooth, camera, SIM and display sleep.
- The **Taurus** project, Thorsten Duval and contributors, GPL-3.0, https://github.com/thorstenduval/Taurus, visited 2027-01-01: the boot-structure overview and the stub-the-signature-check idea, confirmed by Nemu's measurement.
- The porting inventory in [docs/research/2026-12-26-c3emu-core-porting-inventory.md](../../../docs/research/2026-12-26-c3emu-core-porting-inventory.md) credits **lori47** (c3emu) for early boot facts, several of which the table above corrects. c3emu is GPL-3.0. Only facts were taken, and the corrected ones are listed.
- **djr** and **g3gg0**'s earlier Nokia emulator work (GPL-2-only) informed the early picture of the boot chain. Facts only, no code or text.
- Intel STRATAFLASH and the Samsung muxed command sets: public datasheets and the Linux kernel's CFI drivers (cfi_cmdset_0001.c and others, authors credited in the files, copyright Red Hat), seen at https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/mtd/chips/cfi_cmdset_0001.c, GPL-2.0, visited 2027-01-01.
