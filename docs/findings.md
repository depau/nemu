# Findings — prior-art research, 2026-12-26

Synthesis of the six raw reports in docs/research/. Every claim there carries a source URL and confidence tag; this file only summarizes. **Result correction: the 2700 classic is RM-561, not RM-409** (RM-409 = 5320 XpressMusic, a S60 phone). The user's handset must be checked (`*#0000#` or label under battery).

## The big surprise: this field is hot, right now

Full-firmware Nokia emulation went from "MAME skeleton, NOT_WORKING" (2018–2025) to a wave of working projects in **mid-2026**. Three quarters of the relevant repos are months or weeks old. Prior art is deep for DCT3 and emerging for Series 40. nemu must decide **contribute vs. greenfield** per platform (see architecture.md).

### 3310 (DCT3) prior art

| Project | Lang / license | State |
|---|---|---|
| [djr-747/nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) | C / GPL-2 (mGBA core MPL-2.0) | **Reference implementation.** Unmodified firmware, 29 profiles, calls/SMS/WAP on synthetic cell, FBUS PTY (Gammu works). Active Dec 2026. Own ESP32 dump tool, DSP bench, ROM6 study siblings |
| [jmacato/Noks](https://github.com/jmacato/Noks) | C# / MIT | Boots 3310, desktop + browser, own GSM stack. Idle since Sep 2026 |
| [bialasik/nokia-3310-emulator](https://github.com/bialasik/nokia-3310-emulator) | Rust / no license | Stalled at PIN screen. CPU from rustboyadvance-ng |
| [bitplane/nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) | MAME overlay / unclear | 3210 interactive; best hardware docs (evidence-graded) + clean-room C54x |
| MAME `nokia_3310.cpp` | C++ / BSD-3 | 12 models, all NOT_WORKING, NO_SOUND; useful register/keypad tables |
| [LakoMoor/OpenNokia3310](https://github.com/LakoMoor/OpenNokia3310) | SystemVerilog / GPL-3 | FPGA, boots v5.79/v6.39 unreliably |

Key facts: 3310 firmware unencrypted, checksums only. DSP mask ROM (ROM6) is in no firmware package — but **HLE DSP works** (djr default: no dump needed). One core can cover 3310/3330/3210/3410/8210 (djr already does, 29 profiles).

### Series 40 / BB5 (2700 classic) prior art

| Project | Lang / license | State |
|---|---|---|
| [thorstenduval/Taurus](https://github.com/thorstenduval/Taurus) | C++17 / GPL-3 | **Closest blueprint.** X3-00 (RM-540, RAPS2): home screen, menus, Java games, sound, real time on 2012 laptop via x86-64 JIT |
| [lori47/nokia-series40-emulator](https://github.com/lori47/nokia-series40-emulator) | Rust + Python harness / GPL-3 | **Only project touching RM-561.** Date/time screen. ~4000-line boot report with MMU table, IRQ controller, DSP mailbox, secure-gateway findings + Android APK with AArch64 JIT (for X2-01) |
| [androettop/c3emu](https://github.com/androettop/c3emu) | Rust / GPL-3 | C3-00 (Broadcom SoC, S40 6th): home screen, menus, games, sound. ~100 MIPS interpreted vs 208 MHz phone |
| [defteame/ngfxe](https://github.com/defteame/ngfxe) | Rust / MPL-2.0 | DCT4, 11 phones, phones-as-data catalog (467 products, evidence-tagged). **BB5 deliberately out of scope** (security model). Best "how to add a phone" guide |

BB5 blockers seen so far: secure boot ROM lives in silicon (not in firmware) → must HLE the `0xFFFF0808` gateway (Taurus: image-auth call stubbed to return 1, no crypto needed); DSP/modem handshake timeout resets the phone; battery/power-chip readings make firmware power itself off; interrupt-controller global-mask semantics (offsets +0x88/+0x8C/+0x90) hang the firmware if wrong. **2700 advantage vs X3-00: NOR flash, no NAND** — no OneNAND/XSR translation layer to emulate.

### 2700 classic specifics (raw details: research/2026-12-26-2700-classic.md)

Observed boot behaviour in nemu itself is logged in [bringup/rm561-boot-log.md](bringup/rm561-boot-log.md).

- Flash: **64 MB Intel NOR** (ManID 0x0089, DevID 0x8982), 16-bit bus — verified by ATF flash log. Partitions NOLO/KEYS/PRIMAPP/PASUBTOC/PAPUBKEYS/UPDAPP/DSP0/MCUSW; TOC at 0x40000.
- Firmware files: `rm561__09.98.mcusw` + `.ppm_mh` + `.image_mh_blac` (final: 09.98, 2010-06-09). `.mcusw` unencrypted.
- MCUSW runs in place from NOR at 0xF0100000 (entry 0xF01003D0 per lori47).
- No JTAG route for BB5 S40. Dumping a dead one: Phoenix/JAF/ATF **dead-USB or FBUS** flashing (RM-561 not on the no-dead-flash list); last resort chip-off, with a programmer and adapter to be chosen once the NOR's package is confirmed (probably BGA, not TSOP).
- Firmware archived: archive.org `Nokia_BB5_firmwares` item has `2700c RM-561.zip` (2.6 GB, needs IA login).
- Unresolved: exact RAP variant (service manual says RAPS v3.03 + AVILMA/BETTY; LPCwiki says RAPGSM; firmware strings name RETU/TAHVO too), CPU clock (203 vs 235 MHz), keypad matrix and vibra wiring (need the schematic PDFs).

## Why not EKA2L1-style HLE

EKA2L1 replaces the Symbian kernel/servers with host code — it exploits a stable OS API boundary. **Series 40 has none** (direct hardware access), so nemu must be a hardware-level emulator like Taurus/djr/ngfxe. EKA2L1 still teaches: CPU backend interface, block linking, GDB stub, device profiles.

## Known threats (from what stalled others)

1. DSP handshake at boot — firmware waits on shared-RAM mailbox words; without an answer it never proceeds (3310: 0x100FE/0x10002) or resets (BB5: reason 0x18 timeout).
2. Watchdogs & "CONTACT SERVICE" self-tests (CCONT reg 0x0E, checksums, DSP alive, per-unit calibration data).
3. Interrupt controllers with quirks (3310 Timer0 divider skipping 3 of 128 pulses on real hardware; BB5 global mask/mask nesting).
4. NOR flash semantics (only clear bits; programming model).
5. Missing per-unit data (FAID/EEPROM consistency on DCT3; RPL/NPC certificates, IMEI on BB5).
6. Real-time performance on Android (djr's 3410 Android front end: 41–44% speed on an HMD Terra M interpreter; lori47 solved with an AArch64 JIT; Taurus's JIT: 35 s → 4.4 s).

## Validation methodology worth adopting

- Differential fuzzing interpreter↔Unicorn (Taurus: 48K programs, no divergence), interpreter as JIT oracle.
- Lockstep trace format with replay/diff (ngfxe).
- Golden LCD frames + named state predicates (bitplane).
- Real-hardware grounding: djr re-measured RAM diagnostics on real 6110/8210s (found the Timer0 quirk); Taurus ships USB probes for a real X3-00.
- Honest labelling of modeled/unmodeled + evidence tags on every hardware fact (lori47, ngfxe).

## Hardware knowns for the two targets (details in research/)

**3310**: MAD2WD1 ASIC (ARM7TDMI BE32 + C54x ROM6 @ 45.5 MHz), 13 MHz MCU, 2 MB NOR @ 0x200000 (boot entry 0x200040), 128 KB SRAM @ 0x100000, DSP shared RAM @ 0x10000, MAD2 regs @ 0x20000, PCD8544 LCD (data 0x2002E / cmd 0x2006E), 4×5 keypad matrix, CCONT power/ADC/RTC I²C-ish @ 0x2002C/0x2006C, vibra PWM: enable reg 0x15 bit 4, control 0x1B (mode 6:5, freq 4:0) — waveform per setting **undocumented** (oscilloscope on a real 3310 would settle it).

**2700c**: RAP-family ARM926EJ-S, secure-ROM gateway 0xFFFF0808 (HLE'd by all three predecessors), IRQ controller 0x40000000 (+8 pending, mask semantics matter), peripherals from 0x20020000, LCD 240×320 (panel ID unknown), vibra driven by AVILMA (reg encoding unknown), BT/FM BCM2048 must answer HCI init or boot blocks.

## Haptics summary (raw details: research/2026-12-26-android-haptics.md)

- Nothing is guaranteed on any Android device; probes lie (Galaxy S26 Ultra: compose() returns success, zero felt output). Therefore: probe + user override + test button in settings.
- Ladder: API 37.2 Builder/Preset (auto fallback) → 31 Composition (real primitives, no fallback, risky) → 29 predefined CLICK/TICK → 26 waveform+amplitude → 27 HapticFeedbackConstants → click sound only.
- Key feel: press CLICK > release TICK, 10–20 ms pulses, 5–50 ms tactile latency budget, no jitter.
- Firmware vibra: separate USAGE_MEDIA channel; loop on "on", cancel on "off"; map 3310's mode/freq registers to amplitude/source strength only after measuring a real phone (9500 RPM ≈ 158 Hz ≈ LRA resonance).
- iOS: Core Haptics AHAP transient (press, sharpness up) / continuous (vibra, live intensity control).

## Legal position

Firmware = Nokia copyright; "Nokia mobile is dead" is not a legal doctrine. Working consensus of every project surveyed: **ship no firmware**, users supply dumps of their own phones; no Nokia/HMD takedown known against an emulator. EU Directive 2009/24/EC Arts. 5–6 cover observing and testing a program, and interoperability. Not legal advice. We ship no firmware; dumping one's own device is the user's affair.

## License constraints for nemu code (must pick before reuse)

- Reusable permissively: mGBA ARM7 core (MPL-2.0), rustboyadvance-ng (MIT), dynarmic (0BSD), MAME driver (BSD-3), QEMU-C54x knowledge (GPL-2 docs).
- Copy-left islands: djr (GPL-2-only, OpenSSL exception), c3emu/Taurus/lori47 (GPL-3), Unicorn (GPL-2-only → incompatible with both GPL-3 and Apache-2.0 cpal per c3emu's note).
- Clean Rust cores: ngfxe `Arm7tdmiBe32` (MPL-2.0, big-endian, proven) for the 3310; `rsemu-cpu-arm` (MIT, ARM926EJ-S+MMU+JIT, brand-new) or a GPL-3 c3emu-derived core for the 2700. **GPL-3 core + Apache-2.0 audio is fine; GPL-3 + Unicorn is not redistributable.**
- Shared-core requirement (checkbox): Jazelle BXJ treated as BX works on real S40 firmware (c3emu, Taurus agree).
