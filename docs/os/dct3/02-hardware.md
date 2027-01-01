# Hardware

After this chapter you know the parts a DCT3 phone is built from, how they are wired, and which registers and pins the software sees.

## The baseband chip

The heart of the phone is one chip, the MAD2. On the NHM-5NX schematic its part name is MAD2WD1 [H, [Nokia's schematic](https://manualmachine.com/nokia/3310nhm5nx/3834601-schematic/)]. It contains:

- **The main processor.** An ARM7TDMI core, 13 MHz, big-endian [H, Blacksphere and MAME].
- **The DSP.** A 16-bit signal processor of the C54x class. Its program is a mask ROM inside the chip, called ROM6. djr's [ROM6 study](https://github.com/djr-747/nokia-rom6-decomp-preservation) keeps the public record of what is known about it, and no full dump is public. The main processor uploads further radio layers to the DSP at start [M: bitplane's [rom6_dsp_bringup.md](https://github.com/bitplane/nokia-dct3-re)].
- **Peripherals.** Timers, the interrupt controller, the keypad scanner, the buzzer and vibration drive, the SIM card reader and the serial interfaces to the power chip and the display [H: Blacksphere and MAME].

A register on the MAD2 (register 0) tells which version of the chip the software runs on. djr's emulator read 0xA1 from a real 3310 and [MAME](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) returns 0x40. The two do not agree, so which value is right is open, see [chapter 11](11-open-questions.md). The firmware asks only in its self-tests.

## The memory chips

| Part | 3310 | 3410 |
|---|---|---|
| NOR flash | 2 MB, ST M28W160 standard, others catalogued in the firmware | 4 MB, Intel 28F320C3T |
| Static RAM | 128 KB | 512 KB |
| EEPROM | none, its contents are in the last part of the flash | none, same |

The flash sizes are certain [H: the schematic and MAME]. The 3410's RAM size is from [djr's emulator](https://github.com/djr-747/nokia-dct3-emulator)'s model profile (GPL-2.0), whose author compared it with a real phone [M: that profile]. The 3410's flash is a top-boot part, but the wiring hides that: the board inverts address line A21 with a 7SZ04 gate ([H, the 3410 service manual, hosted at [emoc.org](https://emoc.org/materiel/telephone_mobile_nokia_3310/3310_sm_level_34/)]), so what the CPU sees is a plain flat 4 MB.

The 3310's flash is organised as 31 erase blocks of 64 KB and then 8 of 8 KB [H: the schematic's chip and MAME]. The 3410's is 63 of 64 KB and 8 of 8 KB. The small blocks at the end hold the phone's settings [H: runs of 5.79 and 5.06c]. Chapter 6 covers what is inside.

The CPU sees memory like this [M, from wumpus's Blacksphere [memory pages](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x/sub_memrange.htm), followed by this project's emulator]:

![What the CPU of the 3310 sees. 0x000000: boot ROM at reset, later the first 64 KB of the RAM. 0x010000: 4 KB shared with the DSP, repeated 16 times. 0x020000: 256 bytes of MAD2 registers, repeated 256 times. 0x030000: one word, the interface to the DSP. 0x040000: one word that says what is where in memory. 0x100000: RAM. 0x200000: flash. 0x400000: the same flash again.](img/memory.svg)

The processor is big-endian: the byte with the highest value of a word stands at the lowest address [H: Blacksphere and MAME].

## The power system

**CCONT** is the power management chip. It hangs on a serial line from the MAD2. The first byte says which register, and reads and writes are told apart by a bit ([M: [MAME](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) and [MADos](https://github.com/g3gg0/mados), which agree]). Its registers, as the software sees them [M: the same two]:

| Register | What |
|---|---|
| 0x00 | the ADC: which of 8 inputs to measure |
| 0x01 | how long the charger's pulses last, in 256ths |
| 0x02, 0x03 | the ADC's result, low and high |
| 0x05 | the watchdog |
| 0x07 to 0x0A | seconds, minutes, hours, days. The clock keeps these while the phone is off |
| 0x0B, 0x0C | the time of the alarm. With a flag, a write here sets the clock |
| 0x0D | a note byte the clock keeps |
| 0x0E | status: bit 0 always ready, bit 1 says the power key switched it on, the rest are interrupts |
| 0x0F | which interrupts are allowed |

The **ADC** has eight inputs. The battery voltage is on 2, a battery-type pin on 3, a battery temperature pin on 4, the charger voltage on 5 [H, Blacksphere, MAME and MADos agree]. What channels 0, 1 and 7 carry is disputed: Blacksphere and MADos say 0 is an accessory and 7 the charge current, while bitplane's [ccont_subsystem.md](https://github.com/bitplane/nokia-dct3-re) swaps some of these [M: each on its own]. The firmware asks for 0 and 7 while charging.

A buzzer and a **KHN5NB1L vibration motor** (part number from the schematic) are driven by pulse width modulated signals from the MAD2 [H: the schematic and MADos]. How the buzzer sounds was measured in videos of real phones, see chapter 8.

**The watchdog.** The firmware must write to register 0x05 within 32 seconds, or CCONT cuts the power [H: Nokia's service manual of the NHM-5NX, System Module, page 27, and [MADos](https://github.com/g3gg0/mados)]. This is why a firmware that hangs does not drain the battery.

## The radio chips

- **HAGAR** is the receiver and transmitter front end. The DSP controls it through the COBBA [H: Nokia's service manual, System Module, and the schematic].
- **COBBA** contains the audio codec: the microphone and earpiece signals meet the digital world here [H: the same two].
- **CHAPS** controls the charger, under CCONT's command [H: the same two].

Almost nothing is publicly documented about the registers of these three chips in such detail that one could program them, because the DSP drives them, not the ARM. Emulators answer for the DSP instead (chapter 10).

## The display

Both phones have a monochrome LCD, one bit per pixel:

| Model | Controller | Pixels | Size of a pixel in mm |
|---|---|---|---|
| 3310 | Philips PCD8544 or compatible | 84 by 48 | 0.40 by 0.50 |
| 3410 | Philips OM6206 | 96 by 65 | 0.31 by 0.33 |

The PCD8544 is documented in the [Philips data sheet](https://cdn-shop.adafruit.com/datasheets/pcd8544.pdf) hosted by Adafruit. That the 3310 has one is from Nokia's parts and MAME [H: both]. The OM6206 is from MAME [M: MAME]. The pixel sizes were measured in photographs [I: from the photographs]. The 3410's controller keeps 102 columns and 9 banks, and what the firmware sends decides what is used [M, djr].

The backlight is yellow-green, around 570 nm, all LEDs of both lights on one signal [H, the NPB-1 System Module manual [p33](https://manualmachine.com/nokia/3390/200544-service-manual-sysmod/)]. Chapter 7 has the command set of the display chip.

## The keypad

The keypad is a matrix. The MAD2 drives row lines low one at a time and reads the column lines. On the 3310 five row lines (bits 0 to 4 of MAD2 register 0x28) meet four column lines (bits 1 to 4 of register 0x2A) [H, Blacksphere's I/O map]. Nokia's schematic calls them the other way round, COL and ROW, which is a trap when comparing sources [M: the schematic].

The 3310's keys per column are in the profile [nhm5.kdl](../../../models/nhm5.kdl) [H, MAME agrees with the schematic]. [MADos](https://github.com/g3gg0/mados) also knows a "new" 3310 with its keys wired as in the 8210. Which phones have that wiring is not confirmed and is listed in chapter 11.

The 3410 has a power key of its own on top, and two more keys in the matrix, send and end [H: the key table of 5.06c, and runs].

## The battery and the identity pins

Besides power and ground the battery has two contacts: **BSI** says which battery it is, and behind **BTEMP** a thermistor in the pack says how warm it is. BSI is a resistor in the battery against 150 kΩ in the phone: 75 kΩ for a BLC-2, 5.6 kΩ for a BMC-3 [H: Nokia's service manual of the NHM-5NX, System Module, page 19]. The ADC measures BSI on channel 3 and BTEMP on channel 4 [M: Blacksphere]. A bench supply of 3.7 to 3.8 V with 73.7 kΩ on BSI and 47 kΩ on BTEMP boots a 3310 without any battery [H, verified here against a real unit, see the [revival guide](../../hardware-bringup.md)].

What the ADC reads in a phone at rest:

| Phone | Battery | Voltage ADC | Type ADC | Temperature ADC |
|---|---|---|---|---|
| 3310 | BLC-2, lithium ion | 602 | 636 | 327 |
| 3410 | BMC-3, nickel metal hydride | 580 | 68 | 512 |

The 3310's row is [M, MADos], the 3410's is [M, djr]. The firmware converts the voltage as `(value + 22) * 6.25 mV` [M, MADos].

## The service pads

Under the battery the 3310 has four service pads, X201 [H, the schematic, also drawn at [nokia-tuning.net](https://nokia-tuning.net/index.php?s=pinout_3310)]:

| Pad | Name | Direction |
|---|---|---|
| 1 | FBUS_TX | **from** the phone to the computer |
| 2 | FBUS_RX | from the computer **to** the phone |
| 3 | GND | ground |
| 4 | MBUS | both, one at a time. While the flash is written, it is the clock from the computer |

The names are seen from the phone: TX is what the phone sends. So pad 1 goes to the RX of a serial adapter, and pad 2 to its TX [H: Nokia's service manual of the NHM-5NX, System Module, issue 1, 09/00, page 9, table 2, and [djr's ESP32 tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool), which wires them like that].

**A high level on these pads is at most 2.85 V** [H: the same table]. An adapter for 3.3 V or 5 V needs a level shifter. The [revival guide](../../hardware-bringup.md#service-cable--dumping-3310) has the whole cable. Chapter 9 explains the protocols. A plain USB serial adapter can talk FBUS, but dumping the flash needs a clocked synchronous protocol, which is what the old flashing boxes and [djr's ESP32 service tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool) speak.

## What the phones say about themselves

The flash chips answer to Intel's NOR command set. Reading the manufacturer and device ID lets the firmware tell which part it runs on [H: read in 5.79, and runs]. A wrong flash ID is one classic cause of a firmware that starts and then reports a fault, because the erase code picks a table row that does not exist [I: from the table]. Chapter 10 covers that trap.

## Sources and thanks

- **wumpus**, author unknown, *Project Blacksphere* pages, especially [ccont](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_peripherals/sub_ccont.htm), [the ADC map](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_peripherals/sub_ccont/sub_admap.htm), [the I/O map](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x/sub_iomap/sub_00.htm) and [the memory map](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x/sub_memrange.htm) (no licence stated, archived, visited 2026-12): the register maps, the ADC channels, the battery pins.
- **Sandro Ronco / MAME team**, [nokia_3310.cpp](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) (BSD-3-Clause, visited 2027-01-01): the register behaviour of MAD2 and CCONT, the keypad matrix, the flash geometry.
- **g3gg0, krisha and contributors**, [MADos](https://github.com/g3gg0/mados) (LGPL-2.1, visited 2026-12): the watchdog time, the ADC conversion formula and battery values, the keypad variants.
- **bitplane (Gareth Davidson)**, [nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) (licence "Other", documents read only, visited 2026-12): CCONT register meanings, the disputed ADC channels, the DSP loader.
- **djr-747**, [nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) and [the ESP32 service tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool) (both GPL-2.0, only the documentation read, visited 2026-12): 3410 RAM, the flash reorder seen by a programmer, service pads.
- **Nokia**, the [NHM-5NX schematic](https://manualmachine.com/nokia/3310nhm5nx/3834601-schematic/) and the [NPB-1 System Module manual](https://manualmachine.com/nokia/3390/200544-service-manual-sysmod/) (Nokia copyright, visited 2026-12): part names, backlight wiring, service pads.
- **Nokia**, *service manual of the NHM-5NX*, chapter System Module, issue 1, 09/00, in the [Internet Archive's collection of Nokia service documents](https://archive.org/download/Nokia_Service_Documents/), folder `3310 3330 3340 3410` (copyright Nokia, visited 2027-01-01): the direction and the levels of the service pads, the battery's resistors, the watchdog.
- **Philips**, [PCD8544 data sheet](https://cdn-shop.adafruit.com/datasheets/pcd8544.pdf) (via Adafruit, visited 2026-12): the display controller.
- Author unknown, the [nokia-tuning.net pinout page](https://nokia-tuning.net/index.php?s=pinout_3310) (visited 2026-12): the service pads in community drawings.
- The facts about running a 3310 without a battery were measured in this project on a real phone. The full procedure is the [revival guide](../../hardware-bringup.md).
