# RM-146 (Nokia 5300) bring-up notes

What was measured while the firmware 07.20 of the Nokia 5300 XpressMusic learned to run in Nemu, from 2026-12-31 to 2027-01-01. The handbook cites this page. The story, and what one can learn from it, is in [Bringing up another phone](../os/bringing-up-a-phone.md), and the comparison with the 2700 classic (RM-561) in [The 2700 classic and the 5300 side by side](../os/bb5/02b-2700-and-5300.md).

The marks [H], [M] and [I] are [those of the handbook](../os/README.md#evidence-marks). "Run" means the unmodified firmware in Nemu, not a real phone. "M" after a number means million instructions since the start, and 235 M are about one second. "Drawing" is Nokia's *Service Schematics RM-174, RM-181 / RM-146, RM-147*, version 1.0, 2006-08-14, with the page.

The 5300 is work in progress, and it is not in the released Nemu yet. Nothing about its lock, its identity or its security data is described here.

## Chips

| Part | What it is |
|---|---|
| Baseband chip | RAPGSM v1.1, with an ARM9 and the DSP [M: drawing, page 5] |
| Flash and RAM | one case with 256 Mbit NOR flash (32 MB) and 128 Mbit SDRAM (16 MB) [M: drawing, page 5] |
| Power chips | Retu 3.02 and Tahvo 5.2, on the CBUS [H: drawing, pages 3 and 4, and the names in the firmware's texts] |
| Bluetooth | CSR BlueCore4, `BC4-ROM1.0RDL`. The firmware knows the maker as number 0x0A [M: drawing, page 6, and 07.20 at 0xF01BE884] |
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

**How much RAM.** The drawing says 16 MB. The loader asks for 0xECA000 bytes that begin at a full megabyte. In Nemu that fails with 16 MB, and 32 MB work [H: run]. The reason is probably an area that Nemu reserves at the top of the RAM, with the size it has for the 2700 [I].

The flash chip answers to AMD's commands, with some of Intel's. The firmware accepts four Samsung IDs, 0x2204, 0x2208, 0x22FE and 0x2600, and which one the chip has is not known [M: read in 07.20].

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

## Keys, slider and pins

The driver pulls pins 0x27 to 0x2A low, one at a time, and reads pins 0x20 to 0x26 [H: run]. The names are from the drawing, pages 7 and 9 [M]. The keys 1, 2, 3, 4, centre and both soft keys were tried [H: run].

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
| Slider, from a magnet switch | 0x2C (44): high when closed, low when open |
| Power key | not on the baseband chip, but on Retu's input `PwrOnX` |
| Tearing signal of the display | 0x19 (25) |
| Memory card inserted | 0x06 (6) |
| Bluetooth: reset, wakes the phone, may send | 0x40 (64), 0x43 (67), 0x45 (69), the same as on the 2700 |
| Infrared: receive, send, off | 0x38 (56), 0x39 (57), 0x3A (58) |

## Power chips

Retu and Tahvo answer as AVILMA and BETTY do in the 2700, as far as the start needs them [H: run]. The firmware reaches their registers only through the virtual address 0xFFD30700, so a probe on the physical 0x20030700 sees nothing. When the firmware switches the phone off, it writes 0 to register 0x17 of Retu, the watchdog [H: run].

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

## Restarts

| M | Reason | What is known |
|---|---|---|
| 6490 | 0x1D8 | the fault of the rounds above |
| 7021 | 0xF0A56DED, which is a return address and not a reason | the phone asks itself twice for a list of files over OBEX, and the second answer is an error |
| 7571 | 0x1D8 | a wait in the transport task of OBEX ends with an error |

The last two were seen with the version before line 21, and only if the first one did not come before.

## Self-tests

The firmware keeps its self-tests and their results in a table of 23 entries at 0xF0D80CE8 [M: run of 07.20]. In the run that ends with "Contact service":

| Result | Tests |
|---|---|
| failed, and it counts | `ST_SIM_LOCK_TEST` |
| failed, without harm | `ST_RADIO_TEST`, `ST_IRDA_LED_STRESS_TEST`, `ST_TAHVOINT_TEST` |
| passed | `ST_EAR_DATA_LOOP_TEST`, `ST_SIM_CLK_LOOP_TEST`, `ST_SIM_IO_CTRL_LOOP_TEST`, `ST_SLEEP_X_LOOP_TEST`, `ST_UEM_CBUS_IF_TEST`, `ST_SECURITY_TEST` |

The others were not looked at one by one.

## Open questions

- When does a real DSP raise line 21? After each emptied batch is too much, and never is too little.
- Why does the one test fail? Perhaps it is the order of things during the start [I].
- How much RAM is there, and which areas must be reserved?
- Which ID do the flash and the panel have?
- The values of the battery are still those of the 2700, although the 5300 has a smaller one, a BL-5B.
- The slider, the media keys, the camera, the radio and the power key of its own are known from the drawing and not tried.

## Sources and thanks

- **Nokia**, the service schematics named above and the *Service Manual 5200/5300, level 1 and 2*, 2007-09-24, both copyright Nokia, in the [Internet Archive's collection of Nokia service documents](https://archive.org/download/Nokia_Service_Documents/). Only facts were used.
- **ngfxe** by defteame and contributors, MPL-2.0, https://github.com/defteame/ngfxe: its product catalog named the chips before the drawings were at hand.
- **lori47** (Aleph Yod), GPL-3.0, https://github.com/lori47/nokia-series40-emulator: the early research on how phones of this family start. Facts only.
