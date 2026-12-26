# Architectural precedents and feasibility threats for booting retail Nokia ARM firmware (state at 2026-12-26)

**Earlier assumptions that the sources contradict**
- **The Nokia 2700 classic is RM-561, not RM-409.** RM-409 is the Nokia 5320 XpressMusic, a Symbian phone. The 2700 was announced on 2009-01-29 and released in July 2009, not 2008.
- **Full-firmware Nokia emulation is no longer rare.** Several 2026 open-source projects already boot 3310 and Series 40 firmware, two of them in Rust. One has taken 2700 firmware as far as a date/time screen.

**Confidence**
- **high**: read in a primary source.
- **medium**: self-reported technical inference, or seen only through a search summary.
- **low**: weak or single hearsay source.
- Compatibility claims are the projects' own. I ran nothing. `[INFERENCE]` marks my own reasoning.

---

## 1. Executive summary

**3310 (DCT3)**
- The 3310 is solved in public code. `nokia-dct3-emulator` (C, GPL-2.0) runs unmodified firmware for 29 handset profiles, with 3310 v5.79 as its reference. It includes a synthetic GSM cell.
- Other 3310/DCT3 efforts are Noks (C#), bitplane's out-of-tree MAME driver, and an FPGA port. Upstream MAME's driver is still `NOT_WORKING`.
- The firmware is unencrypted, but the DSP mask ROM is in no firmware package. The default in `nokia-dct3-emulator` avoids needing it by using a high-level DSP model.

**2700 classic (BB5, Series 40)**
- Nobody has reached the 2700 home screen publicly. The furthest is `lori47/nokia-series40-emulator`, which reached the date/time screen in a Python/Unicorn harness.
- Its closest working relative is Taurus (Nokia X3-00). It reaches the home screen, menus and Java games with sound, in real time on a 2012 laptop.
- The 2700 is simpler than its peers in one way: it uses NOR flash and no NAND, so it avoids the OneNAND and flash-translation problems Taurus hit.
- **Sources conflict on its chips.** Nokia's service manual, as catalogued by ngfxe, says RAPS v3.03 with AVILMA and BETTY power chips. LPCwiki says RAPGSM. The existing 2700 boot attempt models RETU/TAHVO.

**Architecture precedents**
- **EKA2L1 is not a full-firmware emulator.** It replaces the Symbian kernel and servers with host code. That does not transfer to Series 40, which has no comparable stable API boundary `[INFERENCE]`.
- **The closer precedents** are ngfxe (Rust, DCT4), qembian (real Symbian ROMs, plus real BB5 modem firmware), ngage-emu (real N-Gage ROM, MIT) and pmb887x-emu (Siemens).
- **Nokia's own emulators were hosted.** The Symbian ones ran x86 builds of the OS. I found no evidence that any Series 40 SDK ran phone firmware.

**Main threats**
- The DSP/modem split, and firmware that resets if the DSP does not answer.
- BB5 secure services and undumped boot ROMs.
- Interrupt-mask and timer semantics.
- Missing per-phone calibration data.
- Battery and power-chip readings that make the firmware switch itself off.

**Legal**
- The common practice among these projects is to ship no firmware and require the user to supply it.

---

## 2. Findings

### 2.1 Target hardware

**Nokia 3310 (NHM-5)**

Source for this table unless noted: ngfxe's catalogue, which cites Nokia's L3/L4 service manual page by page: https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/dct3/3310-nhm5/facts.yaml

| Fact | Confidence |
|---|---|
| Main ASIC MAD2WD1 v16 "rom6"; ARM7TDMI class, big-endian, no MMU | high (core class is derived) |
| MCU at 13 MHz; DSP at 45.5 MHz (13 × 7/2) | high |
| DSP is TI "Lead" (C54x) with mask ROM. Each MCU image also holds one uploaded C54x code run of about 30 KB | high; "uploaded" is derived |
| 16 Mbit NOR flash, 1 Mbit SRAM; EEPROM is emulated in flash | high |
| Power chip CCONT: real-time clock, SIM interface, watchdog that starts at 32 s. Charger switch CHAPS, audio COBBA-GJP, RF HAGAR | high |
| **Vibration:** MAD2WD1 `VibraPWM` output through UI switch N400, which also drives the buzzer and LEDs | high |
| Nine firmware versions, 05.11 to 06.39, all plain (not enciphered) | high |
| The manual does not name the display driver chip. Emulators model a PCD8544 | high |

- Memory map: DSP shared RAM 0x010000, MAD2 I/O 0x020000, RAM 0x100000, flash 0x200000. (high) https://raw.githubusercontent.com/mamedev/mame/master/src/mame/nokia/nokia_3310.cpp
- MAD2 registers of interest: 0x1B vibrator, 0x1C buzzer divider, 0x1E buzzer volume. (high, same file)
- bitplane's notes say the vibrator's frequency/mode encoding is still undecoded. (medium) https://github.com/bitplane/nokia-dct3-re (`docs/driver_vision.md`)

**Nokia 2700 classic (RM-561)**

Source for this table unless noted: https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/bb5/2700-classic-rm561/facts.yaml

| Fact | Confidence |
|---|---|
| Announced 2009-01-29, released 2009-07; Series 40 5th Edition FP1 | high |
| Main ASIC **RAPS_V3.03-PA**; power chips **AVILMA + BETTY** (service manual) | high |
| ARM926-class core, by reading the firmware | medium (derived) |
| 512 Mbit NOR + 256 Mbit DRAM stacked on the ASIC; no NAND | high |
| 240×320 262k display; 5×4 key matrix on RAP GPIOs | high |
| **Vibration motor and earpiece are driven by AVILMA** | high |
| Bluetooth/FM: BCM2048. No WCDMA, WLAN, GPS or touch | high |
| Partitions: NOLO, UPDAPP, DSP0 (1.6 MB), MCUSW (18.2 MB), PPM (9 MB) and others. Table of contents at 0x40000 | high |
| Firmware 07.15 to 09.98; no decryption needed. 55 packages listed, 3 read | high |
| 21 named self-tests, 58–59 OS tasks, MIDP 2.1 / CLDC 1.1 | high |
| Closest sibling board: 5130 XpressMusic (RM-495) | medium |

Conflicts between sources:
- **SoC:** LPCwiki says RAPGSM at 235 MHz. https://lpcwiki.miraheze.org/wiki/Nokia_2700_classic
- **Clock:** Wikipedia says 203 MHz, and ngfxe notes that web pages disagree. The service manual is silent.
- **Power chips:** the firmware itself names RETU, TAHVO, VILMA and BETTY, and includes `ST_TAHVOINT_TEST`. Names in the image therefore do not settle which chip is fitted.
- RM-409 is the 5320 XpressMusic. (high) https://www.nokiaprojectdream.com/nokia-5320d-1-xpressmusic-rm-409/

### 2.2 Existing full-firmware Nokia emulators

| Project | Language / licence | Targets | Reported state |
|---|---|---|---|
| [nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) | C, GPL-2.0 + OpenSSL exception | 29 DCT3 profiles; 3310 v5.79 is the reference | All register on an emulated network; calls, SMS, WAP. Web front end at https://retro-phone.com/ |
| [bitplane/nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) | Out-of-tree MAME driver | 3210 reference, others | Interactive idle screen; native DSP calls on some models |
| [MAME upstream](https://raw.githubusercontent.com/mamedev/mame/master/src/mame/nokia/nokia_3310.cpp) | C++, BSD-3 | 12 DCT3 models | All `NOT_WORKING` + `NO_SOUND`; DSP reads are hard-coded to avoid hangs |
| [Noks](https://github.com/jmacato/Noks) | C#/.NET, MIT | 3310 | Runs in the browser, own GSM stack |
| [OpenNokia3310](https://github.com/LakoMoor/OpenNokia3310) | FPGA, GPL-3 | 3310 v5.79/v6.39 | Booted; repeat boots unreliable |
| [ngfxe](https://github.com/defteame/ngfxe) | **Rust, MPL-2.0** | 11 DCT4 phones | Unmodified firmware, real DSP code, emulated cell. Windows and web only |
| [c3emu](https://github.com/androettop/c3emu) | **Rust**, GPL-3 | C3-00 (Broadcom SoC, S40 6th Ed.) | Home screen, menus, games, sound; no SIM or network |
| [lori47/nokia-series40-emulator](https://github.com/lori47/nokia-series40-emulator) | Fork of c3emu, GPL-3 | X2-01, **2700**, 6300 | X2-01 home screen on Android; 2700 at date/time screen |
| [Taurus](https://github.com/thorstenduval/Taurus) | C++17, GPL-3 | X3-00 RM-540 (BB5) | Home screen, menus, Java games with sound |
| [nokia-recomp](https://github.com/aryanazizkhani-new/nokia-recomp) | Static recompiler | 6100 (DCT4) | Not booting |
| [nokia-emu](https://github.com/vytska69/nokia-emu) | QEMU | C5-00 | Plan stage |
| [Nokia 3100 WASM](https://nokia3100-wasm-dev.vercel.app/) | QEMU-based | 3100 | Experiment (low/medium) |

Existence and stated status: high. Overview page: https://emulation.gametechwiki.com/index.php/Cellphone_emulators , which says BB5 still lacks a general emulator.

**nokia-dct3-emulator** (high, from its README and docs)
- The CPU is mGBA's ARM7TDMI adapted to big-endian. The C54x DSP interpreter is its own.
- The default high-level DSP needs no DSP dump. `cosim=1` runs the real DSP ROM.
- It ships its own replacement for the 256-byte boot ROM page.
- An Android front end exists only for the 3410, and is described as untested in the current release.
- December 2026 fixes to timers and interrupts came from measuring real phones.

**ngfxe**
- It runs an ARM core ported from mGBA to Rust, and TI's C55x "Lead3" DSP, with Cranelift and WebAssembly translators. (high) https://raw.githubusercontent.com/defteame/ngfxe/main/docs/architecture/processors-and-dsp.md
- **BB5 is not built there.** Its scope notes say no BB5 phone will be built while BB5's security model is out of scope. Its BB5 node is marked "designed". (high) https://raw.githubusercontent.com/defteame/ngfxe/main/docs/architecture/hardware-coverage.md
- Its catalogue covers 467 Nokia product types with sourced facts. (high) https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/README.md

**The 2700 boot attempt (lori47)**

Reports: https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/docs/reports/rm561-boot-attempt.md and `rm561-soc-diff.md` beside it. Medium confidence throughout: inferences from one low-visibility project.
- MCUSW runs in place from NOR at 0xF0100000, entry 0xF01003D0. A boot-info tag list is required.
- The interrupt controller at 0x40000000 has a global mask. Injecting interrupts while masked corrupted task stacks.
- The secure-ROM gateway at 0xFFFF0808 is replaced with host code.
- With zeroed power-chip reads, the firmware decides the battery is low and powers off.
- Still faked or unproven: encryption service, SIM, security data, self-tests, keypad.
- The report never names AVILMA or BETTY, the chips the service manual lists.

**Taurus**

Sources: `docs/hardware.md`, `docs/boot.md`, https://raw.githubusercontent.com/thorstenduval/Taurus/main/docs/progress-log.md (high for what the log says)
- The boot ROM is not in the firmware files, so it is replaced. The real loader chain then runs.
- SIM, modem, DSP and secure services are high-level stand-ins.
- **The firmware decodes and mixes audio on the ARM side. The DSP only plays PCM from a shared ring buffer.** A small stand-in was enough for music.
- Interrupt-controller offsets +0x88/+0x8C/+0x90 form a nesting global mask. Treating them as plain registers caused hangs.
- A kernel counter modelled 4 bits wide instead of 32 made clocks jump.
- An x86-64 JIT cut 1 billion instructions from 35 s to 4.4 s on a 2012 i5.
- Text and softkeys were missing until the language pack was merged into flash.

### 2.3 EKA2L1

- **What it is:** it "emulates" the Symbian/N-Gage kernel and "reimplements" most critical servers. (high) https://github.com/EKA2L1/EKA2L1
- **Boot:** it does not do a full system boot, only the necessary parts, per its 2018 report. (high) https://gamingfam.wordpress.com/2018/10/20/eka2l1-progress-report-july-october/
- **ROM use:** it needs a ROM image plus an RPKG archive of the phone's Z: drive, or a firmware package. (high/medium) https://github.com/EKA2L1/EKA2L1/wiki/Dumping-the-ROM-and-ROFS , https://eka2l1.github.io/quickstart/basic/installdevice/
- **HLE vs LLE:** guest ARM code runs on an emulated CPU. System calls go to a host C++ kernel, and file, window, font, telephony and other servers are host code. No hardware or modem is emulated. (medium) https://deepwiki.com/EKA2L1/EKA2L1
- **"Recompiled modules":** I found no recompiled kernel. The nearest thing is replacement guest DLLs in `src/patch/` that forward graphics and audio to the host. (medium)
- **CPU:** dynarmic JIT on x86-64/ARM64, its own JIT for ARM32 hosts, and interpreters as fallback. It is not cycle-accurate. (medium)
- **JIT lesson:** in 2018 one loop took 36 min on Unicorn and 1 min on Dynarmic, blamed on frequent JIT stops and restarts. (high, same 2018 report)
- **Memory models:** "multiple" before Symbian 9.5, "flexible" from 9.5. (medium)
- **Device span:** S60v1/N-Gage to Belle FP2. S80v2, S90 and UIQ are imperfect. Symbian^2, S80v1 and UIQ 2.0 are unsupported. (medium) https://emulation.gametechwiki.com/index.php/EKA2L1
- **History:** started in 2018 by Đỗ Trọng Thư (pent0); no commits in 2025; revived in 2026 by yeatse. (medium)
- **Predecessors:**
  - NGEmu, a high-level N-Gage emulator, archived 2024. (high) https://github.com/NGEmu/NGEmu
  - N-GAGE COOL!, payware, Java games only. (medium) https://emulation.gametechwiki.com/index.php/N-GAGE_COOL!
  - "GPFCE" and "ag": not found.

**Transfer to Series 40 `[INFERENCE]`**
- Reusable ideas: CPU backend interface, block linking, software TLB, GDB stub, per-device profiles, message logging.
- Not reusable: the kernel and server replacements. nokia-recomp's notes make the same point about DCT4: no documented API surface, only direct hardware access. https://raw.githubusercontent.com/sp00nznet/nokia-recomp/main/docs/ARCHITECTURE.md

### 2.4 Closer architectural precedents

**qembian** https://github.com/emgfc/qembian (high for documented status)
- Later Symbian phones run their untouched user side on an open-source kernel plus stand-in drivers. Older ones (7650, N-Gage QD, 6600, N70, 9210) run the whole ROM, kernel included. https://raw.githubusercontent.com/emgfc/qembian/master/docs/device-matrix.md
- It also boots the **real modem firmware of the N95 8GB** to offline idle. That modem is a RAP3G chip running Nokia MCUSW. https://raw.githubusercontent.com/emgfc/qembian/master/docs/research/n95-cmt-emulation.md
- Its MCU–DSP notes document a three-step boot handshake, two 16-slot mailbox rings, and registration of DSP device 0x7C. The phone resets with reason 0x18 if the DSP never answers. https://raw.githubusercontent.com/emgfc/qembian/master/docs/research/n95-cmt-mdi-protocol.md
- Whether the 2700's RAPS v3.03 uses the same addresses is unverified.

**ngage-emu** https://github.com/ngagesdk/ngage-emu (high)
- C, MIT. Boots the genuine N-Gage NEM-4 ROM to the home screen and runs games.
- Timing was measured on a real phone. Its accuracy ledger tags each behaviour as measured, read from ROM, documented or assumed: https://raw.githubusercontent.com/ngagesdk/ngage-emu/main/docs/ACCURACY.md
- The cellular DSP is a stand-in by default. Its real firmware can run and register, but without data connections yet.

**pmb887x-emu (Siemens/BenQ/LG)** https://github.com/siemens-mobile-hacks/pmb887x-emu (high)
- QEMU-based, GPL-2. Runs real full-flash dumps, with virtual SIM, Bluetooth and an Android app. It bans AI-authored pull requests.

**Palm**
- POSE descended from Copilot and booted real Palm ROMs at hardware level, for OS 4 and earlier. (medium) https://en.wikipedia.org/wiki/Palm_OS_Emulator
- CloudpilotEmu (GPL-3) derives from POSE and adds a fork of uARM for OS 5. Its README says most Android devices may struggle with native OS 5 apps. (high) https://github.com/cloudpilot-emu/cloudpilot-emu

**MAME in 2026**
- The Nokia directory's only consumer phone driver is `nokia_3310.cpp`. I found no Motorola, Ericsson or Siemens phone drivers. (medium) https://github.com/mamedev/mame/tree/master/src/mame/nokia
- Tracking issue, open since 2018: https://github.com/mamedev/mame/issues/3810

**Flipper Zero**
- I found only game remakes, no Nokia firmware re-hosting. (medium)

**QEMU n800/n810**
- Removed in QEMU 9.2, along with the CBUS and OneNAND device models. Older QEMU trees still have that code. (high) https://www.mail-archive.com/qemu-devel@nongnu.org/msg1063507.html

### 2.5 Nokia's official emulators

| Product | Real firmware? | Confidence and source |
|---|---|---|
| Symbian/S60/UIQ `epoc.exe` (WINS/WINSCW) | No. OS and apps compiled to x86, running as one Windows process | high; https://devlib.symbian.slions.net/s3/GUID-5BDE6462-E6CA-5738-A587-C7D875574789.html , https://www.symbiandev.xyz/course/command-lineemulator.html |
| Symbian Foundation "Syborg" | No. QEMU ran a Symbian build made for a virtual ARM board | high; https://github.com/martintrojer/qemu-syborg |
| Series 40 SDKs | No evidence of it. Windows `emulator.exe` for previewing MIDlets, browser and messages | medium-high; [6th Ed. FP1 guide](https://anshuchoudhury.wordpress.com/wp-content/uploads/2011/08/series_40_6th_edition_sdk_feature_pack_1_installation.pdf) |
| Nokia 3410 SDK, WAP toolkits | Simulators | medium; https://archive.org/details/nokia-3410-sdk |
| N-Gage SDK | S60-derived hosted package | medium |

- Nokia's own Series 40 Java architect described the SDK emulator only as a way to run and test applications on a PC. (high) https://visualstudiomagazine.com/articles/2006/04/17/evolving-java-for-series-40-devices.aspx?m=1
- "WinEmu" as a distinct product and a "PC Suite emulator": not found.

### 2.6 Hard problems

**DSP and modem split**
- 3310: the ARM and C54x share one ASIC. The DSP handles GSM layer 1 and audio; the ARM runs UI and control. (high) https://github.com/bitplane/nokia-dct3-re (`docs/hardware_atlas.md`)
- 2700: one ARM node and a separate DSP program in its own partition, reached through the "MDI" mailbox. No application processor. (high, RM-561 facts)

**Ways existing projects fake GSM**
1. No SIM or network: c3emu, Taurus.
2. High-level layer 1 at the DSP mailbox plus a synthetic cell: nokia-dct3-emulator (default), Noks, ngage-emu (default).
3. Real DSP code against an emulated base station: ngfxe, nokia-dct3-emulator `cosim`.
4. Real network software: QEMU Calypso with Osmocom (https://github.com/bbaranoff/qosmo), or Osmocom's virtual radio layer (https://projects.osmocom.org/projects/cellular-infrastructure/wiki/Virtual_Um).

**Academic baseband re-hosting**
- FirmWire (NDSS 2022) reports 213 images. (high) https://www.ndss-symposium.org/wp-content/uploads/2022-136-paper.pdf
- A 2026 UNISOC paper argues that approximating peers puts deep protocol states out of reach. It models each peer in lockstep, on instruction-counted time, with peer input delivered only at tick boundaries. (high) https://arxiv.org/pdf/2608.07143

**Performance and timing**
- A native-DSP call on a 6210 runs at about real time with no headroom on a fast host. (medium, bitplane)
- c3emu's interpreter manages about 100 MIPS against a 208 MHz phone; its fork added an ARM64 JIT for Android. (medium)
- ngfxe added its translator because interpreting a 117–130 MHz DSP was costly. (high)

**Power, battery and self-tests**
- Watchdogs: the 3310's CCONT starts at 32 s. The N-Gage's cannot be disabled. (high)
- BB5 modem firmware runs self-tests, and failures put it in a self-test-fail state. (medium, qembian)

**Flash and per-phone data**
- NOR programming must only clear bits. Plain overwrites corrupted settings on the 3410. (medium, bitplane)
- Taurus had to synthesise OneNAND translation-layer data. The 2700 has no NAND. (high)
- Per-phone calibration is missing from update packages. ngfxe synthesises tuning values, and qembian synthesises permanent memory. (high)

**Security**
- DCT3: no encryption. DCT4: basic scrambling. https://lpcwiki.miraheze.org/wiki/DCT3_platform (medium)
- BB5: secure-ROM services must be replaced, since the boot ROM is in no package. (high for Taurus; medium for the 2700)

### 2.7 Legal and preservation context (not legal advice)

**United States**
- *Sony v. Connectix* (9th Cir. 2000): copying a BIOS while studying it was fair use. (medium) https://www.bitlaw.com/source/cases/copyright/Sony-Connectix.html

**European Union**
- Directive 2009/24/EC Art. 5(3) allows observing and testing a program. Art. 6 allows what is needed for interoperability, under conditions. (medium) https://eur-lex.europa.eu/eli/dir/2009/24/oj/eng
- Court of Justice C-13/20 allows a lawful purchaser to study a program to correct errors. (medium) https://www.lydian.be/en/news/court-justice-european-union-allows-reverse-engineering-correct-errors
- Directive 2019/790 Art. 6 lets cultural heritage institutions copy works in their collections for preservation. (medium) https://eur-lex.europa.eu/eli/dir/2019/790/oj/eng

**Practice and licences**
- "Abandonware" is not a legal status. (medium) https://en.wikipedia.org/wiki/Abandonware
- The emulators whose documentation I read ship no firmware and require users to supply it. (high)
- I found no Nokia or HMD takedown against emulators or firmware archives. (medium; absence of evidence)
- Reuse constraints: ngfxe is MPL-2.0; Noks and ngage-emu MIT; MAME's driver BSD-3; c3emu, lori47 and Taurus GPL-3; nokia-dct3-emulator, QEMU and Unicorn GPL-2. c3emu notes that its GPL-3 build cannot be redistributed with Unicorn.

---

## 3. Open questions, unknowns and dead ends

**2700 classic**
- No public register map for RAPS v3.03 was found.
- RAPS v3.03 vs RAPGSM, and AVILMA/BETTY vs RETU/TAHVO, need checking against a board or the service manual itself. I read ngfxe's citations, not the manual.
- Real ARM clock unknown; display controller type not found.
- Whether Taurus's audio finding (mixing on the ARM) holds for 5th Edition FP1 is untested.
- AVILMA's vibration register encoding: not found.

**3310**
- The rom6 DSP mask ROM is in no firmware package. nokia-dct3-emulator's README says a ROM4 dump can be found online.
- Vibrator frequency/mode encoding is undecoded.

**Not found**
- Whether Series 40 SDK emulators contained real Series 40 code compiled for x86.
- "GPFCE", "ag", a PC Suite emulator, or Hacker News/Reddit threads on these projects.
- A complete list of EKA2L1's unfinished areas. Its Miraheze wiki is marked inactive and at risk of closure.

**Limits of this research**
- Facts that rest only on search summaries are marked medium.
- Several projects are weeks old and changing daily.

---

## 4. Blocked URLs

| URL | Problem |
|---|---|
| https://usermanual.wiki/Document/S405thEditionSDKUserGuide.1572668102/help | Redirects to manuals.plus, Cloudflare 403. **Worth fetching by hand:** Series 40 5th Edition SDK guide |
| https://docs.huihoo.com/symbian/s60-5th-edition-cpp-developers-library-v2.1/GUID-35228542-8C95-4849-A73F-2B4F082F0C44/sdk/doc_source/NewStarter/3-building.html | HTTP 522 on the last attempt |
| https://www.law.cornell.edu/cfr/text/37/201.40 | Loaded without the regulation text |
| https://api.github.com/repos/mamedev/mame/contents/src/mame/nokia | 403; the normal GitHub page worked |
| https://raw.githubusercontent.com/merryhime/dynarmic/master/README.md | 404, not a block |