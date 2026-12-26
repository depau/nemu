# nemu building blocks: ARM cores, bindings, peripherals, validation, host stack

Research date: 2026-12-26.

**Confidence**
- **High**: I read the primary source.
- **Medium**: an author's claim I could not cross-check, or one secondary source.
- **Low**: search-level or inferred.

Nothing was built, run or benchmarked. All speeds and pass rates are the projects' own claims.

---

## 1. Executive summary

**⚠ The type code of the second target was wrong**
- The Nokia 2700 classic is **RM-561**, announced 2009-01-29 and released July 2009. It is not RM-409 or a 2008 phone.
- RM-409 is the Nokia 5320 XpressMusic (S60). This affects firmware sourcing.

**⚠ Full-firmware emulators already exist for both platforms**
- **3310:**
  - `djr-747/nokia-dct3-emulator` (C, GPL-2.0) boots 29 DCT3 profiles, with calls, SMS and WAP on an emulated network.
  - `jmacato/Noks` (C#, MIT), `bitplane/nokia-dct3-re` (MAME overlay) and `LakoMoor/OpenNokia3310` (FPGA) also target DCT3.
- **2700 classic:**
  - No emulator reaches the home screen.
  - `lori47/nokia-series40-emulator` runs real RM-561 firmware in a Python/Unicorn harness as far as the date/time screen, with several behaviours modelled rather than emulated.
- **Closest sibling to the 2700:** `thorstenduval/Taurus` (C++17, GPL-3.0) boots the Nokia X3-00 (RM-540, RAPS2 SoC) to home screen, menus and Java games.
- **Rust Nokia projects:**
  - `defteame/ngfxe` (MPL-2.0) covers DCT4.
  - `androettop/c3emu` (GPL-3.0-or-later) covers the C3-00.

**CPU cores**
- The 3310 runs its ARM7TDMI **big-endian**. Most Rust GBA cores are little-endian. `armv4t_emu` and `arm32_cpu` both list big-endian as missing.
- The ready-made Rust option for the 3310 is ngfxe's `Arm7tdmiBe32` (MPL-2.0, port of mGBA's core).
- The 2700 needs an ARM926EJ-S-class core with MMU and CP15. Rust candidates:
  - `rsemu-cpu-arm`: MIT, on crates.io, has a named `ARM926EJS_MMU` config and x86-64/arm64 JIT. First published December 2026.
  - The c3emu core: GPL-3.0-or-later, proven on Series 40 firmware.
  - The lori47 fork's AArch64 JIT for that core, which already runs on Android.
- **Jazelle:** three independent projects treat `BXJ` as plain `BX`. That is enough to boot Series 40 firmware on the C3-00 and X3-00.

**C/C++ cores**
- Unicorn is GPL-2.0-only. Its builds cannot be redistributed with GPL-3.0 code or Apache-2.0 `cpal`, according to c3emu. Every Nokia project found uses it as an optional backend, reference or research tool.
- Dynarmic (0BSD) supports v4T and v5TE guests on x86-64 and AArch64 hosts, but expects the embedder to supply memory handling and coprocessors.

**Validation**
- ARMv4T has a 2.25-million-case single-step suite, generated from an emulator rather than silicon. No equivalent was found for ARMv5TE.
- No public 3310 logic-analyzer captures were found. The best real-hardware grounding is djr-747's RAM diagnostics on a Nokia 6110 and two 8210s.

---

## 2. Findings

### 2.1 Target facts that drive component choice

