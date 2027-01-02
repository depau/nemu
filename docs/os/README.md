# How the phones' systems work

How the software of classic Nokia phones works, from the first instruction to the menus, and what we know it from.

## Who this is for

You need to know programming, but nothing about Nokia phones. Each term is explained once, where it first appears.

- **Modders** who want to add functions to the real phones. The chapters on start-up, storage and connections show where the firmware keeps its data and how it checks it.
- **Emulator authors** who want to run the phones' own firmware. The chapters on hardware, start-up and emulating list what must be modelled and the traps.
- **Tool makers** who want a computer and a phone to work together: apps, cables, backups. The chapters on messages, storage and connections describe the protocols the phone speaks over the cable and the air.

## The chapters

Each chapter stands alone, but the one on start-up uses the words of the one on hardware.

### The DCT3 generation (Nokia 3310 and relatives)

| Chapter | What it covers |
|---|---|
| [01 Overview](dct3/01-overview.md) | what the DCT3 family is, its phones and chips |
| [02 Hardware](dct3/02-hardware.md) | MAD2, CCONT, COBBA, HAGAR: processors, memory, buses, clocks |
| [03 Start-up](dct3/03-start.md) | boot ROM to the idle screen, with a timeline |
| [04 The operating system](dct3/04-kernel.md) | tasks, queues, timers, the watchdog, sleep |
| [05 Messages](dct3/05-messages.md) | how the software parts of the phone talk to each other |
| [06 Storage](dct3/06-storage.md) | flash layout, PPM language packs, settings in flash |
| [07 Display and keys](dct3/07-display-and-keys.md) | the LCD controller, the keypad matrix |
| [08 Software](dct3/08-software.md) | menus, messages, games, WAP, Java on the 3410 |
| [09 Connections](dct3/09-connections.md) | FBUS, MBUS, SIM, infrared, the network |
| [10 Emulating these phones](dct3/10-emulating.md) | what an emulator must model, and the traps |
| [11 Open questions](dct3/11-open-questions.md) | what is not yet known, and how to find out |
| [12 Your first change](dct3/12-first-change.md) | another text in the 3310's firmware, a Java program on the 3410 |

### The BB5 generation (Nokia 2700 classic and relatives)

| Chapter | What it covers |
|---|---|
| [01 Overview](bb5/01-overview.md) | what BB5 is, the RAP chipset, Series 40 |
| [02 Hardware](bb5/02-hardware.md) | the RAP ASIC, AVILMA, BETTY, flash and RAM |
| [02b The 2700c and the 5300](bb5/02b-2700-and-5300.md) | what two phones of this family share, and where they differ |
| [03 Start-up](bb5/03-start.md) | boot ROM, secure calls, to the home screen |
| [04 Kernel](bb5/04-kernel.md) | tasks, queues, the nap protocol, timers, the watchdog |
| [05 Messages](bb5/05-messages.md) | the Phonet/ISI message system, the DSP link |
| [06 Storage](bb5/06-storage.md) | flash partitions, the C: drive, settings |
| [07 Display and keys](bb5/07-display-and-keys.md) | the LCD, the keypad matrix, the power key |
| [08 Software](bb5/08-software.md) | the Series 40 application suite |
| [09 Connections](bb5/09-connections.md) | USB, Bluetooth, SIM, radio, the network |
| [10 Emulating a BB5 phone](bb5/10-emulating.md) | what an emulator must model, and the traps |
| [11 Open questions](bb5/11-open-questions.md) | what is not yet known, and how to find out |
| [11b Open questions: software and connections](bb5/11b-open-questions-software.md) | open questions of the application software |
| [12 Your first change](bb5/12-first-change.md) | your own theme and Java program on the 2700 classic |

### About both

- [Which phone is which generation](generations.md): every phone family, its chips and its software platform, including the phones that came after the two covered here.
- [Bringing up another phone](bringing-up-a-phone.md): the obstacles on the way to the home screen and how to search for their causes, with the 5300 as the example, for the 6300, the 5310 or the 5130.
- [Glossary](glossary.md): the abbreviations and names that the chapters use, in one table.
- [Sources and thanks](sources.md): the public projects, documents and people behind the facts in this handbook.

## Evidence marks

Every factual statement carries a mark, used the same way as in the [models README](../../models/README.md#evidence):

| Tag | Meaning |
|---|---|
| [H] | seen on hardware, or confirmed by two or more independent sources |
| [M] | read from the firmware at the address given, or seen in a single run of it, or a single outside source |
| [I] | inferred from other facts, not yet directly confirmed |

The source follows the mark: a firmware version and an address, or the file and heading in this repository where the finding is recorded, or a link. When sources disagreed, the newer measurement won, and the disagreements are named in the text.

Most [H] marks come from runs in Nemu: the phone's own, unmodified firmware ran in the emulator, and somebody saw the result. That shows what the firmware does, not that a real phone was there. Where the text says "seen in Nemu, not on a real phone", the emulator itself had a part in the result, for example because it played the network or the web server.

## Adding a finding

Found something new, or an error? Measure it first, then send it.

1. Say what you did: which phone, which firmware version, which tool.
2. Attach the evidence: a log, a photo of an oscilloscope screen, a memory dump with the addresses, or the URL of the document.
3. Say which chapter and sentence your finding changes.
4. Anything from another project must name its author and its licence, as on the [credits page](../credits.md).

Facts read from firmware are welcome, Nokia's own code or data is not: no firmware files, no dumps of a phone's security areas. Nothing here helps to change an IMEI, open a SIM lock or get around copy protection.

## Licence and affiliation

The text is CC-BY-SA-4.0. Not affiliated with Nokia or HMD Global. Their names are their trademarks, and the firmware is Nokia's.
