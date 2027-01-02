# Software

After this chapter you know what the two phones run, how Java worked on the 3410, how the tones and the composer make their sound, what the Net Monitor is and how it is turned on, how the community makes changed firmware, and what you need to add a function to one.

## What runs

Both phones run Nokia's firmware, one program with a language pack, from the 2 MB or 4 MB flash. Which versions there were is in [chapter 1](01-overview.md#what-runs-on-them). For the 3310, 6.39 of December 2004 is the last that we know [M: its version record].

The application set of the 3310: the menu with the messages, the phone book, the profiles, the settings, four games (Snake II, Pairs II, Space Impact, Bantumi), the composer for ringing tones, reminders and a calculator [H, its user guide at [manualslib](https://www.manualslib.com/manual/299870/Nokia-3310.html)]. The 3410 adds Java applications and a WAP browser [H, its user guide].

The same program runs in all language packs: only the PPM differs (chapter 6).

## Snake and the game speeds

A step of Snake takes, at levels 1 to 9 [H: runs of 6.39]:

```text
level:  1    2    3    4    5    6    7    8    9
ms:   635  465  364  287  217  170  131  101   85
```

[oddurs](https://github.com/oddurs/3310)'s reimplementation, made after the original, has 658 to 88 ms, which differs [M: its source]. The speed lives in the settings area, and the games' switches too (chapter 6).

## How the phone plays a note

The buzzer is driven with narrow pulses. The firmware has a table of five pulse widths per note, one per volume [M: 5.79, 0x32C9F8]. For the note c5, 2093 Hz, the widths are 11, 17, 25, 34 and 71 of 256 [M: the same table]. The widths differ per note, so all notes are equally loud through the buzzer's uneven response [I, from the table's shape].

What the buzzer makes of that was measured in videos of ringing tones of real phones [M: the [implementation note](../../research/2026-12-27-3310-implementation-research.md), part "Sound"]: almost nothing below 1.5 kHz, the most between 2.2 and 6 kHz. An 880 Hz note is itself 30 dB quieter than its fifth harmonic. The firmware's own widths through one response curve explain the measured harmonics of the ringing tones with a median error of 0.9 dB, a square wave misses by 9 dB [M: the same note]. The curve is in the model profile [nhm5.kdl](../../../models/nhm5.kdl).

## The composer

The composer plays the same in 5.79 and 6.39 [H: runs of both]. At the default tempo 112 a whole note takes 2075 ms, a quarter 511 to 519 ms, a sixteenth 124 ms with 15.6 ms of silence at its end [M: the same runs]. The phone counts steps of 7.74 ms as 8, so from tempo 45 to 225 a tune runs about 3.2 per cent faster than its number says [M: the same runs]. The composer can send a tune to another phone in a text message, on port 0x1581 (chapter 5) [H: runs of 5.79 and 6.39].

## Java on the 3410

The 3410 is the only DCT3 phone with Java: MIDP 1.0 over CLDC 1.0 [M: the 3410 user guide and Nokia's Club Nokia pages of the time]. The limits [M: the 3410 user guide and the Club Nokia pages]: at most 49 kB per downloaded application, about 160 kB of heap for the virtual machine.

The virtual machine is in the firmware: a small POSIX-like file layer underlies it, and its strings, the class verifier's messages, sit at CPU address 0x4C486C [M: read in 5.06c].

Two paths put a MIDlet into a real phone [M: read in 5.06c]:

1. **WAP download.** The customer's path: the browser downloads from Nokia's site, the application manager stores and lists it. All the menu texts of that path are in the language pack [M: 5.06c, 0x4D9041 to 0x4D9306].
2. **Factory preinstall.** A function at CPU 0x33393C installs an application from a directory named `/PMM/Java/preinstalled` [M: read in 5.06c].

An installed MIDlet is a directory under `/PMM/Java` with the jar and its descriptor beside it, entered in the flash catalogue of chapter 6 as PMMCAT records: kind 0x91 for a name, kind 0x90 for a file's bytes, kind 0x8f for the table that binds them [H: read in 5.06c, and runs with added files, in the [Java note](../../research/2026-12-31-3410-java.md)]. Instance numbers 0 to 4 are the firmware's own, and a first start makes the list fresh. A suite placed in `/PMM/Java/MyApps/` with its jar and descriptor is listed under the Applications menu and opens [H: run of 5.06c with a MIDlet of our own, `crates/nemu-family-dct3/tests/nhm2.rs`].

Where the settings area holds them: the browser sets and the Java store live in the PMMCAT area, kind 0xA holding the UTF-16BE browser texts [M: the [Java note](../../research/2026-12-31-3410-java.md)].

## Ringing tones and logos

The ringing tones are in the language pack's TONE chunk (chapter 6) [M: NokiaPort]. The user could also get one in a text message, on port 0x1581 (chapter 5) [H: runs]. An operator logo comes in on port 0x1582, and once received shows instead of the network's name [H: runs of 5.79 and 6.39].

The community's tools for taking these out of a pack, or putting new ones in, are open: [PJMOR's export-dct3-bitmap](https://github.com/PJMOR/export-dct3-bitmap) and [export-dct3-font](https://github.com/PJMOR/export-dct3-font), with the [bitmap format written up](https://pjmor.com/extract-nokia-dct3-system-graphics/) by the same author [H, all visited 2026-12].

## How the community changes the firmware

Nokia's firmware has checksums, not signatures or encryption (chapter 6) [H: the forum threads in chapter 6, and changed images that run]. So many people changed it:

- **NokiX** ([sourceforge.net](https://sourceforge.net/projects/nokix/)), by Arkadiusz Wahlig (Yak) [H, his [own page](https://arkadiusz.wahlig.eu/NokiX.html)], patches images with REXX scripts. Its "LOCATE" macros find functions across many firmware versions by byte pattern, not by address [H: its own documentation]. djr's README instead credits Vitaly Nevzorov as the original author from 2002 and Yak from 2005, and the two accounts conflict [M: both pages].
- **g3n0lite** and **ARMada**, by g3gg0 ([g3n0lite](https://web.archive.org/web/20121205041609/http://www.g3gg0.de/wordpress/projects/g3n0lite/), [ARMada](https://www.g3gg0.de/projects/armada/)), the older patcher and an assembler for Thumb and ARM [H: his pages].
- **MADos** ([github.com/g3gg0/mados](https://github.com/g3gg0/mados)), by g3gg0, krisha and others, is not a patch but a replacement operating system, LGPL-2.1: it drives the display, keypad, power chip, vibration and buzzer, but has no GSM [H: its source]. It runs on a 3310 and is a clean test image that needs no Nokia code [H: Nemu's tests use it].
- **TriX** ([github.com/g3gg0/TriX](https://github.com/g3gg0/TriX)), also g3gg0's, analyses flash files [H, licence not stated].

Two community firmwares of the 3310 exist as complete images: **RetroHack 1.00** ([retrohack.eu](https://retrohack.eu/gsm/nokia-3310-retrohack-firmware/)), August 2026, which adds 27 games and vibration control [H: its page], and **ShadoW 8.1** of 2005, an older one about music [M: its texts]. They carry no language-pack mark at a 64 KB boundary, and their version records say what they are [H: read in both images].

RetroHack's "Add-ons", "Light settings" is an empty page in Nemu. Its choices, Off, On and Automatic, show if the phone starts with the settings at the end of the image, from 0x1D0000 on, and not if it starts with those of a new phone, which Nemu makes for every firmware [M: both started]. So a real phone with the whole image on it should show them [I]. Which value is missing, and whether "Restore factory settings" changes anything, has not been looked at.

### The workflow of a patch

What a modder does today [M: the community's practice. Steps 1, 2 and 4 are done with real images in [chapter 12](12-first-change.md)]:

1. Get a retail image and its packs (chapter 6).
2. Patch the program bytes with a tool like NokiX, at an address or by pattern.
3. Correct the sums: the one of the program in both places, and the one of each changed chunk of the pack. For a real phone also the flash check and the FAID, see [chapter 6](06-storage.md#the-flash-check-and-the-faid).
4. Flash the phone or run the image in an emulator.

### Signature checks in one paragraph

DCT3 images are not encrypted or signed [H: the forum threads in chapter 6, and changed images that run]. The sums are there to find damage, and public tools compute them for repair and for changes. The next generation, DCT4, added scrambling, and DCT4+ and BB5 added signatures. No secret key is needed here, and nothing in this handbook helps to open a lock.

## The Net Monitor

DCT3 phones have a built-in test display for technicians, the Net Monitor, that Nokia's service staff used. When it is on, the standby screen is replaced by numbered test pages of live network and phone data: the channel in use and the received signal strength in dBm, the identifiers of the base station and of neighbouring cells, the transmit power and the time slot, and battery and charging figures [M: [PanuWorld's Network Monitor pages](http://panuworld.net/nuukiaworld/misc/netmon/index.htm)]. The pages are turned with the arrow keys, and page numbers typed at the prompt jump straight to a page: 01 is the current link, 02 tells more about it, 03 to 05 list the neighbouring cells [M: the same pages].

A retail phone has the switch off, and nothing in the user menu turns it on: Nokia's service staff had it, not the buyer [M]. The community turns it on over the FBUS cable: LogoManager and `gnokii --netmonitor` send one command that makes the phone switch the byte in its settings area, and a "Net monitor" item then appears in the phone's own menu, from which the pages are chosen [M: [PanuWorld's Network Monitor pages](http://panuworld.net/nuukiaworld/misc/netmon/index.htm) and [gnokii's manual](https://manpages.debian.org/testing/gnokii-cli/gnokii.1.en.html); how the later generations closed this road is in the [NetMonitor note](../../research/2027-01-01-rm561-native-software.md)].

The whole switch is one byte of the settings area (chapter 6): 0 at 0x57C in the 3310's EEPROM is off, and 0xFF is on with test page 1. The 8210 has it at 0x560, and the 3410 where entry 0603 of its directory points [H: read in the dumps of 5.79 and 5.31, and the [implementation note](../../research/2026-12-27-3310-implementation-research.md); the 3410's place is found in the directory of its 5.06c, as in chapter 6, and falls back to 0x54E when the directory is not there]. Nemu's app has a Net Monitor toggle for the phones whose firmware it knows: the toggle changes that byte in place, as in chapter 6, while the phone is off [H: Nemu's tests, which start a phone with the byte changed and read the switch back from the flash]. The phone's own menu still wins: a switch made on the phone itself is what the host shows at the next start.

On a 3310 in Nemu the menu then has "Net monitor" as entry 15, and test 01 shows its page over the standby screen [M: one run]. What the pages of the 3330, 3410 and 8210 show there has not been looked at.

## What a modder needs to add a function

Chapter 4 has the calls of the operating system, chapter 5 says which task does what, and chapter 12 has a small working patch that hooks a routine and sends a message to the sound task.

The short list [M, distilled from the tools above and our own runs]:

| You need | Where |
|---|---|
| A firmware image and one pack | [chapter 6](06-storage.md#update-packages-and-fls-files) |
| A patcher | NokiX or g3n0lite above |
| For a real phone: a tool for the flash check and the FAID | [chapter 6](06-storage.md#the-flash-check-and-the-faid) |
| An emulator that shows the screen, keys and sound | chapter 10 |
| Settings for the phone | none needed for Nemu, which makes them for a new phone. For a real phone: a copy of its own |
| The Net Monitor | one byte, [above](#the-net-monitor); gnokii or LogoManager for a real phone, the app's toggle in Nemu |

Example works to study: the RetroHack and ShadoW firmwares above, and MADos as a from-scratch system.

## Sources and thanks

- **Nokia**, the 3310 and 3410 user guides (hosted at [manualslib](https://www.manualslib.com/manual/299870/Nokia-3310.html) and elsewhere, visited 2026-12) and the Club Nokia pages of the time: the application lists and Java's limits.
- **Arkadiusz Wahlig (Yak)**, [NokiX](https://sourceforge.net/projects/nokix/) and [his page](https://arkadiusz.wahlig.eu/NokiX.html) (his account says BSD-2, visited 2026-12): the patch workflow and the LOCATE macros.
- **g3gg0, krisha and contributors**, [MADos](https://github.com/g3gg0/mados) (LGPL-2.1), [g3n0lite](https://web.archive.org/web/20121205041609/http://www.g3gg0.de/wordpress/projects/g3n0lite/), [ARMada](https://www.g3gg0.de/projects/armada/), [TriX](https://github.com/g3gg0/TriX) (visited 2026-12): the patcher family and the replacement OS.
- **PJMOR (pjmor.com)**, [export-dct3-bitmap](https://github.com/PJMOR/export-dct3-bitmap), [export-dct3-font](https://github.com/PJMOR/export-dct3-font) and the [graphics write-up](https://pjmor.com/extract-nokia-dct3-system-graphics/) (visited 2026-12): tone and logo extraction.
- **oddurs**, [3310](https://github.com/oddurs/3310) (visited 2026-12): the after-the-fact Snake timing, which we compared against our measurement.
- **RetroHack project**, [the 3310 RetroHack firmware page](https://retrohack.eu/gsm/nokia-3310-retrohack-firmware/) (visited 2026-12): their release notes and list of changes.
- **djr-747**, the [ESP32 service tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool) (GPL-2.0, visited 2026-12): checksum and FAID repair in open code.
- **wumpus and the archived nokiafree threads** (as in chapter 6): the flash-check story behind the checksum repair.
- **PanuWorld**, [The Nokia Network Monitor](http://panuworld.net/nuukiaworld/misc/netmon/index.htm) and [its test page examples](http://panuworld.net/nuukiaworld/misc/netmon/tests.htm) (visited 2027-01): what the test pages show and how the monitor is used on the phone.
- **gnokii**, [the `--netmonitor` option in its manual](https://manpages.debian.org/testing/gnokii-cli/gnokii.1.en.html) (visited 2027-01): activation over the cable.
- The Net Monitor byte at 0x57C, its 0xFF value and the places in the 8210 and the 3410's NHM-2 were read in this project from the dumps of 5.79, 5.31 and 5.06c, and the app's toggle was checked by Nemu's own tests. See the [implementation note](../../research/2026-12-27-3310-implementation-research.md) and the [NetMonitor note](../../research/2027-01-01-rm561-native-software.md).
- The buzzer widths at 0x32C9F8, the composer timings, the Snake timings of both tables, the Java addresses 0x4C486C, 0x33393C and the PMMCAT record kinds were measured in this project by reading firmware 5.79, 6.39 and 5.06c and running them. See the [implementation note](../../research/2026-12-27-3310-implementation-research.md) and the [Java note](../../research/2026-12-31-3410-java.md).
