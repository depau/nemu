# Credits

Nemu would have been much harder to make without the work of others. This page names the open source
projects that it took code from, and those whose documents, sources or measurements it learned from.

Nemu itself is GPL-3.0-or-later, its documents are CC-BY-SA-4.0. Names, logos and pictures from
the phones' software belong to Nokia and are not under Nemu's licences; that includes the logos on
the drawn phones.

## Code and artwork

Parts of these projects are in Nemu. Their licences ask to be named.

### c3emu

- Link: https://github.com/androettop/c3emu
- Licence: GPL-3.0-or-later
- Copyright: Pablo Androetto (androettop) and the contributors of c3emu
- What: the interpreter of the ARM926EJ-S, changed since: `crates/nemu-cpu-arm926`, files `arm.rs`, `thumb.rs`, `block.rs`, `bus.rs` and `lib.rs`, from commit 9b0d3ae2da326e109428f64d8760ea823ee1b648

### nokia-series40-emulator

- Link: https://github.com/lori47/nokia-series40-emulator
- Licence: GPL-3.0-or-later
- Copyright: Aleph Yod (lori47), and Pablo Androetto for c3emu, of which it is a fork
- What: the flush of the TLB by a generation number, in `crates/nemu-cpu-arm926/src/lib.rs`

### QR Code generator library

- Link: https://github.com/nayuki/QR-Code-generator
- Licence: MIT
- Copyright: Project Nayuki
- What: `app/shared/src/commonMain/kotlin/eu/depau/nemu/Qr.kt` was written after its generator, and keeps its notice

### rustc

- Link: https://github.com/rust-lang/rust
- Licence: MIT OR Apache-2.0
- Copyright: the Rust project developers
- What: FxHash, from its standard library and its compiler, is the model of `crates/nemu-cpu-arm926/src/fxhash.rs`

### Gammu

- Link: https://github.com/gammu/gammu
- Licence: GPL-2.0-or-later
- Copyright: the authors of Gammu
- What: the layout of the message that saves a message centre, in `crates/nemu-family-rap/src/requests.rs`

### Fira Sans

- Link: https://github.com/mozilla/Fira
- Licence: OFL-1.1
- Copyright: Copyright (c) 2012-2015, The Mozilla Foundation and Telefonica S.A.
- What: the font of the app and of the website. The text of the licence is in `app/shared/src/commonMain/composeResources/files/fira_sans_ofl.txt` and `docs/licenses/OFL-1.1-Fira-Sans.txt`

### Fredoka

- Link: https://github.com/hafontia/Fredoka-One
- Licence: OFL-1.1
- Copyright: Copyright 2016 The Fredoka Project Authors
- What: the headings of the app and of the website. The text of the licence is in `app/shared/src/commonMain/composeResources/files/fredoka_ofl.txt` and `docs/licenses/OFL-1.1-Fredoka.txt`

### Material Symbols and Material Design Icons

- Link: https://github.com/google/material-design-icons
- Link: https://github.com/Templarian/MaterialDesign
- Licence: Apache-2.0
- What: the marks of Android, Windows, macOS and Linux on the download page. They are trademarks of their owners

### Liberation Fonts

- Link: https://github.com/liberationfonts/liberation-fonts
- Licence: OFL-1.1
- Copyright: Digitized data copyright (c) 2010 Google Corporation, with Reserved Font Arimo, Tinos and Cousine. Copyright (c) 2012 Red Hat, Inc., with Reserved Font Name Liberation.
- What: outlines of letters and digits on the keys of the 3310, stretched: `docs/design/nhm5.svg`

### Noto Sans

- Link: https://github.com/notofonts/latin-greek-cyrillic
- Licence: OFL-1.1
- Copyright: Copyright 2022 The Noto Project Authors
- What: outlines of letters and digits on the keys of the 3410, stretched: `docs/design/nhm2.svg`

### Nemu logo

- Licence: GPL-3.0-or-later
- Copyright: Davide Depau
- What: the human hand and green mitten shaking hands, `packaging/logo.svg`, `packaging/icon.svg` and `site/public/icon.svg`, and the icons made from them with `packaging/make-icons.py`

### Loak

