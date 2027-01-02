# Display and keys

After this chapter you know how the firmware draws on the screen, how it reads the keypad matrix, and how the one key that is not in the matrix, the power key, is wired and used.

## The display

### Controller and panel

The display is a 240 by 320 pixel TFT panel on a MIPI-DCS-style command interface, driven by a controller inside the RAP chip at physical address 0x20022200 [M: `crates/nemu-family-rap/src/lcd.rs`; panel part from the RM-561 service manual, link checked 2027-01-01]. The CPU writes one pixel at a time or a run at a time:

| Offset | Register | Meaning |
|---|---|---|
| +0x04 | command | bit 18 set = the value is pixel data |
| +0x08 | status | bit 3 = ready for the next command |

[M: `crates/nemu-family-rap/src/lcd.rs`.] Pixels are 3 bytes, red first, in the panel's natural order. The driver sends DCS command 0x2A (column address), 0x2B (page address), then 0x2C (memory write) [M: `crates/nemu-family-rap/src/lcd.rs`].

For big transfers the firmware uses a DMA channel: the frame, 57600 words, goes from a buffer to the controller, started at PA 0x20040C08 with request 0x12 [M: `crates/nemu-family-rap/src/lcd.rs`]. The transfer has an 80 ms timeout [M: boot log, "QVGA LCD DMA TIMEOUT!!!", 0xF0222110].

### Panel identity

The firmware reads the panel's ID with DCS commands 0xDA to 0xDC and refuses to start the display if the answer is 0, 0xFF, or an echo of the command [M: `crates/nemu-family-rap/src/lcd.rs`]. An emulator must answer with a plausible ID: the real panel of the 2700 classic is not recorded, so Nemu uses one that passes the check [I: `crates/nemu-family-rap/src/lcd.rs`].

### Sleep and wake

The display is switched off with DCS command 0x28 (display off) followed by 0x10 (sleep in), about 20 s after the last key on the home screen [H: unmodified retail firmwares 09.97 and 09.98 observed doing this in `docs/research/2026-12-26-2700-classic.md` section 2.9]. Switching on reverses it: 0x11 (sleep out), 0x29 (display on) [M: `crates/nemu-family-rap/src/lcd.rs`]. The retail 09.98 has no separate screen-saver option: the linked research note records that its Settings menu has no Power saver, Sleep mode or Screen saver entry, and no partial-display widget is constructed on the idle path [H: `docs/research/2026-12-26-2700-classic.md` section 2.9].

### Tearing

The panel raises a "tearing" signal on GPIO bank 0, pin 0x19, interrupt line 212 [M: `docs/research/2026-12-27-rm561-camera.md`]. The camera's live viewfinder waits for it: without it, the picture on the display stands still [H: `docs/research/2026-12-27-rm561-camera.md`]. The tearing pin pulses once per scan of the panel [I].

## The keypad

### The matrix

The keys are read as a matrix of rows and columns on GPIO bank 1 [M: `crates/nemu-family-rap/src/keypad.rs`]:

* **RM-561:** five rows on pins 0x20 to 0x24, four columns on pins 0x27 to 0x2A. The scan, at 0xF017749E, pulls one row low at a time and reads the four columns. Between scans all rows are low, so a pressed key raises the bank's interrupt line. A key is "down" when its column reads low during its row's turn [M: `crates/nemu-family-rap/src/keypad.rs`, 0xF0E17F20].
* **RM-146:** the matrix is bigger, and the driver works the other way round: it pulls pins 0x27 to 0x2A low, one at a time, and reads the seven pins 0x20 to 0x26 [H: RM-146 bring-up notes, "Keys, slider and pins"]. Nokia's drawing calls the seven ROW0 to ROW6 and the four COL0 to COL3.

The keys of the RM-146 [M: service schematics RM-146, version 1.0, 2006-08-14, pages 7 and 9. H for 1, 2, 3, 4, the centre key and both soft keys: pressed in Nemu with the firmware 07.20, they do what the drawing says]:

| Pin | 0x27, COL0 | 0x28, COL1 | 0x29, COL2 | 0x2A, COL3 |
|---|---|---|---|---|
| 0x20, ROW0 | left soft key | right soft key | left | right |
| 0x21, ROW1 | centre | call | up | down |
| 0x22, ROW2 | 7 | 2 | 3 | 8 |
| 0x23, ROW3 | 5 | camera | 1 | 6 |
| 0x24, ROW4 | 9 | * | volume up | # |
| 0x25, ROW5 | none | 0 | volume down | 4 |
| 0x26, ROW6 | forward | play | rewind | End |

Its power key is a key of its own beside the matrix, on the power chip [M: the same schematics, page 3].