| Fact | Confidence | Source |
|---|---|---|
| RM-561 = Nokia 2700 classic (2700c-2). Announced 2009-01-29, released 2009-07 | High | [ngfxe facts.yaml](https://raw.githubusercontent.com/defteame/ngfxe/HEAD/src/product-catalog/data/bb5/2700-classic-rm561/facts.yaml), [LPC wiki](https://lpcwiki.miraheze.org/wiki/Nokia_2700_classic) |
| RM-409 = Nokia 5320 XpressMusic | High | [ngfxe index.yaml](https://raw.githubusercontent.com/defteame/ngfxe/HEAD/src/product-catalog/data/index.yaml) |
| 2700 main ASIC is `RAPS_V3.03-PA` (D2800), citing service manual p. 111 | High that the catalog says so; the manual itself was not read | same facts.yaml |
| **Conflict:** LPC wiki and lori47 call the chip RAPGSM. The firmware contains the strings RAP3, RAP3G and RAPGSM, but a driver may name several chips | Unresolved | facts.yaml, LPC wiki |
| 2700 memory: 512 Mbit NOR and 256 Mbit DRAM stacked on RAP, no NAND | High (catalog) | facts.yaml |
| 2700 keypad: 5×4 matrix on RAP GENIOs. Display: 240×320, 262k colours | High (catalog) | facts.yaml |
| 2700 power/audio: AVILMA N2200 and BETTY N2300. Vibra is driven by AVILMA | High (catalog) | facts.yaml |
| 2700 Bluetooth/FM: BCM2048 (N6000) over UART and PCM | High (catalog) | facts.yaml |
| **Conflict:** 2700 CPU clock is given as 203 MHz (Wikipedia, via the catalog) and 234–235 MHz (5130 page, LPC wiki). Service documents are silent | Unresolved | facts.yaml, LPC wiki |
| 2700 core is ARM926-class, inferred from its MMU and TCM register use | Medium | facts.yaml |
| 3310: MAD2WD1, big-endian ARM7TDMI, C54x DSP with mask ROM, CCONT, COBBA, HAGAR, 84×48 LCD | High | index.yaml, [djr architecture doc](https://raw.githubusercontent.com/djr-747/nokia-dct3-emulator/HEAD/docs/architecture-3310.md) |
| 3310 clock is 13 MHz. Effective ~2.7 cycles per instruction, calibrated empirically | High (as stated) | djr architecture doc |

### 2.2 Existing full-firmware Nokia emulators

#### DCT3 (3310 family)

**[djr-747/nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator)** (high confidence)
- C, GPL-2.0 with an OpenSSL exception. 116★. Last commit 2026-12-21.
- Native SDL and WASM builds. Reference firmware is 3310 NHM-5 v5.79.
- **CPU:** mGBA's ARM7TDMI core, forked to big-endian.
- **DSP:** two modes.
  - An own C11 TMS320C54x interpreter, which needs a DSP ROM dump.
  - An event-driven HLE, which needs no dump and is the default.
- **Boot ROM:** the project supplies its own `mad_reset.S`. Flash maps at `0x00200000`, entry `0x00200040`.
- **Accuracy (author's words):** semantics silicon-accurate, timing approximate.
- **Android:** the front end covers only the 3410.
- FBUS/MBUS are exposed over a PTY, and Gammu works with it.

**[bitplane/nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re)** (high)
- MAME overlay, clean-room C54x core and analysis scripts. Focuses on the 3210 first.
- Last commit 2026-12-25. Strong validation methodology (section 2.7).

**[jmacato/Noks](https://github.com/jmacato/Noks)** (high)
- C#/.NET 10, MIT, 3310 only. Own ARM7TDMI interpreter tested against SingleStepTests.
- Last commit 2026-09-09. [Browser demo](https://noks.vercel.app/).

**[LakoMoor/OpenNokia3310](https://github.com/LakoMoor/OpenNokia3310)** (high)
- SystemVerilog on a Tang Nano 20K, GPL-3.0. Last commit 2026-10-29.
- Booted v5.79 and v6.39; repeated boots are unreliable.

**[MAME `nokia_3310.cpp`](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp)** (high)
- BSD-3, Sandro Ronco. Skeleton flagged not working, no sound.
- Useful for its MAD2/CCONT register names and keypad port tables.
- [Issue #3810](https://github.com/mamedev/mame/issues/3810) is open. The part I read concerns SDK simulators, not hardware data.

#### DCT4

**[defteame/ngfxe](https://github.com/defteame/ngfxe)** (high)
- **Rust, MPL-2.0**, v0.4.6, commits on 2026-12-26.
- 11 DCT4 phones. DCT3 (`mad`) and BB5 (`rap`) families are only "designed".
- Web and Tauri desktop builds, `cpal` audio, Cranelift translator.
- [Guide for adding a phone](https://raw.githubusercontent.com/defteame/ngfxe/HEAD/docs/guide/adding-a-phone.md): phones are data, and each hardware value carries an evidence tag.

#### Series 40 on ARM926

**[androettop/c3emu](https://github.com/androettop/c3emu)** (high)
- **Rust, GPL-3.0-or-later.** Boots the C3-00 (RM-614) to the home screen with menus, games and sound. No SIM or network.
- About 100 MIPS interpreted, against a 208 MHz real CPU. Timing is deterministic by instruction count.
- Last commit seen 2026-10-03.
- The C3-00 uses a Broadcom BCM21351, **not** the 2700's RAP-family chip.

**[lori47/nokia-series40-emulator](https://github.com/lori47/nokia-series40-emulator)** (high for contents, medium for status)
- c3emu fork, GPL-3.0-or-later. Last commit 2026-12-20.
- X2-01 (RM-709) boots to the home screen on desktop and in an Android APK.
- **2700 (RM-561):** the harness reaches the date/time UI. No home screen, keypad input or APK yet.
- The README says "~90% modelled"; the latest log entry says 91% modelled and 82% unmodelled. These are the author's milestone estimates, not measurements.
- 6300 (RM-217) stops at an I2C hardware-ID check, about 45%.

**[RM-561 boot report](https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/docs/reports/rm561-boot-attempt.md)** (~4,000 lines; I read the opening and the latest entries)
- It is the most detailed public 2700 bring-up record I found.
- MCUSW runs in place from NOR at VA `0xF0100000`, entry `0xF01003D0`.
- It documents:
  - boot-info tag types
  - the static MMU table
  - LCD block at PA `0x20022200`
  - DSP mailbox at PA `0x20036600`
  - a CBUS candidate at PA `0x20030700`
  - interrupt controller at PA `0x40000000`, including global mask semantics
- Values are the author's own findings. Several, such as the SDRAM base, are marked inferred.

**[thorstenduval/Taurus](https://github.com/thorstenduval/Taurus)** (high)
- C++17, GPL-3.0-or-later. 38 commits, 0★. Last commit 2026-12-26.
- X3-00 (RM-540) boots to home screen and menus, and runs Java games with sound.
- Modem, SIM, DSP and secure services are HLE.
- Real time on a 2012 laptop with its x86-64 JIT.
- [hardware.md](https://raw.githubusercontent.com/thorstenduval/Taurus/HEAD/docs/hardware.md) documents the RAPS2 V4.1 chip, separating confirmed from inferred.

**Overlap between the 2700 and X3-00 documents** (medium; my comparison)
- Both place the interrupt controller at `0x40000000` with the pending number at `+8`.
- Both have peripherals from `0x20020000`, early SRAM at `0x08000000`, and secure ROM calls through `0xFFFF0808`.
- They differ in flash (NOR vs OneNAND), LCD block (`0x20022200` vs `0x20022600`) and SDRAM base.

#### Other

- [iVledno/NokiaEMU](https://github.com/iVledno/NokiaEMU): Windows front end over [qembian](https://github.com/emgfc/qembian), a QEMU fork. Ten S60 phones, not Series 40. High.
- [irman100/RetroMobileWorld](https://github.com/irman100/RetroMobileWorld): Android phone-shell prototype. Its README says it runs no software yet. High.
- [Emulation General Wiki](https://emulation.gametechwiki.com/index.php/Cellphone_emulators): index of phone emulators. High.

### 2.3 Rust ARMv4T cores (3310)

None of the cores below claims verified ARM7TDMI timing in a phone SoC.

| Core | License | Type and accuracy | Tests claimed | Last activity | Fit for the 3310 | Conf. |
|---|---|---|---|---|---|---|
| [ngfxe `ngfxe-cpu-arm`](https://github.com/defteame/ngfxe) | MPL-2.0 | `no_std` interpreter, mGBA port. Separate translator to Cranelift and WASM | 2.25M SingleStepTests; must fail exactly where mGBA fails (14 forms) | 2026-12-26 | **Best match**: has `Arm7tdmiBe32` | High |
| [armv4t_emu](https://github.com/daniel5151/armv4t_emu) 0.1.3 | MIT | Interpreter, not cycle-accurate | Not verified | 2025-07-25 | Lacks big-endian (#4) and coprocessors (#3) | High |
| [arm32_cpu](https://lib.rs/crates/arm32_cpu) 0.1.3 | MIT | `armv4t_emu` fork with ARMv5. ~2K SLoC | Not stated | 2026-11-24 | Same two gaps | High |
| [rsemu-cpu-arm](https://lib.rs/crates/rsemu-cpu-arm) | MIT | Interpreter and JIT. Has an `ARM7TDMI`-shaped config | Source mentions an ARMv4T conformance corpus | 2026-12-24 | Has a `big-endian` data property; see caveat below | Medium |
| [rustboyadvance-ng `arm7tdmi`](https://github.com/michelhe/rustboyadvance-ng) | MIT | Interpreter in its own crate | gba-tests, FuzzARM, mGBA suite | 2026-12-22 | Little-endian GBA core | High |
| [tessera](https://github.com/tessera-emu/tessera) | GPL-3.0-or-later code ported in | Per-access cycle kinds | All 2.25M including bus accesses, ARMWrestler, FuzzARM, gba-tests | 2026-12-25 | GBA; AI-assisted | High |
| [PocketRustAdvance](https://github.com/Prodigy75000/PocketRustAdvance) | GPL-3.0-or-later | Interpreter with `Bus` trait | All 42 SingleStepTests files it runs | 2026-12-21 | GBA | High |
| [Imago](https://github.com/lilfourn/Imago-Emulator) | MPL-2.0 | GBA and DS cores | All 2.25M, armwrestler, rockwrestler | 2026-11-27 | macOS-focused app | Medium |
| [jgenesis](https://github.com/jsgroth/jgenesis) | GPL-3.0 | Multi-system, includes GBA | Not verified | 2026-12-24 | GBA | High |
| [portlandhodl/rgba](https://github.com/portlandhodl/rgba) | MPL-2.0 (search-level) | mGBA port; claims cycle accuracy | ~240 workspace tests | 2026-10-02 | GBA | Medium |
| [cinnabar-gba](https://github.com/jimmerioles/cinnabar-gba) | Not verified | Interpreter; bus advances in 32-cycle chunks | gba-tests | 2026-11-25 | GBA | Medium |

**Caveat on rsemu big-endian**
- Its source says the big-endian path equals BE-32 for word accesses, but uses a byte-invariant reading for smaller ones.
- Its JIT covers only little-endian executable memory.
- Whether it runs DCT3 code correctly is untested. Medium.

**ARMv4T JIT work**
- ngfxe's translator has an ARM/Thumb front end and is the most developed. High.
- rustboyadvance-ng [PR #200](https://github.com/michelhe/rustboyadvance-ng/pull/200) adds a Cranelift dynarec with differential tests. It was an unmerged draft when read. High.

**Architectural precedent:** [clicky](https://github.com/daniel5151/clicky)
- Rust iPod emulator that boots the original RetailOS on dual ARMv4T cores.
- Active again: last commit 2026-11-20, with recent I2S, DMA and LCD work.
- I found no license file, so reuse terms are unknown. High.

### 2.4 Rust ARMv5TE/EJ cores (2700)

| Core | License | Type | Notes | Last activity | Conf. |
|---|---|---|---|---|---|
| [rsemu-cpu-arm](https://docs.rs/rsemu-cpu-arm/latest/rsemu_cpu_arm/aprofile/index.html) 0.4.x | MIT | Interpreter, plus JIT for x86-64 Linux and AArch64 Linux/macOS | `ARM926EJS` and `ARM926EJS_MMU` configs, CP15 and VMSAv5 MMU, snapshots, GDB maps, `no_std`. Caches and TCMs left to the SoC. Built on `rsemu-core`. First release 2026-12-09, 28 releases | 2026-12-24 | High |
| [c3emu `cpu/`](https://github.com/androettop/c3emu) | GPL-3.0-or-later | Interpreter with decoded-block cache | Boots real Series 40 firmware. Unicorn-compatible API. I saw no unit tests in `arm.rs` | 2026-10-03 | High |
| [lori47 `jit.rs`](https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/crates/c3emu/src/cpu/jit.rs) | GPL-3.0-or-later | Thumb/ARM→AArch64 JIT over the c3emu interpreter | Uses `memfd` dual mapping, which works in Android apps. Falls back to the interpreter on non-AArch64 hosts | 2026-12-20 | High |
| [arm32_cpu](https://lib.rs/crates/arm32_cpu) | MIT | Interpreter | ARMv5-era subset. No coprocessor support, so no CP15 or MMU | 2026-11-24 | High |
| [dust](https://github.com/kelpsyberry/dust) | GPL-3.0 | Interpreter, ARM7 and ARM946E-S | DS emulator; ARM946 has an MPU rather than an MMU | 2025-12-17 | High |
| [DSVita](https://github.com/Grarak/DSVita) | GPL-3.0 | JIT to 32-bit ARM hosts | Host-specific, not a reusable crate. Useful development guide | 2026-07-21 | High |
| [wie](https://github.com/dlunch/wie) | MIT for its CPU crate `arm32_cpu`; app license not verified | App-level HLE for Korean feature phones | Shows Android, iOS and web packaging | 2026-12-26 | High |
| [samsung-gt-c3520-emulator](https://github.com/pristochelovek097/samsung-gt-c3520-emulator) | Not verified | Rust ARM926EJ-S for a Samsung phone | Not read | Unknown | Low |

**rsemu JIT speeds**
- The author reports 23–47 MIPS interpreted and 63–283 MIPS translated on Thumb-2 workloads, on a heavily loaded host.
- Those are not ARM926 workloads. Medium.

**Jazelle**
- c3emu, Taurus and [Weichwolf/armv5](https://github.com/Weichwolf/armv5) all implement `BXJ` as `BX`. High.
- [Taurus's JIT notes](https://raw.githubusercontent.com/thorstenduval/Taurus/HEAD/docs/jit.md) explain why this works: the firmware's Java VM uses its software dispatcher when Jazelle is reported absent. High for the X3-00.
- Behaviour on 2700 firmware specifically was not found documented.

**Other ARM926 requirements seen in Series 40 firmware**
- Taurus found that the X3-00 kernel writes the FCSE PID on context switch, so the MMU must apply FCSE remapping. High for the X3-00.
- [Its CPU notes](https://raw.githubusercontent.com/thorstenduval/Taurus/HEAD/docs/cpu.md) are a usable checklist of required ARM926 behaviour.

### 2.5 Broader Rust translators and frameworks

| Project | License | Relevance | Last activity | Conf. |
|---|---|---|---|---|
| [icicle-emu](https://github.com/icicle-emu/icicle-emu) | MIT/Apache-2.0 | SLEIGH p-code with Cranelift JIT, usable as a library | 2026-12-01 | High |
| [styx-emulator](https://github.com/styx-emulator/styx-emulator) | BSD-2 | Framework for embedded and DSP targets, with GDB server and trace bus | 2026-12-10 | High |
| [rdynarmic in ruzu-emu](https://github.com/vricosti/ruzu-emu) | GPL-3.0-or-later | LLM-assisted Rust port of dynarmic | 2026-12-10 | Medium |
| [ruvm](https://github.com/tamnd/ruvm) | GPL-2.0-or-later, some crates MIT/Apache | Rust QEMU replacement. README: "Nothing runs a guest yet" | 2026 | High |
| [droidemu-cpu](https://github.com/wyourname/droidemu-cpu) | Custom "MIT + NO CLAUDE" | ARM32/Thumb and AArch64 with x86-64 JIT. User-mode focus; ARMv5, CP15 and BE support not stated | 5 commits | High |

- The droidemu-cpu license is not standard MIT. It excludes Anthropic and its products as defined there, and the restriction must be passed on to derivatives. Get a human reading before considering it.

### 2.6 C/C++ cores and Rust bindings

**Unicorn**
- Crate [`unicorn-engine` 2.1.5](https://lib.rs/crates/unicorn-engine) dates from 2025-09-09. GPL-2.0. High.
- Rust bindings moved to [unicorn-engine-rs](https://github.com/unicorn-engine/unicorn-engine-rs). Commits on 2026-09-09 include a soundness fix and an MMIO unmap fix. I saw no newer crates.io release. High.
- It is still based on QEMU 5.0-era code, per its [ChangeLog](https://raw.githubusercontent.com/unicorn-engine/unicorn/master/ChangeLog). High.
- `unicorn.h` offers ARM926, ARM946, ARM1176, big-endian and BE8 modes. High.
- Taurus's differential fuzzer documents two deviations from the ARM manual in Unicorn 2.1.4 (high, as reported):
  1. Unaligned word `LDR` is not rotated.
  2. PC reads as +8 instead of +12 with register-specified shifts.

**Dynarmic**
- [Maintained fork README](https://raw.githubusercontent.com/azahar-emu/dynarmic/master/README.md): v3 to v8 guests including v4T and v5TE; x86-64 and AArch64 hosts only. License 0BSD. High.
- The [A32 config](https://raw.githubusercontent.com/azahar-emu/dynarmic/master/src/dynarmic/interface/A32/config.h) requires little-endian memory callbacks, with the JIT correcting for ENDIANSTATE. It exposes 16 coprocessor slots and a page-table pointer. High.
- Whether that covers ARM7-style BE-32 is unverified.
- Rust bindings: [`dynarmic-sys`](https://lib.rs/crates/dynarmic-sys) 0.2.0, 2026-12-24, 0BSD, vendored C++. High.

**MAME's ARM core**
- [`arm7.cpp`](https://raw.githubusercontent.com/mamedev/mame/master/src/devices/cpu/arm7/arm7.cpp), BSD-3. Covers ARM v1 to v5 including v5TE, with stub v6. High.
- It has big-endian ARM7 variants. The device list I read has ARM920T and ARM946ES, but no ARM926EJ-S. High.
- It includes a recompiler built on MAME's UML layer.
- It is tied to MAME's device framework. No standalone packaging or Rust bindings were found.

**Weichwolf/armv5**
- C++23 on LLVM 19, GPL-3.0, ARM926EJ-S translation with no interpreter fallback. In development, last commit 2026-12-21. High.

**License interactions**
- c3emu states that Unicorn (GPL-2.0-only) is incompatible with GPL-3.0 and with Apache-2.0 `cpal`. Such builds are for private use only. High that it says so.
- djr-747's emulator is also GPL-2.0, so check its exact terms before mixing code with GPL-3.0 projects.
- MPL-2.0 (ngfxe, mGBA) is file-level copyleft.

### 2.7 Peripherals and on-board processors

**LCD**
- Best PCD8544 reference: [MAME `pcd8544.cpp`](https://raw.githubusercontent.com/mamedev/mame/master/src/devices/video/pcd8544.cpp). BSD-3, ~200 lines, full command set, horizontal and vertical addressing, all display modes. High.
- Second implementations: djr-747 (C) and OpenNokia3310 (RTL). High.
- The Proteus PCD8544 model is closed. Adafruit, ESPHome and similar are drivers, not device emulations.
- PCF8812 is a 65×102 controller; [PCF8814](https://mylcd.sourceforge.net/files/pcf8814.pdf) is 65×96. The latter matches the Nokia 3410's 96×65 panel, but no source confirmed which chip the 3410 uses. **The 3310 needs neither.** Low.
- No standalone PCF8812 emulation was found.
- 2700 panel: ID commands `0xDA/0xDB/0xDC` and frame commands `0x2A/0x2B/0x2C` were observed. The real panel ID is unknown. Medium.

**Keypad**
- 3310: rows at `0x20028`, direction `0x200A8`, columns `0x2002A` (active low), interrupt on IRQ0. See [djr keypad notes](https://raw.githubusercontent.com/djr-747/nokia-dct3-emulator/HEAD/docs/keypad-input-3310.md). High.
- That document also covers a practical trap: host key taps must be queued over emulated time so the firmware's scan and debounce see them. High.
- MAME's 3310 driver shows the 5-column port layout. High.
- 2700: lori47 has no proof of keypad input yet. Taurus has working RAPS2 keypad code for the X3-00.

**Other processors and companion chips**

| Platform | Besides the main ARM | Conf. |
|---|---|---|
| DCT3 (3310) | TMS320C54x-type DSP with mask ROM plus uploaded blocks. CCONT handles power, clock and ADC; COBBA is the codec; HAGAR is RF. No second MCU found | High |
| DCT3 (5510 only) | Separate MU4 music DSP | High |
| DCT4 | "Lead3" C55x DSP | High |
| BB5 (2700) | DSP inside RAP, with its program in a `DSP0` flash partition. BCM2048 Bluetooth/FM. AVILMA and BETTY sit on a serial control bus | High for presence, medium for DSP type |

- No 8051-type MCU was found in either phone.
- Reusable DSP cores: ngfxe's `ngfxe-cpu-c55x` (Rust, MPL-2.0), and C54x interpreters in djr-747 (C) and bitplane (clean-room). High.
- Projects reaching a UI without running the DSP: djr-747's default mode, c3emu and Taurus. High.
- lori47 found that 2700 startup was once blocked by a Bluetooth HCI initialisation timeout. A minimal BCM2048 response is therefore likely needed. Medium.
- Linux's [retu-mfd.c](https://raw.githubusercontent.com/torvalds/linux/master/drivers/mfd/retu-mfd.c) is a public reference for a related Nokia power chip. High.

**Secure boot ROM (2700)**
- The boot ROM is inside the SoC and in no firmware file. Firmware calls it at `0xFFFF0808`. Taurus, lori47 and c3emu all answer those calls with HLE. High.

### 2.8 Test suites and validation precedents

**CPU suites**

| Suite | Coverage | Notes | Conf. |
|---|---|---|---|
| [SingleStepTests/ARM7TDMI](https://github.com/SingleStepTests/ARM7TDMI) | ARMv4T, 45 files × 50,000 | MIT. Marked experimental. Generated from NanoBoyAdvance, little-endian only. Last commit 2025-06-13 | High |
| [jsmolka/gba-tests](https://github.com/jsmolka/gba-tests), [FuzzARM](https://github.com/DenSinH/FuzzARM), [mGBA suite](https://github.com/mgba-emu/suite) | ARMv4T | ROM-based, need a small GBA harness | High |
| [rockwrestler](https://github.com/RockPolish/rockwrestler) | ARMv5 additions: `CLZ`, `QADD` family, `BLX`, `SMULxy` family, interworking, LDM/STM edge cases | DS ROM; needs DS hardware stubs | High |
| ARMv5TE JSON single-step suite | Not found | [Another project reports the same gap](https://github.com/devgyurak/ninge/issues/14) | Medium |

**Methods worth copying**
- **Differential fuzzing against Unicorn.** Taurus reports 48,000 random programs with no divergence, excluding the two known deviations. High (as reported).
- **Lockstep traces.** ngfxe defines a trace format with replay and diff commands, and runs Unicorn out of process as the reference. High.
- **Interpreter as the JIT's oracle.** Taurus keeps instruction counts identical in both modes, so any run can be replayed. High.
- **Golden LCD frames and semantic checks.** bitplane mirrors the PCD8544 stream to get frame oracles, checks named state predicates, and logs falsified hypotheses. See [structural_regression.md](https://github.com/bitplane/nokia-dct3-re/blob/HEAD/docs/structural_regression.md). High.
- **External protocol peers.** djr-747 and ngfxe test against Gammu or gnokii. High.
- **Honest labelling.** lori47 separates "modelled" from "unmodelled" progress. ngfxe tags each fact by evidence type. High.

**Real-hardware grounding**
- djr-747 ran RAM diagnostics on a Nokia 6110 and two 8210s, then rebuilt its interrupt and timer model from the results. One finding: the Timer0 divider advances on 125 of every 128 pulses. High.
- bitplane documents a needed physical 6110 DSP-bootstrap capture that has not been obtained. High.
- Taurus includes read-only USB probes for a real X3-00. High.

### 2.9 Rust host-app stack (shallow)

| Need | Option | State | Conf. |
|---|---|---|---|
| UI | [eframe/egui](https://lib.rs/crates/eframe) | 0.38.1, 2026-12-15. MIT/Apache. Linux, macOS, Windows, Android, web. Frequent breaking releases | High |
| UI | [Slint](https://lib.rs/crates/slint) | 1.19.1, 2026-11-24. Desktop, Android, iOS. GPL-3.0, royalty-free or commercial license | High |
| UI | Tauri | Used by ngfxe for desktop | High |
| UI | minifb | Used by c3emu; simple desktop window | High |
| UI | winit + wgpu | Underlies eframe | High |
| Android glue | [android-activity](https://github.com/rust-mobile/android-activity) | Supports NativeActivity and GameActivity | Medium |
| Audio | [cpal](https://lib.rs/crates/cpal) | 0.18.2, 2026-08-16. Apache-2.0. Android via AAudio, minimum API 26 | High |
| Debugging | [gdbstub](https://lib.rs/crates/gdbstub) | 0.7.10, 2026-03-10. MIT/Apache, `no_std`. Ships ARMv4T examples | High |

- Another Rust emulator project recommends an API 27 floor for cpal to avoid an AAudio crash on Android 8.0 ([rustalgia-emu PR #157](https://github.com/jsamuelsen11/rustalgia-emu/pull/157)). Low (search-level).
- Working Android precedent for this exact problem: lori47 uses a Java UI, a JNI bridge crate and an AArch64 JIT, without Gradle. High.

---

## 3. Open questions, unknowns and dead ends

**Open questions**
1. Is the 2700's chip RAPS v3.03 or RAPGSM? The service manual should settle it. I did not read it directly.
2. What is the 2700's real CPU clock?
3. Does rsemu's big-endian mode run DCT3 firmware correctly?
4. Is dynarmic usable for BE-32 code?
5. How good is `rsemu-cpu-arm` in practice? It is under three weeks old on crates.io, and I found no independent use of its ARM926 configuration on phone firmware.
6. Under what license can clicky's code be reused?
7. Which LCD controller does the 3410 use?
8. What lies between lori47's date/time screen and a 2700 home screen? The log lists keypad input, SIM indications, security data and secure-service semantics as unfinished or modelled.

**Searched for and not found**
- Public logic-analyzer or sigrok captures of a 3310's LCD, MBUS or keypad.
- A single-step JSON suite for ARMv5TE.
- A silicon-verified ARM7TDMI single-step dataset.
- Rust bindings for MAME's ARM core.
- A 2700 classic emulator that reaches the home screen.
- An open PCD8544 device model in Wokwi or mainline QEMU.

**Limits of this research**
- Important claims were checked against the source pages.
- Many of these repositories are weeks old and were changing during the research.
- The RM-561 report was only partly read.

---

## 4. Blocked or failed URLs

No paywalls or CAPTCHA pages blocked anything essential.

| URL | Result |
|---|---|
| `https://api.github.com/...` (all repository metadata calls) | HTTP 403. Used HTML and raw pages instead |
| `https://github.com/TorratDev/ds-emu/issues/5` | HTTP 404. Search describes it as a planned Rust ARMv5TE interpreter |
| `https://raw.githubusercontent.com/unicorn-engine/unicorn-engine-rs/HEAD/README.md` | HTTP 404, no README at that path |
| `https://raw.githubusercontent.com/defteame/ngfxe/HEAD/src/product-catalog/data/bb5/2700-classic-rm561/product.yaml` | HTTP 404. `facts.yaml` in the same folder works |

**Worth fetching by hand**
- The RM-561 L3/L4 service manual and schematics v1.0. The ngfxe catalog cites them, but I did not locate a download.
- `https://web.archive.org/web/20031110021252/http://ncsp.forum.nokia.com:80/downloads/nokia/toolkits/3330_forToolKit3.1.exe?ref=ncspsupport`: a Nokia 3330 SDK simulator. I did not try it. A user in MAME issue #3810 reported "Forbidden" while another could open it.