- Link: https://github.com/loakapp/loak
- Licence: GPL-3.0-or-later
- Copyright: Davide Depau
- What: how the nightly builds are made and published, in `.github/workflows/nightly.yml` and `.github/scripts`; how
  the title bar of the desktop app is a part of its pages, in `app/desktop/src/main/kotlin/eu/depau/nemu/Chrome.kt`

### Nucleus

- Link: https://github.com/NucleusFramework/Nucleus
- Licence: MIT
- What: the windows of the desktop app

## Thanks

No code of these projects is in Nemu. What it knows from them is named where it is used.

### nokia-dct3-re

- Link: https://github.com/bitplane/nokia-dct3-re
- Licence: BSD-3-Clause
- What: its documents on the 3310's family: DSP, radio, CCONT, SIM card reader, settings in the flash

### nokia-dct3-emulator

- Link: https://github.com/djr-747/nokia-dct3-emulator
- Licence: GPL-2.0-only
- What: its documents and measurements on real phones, such as the exact speed of the 3310's timer. Its code was not read

### Taurus

- Link: https://github.com/thorstenduval/Taurus
- Licence: GPL-3.0-or-later
- What: how a Nokia X3-00 works, and with it much of the 2700 classic: start, secure ROM calls, interrupts, sound messages

### ngfxe

- Link: https://github.com/defteame/ngfxe
- Licence: MPL-2.0
- What: phones described as data with evidence for each fact, facts on firmware files, on the 3310 and, before its manual was read, on the 3330 (its record of NHM-6, read 2027-01-01), and the design of its translator

### MAME

- Link: https://github.com/mamedev/mame
- Licence: BSD-3-Clause (the driver `nokia_3310.cpp`)
- What: registers, keys and clocks of the 3310; the place of the 3330's settings, whose ROM set `noki3330` of the same version was compared with Nemu's own (visited 2027-01-01); the 3410's flash chip and screen size, and where its firmware came from: the ROM set `noki3410` of version 0.224. MAD2 decodes 24 address bits: [`src/mame/nokia/nokia_3310.cpp:625`](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp#L625), `map.global_mask(0x00ffffff)`. The 3410 v5.06c battery callback at `0x3B57F8` uses the tagged pointer `0x0312E55C` for RAM at `0x0012E55C`; its animation counter needs the same alias.

### Nokia's service documents

- Link: https://archive.org/download/Nokia_Service_Documents/
- Licence: copyright Nokia, all rights reserved. Nothing of them is in the repository; visited 2027-01-01
- What: facts from the service manual and the schematics for the 3310, 3330, 3350 and 3410: the 3330's memories, chips, display and keys

### MADos

- Link: https://github.com/g3gg0/mados
- Licence: LGPL-2.1
- What: a free operating system for the 3310: the first program that ran on Nemu's 3310, and facts on lights, buzzer and battery; where the keys of the 8210 are

### Project Blacksphere

- Link: https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_050main.htm
- Licence: none stated
- What: maps of the 3310's memory and registers

### nokia-3310-emulator

- Link: https://github.com/bialasik/nokia-3310-emulator
- Licence: none stated
- What: an earlier emulator of the 3310 in Rust, read about at the beginning

### Noks

- Link: https://github.com/jmacato/Noks
- Licence: MIT
- What: an earlier emulator of the 3310, read about at the beginning

### OpenNokia3310

- Link: https://github.com/LakoMoor/OpenNokia3310
- Licence: GPL-3.0
- What: the 3310 in an FPGA, read about at the beginning

### nokia-dct3-esp32-service-tool

- Link: https://github.com/djr-747/nokia-dct3-esp32-service-tool
- Licence: GPL-2.0-only
- What: reads the flash of a real 3310, and documents its check sums

### qembian

- Link: https://github.com/emgfc/qembian
- Licence: MIT (its notes)
- What: its notes on the messages between processor and DSP in Nokia's RAP chips

### EKA2L1

- Link: https://github.com/EKA2L1/EKA2L1
- Licence: GPL-3.0-or-later
- What: Nokia's firmware file format, and an example of how to support many phones

### Linux

- Link: https://github.com/torvalds/linux
- Licence: GPL-2.0-only
- What: names and meaning of registers: the power chips, Bluetooth, USB, memory card, radio

### QEMU