A key's index is column * rows + row, and a table of 20 entries on the RM-561, at 0xF0E17F96, turns the index into a key code [M: `crates/nemu-family-rap/src/keypad.rs`, lookup at 0xF0177C40]. The same table holds the repeat rates: first repeat after 800 ms, then every 500 ms [M: `docs/research/2026-12-27-rm561-endkey.md`].

Two pins of the same bank are not keys: pin 0x2E reads high while a memory card is inserted [M: `crates/nemu-family-rap/src/keypad.rs`, 0xF0185B7C], and pin 0x3D reads low while the FM radio wants attention [M: `crates/nemu-family-rap/src/keypad.rs`, 0xF013E8C2].

The firmware also has a "keyboard stuck" test that runs at start: it fails hard if all 20 keys read down at once, and in fact overruns its stack in that case [M: `docs/research/2026-12-26-c3emu-core-porting-inventory.md`, found by lori47]. An emulator whose columns float low will meet that crash.

### The power key

The power key is not in the matrix. It goes to AVILMA, and works like the power key of the older Retu chips [H: Linux CBUS drivers, and `docs/research/2026-12-27-rm561-endkey.md`]:

| Where | Meaning |
|---|---|
| AVILMA register 1, bit 0 | interrupt: the key changed |
| AVILMA register 0x16, bit 5 | level, active low: 1 = key up |
| driver reports code 0xE001 | power key down |

[M: `crates/nemu-family-rap/src/cbus.rs` and `docs/research/2026-12-27-rm561-endkey.md`.] The UI turns 0xE001 into 0xE006, "end", for the short press, and sends 0xE001 for real only after the key has been held about 2.8 s (800 ms first repeat plus four 500 ms repeats) [M: `docs/research/2026-12-27-rm561-endkey.md`, UI at 0xF066ADAA]. So: a short press of the power key ends a call or an application, a long hold offers to switch the phone off [H: the 2700 classic user guide, and `docs/research/2026-12-27-rm561-endkey.md` section 7].

Connected to this, the start-up check of chapter 03: the firmware looks at the power key once, 0.7 s after reset, and switches off if it is up [M: `crates/nemu-family-rap/src/cbus.rs`, 0xF0177788].

### The outside world's view: AT+CKPD

The AT command set has one command for keys, AT+CKPD, whose names come from the same code table: a table at 0xF0EE0562 maps names like P, E and C to 0xE001 and 0xE006 [M: `docs/research/2026-12-27-rm561-endkey.md`]. The command follows the 3GPP TS 27.007 standard [H: 3GPP TS 27.007, "AT command set for User Equipment", the public standard, visited 2027-01-01, link alive, command confirmed in the current archive copy]. This is the hook a host application uses to press keys in the guest phone: Nemu's host interface presses GPIO directly, but any AT-speaking tool reaches the same table [H: tried on a real 2700c, see [Controlling a phone over USB](09-connections.md#controlling-a-phone-over-usb)].

## Sources and thanks

- Nemu's own bring-up records: [crates/nemu-family-rap/src/lcd.rs](../../../crates/nemu-family-rap/src/lcd.rs) and `keypad.rs`, [docs/bringup/rm561-boot-log.md](../../../docs/bringup/rm561-boot-log.md), and the research notes [docs/research/2026-12-26-2700-classic.md](../../../docs/research/2026-12-26-2700-classic.md) (display sleep), `2026-12-27-rm561-endkey.md` (power key, key codes, AT+CKPD), `2026-12-27-rm561-camera.md` (tearing), `2026-12-26-c3emu-core-porting-inventory.md` (the stuck-key test).
- The Linux Retu and Tahvo drivers, original code by Juha Yrjölä, David Weinehall, Mikko Ylinen and others, copyright Nokia Corporation, rewritten by Aaro Koskinen, now at https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/mfd/retu-mfd.c and .../drivers/input/misc/retu-pwrbutton.c, GPL-2.0, visited 2027-01-01: the Retu-style key conventions as a cross-check. Facts only, no code or text.
- 3GPP TS 27.007, "AT command set for User Equipment", public standard, visited 2027-01-01 at https://www.3gpp.org/ftp/Specs/archive/27_series/27.007: the AT+CKPD grammar, confirmed in the archive copy 27007-k10.zip (Release 11).
- The RM-561 service manual L1L2, scan hosted by mobilgyujtemeny.hu at https://www.mobilgyujtemeny.hu/letolt/Service%20manual/Nokia/nokia_2700_classic_servicemanaual_en.pdf, link checked 2027-01-01, underlying document copyright Nokia: display and keypad part numbers. Facts only.
- The porting inventory note records that the stuck-key crash was found by **lori47** (c3emu, GPL-3.0). The rest of the keypad analysis is Nemu's own.
