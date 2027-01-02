# Storage

After this chapter you know how the flash chip is laid out, what the settings area holds, which file formats carry firmware, and which checksums a modified image must satisfy.

## The flash layout

The flash holds the program, the language pack and the settings in one flat space. For the 3310, with flash offsets (add 0x200000 for the CPU address) [H: runs of 5.13 to 6.39 and the community's table at [nokia-tuning.net](https://www.nokia-tuning.net/index.php?s=flashadress)]:

![The flash chips of the 3310 and the 3410 to the same scale. 3310, 2 MB, firmware 5.47 and later: the program from 0x000000, the language pack from 0x140000, the settings from 0x1D0000. 3410, 4 MB: program and language pack from 0x000000, settings from 0x370000, the journal from 0x3FC000.](img/flash.svg)

| Version | Program (MCU) | Language pack (PPM) | Settings area |
|---|---|---|---|
| below 3.24 | 0x000000 to 0x11FFFF | from 0x120000 | 0x1D0000 to the end |
| 4.06 and later | to 0x12FFFF | from 0x130000 | same |
| 5.47 and later | to 0x13FFFF | from 0x140000 | same |

The last block pair, from 0x1D0000, is what older phones keep in a chip of its own, the EEPROM. That is why many tools and texts call this area "EEPROM" [H: Nokia's service manual of the NHM-5NX, System Module, and nokia-tuning.net]. A plain image file stops at 0x1D0000: update packages never contain the settings area [H: the files of the archive, listed in the [note on formats](../../research/2026-12-26-firmware-formats.md)].

The 3410 has the same shape, but the chip is 4 MB: the settings area starts at flash offset 0x370000, and the journal sits at 0x3FC000 [H: run of 5.06c].

## The version block

The program starts with a small pointer chain that says what it is: the word at offset 0x3C leads to a second word, which leads to a 32-byte text record with the version, the date and the product type [H: read in 5.13, 5.79, 6.07 and 6.39, and described in [djr's board-profiles.md](https://github.com/djr-747/nokia-dct3-emulator/blob/main/docs/board-profiles.md)]. In 5.79 the record sits at 0x2001FC. The language pack carries a similar record after its `PPM` header [H, read in images of 5.13, 5.79, 6.07 and 6.39, format per [nokiaport.de](https://nokiaport.de/RE/?p=ppm)]. In those four it names the same version as the program. In an image put together from two releases it can differ [I: nothing in the format prevents it].

## The settings area

The area is a small filing system of its own [H: bitplane's analysis, and runs of 5.79]:

- A header, then one record with the whole contents, then later changes. This is a journal: a power cut mid-write costs one change, not the area.
A **journal** is a list to which one only adds: the newest entry for a place is the valid one.

### How the journal is built

The header is 32 bytes and starts `F0 F0 FF F8` — with `EEPROM` as its name — and a journal is looked for every 0x100 bytes of the area [M: bitplane's analysis of v3 journals, checked in the dumps of 5.79]. The fourth byte tells the generations apart: `F8` is the one in use, and a journal that starts `D0` has been replaced by a newer one — for instance when a journal runs full, the phone begins another elsewhere [M]. A version below, such as `F7`, loses in the same way [M].

The first record after the header holds the whole contents at once: a 6-byte head of its own, then the full image of the EEPROM as it left the factory [M]. The head is a zero byte, then an 8-bit sum of the whole image, then its length as two bytes, then two more zeros. The image is as large as the phone's contents: 0x4800 bytes for the 3310, 0x1390 for the 3410's NHM-2, 0x3800 for the 3330's NHM-6 and 0x8000 for the 8210 [H: read in the dumps of each version].

Every later change is appended after that record. A change begins with a kind byte: four times the length of the change, or a zero followed by the length as two bytes when it does not fit in one byte. Then comes an 8-bit sum of the place and the bytes, the place as two bytes, and the bytes themselves [M]. A single `FF` byte ends the journal, and a change whose sum does not hold is left uncommitted: the phone ignores it and everything after it, and the previous state stands [M].

```mermaid
flowchart LR
  H["header, 32 bytes\nF0 F0 FF F8"] --- R["first record\nsum, length,\nthe whole EEPROM"] --- C1["change\nkind, sum, place, bytes"] --- C2["later change"] --- E["FF\nend"]
```

To read one byte, the phone walks the journal: the value in the first record, replaced by any later change that covers its place. The newest change that covers it wins [M].

A tool can also change a byte of a phone that is off without adding anything: it writes the byte where the newest value stands, in the first record or in the last change that covers the place, and corrects the sum there. Nemu does so, and the firmware takes it [H: runs with a changed byte]. In real flash this needs the block erased and written again, as bits only go from 1 to 0.

Whoever reads the contents uses addresses in them, counted from the start of the EEPROM's image, whether the value comes from the record or from a change [M]. These matter to modders and testers, in 5.79 [H: runs with changed values, in the [implementation note](../../research/2026-12-27-3310-implementation-research.md)]:

| Address | What |
|---|---|
| 0x264, 0x266, 0x268 | settings of the charger: 634, 649 and 30 in a working phone. If one of the first two is 0 or erased, the phone says "not charging" |
| 0x354 to 0x3A6 | the table of what current each activity takes, from which the phone reckons its battery every 31 s |
| 0x498 | the date, in seconds before 2050 |
| 0x49C to 0x4A1 | a copy of some registers of CCONT. At the start the phone compares them, and if one differs, the clock must be set again |
| 0x67C, 0x68E | the language |
| 0x682 | the profile in use |
| 0x159A | the level of Snake |
| 0x1660 to 0x1662 | the switches of the games: lights, sounds, shakes |
| 0x3B4C | the profiles, 12 bytes each: volume, alert, tune, key tones, vibration |

The places of the security code and of the phone's identity are not described here.

Some of these places move from version to version. So the firmware has a small directory of 18 parts, in 5.79 at 0x323852: a number, a place and a size for each. Number 0x74E are the profiles at 0x3B4C, and 0x751 the games at 0x1660. In 6.39 everything from 0x2EF0 on is 0x4C0 bytes further on, and 5.13 has no such directory [H: read in the three versions].

A phone with the area fully erased formats it, fills it with defaults, and then reports "contact service", because the factory's own part is missing [H: run of 5.79]. So do not erase this area to "clean" a phone: it will not work again until a copy of the settings is written back. Make that copy first.

## Update packages and .fls files

Three containers carry DCT3 firmware [H: the files of the archive, read with ngfxe's program, see below]:

1. **Windows self-extracting installers** (`.exe`). Inside, after the installer wrapper, the files travel as a "FIASCO" block stream: each block has tag 0x0B, a 24-bit big-endian CPU address, two one-byte checksums, a 24-bit length, then the data, which lands at address minus 0x200000 [H: ngfxe and the [note on formats](../../research/2026-12-26-firmware-formats.md)].
2. **`.fls` files**: flat flash bytes with no header. File offset equals CPU address minus 0x200000 [H: runs, and MAME]. The same extension is used for DCT4 for a different format, so the extension alone says nothing [H: ngfxe].
3. **Full 2 MB or 4 MB dumps**, the whole chip including the settings area.

The [archive.org Nokia_DCT3_firmwares collection](https://archive.org/download/Nokia_DCT3_firmwares) holds many retail images [H, listing]. The best public reference for every one of these formats is the **ngfxe** project ([github.com/defteame/ngfxe](https://github.com/defteame/ngfxe), MPL-2.0), which states its rules against whole corpora: 1,590 FIASCO files and 142,117 blocks checked [H, its corpus tables].

## The PPM language pack

The language pack is a chain of chunks, each with a 32-bit sum, a length, a four-letter tag and sub-entries [M, per NokiaPort's account, confirmed by runs of 5.79 with a changed text]. The tags [M: NokiaPort]:

| Tag | What |
|---|---|
| LPCS | not known for sure, perhaps the list of the languages |
| GSMC | GSM codes |
| FONT | fonts |
| TEXT | the strings, one section per language |
| AORD | menu order |
| TONE | the ringing tones |
| PLMN | network names, as the test network 244 07 "NOKIA" shows |
| LDB | not known |

A language section begins with an encoding word, then a table of one-byte string lengths ended by FF, then the strings [M: NokiaPort, and read in 5.79].

Each retail release holds one program and many packs, one per letter. The 22 packs of 6.39 offer four languages each, listed in the [implementation note](../../research/2026-12-27-3310-implementation-research.md). Flashing a different pack letter is the classic way to change the phone's languages [M: the modding community's practice].

## Checksums

Four checks guard the image [M: the archived forum threads of 2002 and 2003. The first two also by runs of 5.79, see [chapter 12](12-first-change.md#the-sums-and-what-checks-them)]:

| Check | Method | Where |
|---|---|---|
| MCU sum, for the program | 16-bit sum of big-endian halfwords from 0x24 to the start of the language pack | offset 0x22, and again 6 bytes before the end of the pack, 0x1CFFFA in 5.79 |
| PPM chunk sums | 32-bit word sum of each chunk, excluding the sum word | first word of each chunk |
| Flash check, "fchk" | see below | the last 4 bytes of the pack, 0x1CFFFC in 5.79 |
| FAID | see below | in the settings area of each phone, in no file |

An untouched image needs no repair. It is needed after a change, or if a program and a pack are from different versions [I: from the table].

### The flash check and the FAID

These two decide whether a **real phone** accepts a changed image, and the other chapters link here.

**What the flash check is.** A number of 4 bytes, made from 2 of every 32 bytes of the image, from 0x40 to the end of the pack. They are mixed with XOR, and at the end a constant is added the same way. The result stands in the last 4 bytes of the pack [M: the [thread of 2003](https://web.archive.org/web/20041130140326/http://nokiafree.org/forums/archive/index.php/t-36406-howto_calc_3310_ppm_checksum.html)]. Some versions, such as 5.03 and 5.13, do it in another way, called "double" [M: the same thread].

**Who computes it.** In a real phone the DSP, at the start. The main program hands it the bytes through the shared memory and compares the result [M: wumpus in the same thread].

**What the FAID is.** 12 bytes made from the flash check and the identity of the one phone. They stand in its settings. So if the image changes, the flash check changes, and the FAID in the phone no longer fits. Then the phone says "Contact service" [M: the [thread of 2002](https://web.archive.org/web/20040904203650/http://nokiafree.org/forums/archive/index.php/t-4791.html)].

**What one does about it.** A service tool computes the flash check for the changed image, and after writing it gives the phone a new FAID over the cable. [djr's ESP32 tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool) does both, and its source is open (GPL-2.0) [M: its documentation]. We have not tried it with a changed image.

**In Nemu nobody checks it.** The DSP's program does not run there. An image of 5.79 whose flash check was overwritten with zeros started as usual and reached its standby screen [H: run of 5.79, 2027-01-01]. So a changed image that works in Nemu can still be refused by a real phone.

**What is not known.** The exact method. The program that the threads mention, `fchk.c` by "Mr. Tek", was not found, and the threads do not agree on which parts of the identity go into the FAID. See [chapter 11](11-open-questions.md).

## The 3410's catalogue

On the 3410 the same settings area holds a file catalogue, PMMCAT, that serves the browser settings and Java (chapter 8): a 32-byte header, then 12-byte records: live flag, kind, instance and more [H: read in 5.06c, and runs with added files]. Kinds include 0x91, a name, and 0x90, a file's bytes [H: the [Java note](../../research/2026-12-31-3410-java.md)].

## Sources and thanks

- **wumpus and the archived nokiafree community**, *FAID and checksum threads* ([2002 thread](https://web.archive.org/web/20040904203650/http://nokiafree.org/forums/archive/index.php/t-4791.html) and [2003 PPM thread](https://web.archive.org/web/20041130140326/http://nokiafree.org/forums/archive/index.php/t-36406-howto_calc_3310_ppm_checksum.html), no licence stated, visited 2026-12): the checksum methods and the FAID story. Contemporaneous scene knowledge, checked again where we could.
- **defteame**, [ngfxe](https://github.com/defteame/ngfxe) (MPL-2.0, visited 2026-12): the FIASCO grammar, installer families, corpus checks, the per-version layout.
- **djr-747**, [nokia-dct3-emulator, board-profiles.md](https://github.com/djr-747/nokia-dct3-emulator/blob/main/docs/board-profiles.md) (GPL-2.0, read only, visited 2026-12): the version block, and the ESP32 service tool's checksum repair.
- **bitplane (Gareth Davidson)**, *nokia-dct3-re* (licence "Other", documents read only, visited 2026-12): the journal structure of the settings area.
- Author unknown, [the PPM format page at nokiaport.de](https://nokiaport.de/RE/?p=ppm) (visited 2026-12): the PPM header and chunk grammar.
- **nokia-tuning.net**, [the flash layout table](https://www.nokia-tuning.net/index.php?s=flashadress) (visited 2026-12): the per-version MCU and PPM boundaries.
- **Mr. Tek**, *fchk.c* (not located, named in the threads above): the original flash-check implementation.
- **archive.org**, [Nokia_DCT3_firmwares](https://archive.org/download/Nokia_DCT3_firmwares) (visited 2026-12): the retail images checked here.
- The directory at 0x323852, the settings offsets, the erased-area behaviour, the PMMCAT record format and the journal's shape — its header, its generations, its changes and the end byte — were measured in this project by reading firmware 5.79, 5.31 and 5.06c, their dumps and Nemu's own walks of the area. See the [implementation note](../../research/2026-12-27-3310-implementation-research.md) and the [Java note](../../research/2026-12-31-3410-java.md).