- Link: https://gitlab.com/qemu-project/qemu
- Licence: GPL-2.0
- What: models of older Nokia hardware to compare with, and virtual computers to try the USB cable

### oFono

- Link: https://github.com/DynamicDevices/ofono
- Licence: GPL-2.0
- What: names of the messages between the phone's servers

### Gammu protocol pages

- Link: https://docs.gammu.org/protocol/nokia.html
- Licence: GPL-2.0-or-later
- What: the frame formats of the cable protocols FBUS and MBUS, and what each Nokia message does

### PyUSB

- Link: https://github.com/pyusb/pyusb
- Licence: BSD-3-Clause
- Copyright: Copyright 2009-2017 Wander Lairson Costa, Copyright 2009-2021 PyUSB contributors
- What: the example in the handbook that presses a phone's keys over USB uses it. None of its code is here. Visited 2027-01-02

### gnokii

- Link: https://github.com/pkot/gnokii
- Link: http://web.archive.org/web/20250514184022/https://gnokii.org/docs.shtml (archived, the site is gone)
- Licence: GPL-2.0
- What: the older service-box protocol of the DCT3 phones

### Linux Phonet

- Link: https://docs.kernel.org/networking/phonet.html
- Licence: GPL-2.0 (code), CC-BY-SA (text)
- What: Phonet framing and device addresses, written by the author of the kernel driver

### Wireshark packet-isi

- Link: https://github.com/wireshark/wireshark/blob/master/epan/dissectors/packet-isi.c
- Licence: GPL-2.0-or-later
- What: the public names of the ISI resources. It decodes ISI in Linux cooked captures. Phonet framing itself has no dissector in mainline

### LPCwiki

- Link: https://lpcwiki.miraheze.org/wiki/BB5_platform
- Licence: CC-BY-SA-4.0
- What: early public pages on the BB5 platform structure, cross-checked against Nemu's own readings

### Emulation General wiki

- Link: https://emulation.gametechwiki.com/index.php/Cellphone_emulators
- Licence: the wiki's own terms
- What: the index of phone emulators and their state

### g3gg0's tools

- Link: https://web.archive.org/web/20121205041609/http://www.g3gg0.de/wordpress/projects/g3n0lite/ (archived)
- Link: https://www.g3gg0.de/projects/armada/
- Link: https://github.com/g3gg0/TriX
- Licence: none stated
- What: the patcher, the assembler and the flash analyser of the 3310 scene

### NokiX

- Link: https://sourceforge.net/projects/nokix/
- Link: https://arkadiusz.wahlig.eu/NokiX.html
- Licence: BSD-2, by its author's account
- What: how patching the 3310 firmware has to respect its many versions

### s40homebrew

- Link: https://github.com/s40homebrew/s40
- Licence: MIT
- What: what the Series 40 platform lets a third-party app do

### PJMOR's exporters

- Link: https://github.com/PJMOR/export-dct3-bitmap
- Link: https://github.com/PJMOR/export-dct3-font
- Link: https://pjmor.com/extract-nokia-dct3-system-graphics/
- Licence: none stated
- What: the PPM bitmap and font formats, in code and in words

### AlexD's boot ROM listing

- Link: https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_arm/sub_bootrom.htm (archived)
- Licence: none stated
- What: the annotated DCT3 reset path, published by wumpus on the Blacksphere site

### nokiaport.de

- Link: https://nokiaport.de/RE/?p=ppm
- Licence: none stated
- What: the PPM header and chunk grammar of the DCT3 language packs

### nokia-tuning.net

- Link: https://www.nokia-tuning.net/index.php?s=flashadress
- Licence: none stated
- What: the community flash layout tables of the 3310's firmware versions

### The nokiafree forum

- Link: https://web.archive.org/web/20040904203650/http://nokiafree.org/forums/archive/index.php/t-4791.html (archived)
- Link: https://web.archive.org/web/20041130140326/http://nokiafree.org/forums/archive/index.php/t-36406-howto_calc_3310_ppm_checksum.html (archived)
- Licence: none stated
- What: the checksum methods and the FAID story, worked out by the 2000s scene and re-checked where we could

### RetroHack

