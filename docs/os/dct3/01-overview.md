# DCT3: what these phones are

After this chapter you know what the DCT3 family is, which two phones this part of the handbook covers, what chips they are built from, and how the facts in the following chapters are marked.

## The family

DCT3 is Nokia's name for a group of phones from about 1998 to 2002. The name says "Digital Core Technology, third generation". The family shares one baseband chip that holds both the main processor and the radio's signal processor, one power chip, and much of the software [H: wumpus's archived Project Blacksphere pages and the MAME driver `nokia_3310.cpp` by Sandro Ronco]. Older phones of the family keep their settings in a separate chip, an EEPROM. The two phones here keep them in the last part of the main flash [H: the same two sources].

This handbook covers two models:

| Model | Year | Code | Flash | RAM | Display |
|---|---|---|---|---|---|
| Nokia 3310 | 2000 | NHM-5, NHM-5NX | 2 MB | 128 KB | 84 by 48, one bit per pixel |
| Nokia 3410 | 2002 | NHM-2, NHM-2NX | 4 MB | 512 KB | 96 by 65, one bit per pixel |

The facts about the chips are from [Nokia's schematic of the 3310](https://manualmachine.com/nokia/3310nhm5nx/3834601-schematic/) and [Nokia's service manual of the 3390](https://manualmachine.com/nokia/3390/200544-service-manual-sysmod/), its sister phone for America. The models are also described as data in [nhm5.kdl](../../../models/nhm5.kdl) and [nhm2.kdl](../../../models/nhm2.kdl), and the format of those files is in the [models README](../../../models/README.md).

## The chips

One chip does most of the work. Nokia calls it MAD2, and on the schematic its part name is MAD2WD1 [H: Nokia's schematic, linked below]. It holds:

- the main processor, an ARM7TDMI running at 13 MHz in big-endian mode [H: Blacksphere and MAME]
- a Texas Instruments C54x-class digital signal processor (DSP) with its own program in a mask ROM, "ROM6" [H: djr and bitplane, see chapter 2]
- the timers, the interrupt controller, the keypad scanner, the buzzer and vibration pulse outputs, and the serial lines to the display and the SIM card [H: Blacksphere and MAME]

![The chips of the 3310. MAD2 holds the CPU, an ARM7TDMI at 13 MHz, and the DSP with its program in a ROM. NOR flash of 2 MB and RAM of 128 KB are connected to it, and so are display, keypad, CCONT and COBBA. CCONT has power, clock and watchdog, and the SIM card and the charging chip CHAPS hang on it. COBBA leads to microphone and earpiece and to the radio chip HAGAR. A switch chip drives the buzzer, the vibration motor and the lights.](img/system.svg)

Around it sit four more chips [H, [Nokia's schematic](https://manualmachine.com/nokia/3310nhm5nx/3834601-schematic/) and the NPB-1 System Module manual [p6](https://manualmachine.com/nokia/3390/200544-service-manual-sysmod/)]:

| Chip | Name | What it does |
|---|---|---|
| CCONT | N201 | Power, regulators, the clock, the watchdog, charging, and an 8-input analogue to digital converter |
| COBBA | N100 | The audio codec between the DSP and the microphone and earpiece, and part of the radio path |
| CHAPS | N200 | The charger control |
| HAGAR | N500 | The radio front end |

The main memory is one NOR flash chip and one static RAM chip. On the 3310 the flash is 2 MB and the RAM is 128 KB. On the 3410 the flash is 4 MB and the RAM is 512 KB. Chapter 2 has the details.

## What runs on them

Both phones run Nokia's own firmware from the flash. The program and the language pack come as one image, and the phone's settings live in the last part of the same flash chip [H: nokia-tuning.net and runs of 5.79]. For the 3310 versions from before 3.24 up to 6.39 are on record [M: the table of flash addresses at [nokia-tuning.net](https://www.nokia-tuning.net/index.php?s=flashadress), and the version record of 6.39], and for the 3410 versions from 3.06 to 5.46 [M: Nokia's service bulletins for the NHM-2, file list of the [Internet Archive's collection](https://archive.org/download/Nokia_Service_Documents/)]. What this handbook says was tried with 5.13, 5.79, 6.07 and 6.39 on the 3310, and with 5.06c and 5.46 on the 3410.

The firmware is a multitasking system. Its tasks talk to each other and to the DSP through queues [M: read in 5.79, chapter 4]. Chapter 4 collects what is known about that system, and chapter 5 describes the queues.

The 3410 is the only DCT3 phone with Java. It runs MIDP 1.0 applications, and a customer installed them over WAP [M, the 3410 user guide and Nokia's Club Nokia pages]. Chapter 8 explains what that means in practice and how an application gets into the phone.

## Reading the marks

Every fact carries one of three marks, [H], [M] or [I]. What they mean is in [the first page of the handbook](../README.md#evidence-marks), and it is the same for all chapters.

After the mark stands where the fact comes from. "Run of 5.79" means that Nokia's own firmware 5.79 ran in Nemu and somebody saw the result, not that a real phone was there. The research notes with the full source lists and our own measurements:

- [3310 hardware](../../research/2026-12-26-3310-hardware.md): chips, registers, memory maps, batteries, prior art
- [3310 implementation](../../research/2026-12-27-3310-implementation-research.md): what it takes to run the firmware, the settings area, sound, the network
- [firmware formats](../../research/2026-12-26-firmware-formats.md): image and package formats, checksums
- [the serial port](../../research/2026-12-28-3310-serial-port.md): FBUS on the wire
- [text messages](../../research/2026-12-28-text-messages.md): messages between phones
- [3410 Java](../../research/2026-12-31-3410-java.md): the Java store and its records
- [DCT3 prior art](../../research/2026-12-26-dct3-prior-art.md): emulators, tools and the modding community

The WAP facts for the 3410 in chapter 9 come from a measurement note dated 2027-01-01 that may still change.

## How this handbook is organised

| Chapter | What it covers |
|---|---|
| 2 | The hardware: chips, memory, displays, keys, sound, power |
| 3 | Start: what happens from power on to the standby screen |
| 4 | The operating system: interrupts, timers, clocks, tasks |
| 5 | Messages: between tasks, to the DSP, and over the cable |
| 6 | Storage: the flash layout, the settings area, file formats |
| 7 | Display and keys in detail |
| 8 | Software: what runs, Java, tones, logos, and community firmware |
| 9 | Connections: the cable, the network, WAP |
| 10 | Emulating these phones, and the traps that cost time |
| 11 | What is still not known, and how one could find out |
| 12 | Your first change: another text, a small function, and a Java program |

If you want to change the phone's software, start with chapter 12, and then read 6 and 8. If you want to write an emulator, start at 2 and 10. If you want the emulated phone and the computer to cooperate, chapters 5 and 9.

## Legal limits

Nokia's firmware is Nokia's copyrighted code. This handbook describes what it does and gives addresses in it. It does not reproduce the code. The end of each chapter names every outside source and its licence. Nothing here helps with changing an IMEI, removing a SIM lock or defeating copy protection.

## Sources and thanks

- **wumpus**, author unknown, *Project Blacksphere* (archived at [web.archive.org](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/), no licence stated, visited 2026-12, when the archived pages were read for this project): the memory and I/O maps of the 331x family, the interrupt list, the DSP interface. Most hardware facts above go back to these pages.
- **Sandro Ronco**, *MAME driver nokia_3310.cpp* ([github.com](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp), BSD-3-Clause, visited 2027-01-01): register behaviour, keypad matrix, LCD sizes, per-model ROM lists.
- **Nokia**, *NHM-5NX schematic* and *NPB-1 System Module manual* (hosted at [manualmachine.com](https://manualmachine.com/nokia/3310nhm5nx/3834601-schematic/), Nokia copyright, visited 2026-12): chip names, part numbers, backlight and battery wiring.
- **Nokia**, the 3310 and 3410 announcement press releases at [globenewswire.com](https://www.globenewswire.com/news-release/2000/09/01/1845525/0/en/nokia-introduces-mobile-chat-with-the-nokia-3310.html) and [globenewswire.com](https://www.globenewswire.com/news-release/2002/03/12/1845802/0/en/Get-ready-for-some-serious-mobile-fun.html) (Nokia copyright, visited 2027-01-01): the two models' release years, 2000 and 2002.
- **djr-747**, *nokia-dct3-emulator documentation* ([github.com](https://github.com/djr-747/nokia-dct3-emulator), GPL-2.0, documentation read only, visited 2026-12): measured facts of the 3410, RAM sizes, board profiles.
- **bitplane (Gareth Davidson)**, *nokia-dct3-re documents* ([github.com](https://github.com/bitplane/nokia-dct3-re), licence "Other", read as documents only, visited 2026-12): the DSP loader and shared-memory layout.
- This project's own firmware runs checked the two models' identity, display sizes and word lengths. The research notes linked above hold the measurements.
