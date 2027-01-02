# Overview: the BB5 generation in Nemu

After this chapter you know what "BB5" means, which part of the phone each of this handbook's chapters covers, and how sure we are about each fact: every statement carries an evidence tag and a source.

## What BB5 is

BB5 is Nokia's name for the hardware generation that came after the DCT3/DCT4 phones, and for the firmware that runs on it. It is built around baseband chips of the Infineon RAP line, each with an ARM9 core inside. The two phones this handbook follows are the Nokia 2700 classic (model code RM-561) and the Nokia 5300 (RM-146). Which RAP chip the 2700c has is disputed: LPCwiki says RAPGSM, the ngfxe catalog, which goes by the service manual, says RAPS v3.03 [M: both in [Which phone is which generation](../generations.md)]. Nemu needs neither name. Both run Series 40: the feature-phone user interface and application suite, not Symbian. The 5300 is an earlier RAP device, the 2700 classic a later one, and their firmware versions differ, but their boot procedure, kernel and message system are the same design [H: unmodified firmwares of both phones boot in Nemu with one family crate, `crates/nemu-family-rap`].

Words that the chapters use without saying them out each time, such as MCUSW, NOLO, PPM and PA, are in the [glossary](../glossary.md).

The platform in one line: an ARM9 CPU runs the main firmware from NOR flash, a DSP beside it handles the cellular radio and the audio paths, and two small companion chips handle power, clock and interrupts. Everything else is software.

## The reader this handbook serves

* **Modders** who want to add functions to real phones. The chapters on the kernel and messages say what the firmware expects, so a change can be made at the level the firmware already speaks instead of against it.
* **Emulator builders.** The chapters on start-up and hardware describe the exact sequence a machine must provide, in the order the firmware asks for it, with addresses.
* **Interop builders.** People who want the emulated phone and the host to work together: passing sound, keys, files and the clock between guest and host needs to know which phone component owns each.

## The shape of the system

![The parts of a BB5 phone. Above the RAP chip are the NOR flash, with the program and the files, and the SDRAM, the working memory. In the RAP chip are the CPU, an ARM9 that runs the whole phone, and the DSP for radio and sound. Between them is the IRAM with two rings of messages. Below the chip, on the CBUS: AVILMA with clock, watchdog and power key, and BETTY with lights and USB detection. On the I²C bus: LED controller, camera sensor and headphone amplifier. On pins of their own: display and keypad.](img/system.svg)

The CPU runs the whole machine. There is no second processor for the interface, only the DSP, which the CPU starts and then talks to by passing messages through rings in a shared memory block. AVILMA and BETTY, reached over the serial CBUS, are the power-management companions: they hold the real-time clock, the watchdog that can switch the phone off, the battery readings, and the power key. The kernel is a small real-time design with tasks, message queues and timers, not a desktop kernel.

## How the chapters fit together

| Chapter | What it covers |
|---|---|
| [02 Hardware](02-hardware.md) | chips, memory, clock rates, buses |
| [03 Start-up](03-start.md) | from boot ROM to the home screen, with a timeline |
| [04 Kernel](04-kernel.md) | tasks, queues, wake rules, timers, watchdog, service calls |
| [05 Messages](05-messages.md) | the Phonet/ISI message system, resources, the DSP link |
| [06 Storage](06-storage.md) | flash layout and files |
| [07 Display and keys](07-display-and-keys.md) | the LCD controller, the keypad matrix, the power key |
| [08 Software](08-software.md) | the application suite and services |
| [09 Connections](09-connections.md) | USB, Bluetooth, SIM, radio |
| [10 Emulating](10-emulating.md) | the traps an emulator meets, in order |
| [11 Open questions](11-open-questions.md) | what is not yet known, and how to find out |

The chapters can be read alone, but 03 and 04 build on the vocabulary of 02, and 10 assumes everything before it.

## Evidence: how sure we are

Every factual statement in this handbook carries one of these tags, used the same way as in the [models README](../../../models/README.md):

| Tag | Meaning |
|---|---|
| [H] | seen on hardware, or confirmed by two or more independent sources |
| [M] | read from the firmware at the address given, or seen in a single run of it |
| [I] | inferred from other facts, not yet directly confirmed |

The source follows the tag: a firmware version and an address (virtual addresses start with 0xF0 or 0xD8, physical ones with 0x20 or 0x08, and code is ARM Thumb, where an odd address only means "Thumb code at the even address before it"), or the file and heading in this repository where the finding is recorded, or a link. When two sources disagreed, the newer measurement won, and the disagreement itself is listed in the report to this handbook.

## Where the facts come from

Most facts here were measured during Nemu's bring-up of the RM-561: an unmodified retail firmware (version 09.98) was started on an emulator that models only the hardware, and everything the firmware did was logged and driven down to single instructions where needed. The running boot log is in [rm561-boot-log.md](../../bringup/rm561-boot-log.md) and the research notes behind each feature are in [docs/research/](../../research/). The 5300 facts come from the same method with firmware 09.98-era and later 07.x traces, recorded in the RM-146 bring-up notes. Facts that came from outside sources are credited inline and at the end of each chapter.

## Sources and thanks

- Nemu's own bring-up records: the boot log [docs/bringup/rm561-boot-log.md](../../../docs/bringup/rm561-boot-log.md) and the research notes under `docs/research/` without which these chapters would be empty. All findings there are the author's own, unless a note says otherwise. See each chapter's sources section for outside credits.
- The **Taurus** project (Thorsten Duval and contributors), a full-system Series 40 emulator for the X3-00, GPL-3.0: https://github.com/thorstenduval/Taurus. Its public documentation gave the boot-chain overview of the BB5 ROM start, the secure-gateway calling form and the load addresses, used as a cross-check in chapters 3 and 10. Visited 2026-12-26. Facts were cited, no code or text was copied, and its GPL-3 licence permits that use.
- **lori47** and the **c3emu** project (GPL-3.0, https://github.com/lori47/nokia-series40-emulator, visited 2027-01-01): the porting inventory note [docs/research/2026-12-26-c3emu-core-porting-inventory.md](../../../docs/research/2026-12-26-c3emu-core-porting-inventory.md) records which early facts were learned from their public work and which of those later measurements corrected. The corrections are listed in chapter 10.
- **g3gg0** and **djr**, whose earlier Nokia-phone emulator work informed the boot-chain picture. Their work is GPL-2-only, so only facts were cited, never code or text.
- The **LPCwiki** BB5 pages by the community at lpcwiki.miraheze.org: https://lpcwiki.miraheze.org/wiki/BB5_platform, an early source for platform structure and flash layout, reached through Nemu's research note [docs/research/2026-12-26-2700-classic.md](../../../docs/research/2026-12-26-2700-classic.md). Visited 2026-12-26. Where newer measurements contradicted it, the measurement won.
- The Linux kernel's CFI driver for Intel-compatible NOR, which documents the command set that the flash answers with (authors credited in the file, seen at https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/mtd/chips/cfi_cmdset_0001.c, GPL-2.0, visited 2027-01-01). It gave the flash command names in chapter 10. Only the matching behaviour was taken from it, no code or text.