- Link: https://retrohack.eu/gsm/nokia-3310-retrohack-firmware/
- Licence: none stated for the page. Its games carry their own licences, named there
- What: release notes of a modern 3310 firmware mod, and what a patched firmware must respect

### Osmocom

- Link: https://osmocom.org
- Licence: GPL-2.0-or-later and AGPL-3.0-or-later
- What: how a GSM network behaves

### Unicorn

- Link: https://github.com/unicorn-engine/unicorn
- Licence: GPL-2.0-only
- What: the behaviour and the numbers of registers that c3emu's processor follows

### Dolphin

- Link: https://github.com/dolphin-emu/dolphin
- Licence: GPL-2.0-or-later
- What: how an emulator uses a real Bluetooth adapter, and how it vibrates a phone

### BlueZ, Bumble and Rootcanal

- Link: https://github.com/bluez/bluez
- Link: https://github.com/google/bumble
- Link: https://github.com/google/rootcanal
- Licence: LGPL-2.1-or-later (BlueZ), Apache-2.0 (the others)
- What: virtual Bluetooth controllers to read and to test with

### SingleStepTests

- Link: https://github.com/SingleStepTests/ARM7TDMI
- Licence: MIT
- What: tests for each instruction of the 3310's processor. They are not in the repository

### simulans

- Link: https://pitsidianak.is/blog/posts/2025-08-25_emulating_aarch64_in_software_using_JIT_compilation.html
- Licence: EUPL-1.2
- What: an example of an emulator that translates with Cranelift

### Nokia's service manual of the 8210

- Link: https://www.manualslib.com/manual/925012/Nokia-Nsm-3.html and https://www.manualslib.com/manual/2181665/Nokia-Nsm-3-Series.html, visited 2027-01-01
- Licence: none stated; Nokia's copyright
- What: the keys, memory and battery of the 8210. Only facts, no drawing or text

### Legacy Portable Computing Wiki

- Link: https://lpcwiki.miraheze.org/wiki/Nokia_8210, visited 2027-01-01
- Licence: CC BY-SA 4.0
- What: which memory chip the 8210 has, and its games. The chip's own facts are from Sharp's data sheet of the LRS1341

### Photographs on Wikimedia Commons

- Link: https://commons.wikimedia.org
- Licence: named for each picture in `docs/design/nhm5.md` and `docs/design/nhm2.md`
- What: Smial, Michael Brandtner, Beamish4, Asimzb, Multicherry, Rtz and BosnaIHercegovinaYT photographed the 3310; Erik Baas, Raimond Spekking, Koefbac and Yxyv the 3410. The skins were measured on their pictures

### Nokia 3330 skin references

- Visited: 2027-01-01
- Nokia, *3310/3330/3410 Service Manual*, approved 2.0, 27 May 2002, pp. 6–8: https://manualmachine.com/nokia/3310/200778-service-manual-level-2-v2/
- Licence: copyright Nokia, all rights reserved; facts only, no drawings copied
- What: the 3330's own cover parts and shared 3310/3330 display assembly and keymat, named in `docs/design/nhm6.md`
- Mobile Phone Museum: https://www.mobilephonemuseum.com/phone-detail/3330
- Licence: no open licence stated; all rights reserved, photographer not named
- What: the silver cover, navy bezel, earpiece and key placement, observed rather than traced
- GSMArena: https://www.gsmarena.com/nokia_3330-239.php and https://www.gsmarena.com/nokia_3330-pictures-239.php
- Licence: copyright GSMArena; official product photograph Nokia/GSMArena, no open licence stated
- What: dimensions and a separate promotional-cover reference, not the silver colour sample
- Shared artwork: Nemu's 3310 geometry, Liberation Sans outlines (OFL-1.1) and the existing public-domain wordmark source; see `docs/design/nhm5.md`

### Nokia 8210 skin references

