# Prior art: emulating Nokia DCT3 phones and running real 3310 firmware

Compiled 2026-12-26 from web reading only; no code was run.

- **Confidence:** **H** = I read the primary source. **M** = secondary source, self-reported claim, or old forum testimony. **L** = search snippet or inference.
- "How far it got" is always the project's own claim. I did not test any emulator.

## 1. Executive summary

- **⚠ The second target's type code looks wrong.** The Nokia 2700 classic is **RM-561** (BB5, RAPGSM, announced Jan 2009). **RM-409 is the Nokia 5320 XpressMusic.** Any firmware search on RM-409 finds the wrong phone.
- **3310 firmware emulation is already solved in the open.** `djr-747/nokia-dct3-emulator` (C, GPL-2.0, from July 2026, very active) boots unmodified 3310 v5.79. It has menus, sound, SIM, network registration, calls and SMS on an emulated GSM cell. It covers 29 handset profiles and has native, browser and one Android front end.
- **At least five more independent efforts run 3310 firmware:**
  - Noks (C#, MIT)
  - bialasik (**Rust**, stalled at PIN entry)
  - bitplane (MAME overlay, best hardware documentation)
  - upstream MAME (not working)
  - OpenNokia3310 (FPGA)
- **The public wave started around May–July 2026.** Two older attempts are known:
  - Peter Hanzel's 5110 simulator (by 2004), which reached the SIM error message. No code was found.
  - The MAME driver, which is still flagged not working.
- **The 2700 classic has prior art, but only partial.** `lori47/nokia-series40-emulator` (Rust and Python, GPL-3.0) gets RM-561 firmware to the set-date/time screen in a Unicorn test harness. It does not reach the home screen.
- **Closest Rust/licence matches for nemu:**
  - `defteame/ngfxe`: Rust, MPL-2.0, DCT4, includes an mGBA-derived ARM7TDMI core and reads DCT3 firmware packages.
  - `androettop/c3emu`: Rust, GPL-3.0, Series 40 on C3-00.
- **3310 flash has checksums, not signatures or encryption.** The algorithms are recoverable from 2002–2003 forum threads (§2.5).
- **Recurring blockers:** the DSP handshake and mask ROM, the "CONTACT SERVICE" self-tests, FAID/EEPROM consistency, and network registration.
- **No takedown by Nokia or HMD was found** against an emulator or DCT3 firmware archive. Several sites host the firmware openly.

## 2. Findings

### 2.1 Emulators that run DCT3 firmware

| Project | Who / dates | Language, licence | Approach | Furthest point | Status |
|---|---|---|---|---|---|
| [djr-747/nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) | djr-747; 2026-07-09 → 2026-12-21; 116★ | C; GPL-2.0 + OpenSSL exception; mGBA core MPL-2.0 | mGBA ARM7TDMI made big-endian; own MAD2, CCONT, PCD8544, SIM, EEPROM, flash; DSP high-level by default or real C54x ROM | Calls with speech, SMS, WAP, FBUS/MBUS (Gammu works), 3410 Java | Active |
| [jmacato/Noks](https://github.com/jmacato/Noks) | Jumar Macato; 2026-07-19 → 2026-09-09; 40★ | C#/.NET 10, Avalonia; **MIT** | Own ARM7TDMI, MAD2, SIM and GSM stack; 3310 only | Desktop, CLI, [browser build](https://noks.vercel.app/); peer-to-peer calls and messages | No push since September |
| [bialasik/nokia-3310-emulator](https://github.com/bialasik/nokia-3310-emulator) | Marcin Selerowski with Claude Code; notes from 2026-05-31, last push 2026-06-19; 6★ | **Rust**; no repo-wide licence seen; CPU crate from rustboyadvance-ng (MIT) | Full-system, HLE stubs behind environment flags | v6.39 to boot animation and PIN entry; keypad, buzzer, DTMF | Stopped: no DSP layer 1 or network |
| [bitplane/nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) | Gareth Davidson; 2026-06-28 → 2026-12-25; 7★ | Python + C++ MAME overlay; licence "Other" | MAME driver, analysis scripts, clean-room C54x; AI-agent driven | 3310 v6.39 interactive, registers, calls, SMS on a lab cell using a borrowed 8210 ROM6 | Active |
| [MAME `nokia_3310.cpp`](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) | Sandro Ronco | C++; BSD-3-Clause | 12 DCT3 models, no DSP emulation | Flagged `NOT_WORKING`, `NO_SOUND`; DSP/boot ROMs `NO_DUMP` | Maintenance commits only |
| [LakoMoor/OpenNokia3310](https://github.com/LakoMoor/OpenNokia3310) | 2026-10-22 → 10-29 | SystemVerilog; GPL-3.0 | FPGA (Tang Nano 20K) | v5.79 and v6.39 booted, Phonebook/Settings over HDMI; repeat boots unreliable, no radio | Quiet since |
| [tayga16/esp32-dct3](https://github.com/tayga16/esp32-dct3) | 2026-11-08, one commit | C/C++; MIT + MPL-2.0 core | Port of djr's core to ESP32-S3 | 3310, OLED, PWM sound, network off | One-off |
| Hanzel 5110 simulator | Peter Hanzel, before Aug 2004 | Unknown | Unknown | "came just up to the SIM error message" | Lost |

Confidence is **H** for all rows except Hanzel (**M**).

**Extra detail on djr's emulator** (**H** unless noted)
- It ships 29 handset profiles. The reference 3310 firmware is NHM-5 v5.79.
- The native build is tested on Linux. macOS is untested at runtime, and Windows goes through WSL2.
- Timing is approximate: about 2.7 cycles per instruction at 13 MHz.
- **[Android front end](https://github.com/djr-747/nokia-dct3-emulator/blob/main/android/README.md):** contributed by Henri Lavikainen, 3410 only, JNI over the C core. It reached about 41–44% of real time on an HMD Terra M.
- Key docs in the [docs folder](https://github.com/djr-747/nokia-dct3-emulator/tree/main/docs): `architecture-3310.md`, `MODELS.md`, `factory-eeprom.md`, `fbus-uart.md`, `mbus.md`, `forensics-toolkit.md`.
- The repo bundles ten I²C EEPROM templates and 140 bytes of 5210 audio defaults, but no firmware: [asset notices](https://raw.githubusercontent.com/djr-747/nokia-dct3-emulator/main/ASSET-NOTICES.md).
- Four forks (bisaalz007, merojjddin-glitch, merojjddin51-png, e78744321-cmd) look like plain copies (**M**).

**Sibling repos by djr-747** (**H**)
- [ESP32 service tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool): dumps and writes real phones, imports FIASCO packages, checks and repairs checksums and FAID. GPL-2.0, active.
- [DSP bench](https://github.com/djr-747/nokia-dct3-dsp-bench): single-steps a real phone's DSP and reads its ROM. GPL-2.0.
- [ROM6 study](https://github.com/djr-747/nokia-rom6-decomp-preservation): clean-room C54x work; no licence seen.
- [Call/SMS relay](https://github.com/djr-747/nokia-dct3-relay).

**Evidence for the older attempts**
- g3gg0 describes the Hanzel simulator in Aug 2004: [archived thread](https://web.archive.org/web/20050116211508/http://www.nokiafree.org/forums/archive/index.php/t-66916-emulating_flash_files.html) (**M**).
- A Dec 2004 Polish post independently recalls a 5110 emulator project with display and program tracing: [elektroda](https://www.elektroda.pl/rtvforum/topic214305.html) (**M**).
- A Nov 2006 reply says no 3310 firmware emulator exists: [elektroda](https://www.elektroda.pl/rtvforum/topic632931.html) (**M**).
- MAME's request issue dates from 2018 and later mentions a bounty for the 3395: [#3810](https://github.com/mamedev/mame/issues/3810) (**H**). It also notes that Nokia's 3330/6210/7110 simulators are ported phone software, not hardware emulation.

**Not firmware emulators, or not inspected** (**L**)
- Nikendo/CellPhone, giovannimontanucci/nokiaemulator.github.io, shampuan/NOKIA3310-IMAGES-for-EMULATOR, divkarakshay/Nokia3310Emulator
- shuklasudhanshu694-png/nokia3310-emulator, cuplizzz/DCT3-NOKIA

### 2.2 Where others got stuck

| Blocker | Detail | Source | Conf. |
|---|---|---|---|
| DSP handshake | The MCU waits on shared-RAM words at 0x100FE / 0x10002; without a DSP reply, boot stops | bialasik `docs/bringup-notes.md` | H |
| DSP mask ROM | ROM6 is used by the 3310; ROM4 by the 5110/6110/3210/7110. MAME lists them as undumped | djr README, MAME driver | H |
| CONTACT SERVICE | Self-test gates: CCONT register 0x0E bit 0, EEPROM checksums, DSP service drain | [djr issue #4](https://github.com/djr-747/nokia-dct3-emulator/issues/4) | H |
| FAID / identity | EEPROM must match the flash checksum and phone identity | §2.5 | H |
| Per-phone calibration | Factory EEPROM/PMM differs per product and unit | bitplane `model_coverage.md` | H |
| Network | Idle and menu behaviour depends on layer-1 replies | bialasik, djr | H |

### 2.3 Other Nokia firmware emulators

**BB5 / Series 40 (relevant to the 2700 classic)**
- **[lori47/nokia-series40-emulator](https://github.com/lori47/nokia-series40-emulator)**: c3emu fork, Rust plus Android app with an ARM→AArch64 JIT, GPL-3.0-or-later, published 2026-12-20 (**H**).
  - The X2-01 (RM-709) boots to the home screen on desktop and Android.
  - The **2700 (RM-561)** reaches the date/time screen in a Python/Unicorn harness. There is no home screen, keypad proof or APK. The project rates it about 90% modelled itself (**M**).
  - Its [RM-561 boot report](https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/docs/reports/rm561-boot-attempt.md) (about 4,000 lines) covers flash layout, entry point 0xF01003D0, MMU table, interrupt controller, timers, DSP mailbox, LCD and the secure-call gate.
- **[androettop/c3emu](https://github.com/androettop/c3emu)**: Rust, GPL-3.0, 2026-10-02 → 10-03. The C3-00 (RM-614) boots to home with menus, apps and sound; no SIM or network. About 100 MIPS against a 208 MHz real CPU (**H**).
- **[torxantenna/nokia-bb5-emulator](https://github.com/torxantenna/nokia-bb5-emulator)**: README only (**H**).
- The [Emulation General Wiki](https://emulation.gametechwiki.com/index.php/Cellphone_emulators) reported no verified general BB5 emulator as of Nov 2026 (**M**).

**DCT4**
- **[defteame/ngfxe](https://github.com/defteame/ngfxe)**: Rust, MPL-2.0, active (**H**).
  - Runs 11 phones: 6220, 6610i, 3220, 5140, 7250i, 3100, 8310, 6020, 1600, 2300 and 1100. They have calls and SMS, plus data, Java and camera on the models that had them.
  - Default mode runs the phone's own DSP code.
  - 6230 (TIKU), 6600 and 7610 (WD2) are in progress; BB5 is planned.
  - Browser and Windows only. See [known limitations](https://raw.githubusercontent.com/defteame/ngfxe/main/docs/reference/known-limitations.md).
- **[sp00nznet/nokia-recomp](https://github.com/sp00nznet/nokia-recomp)**: static recompiler for the 6100, MIT; no boot yet (**H**).
- **[Nokia 3100 in the browser](https://nokia3100-wasm-dev.vercel.app/)**: QEMU-based, closed source; the wiki alleges stolen QEMU code (**M**).
- **[aryanazizkhani-new/nokia-1600-test](https://github.com/aryanazizkhani-new/nokia-1600-test)**: only firmware files and an empty README (**H**).

**Low-end and other platforms**
- **Nokia 1100:** covered by ngfxe. **Nokia 1280:** no emulator found.
- [rohit746/nokia105-emu](https://github.com/rohit746/nokia105-emu): Python + Unicorn, MIT. The Nokia 105 TA-1423 boots to a usable UI (**H**).
- [emgfc/qembian](https://github.com/emgfc/qembian): QEMU for Symbian phones, with native Android hosting and an ARM32→arm64 translator (**H**). [iVledno/NokiaEMU](https://github.com/iVledno/NokiaEMU) is a Windows front end for it. [vytska69/nokia-emu](https://github.com/vytska69/nokia-emu) targets the C5-00.
- [pmb887x-emu](https://github.com/siemens-mobile-hacks/pmb887x-emu): QEMU-based, GPL-2.0, Siemens/BenQ/LG; self-described early alpha (**H**).
- [bbaranoff/qosmo](https://github.com/bbaranoff/qosmo): QEMU for the TI Calypso baseband, able to run TI's mask ROM on an emulated C54x (**H**).

### 2.4 Firmware studies and modifications

**Main bodies of knowledge**

| Source | What it offers | Conf. |
|---|---|---|
| [Project Blacksphere (archived)](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_050main.htm), by wumpus, last updated Feb 2005 | 331x memory and I/O maps, interrupts, timers, serial, DSP interface, FBUS/MBUS, annotated boot ROM. Lists SIM interface and GSM stack as unfinished | H |
| [bitplane docs](https://github.com/bitplane/nokia-dct3-re/tree/master/docs) | `hardware_atlas.md`, `mad2_fidelity.md`, `ccont_subsystem.md`, `rom6_dsp_bringup.md` | H |
| MAME driver | MAD2 and CCONT register names; register 0x1B = vibrator, 0x1C/0x1E = buzzer | H |
| [NokiX](https://sourceforge.net/projects/nokix/) | Firmware patcher and SDK; its LOCATE macros hold byte patterns for firmware functions across versions | H |
| [Archived nokiafree developer forum](https://web.archive.org/web/20041210152039/http://www.nokiafree.org/forums/archive/index.php/f-27.html) | Index of about 400 threads; many are individually archived | H |

**People and tools**
- **NokiX** was written by Arkadiusz Wahlig [Yak] as a successor to g3n0lite. It uses REXX scripts plus GCC/binutils. He says [he no longer develops it](https://arkadiusz.wahlig.eu/NokiX.html) (**H**). djr's README instead credits Vitaly Nevzorov (2002) as original author and Yak from 2005; the two accounts conflict (**M**).
- **MADos** ([mirror](https://github.com/g3gg0/mados)) is an open replacement OS by g3gg0, krisha and others, LGPL-2.1. It drives LCD, keypad, power chip, vibration and buzzer, but has no GSM. bialasik used it as a test image (**H**).
- **g3n0lite** and **ARMada** (Thumb/ARM assembler) are by g3gg0: [g3n0lite](https://web.archive.org/web/20121205041609/http://www.g3gg0.de/wordpress/projects/g3n0lite/), [ARMada](https://www.g3gg0.de/projects/armada/) (**H**).
- **[TriX](https://github.com/g3gg0/TriX)** by g3gg0 is a flash-file analysis tool; no licence seen (**H**).
- **Hanzel's 5110 v5.24 source listing** (Apr 2003) assembled to a byte-identical image. The [announcement](https://web.archive.org/web/20041130141444/http://nokiafree.org/forums/archive/index.php/t-22111-Nokia_5110_dissasembled_source.html) survives; the download host looks dead (**H** for the thread, **L** for the host).
- **Flashing tools of the era:** Rolis, Dejan, KNOK, WinTesla, PPM Manager, nFree (**M**).
- **Resource extractors:** [export-dct3-bitmap](https://github.com/PJMOR/export-dct3-bitmap), [export-dct3-font](https://github.com/PJMOR/export-dct3-font), [dct3-font-explorer](https://github.com/x2nie/dct3-font-explorer), with a [bitmap format write-up](https://pjmor.com/extract-nokia-dct3-system-graphics/) (**H**).
- **Protocols and traces:** gnokii, Gammu, [osmocom/dct3-gsmtap](https://github.com/osmocom/dct3-gsmtap) (**H**).

### 2.5 3310 image layout, checksums, encryption

**Layout** (2 MB flash mapped at 0x200000; boot ROM jumps to 0x200040). Source: [nokia-tuning.net](https://www.nokia-tuning.net/index.php?s=flashadress), consistent with [mastrogippo](https://www.mastrogippo.it/2014/12/nokia-3310-firmware-hacking/) (**H**).

| Firmware version | MCU (code) | PPM (language/resources) | EEPROM area |
|---|---|---|---|
| below 03.24 | 0x200000–0x31FFFF | 0x320000–0x3CFFFF | 0x3D0000–0x3FFFFF |
| 04.06 and later | to 0x32FFFF | from 0x330000 | same |
| 05.47 and later | to 0x33FFFF | 0x340000–0x3CFFFF | same |

PPM holds up to eight blocks: version, GSM code version, fonts, text, language index, tones, network codes and language packs (**H**, thread below).

**Checksums.** Sources: [FAID and checksum thread, 2002](https://web.archive.org/web/20040904203650/http://nokiafree.org/forums/archive/index.php/t-4791.html) and [PPM checksum thread, 2003](https://web.archive.org/web/20041130140326/http://nokiafree.org/forums/archive/index.php/t-36406-howto_calc_3310_ppm_checksum.html). The descriptions are contemporaneous scene knowledge (**M**); the poster confirmed the PPM one worked.

| Check | Method | Stored at |
|---|---|---|
| MCU | 16-bit sum from offset 0x24 to end of MCU | Offset 0x22, repeated at end of PPM − 6 |
| Each PPM block | 32-bit **big-endian** sum, excluding the checksum itself | Start of each block |
| Flash check | XOR-style calculation on 2 bytes per 0x20, from 0x40 to end of PPM, then XOR with a constant; some versions use another variant | Last 4 bytes of MCU+PPM |
| FAID | 12 bytes derived from the 13-byte phone ID (MSID) and the flash check | EEPROM, written over MBUS |

- wumpus reported that the **DSP** computes the flash check from data the MCU feeds through shared RAM. A high-level DSP replacement would need to answer that (**M**; the second sentence is inference).
- **Encryption:** none found on DCT3 images. DCT4 added a keyless scramble, implemented openly as DCT4Crypt. DCT4+ added SHA-1 and ROM checks: [PoC\|\|GTFO 3:7](https://mcfp.felk.cvut.cz/publicDatasets/pocorgtfo/contents/articles/03-07.pdf) (**H**).

### 2.6 Firmware dumps in circulation

**Formats:** raw `.fls` (MCU+PPM, or the full 2 MB), EEPROM/PMM images, and WinTesla/FIASCO packages such as `nhm5ny06.390`.

- [archive.org Nokia_DCT3_firmwares](https://archive.org/download/Nokia_DCT3_firmwares): many 3310 installers, including 5.79 and 6.39 (**H**, listing).
- [cosconor.fr full backups](https://cosconor.fr/GSM/Nokia/Netmonitor/DCT-3/Nokia%203310/Flash%20Files/My%20phones%20original%20FuBu/): full 2 MB dumps of 3310 v5.79 and v4.18. Filenames match those used by djr and Noks (**H**).
- [UnlockMe downloads](https://www.unlockme.co.uk/downloads/): historic links only; the page says the files have not been recovered (**H**).
- **Reference hashes in MAME** (**H**):

| File | CRC32 |
|---|---|
| `3310 nr1 v5.79.fls` | `26b4f0df` (SHA-1 `649de05ed88205a080693b918cd1295ac691dff1`) |
| `3310_607_ppm_c.fls` | `5743f6ba` |
| `3310 v. 5.13 c.fls` | `0f66d256` |
| `3310 virgin eeprom 003d0000.fls` | `8393b1f7` |

- **DSP ROM:** djr's README says the ROM4 program dump "can be found online", while ROM5/ROM6 must be extracted from a phone. His default mode needs no DSP ROM (**H**).

### 2.7 Legality and takedowns

- No takedown, lawsuit or DMCA notice from Nokia or HMD about DCT3 firmware or emulators turned up in English, Polish or Indonesian searches (**M**, absence of evidence).
- Most emulator repos ship no firmware and ask users to supply their own (**H**).
- Hosted sites do serve firmware:
  - [retro-phone.com](https://retro-phone.com/) has a built-in 3310 v5.79. Its [licence page](https://retro-phone.com/licenses.html) attributes the firmware to Nokia and promises prompt takedowns (**H**).
  - ngfxe's hosted registry offers Nokia images under a [takedown policy](https://raw.githubusercontent.com/defteame/ngfxe/main/SECURITY.md) (**H**).
  - [UnlockMe](https://www.unlockme.co.uk/nokia-6110-emulator/) runs original 3310/6110/7110 software in the browser; its engine is not credited on the page (**H**).

**Licences that matter for reuse** (**H**)
- **Permissive:** Noks (MIT), MAME driver (BSD-3-Clause), NokiX (author's page says BSD-2).
- **File-level copyleft:** ngfxe and the mGBA core (MPL-2.0).
- **Strong copyleft:** djr (GPL-2.0), c3emu / lori47 / OpenNokia3310 (GPL-3.0).
- **Unclear:** bialasik (no repo-wide licence), bitplane ("Other"), the ROM6 study, TriX.

### 2.8 Revival interest, 2017–2026

- 2021: Janus Cycle's [DCT3 modding video](https://www.youtube.com/watch?v=_7tkjJ-F95U), covered by [Hackaday](https://hackaday.com/2021/09/13/firmware-modding-your-vintage-nokia-handset/) with a comment from g3gg0 (**H** for the article).
- 2019–2025: dct3-gsmtap, dct3ngine, and font and bitmap extractors (**H**).
- 2026: [IRZ](https://irz.fr/en/articles/nokia-dct3-emulator-en) and [Adafruit](https://blog.adafruit.com/2026/08/19/an-open-source-emulator-analysis-toolkit-for-nokia-dct3-phones/) covered djr's emulator. A [Hacker News submission](https://news.ycombinator.com/item?id=48889791) got 3 points and no comments (**H**).
- 2026-08-30: [RetroHack 3310 firmware 1.00](https://retrohack.eu/gsm/nokia-3310-retrohack-firmware/) adds 27 games and vibration-strength control, and was tested in djr's emulator (**H**).

### 2.9 Target identity

- **2700 classic = RM-561**, BB5, RAPGSM, ARM9 at about 235 MHz, S40 5th Edition FP1: [LPCwiki](https://lpcwiki.miraheze.org/wiki/Nokia_2700_classic), [service manual](https://manualzz.com/doc/4124911/nokia-2700-classic-rm-561-phone-service-manual) (**H**).
- **RM-409 = 5320 XpressMusic:** [LPCwiki](https://lpcwiki.miraheze.org/wiki/Nokia_5320_XpressMusic) (**H**).

## 3. Open questions, unknowns, dead ends

- **Hanzel's 5110 simulator:** no source, binary or licence found.
- **`fchk.c` (Mr. Tek):** the reference flash-check source was not located. djr's service tool implements checksum and FAID repair.
- **FAID inputs:** forum posts disagree on whether they include the IMEI, COBBA ID or only the MSID.
- **ROM6 dump:** no public source confirmed.
- **bialasik licence:** needs asking before any code reuse.
- **bitplane licence:** GitHub reports "Other"; the terms were not read.
- **MAME driver's first commit date:** not established.
- **Real-time speed of a DCT3 core on current Android phones:** only the HMD Terra M figure was found.
- **GitLab and Indonesian-forum searches:** no DCT3 emulator found. Search was partly degraded by rate limits, so coverage there is thin.
- **Not read:** source code of the emulators beyond docs and the MAME driver, and the videos.

## 4. Blocked URLs

**Anti-bot or access errors**
- `http://nokiafree.org/forums/archive/index.php/t-905.html` (Cloudflare 403; PPM editing; tried Wayback captures returned 404)
- `https://api.github.com/repos/mamedev/mame/commits?path=src/mame/drivers/nokia_3310.cpp&per_page=100` (403)

**Archived copy not found at the URLs tried; the live site may work in a browser**
- `http://nokiafree.org/forums/showthread.php?t=7064` (MCU checksum software)
- `http://nokiafree.org/forums/showthread.php?t=32895` (DCT3 range 0x000000–0x00020000)
- `http://nokiafree.org/forums/showthread.php?t=55911` (Blacksphere opened to public)
- `http://nokiafree.org/forums/showthread.php?t=8935` (previewing g3n0lite changes)

**Not attempted, worth a human look**
- `http://nokiafree.org/forums/download.php?file=fchk.c&phone=Nokia/sources/`
- `http://nokiafree.org/forums/showthread.php?t=1174` (3330 "contact service")
- `http://62.168.95.179/~hanzel` and `http://www.nex.sk/~hanzel` (Hanzel's files, probably dead)
- `http://tudor.rdslink.ro/MADos/` (probably dead)