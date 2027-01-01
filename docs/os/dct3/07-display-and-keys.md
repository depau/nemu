# Display and keys

After this chapter you know how the display controller is driven, how the keypad matrix is read, and how the lights and the power key behave. Emulator authors find here what to model, modders find where the picture comes from.

## The display controller

Both phones use a controller of the PCD8544 family [H, the [Philips data sheet](https://cdn-shop.adafruit.com/datasheets/pcd8544.pdf)]. The 3410's OM6206 answers to the same commands and keeps a bigger memory [M, MAME]. The 3310's controller drives 84 by 48 pixels of one bit each [H: the data sheet and the user guide].

The picture is a memory of columns: each column holds 6 bytes, one per bank of 8 rows. The lowest bit of a byte is the top pixel of its bank [H, the data sheet]. The MAD2 writes the controller over a three-wire serial interface: one byte commands, then data bytes. The commands [H, the data sheet]:

| Command byte | What |
|---|---|
| 0x20 or 0x21 | function set. With 0x21, bit H is on, and the commands marked "extended" are valid |
| 0x40 to 0x45 | the bank, 0 to 5, where the next byte goes |
| 0x80 to 0xD3 | the column, 0 to 83, where the next byte goes |
| 0x0C to 0x0F | display control: blank, normal, all pixels on, inverted |
| extended: 0x04 to 0x7C | temperature control and bias |
| extended: 0x80 to 0xFF | the contrast, called the operating voltage |

The firmware sets a column address and a bank address, then sends the bytes. After each one the controller goes one column to the right by itself [H: the data sheet, and runs of 5.79]. A full frame of the 3310 is 84 times 6, that is 504 bytes [I, arithmetic].

The 3410 uses 96 of the 102 columns its controller keeps. It does write the ninth bank: during the boot moment the emulation saw ink in the 65th row, which only that bank reaches, straight from 0.29 to 1.26 seconds after the switch on [M, a 16 s run of 5.06c with menu keys]. After the boot moment no tested screen has ever inked that row, so a frame is 96 times 8 bytes for everything that follows [M: the same run].

The contrast: the menu lets the user set it, and the number goes straight into the extended command. On a phone with erased settings the firmware makes its own default from erased memory [I: a run of 5.79 showed a fixed grey].

## The display in the model profiles

For rendering, the pixel shape and empty border of each panel are in the model profiles, measured in photographs [I: from the photographs]: the 3310's pixels are 4 to 5 wide to high with a 4 pixel border at the sides and 2 above and below, the colours of an empty and a dark pixel included. See [nhm5.kdl](../../../models/nhm5.kdl) and [nhm2.kdl](../../../models/nhm2.kdl) for the exact numbers.

## The keypad

The matrix has five rows and four columns. The MAD2 pulls one of the five row lines low, bits 0 to 4 of register 0x28, and reads four column lines, bits 1 to 4 of register 0x2A [H, Blacksphere, MAME agrees]. A pressed key reads its column low.

The keys of the 3310 [H: [nhm5.kdl](../../../models/nhm5.kdl), after MAME and Nokia's schematic, and runs]:

| Row: bit of 0x28 | Bit 1 of 0x2A | Bit 2 | Bit 3 | Bit 4 |
|---|---|---|---|---|
| 0 | up | 0 | - | clear |
| 1 | down | - | 2 | 1 |
| 2 | - | 6 | 5 | 4 |
| 3 | - | 9 | 8 | 7 |
| 4 | 3 | # | menu | * |
| any row | power | | | |

The power key pulls the line of bit 1 through a diode, whatever row is driven [M: MADos, and Nokia's schematic]. MADos knows a second wiring, the "new" 3310 with the keys placed as in the 8210. There the power key is on bit 4. Which production phones have it is unknown [M: MADos]. The 3410's own table, with its two soft keys, send and end, is in [nhm2.kdl](../../../models/nhm2.kdl) [H, confirmed in the firmware's key table at 0x4C440C].

A key that arrives in the exact moment the firmware switches interrupts on can be lost [M, MADos's account of its own 3310].

**The power key.** It has two ways at once. It goes to CCONT, the power chip, which switches the phone on. And through a diode it pulls one line of the keypad, so the running firmware sees it as a key and can switch the phone off [H: Nokia's schematic and service manual of the NHM-5NX, System Module, page 30]. Chapter 3 tells what happens at the start. On the 3410 the power key is a key of its own on top of the phone, and send and end are two normal keys in the matrix [H: runs of 5.06c, and its key table at 0x4C440C].

## Lights

| Light | How |
|---|---|
| Display | 4 LEDs, driven by one KBLIGHTS signal |
| Keypad | 5 LEDs, same signal |

Both lights are yellow-green, around 570 nm, and all LEDs share one control signal [H, the NPB-1 System Module manual p33]. The firmware turns them off after a time without a key press [H: runs of 5.79, 30 s after the last key].

## Sound as part of the panel

The buzzer is not on the display, but its drive lives beside the keypad registers on the MAD2, and its behaviour fills out the "front panel" picture: register 0x1E sets the width of the buzzer's pulse in 256ths of a period [M, MADos]. Chapter 8 covers the tone tables.

## What a modder takes from this

- The picture is one byte per 8 pixels, written column by column. Patching the firmware's own drawing code means finding its column stream, not a frame buffer: there is none.
- The contrast is the extended command, so a patch that wants a "brighter screen" changes one byte in the display setup, not a voltage somewhere else.
- Adding a key means adding it to the matrix scan, which is the firmware's own code over registers 0x28 and 0x2A.

## What an emulator takes from this

- Model the controller, not the panel: the controller's command state machine decides what bytes mean what. The panel shape is the model profile's business.
- The 0x21 function set bit H is the classic bug: bytes after 0x21 are extended commands, and treating them as normal commands makes a garbage contrast setting.
- Keypad input is a matrix, so two keys pressed together can bridge columns and emulate a third key [I, from the matrix shape]. Test with the real key list, not with numbers.

## Sources and thanks

- **Philips**, [PCD8544 data sheet](https://cdn-shop.adafruit.com/datasheets/pcd8544.pdf) (hosted by Adafruit, visited 2026-12): the command set and column memory. Nearly everything in the first section.
- **wumpus**, author unknown, *Project Blacksphere* [LCD page](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_peripherals/sub_lcd.htm) and I/O map (no licence stated, archived, visited 2026-12): the keypad registers.
- **Sandro Ronco / MAME team**, [nokia_3310.cpp](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) (BSD-3-Clause, visited 2026-12): the key matrix and the OM6206.
- **g3gg0 and contributors**, [MADos](https://github.com/g3gg0/mados) (LGPL-2.1, visited 2026-12): the buzzer register, the lost-key-at-interrupt note.
- **djr-747**, *nokia-dct3-emulator* profile of the 3410 (GPL-2.0, read only, visited 2026-12): 102 columns, 9 banks.
- **Nokia**, the [NHM-5NX schematic](https://manualmachine.com/nokia/3310nhm5nx/3834601-schematic/) (visited 2026-12): where the keys and the lights are wired, the power key's diode.
- The 3410's key table address and the light timeout behaviour were measured in this project by running firmware 5.06c and 5.79.