- Visited: 2027-01-01
- Nokia, *8210 User's guide*, 9352346 issue 4, ©2000, pp. 11–12: https://www.telefonguru.hu/manuals/nokia_8210_en.pdf
- Nokia, *NSM-3 System Module RM7L*, issue 1, December 1999, first schematic preview: https://elektrotanya.com/nokia_8210_nsm-3.pdf/download.html
- Licence: copyright Nokia, all rights reserved; control facts and model identity only, no drawings copied
- Mobile Phone Museum: https://www.mobilephonemuseum.com/phone-detail/nokia-8210
- Licence: no open licence stated; all rights reserved, photographer not named
- What: front proportions and materials of `docs/design/nsm3.svg`, drawn independently
- The Nokia Collection: https://nokiacollection.com/phone/nokia-8210/
- Licence: CC-BY-4.0, photographs credited to The Nokia Collection
- What: blue-cover material and key arrangement cross-check; the pictured operator branding is not reproduced
- GSMArena: https://www.gsmarena.com/nokia_8210-19.php
- Licence: copyright GSMArena, no open licence stated
- What: external dimensions, with uncertainty recorded in `docs/design/nsm3.md`
- Legends: Noto Sans Medium (OFL-1.1); wordmark source as already credited for `nhm5.svg`

### Nokia's service documents of the 5130

- Link: https://archive.org/download/Nokia_Service_Documents/, `5130 xpressmusic RM-495 RM-496.zip`, visited 2027-01-01
- Licence: copyright Nokia, all rights reserved
- What: the chips, pins, keys and battery in `models/rm495.kdl`. Only facts, no drawing or text

### Service documents of the Nokia 5300

- Link: https://archive.org/download/Nokia_Service_Documents/, the schematics RM-174, RM-181 / RM-146, RM-147, version 1.0, and the service manual, level 1 and 2, visited 2027-01-01
- Licence: copyright Nokia, all rights reserved
- What: the chips, pins, keys and battery in `models/rm146.kdl`. Only facts, no drawing or text

### Nokia's service documents of the 5310

- Link: https://archive.org/download/Nokia_Service_Documents/, `5310 xpressmusic RM-303 RM-304.zip`, visited 2027-01-02
- Licence: copyright Nokia, all rights reserved
- What: the chips, pins, keys and battery in `models/rm303.kdl`. Only facts, no drawing or text

### Nokia's service documents of the 6300

- Link: https://archive.org/download/Nokia_Service_Documents/, `6300 6300b RM-217 RM-222.zip`, visited 2027-01-02
- Licence: copyright Nokia, all rights reserved
- What: the chips, pins, keys and battery in `models/rm217.kdl`. Only facts, no drawing or text

### Videos of a real Nokia 5310 that starts

- Toca GabyChannel: https://www.youtube.com/watch?v=Em9JpTsxKfo; danielboyzyt: https://www.youtube.com/watch?v=yJp8NsHIgcY; both visited 2027-01-02
- Licence: copyright of their makers, no open licence stated
- What: how many seconds the steps of the start take, in `docs/re/rm303-notes.md`. Nothing was copied

### tlv320dac33.h of Linux

- Link: https://github.com/torvalds/linux/blob/master/sound/soc/codecs/tlv320dac33.h, visited 2027-01-02
- Licence: GPL-2.0
- What: names and meaning of the registers of the audio converter in the 5310. Facts only, no code was copied

### STMicroelectronics STV0984

- Address: https://www.alldatasheet.com/datasheet-pdf/pdf/130488/STMICROELECTRONICS/STV0984.html (data brief, September 2005)
- Licence: copyright STMicroelectronics, all rights reserved; facts only
- What: what the camera chip D3300 is: a processor between the sensor and the phone
- Visited 2027-01-02

### STMicroelectronics AV5205

- What: the data sheet DM00026637, visited 2027-01-01: the two I2C addresses of a relative of the STW5210, and how its pin CID chooses between them
- Licence: copyright STMicroelectronics, all rights reserved; facts only

### radio-bcm2048.c of Linux

- Link: https://github.com/torvalds/linux/blob/v4.19/drivers/staging/media/bcm2048/radio-bcm2048.c
- Licence: GPL-2.0
- What: names and meaning of the radio's registers, for `crates/nemu-family-rap/src/tuner.rs`. Facts only, no code was copied

### Nokia 5130 XpressMusic skin references

- Visited: 2027-01-01
- GSMArena, review of the 5130: https://www.gsmarena.com/nokia_5130_xpressmusic-review-344p2.php
- Licence: copyright GSMArena, no open licence stated
- LPC wiki, photograph of the front: https://lpcwiki.miraheze.org/wiki/Nokia_5130_XpressMusic
- Licence: none stated for the picture
- What: size, proportions and colours of `docs/design/rm495.svg`, drawn independently

