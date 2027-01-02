# Which phone is which generation

After this page you know which hardware generation each classic Nokia phone belongs to, which chips and software it runs, and what an emulator would meet that is new in each of the phones that followed the two this handbook covers in depth (the 3310 and the 2700 classic). Hearsay is named as such: single-source claims carry an [M] and a flag.

Nokia never published one clean map of its platforms. The names below are the community's own work, worked out over two decades of modding, and the evidence for each row is named inline. The generation names group phones by their firmware's packaging and their baseband silicon [H: LPCwiki's [platform pages](https://lpcwiki.miraheze.org/wiki/Finding_specs_for_Nokia_phones) and ngfxe's product catalog, which files a phone by its firmware's image platform]. Two useful sources for identifying any phone are the type code on the label under the battery (NHM-5 for a 3310, RM-561 for a 2700 classic) and the ngfxe catalog, which names chips and clock rates with a source for every fact ([defteame](https://github.com/defteame/ngfxe), MPL-2.0, visited 2027-01-01).

## The one table

| Phone | Year | Generation | Main silicon | Processor | Display | Java | Storage |
|---|---|---|---|---|---|---|---|
| 3210, 3310, 3330, 3410, 8210, 8850 | 1999–2002 | DCT3 | MAD2 + CCONT, COBBA, HAGAR; DSP Lead (TI C54x) | ARM7TDMI, 13 MHz, big-endian [H] | 84 × 48 mono, PCD8544-class [M: emulator convention; the service manual does not name the chip] | none, except 3410: MIDP 1.0 [H] | NOR flash, settings in flash; no card |
| 8310, 3100, 3220, 5140, 6100, 6220 | 2001–2004 | DCT4 (UPP) | UPP + UEM, Lead3 DSP (TI C55x) | ARM7TDMI, big-endian [H: ngfxe] | 84 × 48 mono to 128 × 128 colour [H] | MIDP 1.0 [M] | NOR flash; some with MMC |
| 6230 | 2004 | DCT4 (TIKU) | TIKUEDGE 1.1, two Lead3 DSPs, UEME [H: ngfxe catalog `6230-rh12`, tag [C:fw]] | TI925T (ARM9, ARMv4T) with MMU [C:fw] | 128 × 128, 65,536 colours [H] | MIDP 2.0 [H: ngfxe] | NOR 8 MB + MMC under the battery |
| 6600, 7610 | 2003–2004 | DCT4 (WD2) with Symbian | UPP_WD2 v3.2E one-node (MCU, Lead3 DSP and control logic in one die), UEMK [H: ngfxe `6600-nhl10` and `7610-rh51`, tag [C:fw]. The 9500 Communicator is the two-node OMAP1510 one [H: ngfxe `9500-ra2`]] | TI915T (ARMv4T) measured by the main id register on a 7610 [C:fw via ngfxe, which refutes the ARM926EJ-S guess] | 176 × 208 colour [M] | MIDP 2.0 + Symbian .sis [H: ngfxe] | MMC |
| 6300 | 2007 | BB5 (RAPGSM) | RAPGSM v1.1 + Retu/Tahvo + DSP partition [H: ngfxe catalog `6300-rm217`] | ARM926-class at "235 MHz, ARM9" [M: Wikipedia, one voice in a conflict; the service manual does not state the core, see ngfxe `6300-rm217` arm_core] | 240 × 320, 16 M colours [M] | MIDP 2.0, CLDC 1.1 [H: ngfxe] | NOR (~7 MB user) + microSD to 2 GB |
| 5310 XpressMusic | 2007 | BB5 (RAP3GS or RAPS v3.01) | RAP3GS v23.1 by the key table, RAPS_V3.01 on the schematic [M ngfxe, conflict kept] | ARM926-class [M by images] | 240 × 320, 16 M colours [M] | MIDP 2.1, CLDC 1.1 [H: ngfxe] | microSDHC to 32 GB [H] |
| 2700 classic | 2009 | BB5 (RAPS v3.03) | RAPS_V3.03-PA + AVILMA/BETTY [H: ngfxe, service manual; LPCwiki instead says RAPGSM: conflict kept] | ARM926-class at 203 to 235 MHz [M: sources disagree] | 240 × 320, 262k [H: ngfxe] | MIDP 2.1, CLDC 1.1 [H: ngfxe] | 512 Mbit NOR + 256 Mbit DRAM, no NAND [H] |
| 5130 XpressMusic | 2009 | BB5 (RAPS v3.03) | RAPS_V3.03-PA, board family of the 2700c [H: ngfxe] | "234 MHz ARM9" [M: ngfxe, key table] | 240 × 320, 262k [H] | MIDP 2.1, CLDC 1.1 [H] | microSDHC to 8 GB [ngfxe [C:fw]] |
| X3-00 | 2010 | BB5 (RAPS2) | RAPS2 v4.1 + PEARL + MuxOneNAND [H: Taurus docs, from the RM-540 schematic] | ARM926EJ-S at 299.52 MHz [H: Taurus, HW config record] | 240 × 320 QVGA, DMA-fed [H: Taurus] | MIDP 2.1 [M] | MuxOneNAND + FAT16 content image [H: Taurus] |
| C3-00 | 2010 | BB5 container (Broadcom) | BCM21351 single chip + BCM59036 PMU [H: ngfxe, service manual] | integrated ARM9 at 208 MHz [H: ngfxe [C:fw]] | 320 × 240 landscape [M] | MIDP 2.1, CLDC 1.1 [H: ngfxe] | ~55 MB user + microSD to 8 GB [M] |
| C3-01 | 2010 | BB5 (RAPU "RapuYama") | RapuYama v1.13 [H: ngfxe, key table] | ARM11-class [M: ngfxe, by the images: writes the ARM11 remap registers] | 240 × 320 + touch [M] | MIDP 2.1 [M] | NAND combo + microSD to 32 GB |
| Asha 311 | 2012 | Asha platform / Series 40 full touch | Samsung K5W2G1GACT "AP50" single chip [M: Wikipedia, single source; hearsay] | ARM11 at 1 GHz [M: Wikipedia; hearsay: no second source found] | 400 × 240 capacitive multi-touch [M: GSMArena, single source] | MIDP-based Java apps [M] | 256 MB NAND combo + microSD [M] |

Every row of this table that names silicon comes from the ngfxe product catalog or from a named emulator's docs, with the tag the catalog itself carries. Where two sources disagree, both readings are kept and the conflict is named. The full catalog, with 470 product types, is the place to check any phone not listed here.

## The generations in short

### DCT3, 1998 to 2002

One baseband chip, the MAD2, holds an ARM7TDMI running the whole phone and a Texas Instruments C54x "Lead" DSP running the radio's layer 1. Around it: CCONT for power and the SIM, COBBA for audio, HAGAR for the radio. The flash is plain NOR with no encryption, and the phone's settings live in the flash, guarded by checksums and one secret 12-byte value, the FAID. This is the generation of the 3310, the 3410 (which added MIDP 1.0 Java [H: Nokia's own 2002 interim report naming "the Nokia 3410 with Java"]), the 3330 (a 3310 with WAP) and the 8210 [H]. The [DCT3 chapter list](README.md) covers it in depth.

### DCT4, 2001 to 2005

The UPP line: an ARM7TDMI with a Lead3 (early C55x) DSP, and later variants with ARM9-class application processors. The 6230 runs on TI's TIKU chip with two Lead3 DSPs and Bluetooth built in. Symbian phones came in this packaging too: the one-node 6600 and 7610 keep MCU, DSP and control logic in one UPP_WD2 die, and only the 9500 Communicator adds an OMAP1510 as a second node [H: ngfxe]. Firmware images gained a scramble, then real checks: DCT4+ added SHA-1 and ROM checks ([PoC or GTFO, issue 3, article 7](https://mcfp.felk.cvut.cz/publicDatasets/pocorgtfo/contents/articles/03-07.pdf), visited 2027-01-01) [H]. The ngfxe emulator runs 16 of these phones today with their real DSP code [H: ngfxe README].

### BB5, 2004 to about 2012

The RAP line of baseband chips: ARM926- or ARM11-class cores with an MMU, a DSP whose program is a flash partition of its own, secure boot services in a ROM that is in no firmware file, and NOR or OneNAND flash partitioned by a table of contents. The 2700 classic (RAPS), the 6300 (RAPGSM with Retu and Tahvo companions) and the X3-00 (RAPS2) are all here, running Series 40. The two-node members put an application processor beside: OMAP or Nomadik, running Symbian [H: ngfxe `bb5/README.md`]. Late members left the RAP line: the Broadcom BCM21351 single chip of the C3-00 family arrived in BB5's containers, with no DSP partition [H: ngfxe]. The [BB5 chapter list](README.md) covers this generation in depth.

There is no public name for the kernel inside a Series 40 phone. Nokia's own packaging calls the main firmware partition MCUSW, and this handbook follows that: we say MCUSW and "the kernel" [M: the name is Nokia's own, from the firmware's partition table. No kernel name appears in any public source]. Names sometimes heard, like EKA, belong to Symbian's kernels and do not apply here [I].

### Series 40 and after

"Series 40" is the software platform (the user interface and applications) that ran on DCT4's later BB5-ready members and then BB5, not a hardware generation [H: [Wikipedia](https://en.wikipedia.org/wiki/Series_40) and the ngfxe catalog, both visited 2027-01-01. Both rest on Nokia's own wording]. From Series 40 3rd Edition (the 6300 era) the platform gained MIDP 2.0 and memory cards. After 2012 Nokia replaced it in this class with the Asha platform, a Series 40-derived full-touch software stack on single-chip silicon like the Asha 311's AP50 [M: single-source hearsay for the chip. See the table].

## What an emulator meets that is new, phone by phone

The two covered phones in depth are the 3310 and the 2700 classic. Here is what changes, in rough order of difficulty, for the phones that come next:

- **3330 and 8210 (DCT3).** Nearly the covered 3310 [H: same MAD2/CCONT family in the ngfxe catalog]. The 3330 adds a WAP stack and a different layout. The 8210 is a smaller ROM5/ROM6 board with its own flash and vibration wiring [H: djr's emulator runs both from the same core as the 3310]. An emulator of the 3310 meets no new silicon, only firmware layout and resource differences.
- **6230 (DCT4, TIKU).** New: an ARM9 with an MMU instead of the ARM7, two DSPs reached through separate MDI and MADI mailboxes, Bluetooth, and an MMC card under the battery [H: ngfxe `6230-rh12`]. The emulation model of "one CPU and a co-processor" must become "one CPU and two service-addressable DSPs".
- **6300 (BB5, RAPGSM).** New relative to the 2700 classic: the Retu and Tahvo power chips instead of AVILMA and BETTY (same CBUS protocol, different register sets), an integrated camera accelerator (STV0984N, called D3300), microSD as a first-class feature, and the MIDP 2.0 Java environment [H: ngfxe `6300-rm217`. lori47's research harness stops at its I2C hardware-ID check, a sign of how central the companion chips are [M]].
- **5310 and 5130 XpressMusic (BB5, RAP3GS/RAPS).** New: the RAPS v3 silicon line the 2700c has (so nearly covered already), with MIDP 2.1, a music-first audio chain with a FIFO-buffered stereo DAC, and microSDHC [H: ngfxe]. The 5310's catalog sheet keeps a conflict: its key-components table says RAP3GS v23.1, its schematic says RAPS v3.01 [M]: an emulator must identify the die at runtime, as the firmware's ASIC-id checks do.
- **C3-00 (Broadcom single chip).** New: the whole baseband, radio included, is one Broadcom die with an integrated ARM9 and no DSP partition [H: ngfxe. c3emu boots it]. The keypad is a full QWERTY matrix. The BB5 boot chain's RAP assumptions end here: the boot model is different enough that c3emu is its own project, not a RAP emulator derivative [H: c3emu and lori47 are separate codebases].
- **C3-01 (RAPU).** New: an ARM11-class core with performance-monitor and remap registers, a touch controller on I2C, USB through a ULPI transceiver, and WLAN on SPI beside the modem [M: ngfxe `c3-01-rm640`, tags as cited there]. The first covered-relevant phone whose touch screen the emulator must feed.
- **Asha 311 (Asha platform).** New: a full-touch, capacitive UI on a 1 GHz-class single chip, with no public map of the hardware. The chip naming rests on one source (Wikipedia's "Samsung K5W2G1GACT, the AP50, at 1 GHz", ARM11) [M, hearsay: not confirmed in any service manual we could read. vrm24's photo review shows the motherboard but names no chip we could verify]. A would-be emulator starts from nothing public: no emulator exists for it, no service docs are archived here, and even the SoC identity needs a first-hand source [I]. A service manual (RM-714 L1/L2) exists and names the display size. The L3/L4 documents would name the silicon, and none is public [I: how to find out].

## Sources and thanks

- **defteame and contributors**, the [ngfxe product catalog](https://github.com/defteame/ngfxe/tree/main/src/product-catalog/data) (MPL-2.0, visited 2027-01-01): nearly every silicon fact in the table above, each with the service-manual page and the evidence tag it rests on. Its own conflict notes (5310, 2700c clock, 6300 core) are named above as conflicts rather than resolved.
- **Thorsten Duval and contributors**, [Taurus](https://github.com/thorstenduval/Taurus) (GPL-3.0-or-later, only its docs read, visited 2027-01-01): the X3-00's SoC, clock, boot chain, MCUSW naming and MMU facts.
- **djr-747**, [nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) (GPL-2.0, only its docs read, visited 2027-01-01): which DCT3 models share the 3310's hardware (3330, 8210 and more run on one core), and the model-by-model ROM families.
- **Aleph Yod / lori47**, [nokia-series40-emulator](https://github.com/lori47/nokia-series40-emulator) (GPL-3.0-or-later, docs read, visited 2027-01-01): the 6300 hardware-ID check, the 2700c's state, per-chip status of the BB5 research.
- **Pablo Androetto / androettop**, [c3emu](https://github.com/androettop/c3emu) (GPL-3.0-or-later, docs read, visited 2027-01-01): the C3-00's Broadcom chip and what a single-chip BB5 phone needs.
- **LPCwiki community**, the [platform pages](https://lpcwiki.miraheze.org/wiki/Finding_specs_for_Nokia_phones) (CC-BY-SA 4.0, visited 2027-01-01): what DCT3, DCT4 and BB5 mean as the community uses the names.
- **Wikipedia** ([Series 40](https://en.wikipedia.org/wiki/Series_40), [Nokia Asha 311](https://en.wikipedia.org/wiki/Nokia_Asha_311), [Nokia 6300](https://en.wikipedia.org/wiki/Nokia_6300), visited 2027-01-01): release years, the Asha 311's chip claim (kept as hearsay), and the 6300's clock claim (kept as one voice in a conflict).
- **GSMArena**, the [Asha 311 specifications](https://www.gsmarena.com/nokia_asha_311-4802.php) (visited 2027-01-01): display type and camera facts, single source.
- **The PoC or GTFO authors**, [issue 3, article 7](https://mcfp.felk.cvut.cz/publicDatasets/pocorgtfo/contents/articles/03-07.pdf) (its own free-copy terms, visited 2027-01-01): DCT4+ firmware protection facts.
