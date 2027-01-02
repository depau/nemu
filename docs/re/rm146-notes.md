# RM-146 (Nokia 5300) bring-up notes

What was measured while the firmware 07.20 of the Nokia 5300 XpressMusic learned to run in Nemu, from 2026-12-31 to 2027-01-02. The handbook cites this page. The story, and what one can learn from it, is in [Bringing up another phone](../os/bringing-up-a-phone.md), and the comparison with the 2700 classic (RM-561) in [The 2700 classic and the 5300 side by side](../os/bb5/02b-2700-and-5300.md).

The marks [H], [M] and [I] are [those of the handbook](../os/README.md#evidence-marks). "Run" means the unmodified firmware in Nemu, not a real phone. "M" after a number means million instructions since the start, and 235 M are about one second. "Drawing" is Nokia's *Service Schematics RM-174, RM-181 / RM-146, RM-147*, version 1.0, 2006-08-14, with the page.

Nothing about its lock, its identity or its security data is described here.

## Chips

| Part | What it is |
|---|---|
| Baseband chip | RAPGSM v1.1, with an ARM9 and the DSP [M: drawing, page 5] |
| Flash and RAM | one case with 256 Mbit NOR flash (32 MB) and 128 Mbit SDRAM (16 MB) [M: drawing, page 5] |
| Power chips | Retu 3.02 and Tahvo 5.2, on the CBUS [H: drawing, pages 3 and 4, and the names in the firmware's texts] |
| Bluetooth | CSR BlueCore4, `BC4-ROM1.0RDL`. [M: drawing, page 6] |
| FM radio | TEA5761, on the CBUS [M: drawing, page 6] |
| Infrared | GP2W1302YP [M: drawing, page 5] |
| Camera | behind a helper chip called D3300 [M: drawing, page 9] |
| Display | 240 × 320, spoken to with DCS commands [H: run]. The real ID of the panel is not known |

## Memory map

In the flash [H: read in the files of 07.20]:

| Place | What |
|---|---|
| 0x000480 | a word that leads to the table of contents: its address is 0x480 plus this word |
| 0x020000 | the table of contents, 20 entries |
| 0x200000 | the DSP's program |
| 0x320000 | the main program, MCUSW |
| 0x1080000 | the texts, PPM |

For the CPU, the main program is at 0xF0100000 and the flash also at 0xC0000000. The RAM begins at physical 0x18000000 [H: run].

**How much RAM.** The drawing says 16 MB, and the program's own memory ends at 0xD8EC9240, which is within them [M: 07.20]. In Nemu 32 MB work and 16 MB do not [H: runs]. The reason is the boot info of Nemu's own boot loader:

- It reserves two areas of 1 MB at the top, as for the 2700. With them the firmware finds no room for 0xECA000 bytes that begin at a full megabyte, and stops after 0.15 M.
- With smaller areas it goes on to 404 M. There it wants the area of tag 0x10 to have 256 KB or more, for the DSP (0xF08B2806).
- With exactly 256 KB it stops after 0.16 M again: 40 KB are missing, because the page tables and the boot info are in the first megabyte.

Two RAM areas instead of one are refused. How Nokia's boot loader divides the 16 MB is not known.

The flash chip answers to AMD's commands, with some of Intel's. The firmware accepts four Samsung IDs, 0x2204, 0x2208, 0x22FE and 0x2600 [M: read in 07.20].

**The chip is 0x22FE.** The firmware works out the size of the blocks from the ID (0xF08A24EC): 64 KB, and 8 KB in the last one, with 0x22FE, and 128 KB with 0x2204 [M]. The file system in the content file has blocks of 64 KB. With 0x2204 the phone took it for damaged, and its gallery and its games were empty; with 0x22FE they are there [H: runs].

## The start

What stopped the start, in order [H: runs]:

| M | What one saw | What was missing |
|---|---|---|
| 0.14 | "BSE: out of RAM", restart | room for the block above |
| 37.5 | restart | a flash ID that the firmware knows |
| 80 | endless loop | AMD's flash commands |
| 370 | data abort | the DSP's program in the list that the loader gives to the kernel |
| 406 | "Divide by zero", restart | the clock registers 0x20032D20 and 0x20032D24. The kernel accepts 96, 112, 117.6, 121.6 and 124.8 MHz |
| 407 | assert | the part `UPDAPP` in the loader's table of images |
| 414 | data abort | a part in the first 256 KB of the flash in the loader's list |
| 1245 | no key works | the roles of the keypad's pins |
| 1812 | "Divide by zero", restart | bit 0 of 0x20032D20, "the clock generator is on", which the infrared driver needs |
| 3600 | "Phone restricted" | an answer of the secure ROM that the emulator had left out |
| 4700 | restart | a database key from the secure ROM. Nemu makes one up, as for the 2700 |

Each run is the same to the instruction. An early note that the start depended on timing was wrong: a fault in Nemu's CPU core had made a probe disturb the run.

## SIM reader

It is the reader of the 2700, at physical 0x20036000 [H: run]. The phone first speaks to the card with class 0x00. A GSM card must refuse that with `6E 00`, and then the phone uses class 0xA0. The value 0x38 in the register at +0x10 empties both buffers, the one for sending and the one for receiving [H: run].

The threshold at +0x14 counts only for the next bytes. After them it is 16 again: the driver takes a long answer in parts of 16 and writes the register only for the last one (0xF0DFA04C) [M]. With a threshold that stayed, the phone lost step with the card and said "SIM card registration failed" 25 to 33 s after the home screen [H: runs].

## Keys, slider and pins

The driver pulls pins 0x27 to 0x2A low, one at a time, and reads pins 0x20 to 0x26 [H: run]. The names are from the drawing, pages 7 and 9. Each key was pressed on the home screen and does what its name says [H: run]. Forward and rewind do nothing there, but they change the track of the music player [H: run].

| Pin | 0x27 | 0x28 | 0x29 | 0x2A |
|---|---|---|---|---|
| 0x20 | left soft key | right soft key | left | right |
| 0x21 | centre | call | up | down |
| 0x22 | 7 | 2 | 3 | 8 |
| 0x23 | 5 | camera | 1 | 6 |
| 0x24 | 9 | * | volume up | # |
| 0x25 | none | 0 | volume down | 4 |
| 0x26 | forward | play | rewind | End |

Other pins [M: drawing, pages 3 and 5]:

| What | Pin |
|---|---|
| Slider, from a magnet switch | 0x2C (44): high when open, low when closed, see below |
| Power key | not on the baseband chip, but on Retu's input `PwrOnX` |
| Tearing signal of the display | 0x19 (25) |
| Memory card inserted | 0x06 (6): high when a card is in [H: 07.20 at 0xF093C894, and run] |
| Something in the headset socket, `AVPlugDet` | 0x00: low with a plug in [M: drawing, pages 2 and 5, and 07.20 at 0xF096AB56; H: run] |
| Bluetooth: reset, wakes the phone, may send | 0x40 (64), 0x43 (67), 0x45 (69), the same as on the 2700 |
| Infrared: receive, send, off | 0x38 (56), 0x39 (57), 0x3A (58) |

**Which way the slider is.** The drawing says "Slide open: 0V, Slide closed: 1.8V", for a test with a loose magnet. The firmware takes it the other way round. When the pin goes low, it shows "Lock" and "Cancel"; with "Lock" the keypad is locked, and when the pin goes high it says "Keypad unlocked" [H: run]. Nokia's user guide describes the same: close the phone and select Lock, and open the phone to unlock it.

**The power key** opens the list of profiles, and held down it switches the phone off [H: run].

## Power chips

Retu and Tahvo answer as AVILMA and BETTY do in the 2700, as far as the start needs them [H: run]. The firmware reaches their registers only through the virtual address 0xFFD30700, so a probe on the physical 0x20030700 sees nothing. When the firmware switches the phone off, it writes 0 to register 0x17 of Retu, the watchdog [H: run].

**The FM radio** is device 3 of the same bus. Its registers 0 and 1 are the maker and the chip, and the firmware takes 0x5760 and 0x5761 (0xF0985464) [M]. It asks the chip again and again whether a search is over, and needs no interrupt (0xF09854B6) [M]. With a model of the TEA5761 it finds the stations and plays them [H: run]. It wants a headset first, and says "Connect an enhancement" without one [H: run].

## I2C and the camera

The driver writes the start and the stop of a transfer together (0xF0AFA06C) [M], and the 2700's writes the stop at the end.

The helper chip of the camera answers at address 0x10, where the 2700 has its sensor [H: run]. The firmware's texts call it "0984" [H]. From the driver, 0xF08F0FDE to 0xF08F18E4:

- It first writes 0xBE07 and 0xA080, then some settings and a patch of about 250 bytes from 0xE8D0 on [H: run].
- A mode is written to 0x4700, and read at 0x4780 until the chip is there. Mode 0x39 ends as 0x11 [M].
- The chip makes the finished picture, and JPEG for a photo [I: from the names in the texts].

Nemu has a model of this chip, `crates/nemu-family-rap/src/d3300.rs`. Viewfinder, photo and video work with it [H: run].

## Looking away from the channel

About every 30 s the phone leaves its channel for one block of system information, and then goes back. It does so from the packet channel and from the common channel (CCCH). On the common channel it misses a call in that time. Nemu called it just then, took the call for heard, and did not answer when the phone asked for a channel. A download of 204 KB stopped there [H: run, trace of the radio messages]. Now Nemu waits until the phone is back, and the same download ended well twice [H: run].

## In the phone's storage

The file system lies in blocks of 64 KB, where the 2700 has 128 KB. The heads of the blocks and the sectors in them are the same [H: read in three content files]. With that Nemu finds the games in a content file, and can put its certificate for secure pages into the phone, which shows it in its list as "Nemu Internet" [H: run].

## Settings for the internet and picture messages

A content file of an operator has the operator's settings as the default. With those of Era the phone asked for a picture message through 213.158.194.226, port 8080, on the real internet [H: run]. After Nemu's settings are saved and activated, it fetches the message from Nemu [H: run].

## The radio of the network

- Message 0x11 with 3 in its first byte asks the DSP for one block of system information, and names the frame it begins in, of 408 [M: 0xF0314B0C; H: run]. The phone asks so for type 13 if it did not get it with the others. Until then it says "Packet data connection not available" [H: run].
- Bit 2 of byte 12 in message 0x02 puts the change of channel off until the frame in bytes 14 and 15. The phone looks so at type 13 while packets come, and goes back [H: run].

## Bluetooth

The chip is a BlueCore4 of CSR, and the wake pin is GenIO29, as on the 5310 [M: drawing, pages 5 and 6].

- **The maker in the negotiation.** The firmware looks only at its upper half: 0x0_ is Broadcom, 0x2_ is CSR and 0x3_ a third one (0xF0A9CD06) [M]. With CSR's usual number, 0x0A, the phone took the chip for Broadcom's and then sent nothing more [H: run].
- **The start** (0xF0A9E0EC) [M, H: run]: the chip says "ready" with a status of no command. The phone asks for the chip's program, a text of four digits, and knows seven of them. Then it writes about 45 settings, the first of which is the address, lets the chip start anew, and switches on with the usual commands.
- **Which program the chip has** is not known. Nemu says `06cc`, the newest that 07.20 knows [I].
- **The address.** The phone tests the chip 1.3 s after the start, before it can ask for its address, and then uses CSR's default one, 00:02:5B:00:A5:A5. When Bluetooth is on it starts the chip again later, with the phone's own address [H: run].

## DSP and interrupt lines

The loader copies the first 256 bytes of the DSP's program, with the two bytes of each halfword exchanged, to 0x08003F00. The register 0x20032D18 then starts the DSP. The doorbell is at physical 0x20040284, which the firmware uses as 0xFFD40284, and the register to clear a line is 4 bytes behind it [H: run].

| Line | Bit | Meaning |
|---|---|---|
| 19 | 0x02 | the DSP sent a message |
| 21 | 0x08 | there is room again in the ring to the DSP |
| 23 | 0x20 | the link is being set up, twice after the start |

The link is set up exactly as on the 2700, message by message [H: runs of both].

## Rounds of measurement

The handbook names these rounds. They followed one fault, a restart at 6490 M.

- **Round 4.** A message that ends a transport is sent on both phones. On the 5300 nobody takes it. The first explanation, that the router threw it away, was wrong.
- **Round 5.** The message is delivered to the right task on both phones, 0x30 on the 5300 and 0x32 on the 2700. Messages of type 0x25, which release something reserved, stay in a queue.
- **Round 6.** The 5300 has 68 tasks, with control blocks of 32 bytes from 0xD837CCBC, and the 2700 has 69. Task 0x30 is parked with a flag that says "do not wake for what waits already". The flag was set at 416 M and never cleared.
- **Round 7.** Both phones side by side: the link to the DSP behaves the same, so the fault is not in its setup.
- **Round 8.** The first event that only the 5300 has: at 415.96 M the task sends itself the fixed mark `BEEFCAFE 10AD1337`. The 2700 has no such mark in its program.
- **Round 9.** The mark is sent after three long messages from the DSP. The counter for them is at 0xD83853D0. Also corrected here: 0xFFD40284 is the doorbell, not an unknown register for sleep.
- **Round 9b.** The task gives the three buffers back with one cell of kind 2, 0x19, and then waits for line 21, which Nemu had never raised. Its handler sends a message on another way, and that clears the flag. The 2700 has line 21 switched off.
- **Round 9c.** With line 21 raised after each emptied batch, the restart is gone, and two runs reached 20,000 M. Both had only waited at the question about the missing SIM card.
- **After that.** The same change brings another fault: with a SIM card the phone shows "Contact service" at 2285 M and switches itself off at 3095 M. Without the change it reaches its home screen with the same input.
- **Round 10.** Task 0x30 stops taking messages from its queue in two cases only: it has sent a cell that gives buffers back (0xF08B29EA), or the ring is full (0xF08B32E0) [M: 0xF08B2BA6]. Line 21 starts it again. So Nemu raises the line in these two cases, and no longer after other cells.
  - Without the line the queue, which has room for 31 messages, fills up. The next message is refused with -6, and the self-tests stop at 0xF09E1592 when they cannot send theirs. A headset bus that answers brings twelve more messages, so this came at 1808 M instead of 6994 M [H: runs of both].
  - "Contact service" at 2285 M has nothing to do with how often the line comes: it is the same with this rule. Without the answer on the headset bus, the self-tests send the same messages up to then [H: runs].

## Battery, lights and display

- The battery has a resistor of 75 kOhm [M: two lists of batteries], against 120 kOhm at 2.5 V on the board [M: drawing, page 3]. The firmware computes 830 mAh from it, with the formula of the 2700 (0xF0A73F6A) [H: run]. The guide names a BL-5B, which has 820 to 890 mAh.
- The temperature comes from an NTC of 47 kOhm against 100 kOhm [M: drawing, page 3].
- The voltages of the 2700's four bars give one to four bars here as well [H: run].
- The display's light hangs on Tahvo's PWM300, that of the keys on GenOut3 [M: drawing, page 4]. The firmware writes the same registers as on the 2700, 5 and 9 [H: run].
- The table of panels is at 0xF0D55940, with 17 entries of 16 bytes: three ID bytes, where 0xFF is "any", and two command sequences [M: 07.20].

## Restarts

| M | Reason | What is known |
|---|---|---|
| 6490 | 0x1D8 | the fault of the rounds above |
| 7021 | 0xF0A56DED, which is a return address and not a reason | the phone asks itself twice for a list of files over OBEX, and the second answer is an error |
| 7571 | 0x1D8 | a wait in the transport task of OBEX ends with an error |

The last two were seen with the version before line 21, and only if the first one did not come before.

## Self-tests

The firmware keeps its self-tests and their results in a table of 23 entries at 0xF0D80CE8 [M: run of 07.20]. The run that ended with "Contact service" had these results. All that count pass now [H: run].

| Result | Tests |
|---|---|
| failed, and it counts | `ST_SIM_LOCK_TEST` |
| failed, without harm | `ST_RADIO_TEST`, `ST_IRDA_LED_STRESS_TEST`, `ST_TAHVOINT_TEST` |
| passed | `ST_EAR_DATA_LOOP_TEST`, `ST_SIM_CLK_LOOP_TEST`, `ST_SIM_IO_CTRL_LOOP_TEST`, `ST_SLEEP_X_LOOP_TEST`, `ST_UEM_CBUS_IF_TEST`, `ST_SECURITY_TEST` |

The others were not looked at one by one.

## Open questions

- How does Nokia's boot loader divide the 16 MB of RAM?
- Which ID does the panel have?
- Which program does its Bluetooth chip have?
- A card that is put in later is in the gallery within some seconds [H: run]. How long exactly was not measured.

## Sources and thanks

- **Nokia**, the service schematics named above and the *Service Manual 5200/5300, level 1 and 2*, 2007-09-24, both copyright Nokia, in the [Internet Archive's collection of Nokia service documents](https://archive.org/download/Nokia_Service_Documents/). Only facts were used.
- **ngfxe** by defteame and contributors, MPL-2.0, https://github.com/defteame/ngfxe: its product catalog named the chips before the drawings were at hand.
- **lori47** (Aleph Yod), GPL-3.0, https://github.com/lori47/nokia-series40-emulator: the early research on how phones of this family start. Facts only.