### Nokia 5300 XpressMusic skin references

- Visited: 2027-01-01
- Nokia, *5200/5300 Service Manual Level 1 & 2*, approved 4.0, 24 September 2007, pp. 1, 4, 40–42: https://www.s-manuals.com/phone/nokia_5300
- Nokia, *5300 User's guide*, “Keys and parts”, printed p. 5: https://www.manualslib.com/manual/505184/Nokia-5300.html?page=20
- Licence: copyright Nokia, all rights reserved; facts only, no drawings copied
- What: slider construction, QVGA display and names and placement of the separate power, music, volume and camera keys in `docs/design/rm146.md`
- GSMArena: https://www.gsmarena.com/nokia_5300-pictures-1718.php and https://www.gsmarena.com/nokia_5300-review-117.php
- Licence: copyright GSMArena; official product photograph Nokia/GSMArena, no open licence stated
- What: red/white open-slider proportions, grey open and closed samples, front and side controls; viewed and measured, never traced
- The Nokia Collection: https://nokiacollection.com/phone/nokia-5300/
- Licence: CC-BY-4.0, photographs credited to The Nokia Collection
- What: closed red-cover colours and materials, checked against the press photograph
- Eric Zeman, Phone Scoop, 5 April 2007: https://www.phonescoop.com/articles/article.php?a=118&p=710
- Licence: copyright Phone Factor LLC, all rights reserved
- What: near-frontal closed geometry and the description of blue numeric illumination; no operator branding or screen content reproduced
- Dimensions: https://www.gsmarena.com/nokia_5300-1718.php and https://www.nokiamuseum.net/nokia-5300-xpressmusic---2006
- Licence: no open licence stated; the latter reproduces marketing-style specifications, not an authenticated original Nokia data sheet
- What: the closed 92.4 × 48.2 × 20.7 mm size; open travel and physical glass size remain marked as estimates
- Legends: drawn for Nemu, no font; wordmark source as already credited for `nhm5.svg`

### WAP Forum specifications

- Link: https://www.openmobilealliance.org/specifications/affiliates/wap-forum
- Licence: to be read and implemented, copyright Wireless Application Protocol Forum, Ltd.
- What: WSP (WAP-230), WTP (WAP-224), WBXML (WAP-192), WML (WAP-191) and WBMP (WAP-237), after which the gateway for the 3410 was written: `crates/nemu-host/src/wap.rs` and `wap/`. Two tests use examples from them

### Kannel

- Link: https://www.kannel.org/
- Licence: Kannel Software License 1.0, like Apache-1.1 and not compatible with the GPL
- What: only looked at for how a gateway writes a `$` in a compiled page. No code was taken

### libwbxml

- Link: https://github.com/libwbxml/libwbxml
- Licence: LGPL-2.1-or-later
- What: its `wbxml2xml` read the pages that the gateway makes, as a check. It is not in Nemu

### Nokia 6300 skin references

- Visited: 2027-01-01
- Nokia, *6300 RM-217 / 6300b RM-222 Service Manual Level 1 & 2*, approved 4.0, 12 September 2007: https://www.s-manuals.com/phone/nokia_6300 and https://www.s-manuals.com/pdf/phone/nokia/nokia_6300_rm-217,_6300b_rm-222_service_manual-1,2_v4.0.pdf
- Nokia, *6300b User Guide*, “Keys and parts”, printed p. 10: https://www.fido.ca/cms/pdf/en/userguides/6300_en.pdf
- Licence: copyright Nokia, all rights reserved; assembly and control facts only, no drawings copied
- Mobile Phone Museum: https://www.mobilephonemuseum.com/phone-detail/nokia-6300 and https://static-mpm-optimized.s3.eu-west-2.amazonaws.com/1ab1daed-97ab-4908-a5bc-95dacbcfbd2c_large.png
- Licence: no open licence or photographer stated; all rights reserved
- The Nokia Collection: https://nokiacollection.com/phone/nokia-6300/ and https://nokiacollection.com/img/phones/nokia-6300/886-630.webp
- Licence: photographs credited to The Nokia Collection, CC-BY-4.0 as stated there
- GSMArena: https://www.gsmarena.com/nokia_6300-1800.php
- Licence: copyright GSMArena, no open licence stated
- What: steel/black case, rectangular keypad, framed navigation key and front proportions for the independently drawn `docs/design/rm217.svg`; individual evidence and uncertainties are in `docs/design/rm217.md`
- Legends: Liberation Sans Regular (OFL-1.1); public-domain wordmark source already credited for `nhm5.svg`

