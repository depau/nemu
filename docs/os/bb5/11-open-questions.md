# Open questions

After this chapter you know what this handbook could not pin down, why, and in most cases how someone could find out. Each item says what is missing and what experiment or source would close it.

## The DSP's own words

**Q: What does a real DSP put into the FROM_DSP ring first, and in what order?**
Nemu's DSP model sends the alive answer (resource 0xDA) and then behaves. A real DSP's first cells, and its full message grammar over the MDI link, are not recorded anywhere public [I]. How to find out: a logic capture of the doorbell pins on a running phone, or a dumped DSP0 image cross-referenced with the driver's cell kinds (chapter 05). Confines: the DSP0 image is Nokia code, so facts may be cited from it but it cannot be reproduced here.

## What hardware posts to task 0x30

**Q: In the nap protocol (chapter 04), what exactly does the real hardware post through the linked-list path?**
The trace proves line 21 feeds a handler that posts through the list and that the post clears the skip flag [H: RM-146 round 9b]. The identity of every list message is not decoded. How to find out: a hook on the list-delivery sites 0xF04FF6C2 and 0xF04FF75C in a run with the real audio path.

## When line 21 comes

**Q: At which moments does a real DSP raise line 21, "room in the ring"?**
The 5300 cannot do without it, and cannot stand it after every emptied batch: then a check at the start fails, and the screen says "Contact service" [H: runs in Nemu, 2027-01-01, in [Bringing up another phone](../bringing-up-a-phone.md#9-the-right-finding-in-the-wrong-dose)]. Possible rules are: only after the ring was full, only after a cell that gives buffers back, or only if the CPU asked for it [I]. How to find out: read the handler of line 21 and the place that switches the line on, and compare the first event that differs between a run with and a run without the line.

## The 0x25 releases on the 5300

**Q: Who consumes the 0x25 "release" messages that the reply path posts?**
On the 5300 they were seen queuing and staying queued while the phone ran into its restart [H: RM-146 round 5, the leak check]. The votes point at an OBEX transport table at 0xF0DA70B0 and a reservation protocol (ops 0x21, 0x22, 0x25, slot table at slot flag 0xD839CCC7 clearing after the line-21 fix) [H: RM-146 rounds 5, 9c]. The final consumer on the 5300 is not proven. How to find out: a hook on the entity table at 0xD8384C0C watching for the release's arrival.

## The OBEX restarts

**Q: The 7.021B restart: the folder listing answered twice, then nothing.**
Unclear whether an emulator timing fault of Nemu or a genuine firmware behaviour at the edge of its transport task [H: RM-146 round 4 traces; verdict open]. The 7.571B restart, the transport task's own wait, is likewise traced but not explained [H: RM-146 notes, "Restarts"]. Both need side-by-side traces of a real 5300 over OBEX, which cannot be done without the owner's phone [I].

## Panel identity of the 2700 classic

**Q: What is the real panel ID of the RM-561's display?**
Nemu answers the panel ID check with values that pass (chapter 07) without being the real panel's [I]. The real ID, read with DCS 0xDA to 0xDC, is not documented in the service manual. How to find out: any of the public "read LCD ID" service procedures on a real 2700 classic, or a datasheet of the panel named in the service manual's parts list.

## SDRAM size

**Q: Is the RM-561's SDRAM really 32 MB?**
The figure is the secondary-source class value (chapter 02) [M]. The boot's mapper asks for a range that fits in 32 MB, which proves a lower bound only [I]. How to find out: the RAM count that the second-stage loader writes into the boot-info tags, read straight from a phone's start with a service trace.

**Q: And the RM-146's?**
Nokia's drawing shows 128 Mbit, 16 MB [M: service schematics RM-146, version 1.0, 2006-08-14, page 5]. In Nemu the start fails with 16 MB and works with 32 MB [H: RM-146 bring-up notes, "Memory map"]. The likely reason is an area that Nemu reserves at the top of the RAM with the size that the 2700 has [I]. How to find out: start with 16 MB and a smaller reserved area.

## CPU core revision

**Q: ARM926EJ-S, or an Infineon variant of it?**
The class claim says ARM9 at 235 MHz, Wikipedia says ARM926EJ-S at about 203 MHz for the 2700 classic, and no first-party public source names the exact core revision or reconciles the two rates [M: both via `docs/research/2026-12-26-2700-classic.md` section 2.2]. For an emulator the difference is invisible so far: no CP15 behaviour beyond cache and clock registers has been needed [I]. How to find out: an Infineon RAP datasheet, none public, or a disassembly of the core's startup that probes a revision register.

## IRAM size

**Q: Is tag 5's 16 KB the whole IRAM, or does a larger mapping exist early?**
The boot-info tags say 16 KB and the rings live in its last 2 KB, but an early porting note allowed 1 MB at virtual 0xFF000000 [M: boot log for the 16 KB, `docs/research/2026-12-26-c3emu-core-porting-inventory.md` for the 1 MB]. The early loader may see more, or the note may describe another RAP variant. How to find out: a trace of the bus around the early boot, watching which IRAM addresses answer.

## I2C clients never seen in boot

**Q: The camera (0x10) and the FM tuner never answer in the boot log, yet the camera application needs 0x10.**
The boot probes them and moves on [M: boot log]. Which probes run at which moment, and whether a real phone's tuner answers something at power-on, is not recorded. How to find out: a scope on the I2C lines of a real phone from power-on.

## Restart reason 0x0C

**Q: When does the firmware restart with reason 0x0C (12)?**
The routine that does the reset writes the value 4 for this one reason and 2 for all others [M: `crates/nemu-family-rap/src/lib.rs`, 0xF029A268]. No run ever ended with it. How to find out: search the program for callers that pass 12, and read what they check before.

## Medium 0x00

**Q: Do messages between servers on the CPU carry the medium byte 0x00?**
On the links we can watch, the byte is 0x12 (DSP) or 0x1B (USB). Messages that stay on the CPU were not dumped with their first byte. How to find out: a hook on the router that hands messages to the servers, in a run that opens the Gallery.

## What a real 2700 does with a changed firmware

**Q: Does a real phone refuse a changed program, and does it take a changed language pack or content image?**
Nemu answers every signature check with yes, so no run of ours can tell. What points one way or the other is collected in [What a real phone accepts](12-first-change.md#what-a-real-phone-accepts). How to find out: flash a changed content image, then a changed language pack, to a spare phone whose own files are saved.

## Sources and thanks

This chapter names no outside sources beyond the ones credited in the chapters it points back to: all of the facts above are from Nemu's own bring-up records, except where a chapter 02 credit applies (LPCwiki, Wikipedia) and the open question exists because those secondary sources could not be confirmed.
