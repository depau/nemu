# Storage

This chapter explains where the Nokia 2700 classic (RM-561) keeps everything: the three firmware files it runs from, the settings that survive a restart, and the folders the phone shows and hides. After reading it you know how the 64 MB flash chip is laid out, what is inside `.mcusw`, `.ppm` and `.image` files, and how to reach the phone's folders as files.

## Evidence in this chapter

Every fact carries a mark: [H] for what was seen on a phone or in two independent sources, [M] for what was read from the firmware of one version, [I] for inference. Firmware means RM-561 version 09.98 unless the text says otherwise. Addresses are in the flash and count from zero unless they start with `0xF`, which marks a virtual address of the program.

## The chip

The phone has one 64 MB NOR flash chip [H]. It is an Intel command-set chip: the driver in the firmware uses the read, status, lock, erase and program-word and buffer commands with the codes of the Intel 0x8982 device family [M]. NOR flash can be erased and written in blocks only, so the firmware appends new versions of a setting and marks the old ones, rather than writing over them (see "The settings area" below). What was erased reads as `FF` bytes.

## The map of the chip

![The 64 MB flash of the 2700c to scale: the start area, the program MCUSW from 0x0140000, the DSP's program DSP0 from 0x1380000, the texts PPM from 0x1520000, the settings from 0x1DC0000, the folders and files of the content from 0x2160000, which fill almost half of the chip, and a second small settings area from 0x3FC0000.](img/flash.svg)

![The first 1.25 MB of the flash to scale: the boot marker at 0x0000400, this phone's certificates at 0x0020000, the table of contents at 0x0040000, the boot loaders NOLO at 0x00402C0, UPDAPP at 0x0060000, SUSD at 0x00BF000, and the start of MCUSW at 0x0140000.](img/flash-start.svg)

| Place | What is there | Which firmware file |
|---|---|---|
| 0x0000400 | a boot marker of 0xA0 bytes, in the form of a small table of contents, with the entries "RAP3" and "TOC" | |
| 0x0020000, 0x0025000, 0x002A000, 0x0030000 | NPC, HWC, R&D and CCC, the certificates of the one phone, written in the factory | none |
| 0x0040000 | the table of contents | mcusw |
| 0x00402C0 | NOLO, the boot loaders | mcusw |
| 0x0060000 | UPDAPP | mcusw |
| 0x00BF000 | SUSD | none |
| 0x0140000 | MCUSW, the program | mcusw |
| 0x1380000 | DSP0, the DSP's program | mcusw |
| 0x1520000 | PPM, the texts | ppm |
| 0x1DC0000 | the settings area | none, the phone writes it |
| 0x2160000 | content, the user files | image |
| 0x3FC0000 | the second settings area | none |

[H for the offsets: the package's table of contents and the erase log of a flashing tool agree. The flashing log was posted, author unknown, at [electronicstrick.blogspot.com](https://electronicstrick.blogspot.com/2015/08/nokia-2700-rm-561-flashing-with-atf.html), seen 2027-01-01. The 09.97 layout analysis is by Aleph Yod, [rm561-analysis.md](https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/docs/reports/rm561-analysis.md), GPL-3.0, seen 2027-01-01]

The details, and how the DCT3 phones differ, are in our note on [firmware formats](../../research/2026-12-26-firmware-formats.md).

The table of contents at `0x40000` holds 32-byte entries [M: read from the firmware file itself]. Each names a region and says where it is, relative to the table, and how large. The first entry names `SWBL`, the last one `PPM` [M]. The entries read from this firmware's file, in order: `SWBL`, `NOLO`, `KEYS`, `PRIMAPP`, `PASUBTOC`, `PAPUBKEYS`, `UPDAPP`, `SUSD`, `NPC`, `HWC`, `R&D`, `CCC`, `DSP0`, `MCUSW`, `NOR_DATA_CF`, `PPM` [M]. The program itself has its own `MCUSW` entry: offset `0x100000` from the table, so flash `0x140000`, with the entry point at its offset `0x148` [M]. The phone's own start reads the entry point but not the PPM's place: that is a constant in the program [M]. The TOC location differs on other phones, for example the X3-00 has it at `0xA0000` ([Taurus, by Thorsten Duval](https://raw.githubusercontent.com/thorstenduval/Taurus/main/docs/firmware.md), GPL-3.0, seen 2027-01-01) [H].

Two things never change in normal use: nothing below `0x1DC0000` is written, and the phone writes the areas above it [H]. Flashing a new firmware erases its own ranges, never `0x20000` to `0x3FFFF`, where the one phone's certificates live [H].

## The three firmware files

An update package holds three files for the flash, each a container of type `0xB2` [H]. The format descriptions come from the ngfxe project ([header.rs](https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/header.rs), MPL-2.0, seen 2027-01-01).

| File | End name | Goes to | What it holds |
|---|---|---|---|
| `rm561__09.98.mcusw` | `mcusw` | `0x40000`, `0x140000`, `0x1380000` | loaders and program |
| `rm561__09.98.ppm_mh` | `ppm` | `0x1520000` | texts of one language pack |
| `rm561__09.98.image_mh_blac` | `image` | `0x2160000` | the phone's ready-made folders and files |

| Container part | Meaning |
|---|---|
| Header | type byte `B2`, a length, tokens with an id, a length and data |
| Tokens | platform string `BB5`, flash algorithm, erase areas, build time |
| Records | the flash data, with the address, a length and checksums |
| Partition header | for a certified area: magic `0x809795A3`, a time, a SHA-1 hash over the area, and the name, for example `CMCU` |

[H: verified files of the public repack on [archive.org](https://archive.org/download/n_2700-rm-561-9.98.zip/), author of the repack unknown, seen 2027-01-01, and the ngfxe catalogue, MPL-2.0, seen 2027-01-01]

The records of a file are not encrypted [H]. The checksum of a record's data is the exclusive-or of its big-endian 16-bit words [H]. The SHA-1 hash in a partition header covers the named range as it is. From the middle of 2009 the first hash byte's highest bit is stored inverted, and tools must account for that [H].

One partition can appear several times at the same address: in the 09.97 files each large image appears three times, and the first two copies hold only a stub of 1 KB [M]. A reader that takes the first match gets the stub and not the data [M].

Beside the three, a package holds a `.vpl` packing list with the product code and CRC-32 sums, and signature data for the package's own files [H]. In the 09.98 packages the `mcusw`, `ppm` and `image` files themselves are marked unsigned [H]. That is a note in the package for the service software. It does not say that the phone itself checks nothing: see [what a real phone accepts](12-first-change.md#what-a-real-phone-accepts). What certificate checks a flashing tool performs on the per-phone areas is not known.

## The settings area

Settings, the call log and the phone's saved state live at `0x1DC0000` to `0x215FFFF`, in erase blocks of 128 KiB each. There are 29 blocks. A second, smaller area sits at the top of the chip [H, M].

Each block starts with 12 bytes, `F0 F0 03 00 FF FF FF CC 00 00 00 00`, then records, one behind the other [M]:

| Offset | Size | Meaning |
|---|---|---|
| 0 | 2 | state: `0x30FF` valid, `0x30CC` replaced |
| 2 | 2 | group |
| 4 | 2 | record number in the group |
| 6 | 2 | `FFFF` |
| 8 | 4 | length of the data |
| 12 | 4 | length with this header |
| 16 | | the data, padded to an even length |

A fresh phone fills this area with 480 valid records at its first start [M]. To change a record the firmware appends the new version and marks the old state word, so no record is written over [M]. When a block is full it continues in the next one [H]. The date and time live in group 8 [M].

## The user folders

At `0x2160000` the ready-made folders and files of the image file begin. They are not a plain disk. The area is a **sector store**, blocks of 128 KiB, each with 252 slots of 520 bytes [M]. Each slot holds a state word, `FFFF`, a 4-byte sector number, then 512 bytes of data [H]. The older note read the area as 64 KiB blocks of 126 slots, a measurement taken on a 3220 by the ngfxe project [M]. This phone's own boot measurement settled the question at 128 KiB blocks of 252 slots [M]. Slot states: `FFFF` free, `FFFC` being written, `FFF0` live, `FFC0` being replaced, `FF00` dead [M: measured by ngfxe on a 3220, a phone of the generation before, DCT4. In the 2700c's own image file we saw `FFF0` and `FFFF`, see [firmware formats](../../research/2026-12-26-firmware-formats.md)].

Behind the slot map the firmware runs a FAT volume, which gives the phone a filesystem view of its own files [M]. Any host-side tool that reads out built-in Java games from an image file needs the slot map, not a plain copy [H].

The phone's own folders, with their attributes, come from our walk of a real phone over the cable in Phonet mode [H]. Attributes: R means read-only, S system, H hidden. This is the view the phone itself gives: the maker's tools see only the Gallery part over OBEX, while the Phonet path reaches everything [H].

| Folder | Holds | Attr. |
|---|---|---|
| `predefgallery` | the Gallery: photos, tones, themes, videos, music, graphics | S |
| `predefjava` | Java: `predefgames` (Snake III, Rally 3D, Sudoku), `predefcollections` (Ovi entries) | RHS |
| `predefmessages` | messages | RS |
| `predefbookmarks` | bookmarks of the browser | RHS |
| `predefmenuapps` | start entries for some Nokia programs (visual radio, email, SMS) | RHS |
| `predefomadm` and `PRECFG` | configuration: more than 220 files of operator settings in WBXML format | HS |
| `HTTP` | the browser's cache and cookies | RHS |
| `persistentmemory` and `certificates` | the root certificates of the browser, about 21 of 2007, and `ext_info.sys` | RHS |
| `predefhiddenfolder` | the rest of the system, see below | RHS |

`predefhiddenfolder` holds the working files: the Java registries `.jmr*`, an MMS database `mmdb.db`, settings of programs, UI definitions at `predeftransitions` (XML files, for example `popup.kml`), the active theme at `predefthemeactive`, and folders for the browser, the DRM rights and the equaliser [H].

The full list is in the note [Real-phone filesystem access](../../research/2026-12-27-real-phone-filesystem.md).

## The memory card

A card in the phone's slot is a normal FAT volume, and the phone formats one itself: the format writes a new partition beginning at block 32, names it "Memory card" and lays out FAT32 [H]. It also takes a card made by a computer: a 64 MB card with a partition table and FAT16 was accepted [H]. Cards larger than 2 GB are likely to work, because the driver asks for SDHC during startup, but none was tried [I].

The phone writes to the card at every start, and adds a hidden folder `nokia_unprocessed_images_` [H]. Its contacts backup goes to the card too, under `Backup files`, as one `.NBF` file: a ZIP whose members are the contacts as vCards, with about 110 bytes of the phone's own after the ZIP [H]. The phone accepts its own backup back unchanged but refuses an edited one [H].

## What this means for the emulator

Nemu keeps the whole chip as one 64 MB file and writes it back for you, so a saved phone restarts with its settings, messages, contact list and the installed Java records intact [H]. On a real phone the same picture is a dump of the chip, but that carries its certificates and personal data with it, so Nemu works from the update files instead of a dump.

## What this means for host and guest

The folders and files form the meeting point of every outside path: a file that arrives by cable, Bluetooth or download lands in one of these folders, and the settings area holds what the phone learns about itself (clock, paired devices, operator settings). An emulator that keeps a whole chip image, as Nemu does, gets persistence for free: the same rules apply as on a real phone, so the firmware cannot tell the difference.

## Sources and thanks

- Aleph Yod (lori47), [rm561-analysis.md](https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/docs/reports/rm561-analysis.md), GPL-3.0, seen 2027-01-01: the 09.97 flash map, table of contents and partition repeats.
- The ngfxe project (defteame), [BB5 container code](https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/header.rs) and [RM-561 catalogue](https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/bb5/2700-classic-rm561/builds.yaml), MPL-2.0, seen 2027-01-01: the `0xB2` container, tokens, records, partition hashes, package structure, catalogue of versions.
- Thorsten Duval, [Taurus firmware documentation](https://raw.githubusercontent.com/thorstenduval/Taurus/main/docs/firmware.md), GPL-3.0, seen 2027-01-01: the flash layout of the X3-00, used to place the TOC of RM-561.
- gtrxAC, [predeftool extract.py](https://raw.githubusercontent.com/gtrxAC/predeftool/main/extract.py), MIT, seen 2027-01-01, and protopych, [S40ImageExtractor](https://raw.githubusercontent.com/protopych/S40ImageExtractor/main/main.py), MIT, seen 2027-01-01: two independent readings of the content area as a slot store.
- A flashing log of the ATF tool, author unknown, at [electronicstrick.blogspot.com](https://electronicstrick.blogspot.com/2015/08/nokia-2700-rm-561-flashing-with-atf.html), seen 2027-01-01: erase ranges and per-phone areas of a real flashing.
- The public [archive.org firmware repack](https://archive.org/download/n_2700-rm-561-9.98.zip/), uploaded 2021, author unknown, seen 2027-01-01: the 09.98 files and their packing list.
- All measurements of the running firmware (settings record format, content area, block size, folders) are the project's own, in the [RM-561 boot log](../../bringup/rm561-boot-log.md) and its research notes. No outside code was copied.