### Nokia 5310 XpressMusic skin references

- Visited: 2027-01-02
- Nokia, *5310 Xpress Music RM-303/RM-304 Service Manual Level 1 & 2*, Issue 1 (2007), pp. 1, 6: https://www.s-manuals.com/phone/nokia_5310xm and https://www.s-manuals.com/manuals/phone/nokia/nokia_5310xm_rm-303_rm-304_service_manual-12_v1.pdf
- Nokia, *5310 XpressMusic User Guide*, 9203494 Issue 1, printed p. 13: http://download-support.webapps.microsoft.com/supportFiles/phones/files/guides/Nokia_5310_Xpress_Music_UG_en.pdf
- Nokia, *5310 XpressMusic Data Sheet*, regional edition with planned introduction May 2008, hosted by Mobile Phone Museum: https://cms.mobilephonemuseum.com/assets/3a6e5dc2-d6ac-4705-8b74-169c7e152b9d
- Licence: copyright 2007 Nokia, all rights reserved; assembly, control and specification facts only, no drawings copied
- Mobile Phone Museum: https://www.mobilephonemuseum.com/phone-detail/nokia-5310-xpressmusic and https://static-mpm-optimized.s3.eu-west-2.amazonaws.com/79c21ebc-dd89-4255-b1c7-c29316af310a_large.png
- Licence: no open licence or photographer stated; all rights reserved
- The Nokia Collection: https://nokiacollection.com/phone/nokia-5310-xpressmusic/ and https://nokiacollection.com/img/phones/nokia-5310-xpressmusic/1326-651.webp
- Licence: photographs credited to The Nokia Collection, CC-BY-4.0 as stated there
- GSMArena: https://www.gsmarena.com/nokia_5310_xpressmusic-2087.php
- Licence: copyright GSMArena, no open licence stated
- What: the 2007 phone's black/red case, left-only music controls, square navigation cap and numeric grid for the independently drawn `docs/design/rm303.svg`; evidence, the primary-source display-size choice and uncertainties are in `docs/design/rm303.md`
- Legends and XpressMusic text: Liberation Sans Regular (OFL-1.1); public-domain NOKIA wordmark source already credited for `nhm5.svg`

### LegacyProxy

- Link: https://github.com/zenwheel/legacyproxy
- Licence: MIT
- What: inspiration for the optional page simplifier for old phone browsers. No code was copied

## Hub samples

The bundled files live in `app/shared/src/commonMain/composeResources/files/samples`.

- Pictures: twelve monochrome drawings and six colour drawings made for Nemu, under GPL-3.0-or-later like the app. The monochrome ones have 72 x 28 dots, the colour ones are SVGs that the build draws.
- Tones: short arrangements of public-domain melodies, entered for Nemu as RTTTL, one in a line of `tones.txt`. Each fits the composer of a 3310: 50 notes, octaves 5 to 7. No recordings are included.
  - Ode to Joy: Beethoven, Symphony No. 9, 1824.
  - Fur Elise: Beethoven, WoO 59, 1810, first published in 1867.
  - Jingle Bells: James Lord Pierpont, 1857.
  - Greensleeves: traditional English song, 16th century.
  - Turkish March: Mozart, Piano Sonata No. 11, first published in 1784.
  - William Tell: Rossini, overture, 1829.
  - Happy Birthday: the melody of Good Morning to All, Patty and Mildred J. Hill, 1893.
  - Auld Lang Syne: traditional Scottish song, this melody published in 1799.

## Libraries

The Rust crates and their licences are in the metadata of Cargo: `cargo metadata --locked`. The app also uses
Kotlin, Compose Multiplatform, kotlinx.serialization and AndroidX, all Apache-2.0. The Gradle wrapper
in `app/gradle/wrapper` is Apache-2.0 as well.
