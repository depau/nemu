# Sources and thanks

After this page you know which public projects, documents and people this handbook learned from, what each one gave, where to find it, and under which licence. This is also the handbook's page of thanks: without these people and projects, most of what follows would not exist. Each chapter also credits its sources inline, at the fact.

The table for each topic names the author or project, what one learns from it, the licence as stated at the source, the date this project last read it, and how reliable we found it. Links that died carry a copy on the Internet Archive. Facts the sources contributed are theirs. Where our notes took a fact from another writer, the credit here follows the fact to its original author.

## DCT3: the phones of the 3310 era

| Source | Author | What it gives | Licence | Reliability |
|---|---|---|---|---|
| [Project Blacksphere](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_050main.htm) (archived) | wumpus, last updated Feb 2005 | Memory and I/O maps of the 3310, interrupts, timers, the DSP interface, FBUS/MBUS, an annotated boot ROM | none stated | high for its time. The first public map of the 3310's insides. Unfinished: no SIM interface, no GSM stack |
| [NokiX](https://sourceforge.net/projects/nokix/) (archived: [copy](http://web.archive.org/web/20261211182008/https://sourceforge.net/projects/nokix/)) | Arkadiusz Wahlig (Yak); the project's history credits Vitaly Nevzorov as well. The two accounts conflict (see below) | A firmware patcher and SDK. Its LOCATE macros hold byte patterns for firmware functions across versions, which is the public map of the firmware's functions | BSD, per the author's [project page](https://arkadiusz.wahlig.eu/NokiX.html) | high. The central tool of the DCT3 modding scene |
| [MADos](https://github.com/g3gg0/mados) (mirror) | g3gg0, krisha and contributors | A free replacement operating system for DCT3 phones. It drives LCD, keypad, the power chip, vibration and buzzer. Its source is a complete second opinion on the hardware | LGPL-2.1 (GitHub licence) | high. Code that runs on the phones it describes |
| [g3n0lite](https://web.archive.org/web/20121205041609/http://www.g3gg0.de/wordpress/projects/g3n0lite/) (archived) | g3gg0 | The first firmware patcher of the scene, NokiX's predecessor | none stated | high for its time |
| [ARMada](https://g3gg0.de/projects/armada/) | g3gg0 | A Thumb/ARM assembler for DCT3 firmware work | none stated | high |
| [TriX](https://github.com/g3gg0/TriX) | g3gg0 | A flash-file analysis tool | none seen | medium |
| [Nokia 3410 SDK](https://archive.org/details/nokia-3410-sdk) (archived) | Nokia | How Nokia itself packaged 3410 MIDP 1.0 Java development | Nokia copyright | medium. The SDK is a simulator, not an emulator of the phone |
| [DCT3 flash archives](https://archive.org/details/Nokia_DCT3_firmwares) | various uploaders | Firmware installers of the era, for study by their owners | Nokia copyright, no open licence | a source of images only, not of facts |
| [PPM format page](https://nokiaport.de/RE/?p=ppm) | nokiaport.de, author unknown | The PPM header and chunk grammar | none stated | medium. Matches the images we checked |
| [Flash layout tables](https://www.nokia-tuning.net/index.php?s=flashadress) | nokia-tuning.net | Per-version MCU and PPM boundaries of the DCT3 flash | none stated | medium. Scene tables, re-checked where we could |
| [RetroHack firmware](https://retrohack.eu/gsm/nokia-3310-retrohack-firmware/) | the RetroHack project | A modern DCT3 firmware patch project, with release notes and a change list | none stated | high for what they ship. Their notes say what a patched firmware must respect |
| *fchk.c* (not located) | Mr. Tek, the 2000s scene | The original flash-check implementation the checksum threads name | none | the name survives, the code has not been found. Named here so it is not lost |

On NokiX authorship: Arkadiusz Wahlig's own project page presents NokiX as his work, written as the successor to g3n0lite, while djr's emulator README credits Vitaly Nevzorov (2002) as the original author and Wahlig (Yak) from 2005. The two accounts conflict [M]. We credit both names and the conflict rather than pick a side.

## DCT4 and the Symbian phones

| Source | Author | What it gives | Licence | Reliability |
|---|---|---|---|---|
| [ngfxe](https://github.com/defteame/ngfxe) and its [product catalog](https://github.com/defteame/ngfxe/tree/main/src/product-catalog/data) | defteame and contributors | An emulator of DCT4 phones, and a catalog of 470 Nokia product types with a source and an evidence tag for every fact. This handbook's cross-generation tables lean on it heavily | MPL-2.0 | high. Every catalog fact names the Nokia service-manual page it came from, and records conflicts where sources disagree |
| [PoC or GTFO, issue 3, article 7](https://mcfp.felk.cvut.cz/publicDatasets/pocorgtfo/contents/articles/03-07.pdf) | the PoC or GTFO authors | DCT4 and DCT4+ firmware scrambling, and what DCT4+ added (SHA-1 and ROM checks) | free to copy under the issue's own terms | high |
| [qembian](https://github.com/emgfc/qembian) | emgfc | A QEMU fork for Symbian phones. Its notes cover the boot handshake and the mailbox protocol between the ARM and the DSP in Nokia's RAP chips | the notes are MIT. The tree is a QEMU derivative | high for its notes, which are first-hand |

## BB5 and Series 40

| Source | Author | What it gives | Licence | Reliability |
|---|---|---|---|---|
| [LPCwiki](https://lpcwiki.miraheze.org/wiki/Finding_specs_for_Nokia_phones), pages [DCT3](https://lpcwiki.miraheze.org/wiki/DCT3_platform), [DCT4](https://lpcwiki.miraheze.org/wiki/DCT4_platform), [BB5](https://lpcwiki.miraheze.org/wiki/BB5_platform), [Series 40](https://lpcwiki.miraheze.org/wiki/Series_40) | the LPCwiki community | The clearest public overview of what the generation names mean and how to identify a phone's platform | CC-BY-SA 4.0 | medium-high. Second-hand summaries, but stable and widely used |
| [Taurus](https://github.com/thorstenduval/Taurus) | Thorsten Duval and contributors | A full-system emulator of the X3-00 (BB5, RAPS2). Its docs cover the real boot chain, the secure ROM gateway, the kernel's interrupt controller and the ARM926's use, with the evidence for each | GPL-3.0-or-later | high. First-hand firmware reading, cross-checked against its own runs |
| [c3emu](https://github.com/androettop/c3emu) | Pablo Androetto (androettop) | An emulator of the C3-00 (Broadcom single-chip BB5): desktop and web, runs the stock firmware | GPL-3.0-or-later | high |
| [lori47 / nokia-series40-emulator](https://github.com/lori47/nokia-series40-emulator) | Aleph Yod (lori47), from c3emu | A c3emu fork: the X2-01 boots to the home screen on desktop and Android. Boot research for the 2700 classic, the 6300 and their chips | GPL-3.0-or-later | high. Its boot reports state their own confidence levels |
| [s40homebrew / s40](https://github.com/s40homebrew/s40) | S40 Homebrew contributors | Native homebrew for BB5-era Series 40 phones, which shows what the platform lets a third-party app do | MIT | medium. Not an emulator. |

Later Series 40 tools:

| Source | Author | What it gives | Licence | Reliability |
|---|---|---|---|---|
| [Carbide.ui theme edition](https://archive.org/search?query=carbide.ui) (archived, search) | Nokia | The official tool that made Series 40 themes; a working copy survives on the Internet Archive | Nokia freeware, not open | medium. Runs on old Windows |

## The cable protocols: FBUS, MBUS, Phonet, ISI

| Source | Author | What it gives | Licence | Reliability |
|---|---|---|---|---|
| [Gammu protocol pages](https://docs.gammu.org/protocol/nokia.html) | the Gammu project (Michal Čihař and contributors) | The frame formats of MBUS2, FBUS1 and FBUS2, message layouts, and what each Nokia message does. The public reference for the cable protocols | GPL-2.0-or-later (docs under the project's terms) | high |
| [gnokii](https://github.com/pkot/gnokii) | Pawel Kot and the gnokii team. The project's site [gnokii.org](http://web.archive.org/web/20261118225548/https://gnokii.org/) is dead (archived: [copy](http://web.archive.org/web/20261118225548/https://gnokii.org/); [docs](http://web.archive.org/web/20250514184022/https://gnokii.org/docs.shtml)) | The other classic free tool for Nokia cables. Its docs were the earliest public map of FBUS | GPL-2.0 | high. Use the archived site or Gammu's docs, the live site is gone |
| [Linux kernel Phonet docs](https://docs.kernel.org/networking/phonet.html) | Rémi Denis-Courmont (kernel Phonet author) and kernel contributors | The Phonet protocol family as Nokia's N900 used it over USB. The canonical public description of Phonet framing | the kernel docs (GPL-2.0, CC-BY-SA for text) | high |
| [oFono isimodem](https://elixir.bootlin.com/ofono/1.7/source/drivers/isimodem/) | the oFono project (Intel and contributors) | Headers that name the ISI resources, messages and sub-blocks of Nokia modems. Written from Nokia's own published ISI headers of the N900 era | GPL-2.0 | high. An independent implementation, and the names match what the phones send |
| [Wireshark packet-isi dissector](https://github.com/wireshark/wireshark/blob/master/epan/dissectors/packet-isi.c) | Sebastian Reichel, Tyson Key and the Wireshark team | Decodes ISI traffic in captures: a second naming of the same resources and messages. It reads ISI inside Linux cooked captures; the Phonet framing itself has no dissector in Wireshark mainline (bug 11676 asked for one and it was not made) | GPL-2.0-or-later | high |
| [Replicant wiki](https://redmine.replicant.us/projects/replicant/wiki/OtherModemProtocols) | the Replicant project | Background: Nokia published ISI headers in an N900 SDK and later withdrew them | the wiki's terms | medium. Useful history, not a protocol reference |
| [qembian ISI notes](https://github.com/emgfc/qembian/blob/master/docs/research/isi-external-references.md) | emgfc | A catalog of the public ISI resources and message ids, rewritten from the GPL sources above, with its own trace as cross-check | MIT | high |

On "ISI": the abbreviation's expansion varies by source, and Nokia never published one official wording. We use it as the community does, for Nokia's modem message protocol, and say nothing more [I].

## Firmware formats and tools

| Source | Author | What it gives | Licence | Reliability |
|---|---|---|---|---|
| [djr's ESP32 service tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool) | djr-747 | Reads and writes a real 3310's flash over cable, and documents the flash checksums and FAID | GPL-2.0-only | high. Working algorithms, measured on real phones |
| [dct3-gsmtap](https://github.com/osmocom/dct3-gsmtap) | the Osmocom project | Sends a DCT3 phone's GSM layer 1 into a traceable mode. The public bridge between a DCT3 phone and Wireshark | GPL-2.0-or-later | high |
| [export-dct3-bitmap](https://github.com/PJMOR/export-dct3-bitmap) and [export-dct3-font](https://github.com/PJMOR/export-dct3-font), with the [bitmap format write-up](https://pjmor.com/extract-nokia-dct3-system-graphics/) | PJMOR | The DCT3 bitmap and font formats of the PPM, explained and in working code | none stated | high |
| [PPM and flashing tools of the era](https://www.unlockme.co.uk/downloads/) (Rolis, Dejan, KNOK, PPM Manager, nFree) | many authors of the 2000s scene | How the scene read and rewrote PPM packs. The linked page says the files were not recovered, and the knowledge lives in archived threads | varies, mostly closed | medium. Scene knowledge, often first-hand but sparsely documented |
| Nokia firmware layout threads, [FAID and checksums, 2002](https://web.archive.org/web/20040904203650/http://nokiafree.org/forums/archive/index.php/t-4791.html) and [PPM checksums, 2003](https://web.archive.org/web/20041130140326/http://nokiafree.org/forums/archive/index.php/t-36406-howto_calc_3310_ppm_checksum.html) (both archived) | the nokiafree forum members of the time | The checksum algorithms of the 3310's flash areas, as the scene worked them out | none | medium. Contemporaneous scene knowledge; the poster of the PPM method confirmed it worked, and djr's tool implements the same |
| [3310 firmware hacking](https://www.mastrogippo.it/2014/12/nokia-3310-firmware-hacking/) | Marco Mastrogippo | A modern walk-through of the 3310's flash layout and PPM structure | none stated | medium. Second-hand, but consistent with the above |

## Emulators that run the phones' own firmware

| Source | Author | What it gives | Licence | Reliability |
|---|---|---|---|---|
| [nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) | djr-747 | Runs unmodified DCT3 firmware: 31 profiles, calls and texts on an emulated network. Its docs cover the architecture, per-model hardware, forensics and the cable links | GPL-2.0 with the OpenSSL exception; the mGBA-derived core is MPL-2.0 | high. The reference work of the field. This project read its documentation only, never its code |
| [Noks](https://github.com/jmacato/Noks) | Jumar Macato | A C# DCT3 emulator with its own GSM stack, running in the [browser](https://noks.vercel.app/) | MIT | high |
| [nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) | Gareth Davidson (bitplane) | A MAME overlay and, above all, its `hardware_atlas.md`: the best free documentation of DCT3 hardware behaviour | licence "Other" on GitHub | high for its documents |
| [nokia-3310-emulator](https://github.com/bialasik/nokia-3310-emulator) | Marcin Selerowski (bialasik) | An earlier emulator attempt in Rust, with bring-up notes | none stated | medium |
| [oddurs/3310](https://github.com/oddurs/3310) | oddurs | An independent 3310 emulation attempt, with a timing study of Snake | none stated | medium |
| [Annotated boot ROM listing](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_arm/sub_bootrom.htm) (archived) | AlexD, published by wumpus on the Blacksphere site | The DCT3 reset path, annotated | none stated | high. Named so the first annotator is not lost |
| [MAME driver nokia_3310.cpp](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) | Sandro Ronco and the MAME team | Register names and clocks for 12 DCT3 models in one driver, flagged NOT_WORKING | BSD-3-Clause | high for names and clocks |
| [OpenNokia3310](https://github.com/LakoMoor/OpenNokia3310) | LakoMoor | The 3310 in an FPGA | GPL-3.0 | medium. Boots, but repeat boots are unreliable by its own report |
| [ngfxe](https://github.com/defteame/ngfxe) (see above) | defteame | 16 DCT4 phones run today, Symbian included, with the DSP interpreted from TI's public manuals | MPL-2.0 | high |
| [Taurus](https://github.com/thorstenduval/Taurus), [c3emu](https://github.com/androettop/c3emu), [lori47](https://github.com/lori47/nokia-series40-emulator) (see above) | | The BB5 and Broadcom-era Series 40 emulators | GPL-3.0-or-later | high |
| [EKA2L1](https://github.com/EKA2L1/EKA2L1) | Đỗ Trọng Thư (pent0) and contributors | Not a full emulator: it reimplements the Symbian kernel and servers. The boundary of what a hosted approach can do | GPL-3.0-or-later | high for Symbian. Its approach does not transfer to Series 40 |
| [Emulation General wiki](https://emulation.gametechwiki.com/index.php/Cellphone_emulators) | the wiki's community | An index of phone emulators and their states | the wiki's terms | medium. Snapshot of a moment, projects move faster |

## Sources of the pictures and copies

Photographs of the phones, where the design documents use them, come from Wikimedia Commons and are credited in each document that uses them, as the [credits page](../credits.md) shows. Archived copies of dead pages come from the [Internet Archive](https://archive.org).

## Thanks

The people above gave their time to phones that their maker has long left behind. Some mapped a chip's registers one probe at a time, some wrote a whole emulator, some kept a forum alive for a decade so the knowledge would not be lost. Every chapter of this handbook stands on that work. Mistakes in it are ours, not theirs. Each chapter's sources section names the facts that source gave it. What is right in this handbook is theirs, and what is wrong is this project's.

Visit dates: the sources above were read by this project on the dates named in each chapter's sources section. Links were last checked on 2027-01-01. Dead links carry their archived copy inline.
