# Start-up

After this chapter you know what happens between pressing the power key and seeing the home screen: what the boot ROM does, what the signed boot code maps and checks, and roughly when each step runs. The chapter follows the 2700 classic (RM-561, firmware 09.98), and says where the 5300 (RM-146) differs.

![The steps from the power key to the home screen: the boot ROM asks the flash which one it is, the first stage of the boot loader NOLO, its second stage, which writes the list of what the phone has, the kernel in MCUSW, the self-tests, the service groups, and the home screen about 20 seconds after the start. Services of the ROM check the signature of each part.](img/start.svg)

## The clock of the timeline

Times in this chapter are instruction counts of the ARM core. At 235 MHz, one second of wall time is about 235 million instructions [M: chapter 02]. The run this chapter follows is Nemu's reference boot of the RM-561 [M: `docs/bringup/rm561-boot-log.md`], the same one the emulator reproduces on every start. Instruction counts differ between machines with different peripherals, but the order of the steps does not.

## Step 1: the boot ROM

At reset the ARM core starts in the mask ROM at 0xFFFF0000 [H: Taurus, https://github.com/thorstenduval/Taurus, documents the same start for the X3-00, and the RM-561 boot log shows the entry at 0xF01003D0 coming from the ROM's loader]. The ROM cannot know what flash is fitted, so it asks the flash for its device IDs and looks the model up in a table of loaders. On the RM-561 the answer is Intel NOR, 0x0089/0x8982 [H: the ATF log in `docs/research/2026-12-26-2700-classic.md`]. On the RM-146 it is a Samsung muxed NOR, for which Nemu answers 0x00EC/0x2204 [I: `models/rm146.kdl`, picked from the four codes that the firmware accepts].

The ROM then runs the boot loader, which Nokia calls **NOLO**. It is in the flash in two stages: the first one starts the second one, and that one starts the main program, MCUSW [H: Taurus documents the chain, and the RM-561 log shows its calls]. Each part is checked before it runs: a secure service of the ROM verifies the signature of its image [M: boot log, secure-ROM convention]. In Nemu that service always says yes (chapter 10). What a real phone accepts, and what not, is in [chapter 12](12-first-change.md#what-a-real-phone-accepts).

## Step 2: the secure gateway

The ROM keeps a small set of services behind a gateway at 0xFFFF0809, which is Thumb code at 0xFFFF0808 [M: `crates/nemu-family-rap/src/secure_rom.rs`]. A call passes a descriptor block that names the service and the arguments. The services an emulator must answer include:

| Service | What it gives |
|---|---|
| run protected application (0x12) | runs one of the **protected applications**: signed helper programs whose names begin with `PA_`, listed in the flash's table PASUBTOC |
| read public device ID (0x1B) | the IMEI and serial numbers |
| random numbers | seeds for the firmware's random pool |

The gateway has a UUID, AB0FBD96 AF2AC271 D26264AF, that the caller passes to prove it speaks to the right ROM [M: `crates/nemu-family-rap/src/secure_rom.rs`]. Nemu's ROM answers with synthetic serial numbers and a synthetic DRM key, so no per-device secret is needed to boot [M: `crates/nemu-family-rap/src/secure_rom.rs`].

## Step 3: boot-info tags

The second-stage loader writes a tag list at physical address 0x18020000, in SDRAM [M: boot log]. The tags tell the kernel what the machine has: RAM size and base, IRAM, the ROM's version, the flash layout, and the PPM and content image to map. The kernel is the part of MCUSW that never stops running, and everything else is tasks it starts (chapter 04).

The firmware's own image table, at physical 0x18010800, names the pieces that the kernel needs: the main program, three small tables copied out of the flash (PASUBTOC, PAPUBKEYS and NOR_DATA_CF) and the DSP's program [M: boot log, the table "Image table"]. The images are mapped one by one: 53 calls, each giving a physical address, a size, a virtual address and the memory attributes [M: boot log, mapping sequence]. The kernel lands at virtual 0xF0100000 with its entry at 0xF01003D0 [M: boot log, "reset, entry 0xF01003D0"].

### Three kinds of address

The **PPM** is the language pack: the texts of the menus in the languages of one region. It is a good example for how one place has three numbers:

| Kind | Start of the program (MCUSW) | Start of the PPM |
|---|---|---|
| Place in the flash chip, as in [chapter 06](06-storage.md) | 0x0140000 | 0x1520000 |
| Base in the boot-info tags | 0x30100000 | 0x314E0000 |
| Virtual address, which the program uses | 0xF0100000 | 0xF14E0000 |

![The program MCUSW and the texts PPM in three rows of numbers. In the chip: 0x0140000 and 0x1520000. In the tags: 0x30100000 and 0x314E0000. For the program: 0xF0100000 and 0xF14E0000. From chip to program one adds 0xEFFC0000, from tags to program 0xC0000000.](img/addresses.svg)

The distance between the two is 0x13E0000 in each row. So for an address in the program or the PPM:

- virtual address = place in the chip + 0xEFFC0000
- virtual address = base in the tags + 0xC0000000

An example: the routine with the second formula is at the virtual address 0xF0103B6A. Minus 0xEFFC0000 is 0x0143B6A, its place in the chip, and that is 0x3B6A bytes after the start of the program [M: boot log, "How the firmware finds the PPM"]. The tag bases are numbers that Nemu writes so that the formula comes out right. What a real loader writes there is not known [I].

## Step 4: the kernel comes up

The kernel starts its tasks, timers and message queues (chapter 04). Then it brings the machine up in a fixed order. The reference run's milestones, in instruction counts:

![The reference start to scale. 0.17 s: first calls to the ROM's services. 0.52 s: result of the self-tests, and right after it the LED controller. 0.67 s: timer 36 begins. 0.70 s: the power key is looked at, once. 1.5 to 1.7 s: the Bluetooth chip is set up. 2.0 s: the DSP sends its first message. 14 s: the screen for date and time. 20.4 s: the home screen.](img/timeline.svg)

| Instructions | What happens |
|---|---|
| 0 | reset, the ROM begins |
| about 38.9 M | first calls to the services of the secure ROM, for the serial numbers |
| about 121.8 M | result of the self-tests |
| about 123.7 M | the LED controller is set up over I²C |
| about 157.8 M | timer 36 fires for the first time |
| about 362 to 404 M | the Bluetooth chip is set up |
| about 480 M | the link to the DSP comes up, with its first message, see below |
| about 3300 M | the screen for date and time |
| about 4800 M | the home screen, about 20 s after the reset |

[M: all from the reference run in the boot log.]

Two of these are deadlines, not just milestones:

* **Bluetooth.** The firmware waits about 2.5 s for the chip's answer and stops with a failed check, an "assert", and restarts if it never comes [M: `docs/research/2026-12-27-rm561-bluetooth.md`].
* **The DSP.** The DSP must speak first. If no message from it has come 5 s after the kernel began to wait, the mode server (MTC, the part that switches the phone between its modes) restarts the phone with reason 0x18 [M: boot log, DSP entries]. Much later, about 33 s after the start, the kernel begins to ask the DSP whether it is alive (resource 0xDA), and no answer to that is reason 0x09 [M: boot log, "What the DSP says"].

## Step 5: the self-tests

Before the phone looks usable, the firmware runs loopback self-tests over its own buses and prints a verdict. A verdict of 0xC means that an important test failed, and sets the start mode to 8: only the service groups 0, 1 and 2 start, so the phone never gets to its home screen. 0 means that all passed. With 0xA, a less important test failed, and the start goes on in the normal mode, 1 [M: boot log, "The self-tests" and "Why it stops here"]. In Nemu the tests pass because the buses answer. On a real phone with a broken part the same rules would apply [I].

## Step 6: service groups

The phone's applications are started in numbered service groups. The reference run completes groups 0 to 15, 17 and 19 to 25 [M: boot log, service-group sequence entry]. Group 19 is where a SIM-less start can stall: task 52 sends "start" (0x82) to group 19 and waits for each member's answer (0x83) [M: boot log]. A missing I2C acknowledge from the camera's bus once stopped service 0x54 of resource 0x08 from answering, and with it the whole group and the boot [M: boot log, camera-stall entry, corrected]. That is the trap that earned the camera its own research note ([docs/research/2026-12-27-rm561-camera.md](../../../docs/research/2026-12-27-rm561-camera.md)).

## Step 7: power-key check

The firmware checks the power key once, about 0.7 s into the start [M: `crates/nemu-family-rap/src/cbus.rs`, 0xF0177788]. If the key is already up, the phone switches off again [M: `crates/nemu-family-rap/src/cbus.rs`, 0xF044BAA0]. This is why a real phone needs a held press to start, and an emulator must hold the key down through that moment.

## Step 8: home screen

The UI draws the home screen at about 4800 M instructions [M: boot log]. With a SIM card absent, the phone starts in flight mode: the mode server (MTC) asks the DSP's resource 0xE6 to switch the transmitter off [M: boot log, flight mode entry]. From here on the machine is the kernel of chapter 04 and the messages of chapter 05.

## The 5300, briefly

The RM-146 boots through the same chain. Two differences of the start [M: RM-146 bring-up notes], and [all others on a page of their own](02b-2700-and-5300.md): The Samsung muxed NOR needs a different loader and a different command set (chapter 10). The DSP's first 256 bytes are halfword-swapped and copied to IRAM 0x08003F00 before the DSP is started.

## Sources and thanks

- Nemu's own bring-up records: [docs/bringup/rm561-boot-log.md](../../../docs/bringup/rm561-boot-log.md) (the reference run this chapter follows) and [docs/research/2026-12-27-rm561-bluetooth.md](../../../docs/research/2026-12-27-rm561-bluetooth.md), `2026-12-27-rm561-camera.md`, `2026-12-28-rm561-sim.md`.
- The Taurus project, Thorsten Duval and contributors, GPL-3.0, https://github.com/thorstenduval/Taurus, visited 2027-01-01: the boot-chain structure (ROM at 0xFFFF0000, stages, image checks) as a cross-check for the RM-561 findings.
- The ATF flashing log for the RM-561, quoted in [docs/research/2026-12-26-2700-classic.md](../../../docs/research/2026-12-26-2700-classic.md): flash device IDs and the certified-area layout.
- The porting inventory note [docs/research/2026-12-26-c3emu-core-porting-inventory.md](../../../docs/research/2026-12-26-c3emu-core-porting-inventory.md), which records facts learned from **lori47**'s and **djr**'s public emulator work (GPL-2/3), where later measurements corrected some of them.
