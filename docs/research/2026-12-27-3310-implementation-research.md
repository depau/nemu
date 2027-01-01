# 3310 (NHM-5) implementation research

Date: 2026-12-27. Evidence: an emulator built on
nemu's crates, not a question of whether DCT3 boots — three prior projects
did — but of which of nemu's existing seams it fits and what has to be
researched further before code.

## Executive summary

- **Boot shape.** The 3310 starts at address 0 in a 256-byte internal boot
  ROM. It maps flash at 0x200000, enters the flash reset vector at
  0x2000040 (config word 0x590F6520 for v5.79), stages a DSP
  program-upload ping-pong (two loader uploads, one resident-init upload),
  and boots no further than a blank screen until the DSP self-test
  completes. The CCONT, MAD2 internal registers, PCD8544 LCD, keypad
  matrix and in-flash EEPROM must all be answered on the way up. [H —
  djr-747/nokia-dct3-emulator architecture-3310.md; MAD2 interface from
  2026-12-26-3310-hardware.md (M)]
- **Only two known blockers are structural.** (a) The 2700 classic is
  little-endian with an MMU-capable ARM9; the 3310 is big-endian (BE32)
  with a v4T core and no MMU. (b) The DSP and RF stack are not modeled by
  any emulator so far at DCT3's level; every prior project HLEs the
  phone's minimal DSP boot handshake and stops short of real GSM. That is
  fine for nemu M3: the goal is a working phone UI running real firmware,
  not a radio. [H]
- **Seam fit.** Of the seams the Auditable Phones as Data audit names, all
  but the CPU-core one are accounted for by the same family trait the 2700
  classic uses (storage 2MB fits nemu's per-machine model as-is; KDL
  profile is generic enough). The core seam is the real decision: the
  investigation below concludes a **unified `nemu-cpu-arm926` parameterized
  by architecture version and byte order is worth attempting**, and
  byte order is the load-bearing hard part, not the MMU. [H, from code]
- **No firmware or EEPROM data exists yet** (section 5), and the ROM6 DSP
  mask ROM of the 3310's MAD2 is not publicly dumped. Both were research
  tasks, not blockers, for prior projects: djr runs on a user-supplied
  `.fls` and a factory-eeprom it ships as compiled defaults; bitplane uses
  an acquired 8210 ROM6 for cross-product trials and synthetic NVRAM
  records that boot v5.79 and v6.39 cleanly to idle. nemu can do the same
  two-file scheme: user firmware + user-or-nemu-synthesized EEPROM area
  image. [M]

## 1. The unified parameterized ARM core — investigation status

Working direction (user, 2026-12-27): one core crate, `nemu-cpu-arm926`,
parameterized for ARMv4T big-endian use instead of a separate
`nemu-cpu-arm7` crate. Not final until this investigation and the needs
of the JIT agree.

### What an ARM7TDMI actually needs, mapped to this crate's code

| Need | Where in `nemu-cpu-arm926` | Cost |
|---|---|---|
| No MMU, identity translation | Already there: `walk()` at lib.rs:852 returns `va` with all permissions when `sctlr & 1 == 0`; the TLB becomes a host-pointer cache; CP15 reads via MCR/MRC made undefined for v4T | one config flag + a few match arms in `cp15_read/cp15_write` |
| ARMv4T encoding (no BLX/CLZ/PLD/LDRD/STRD, no v5 interworking) | arm.rs:254 (BLX imm), arm.rs:343 (CLZ), arm.rs:355 (BLX reg), arm.rs:263 (PLD skip), arm.rs:102 (BX/BLX decode guard), thumb.rs:307 (t_blx_suffix), thumb.rs:23/242/425 (interworking BX/BLX), LDRD/STRD path in arm.rs | gate ~8–10 match arms behind an arch-version field; decode stays one table |
| v4T semantics the v5 core gets wrong | no interworking on `ldr pc`, `ldm {pc}`, `pop {pc}`; misaligned LDRH/LDRSH/STRH; LDM with base in register list; STR of pc (+8 vs +12); no alignment-fault bit | each needs a manual check against the ARM7TDMI ARM ARM; a handful of small conditional corrections. **Verify each against the manual before gating; not yet done.** |
| BE32 byte order | `load`/`store` (lib.rs:1039–1093), `ld32`/`ld16` rotation paths (lib.rs:1107–1121), `fetch_word` in block.rs (halfword swap within a word), plus any device that copies bytes | **the real cost.** Either a const generic/type param on `Cpu` (no runtime branch, but layout must stay `repr(C)` for the JIT: jit::layout) or a runtime endianness flag (a xor/branch on each sub-word access). Only byte and halfword accesses xor (`addr ^ 3`, `addr ^ 2`); words and LDM/STM are layout-invariant. |
| Multiple machines in one process, determinism (state hash), wasm | `Cpu` already owns a per-instance `Box<dyn Bus>`; no globals observed in the core path; icount contract is exact | no change observed [M, needs the "no globals" claim spot-checked against `fxhash` use] |

### Where the two candidate plans stand (what code the investigation has read)

**Unified (in-crate parameterization), observed cost:**
- Pros: one decode table, one test suite (llvm-mc `armv5te-none-eabi`
  triple gains a `armv4t` sibling), the JIT's fixed `Cpu` layout can stay
  `repr(C)` if endianness is a type parameter; the JIT lifter assumes
  v5TE+LE and can simply refuse to attach to a v4T/BE instance (fine at 13 MHz); host-side, one `Cpu` type keeps
  family-rap and any future family-dct3 honest about which features exist.
- Cons: the MMU state (sctlr/ttbr/dacr/fcse/ifsr/dfsr/far) and
  `host_page` raw-pointer TLB paths are structurally present in every
  access; an ARM7 machine runs with SCTLR=0 forever and never faults on
  translation, but each fast access still carries the tag compare and
  permission check. Measurable, not decidable, by reading: needs a
  boot-time benchmark. **Do not guess — measure.**

**Separate `nemu-cpu-arm7` (ngfxe lift), observed facts (repo inspected
2026-12-27, defteame/ngfxe, MPL-2.0, src readable):**
- It is **Rust**, `#![no_std]`, nothing allocates in `step` [H —
  crate root and README]. Not C; no bindgen; wasm-clean in principle.
- The core is `Arm7tdmi<V, B>` — mGBA's ARM7TDMI **ported to Rust**
  (cpu.rs/exec_arm.rs/exec_thumb.rs keep mGBA's notice; declared
  equivalent to mGBA's dispatch tables index for index) [H].
- **BE32 already exists**: `CoreVariant` has `Arm7tdmiBe32` and
  `Arm7tdmiLe` as first-class variants, byte order threaded through the
  variant [H — variant exports in lib.rs].
- **Conformance-tested**: SingleStepTests/ARM7TDMI (MIT, 50k vectors),
  with golden files pinning mGBA's 14 known corner-case behaviors
  (R15 operands, MSR masks, multiply flags, BLX(2)...) [H — README].
  mGBA's lineage is the same core djr runs on stock DCT3 firmware for
  3.7 billion cycles [H] — the most DCT3-proven interpreter in
  existence.
- Bus seam: its own `ArmBus` trait (ack-based, FetchRegion, WaitStates) —
  nemu's `Bus` (read8/16/32 + host_page) would need an adapter layer,
  not dissimilar in size to the family bus adapters nemu already writes.
- Dependencies: five ngfxe workspace crates (ngfxe-bytes, digest,
  isa-arm, emu-core, emu-state) — a lift either vendors those paths or
  takes the crate as a dependency; state-hashing visitor (`Visit`) fits
  nemu's determinism must-holds directly.
- Size: ~250 KB of Rust for the whole interpreter; nemu needs mGBA +
  variants + bus + regs, not the LST1 trace/tripwire/run-ahead extras.
- Cons of the lift: a second CPU crate forever; JIT lifter refuses a
  second core (interpreter-only for DCT3 — fine at 13 MHz); host plumbing
  (icount/poll_at analogues) duplicated across two core crates; every
  ARM fix applied twice; and its icount model is mGBA's `cycles` cache,
  not nemu's exact-icount contract — the family machine would bridge
  that (djr's own "faithful-relative, approximate-absolute" timing
  suggests this bridge is real work [H]).

**Observation (not a decision):** the unified plan's hard part is small
and localized (endianness on sub-word accesses); the separate plan's hard
part is permanent (two cores forever). The user has since picked the
unified core as the direction (section 6.1), the ngfxe lift is the
fallback, and the experiment below settles it.

### 1.5 Does 3310 firmware depend on instruction-level cycle counts?

nemu's clock is one tick per retired instruction; a real ARM7TDMI takes
several cycles for many instructions. Reviewed 2026-12-27 from other
projects' documents and MAME's source. **The firmware itself was not
searched for delay loops.**

- djr runs stock firmware on a cycle-approximate mGBA core (GBA waitstate
  numbers, empirically calibrated to ~2.7 cycles/instruction) and calls
  the result "faithful-relative, approximate-absolute" — the full UI runs
  [H, architecture-3310.md].
- The phone has clocks of its own: MAD2 programmable timer (MAME models
  33055/256 Hz and 1057 Hz), FIQ8 (1 kHz in MAME, 100 Hz per bitplane),
  CCONT RTC, watchdogs [M, MAME driver]. In nemu those advance by icount
  deltas, as the 2700's timers do. That the firmware takes all its times
  from them is an assumption [I]: a delay made of counted instructions
  would last wrong by the ratio of the real cost of its loop to the
  average.
- Only counter-example found: bitplane's LLE-DSP stall at a provisional
  13 MHz rate — native ROM6 code, out of M3 scope (HLE responder) [H].
- ngfxe times instructions differently per core (ARM9TDMI cycle classes
  in eighths for its arch core, mGBA `cycles`/`nextEvent` for its mGBA
  core) and phones run on both: the CPI is a family-layer modeling
  constant, not a core property [H].

Answer: no dependence on instruction-level cycle counts is known, but the
first boot has to show it. The question is the same for both cores, so it
does not decide between them. The DCT3 family converts
icount to guest time with an effective-CPI constant (djr's ~2.7 is the
starting value); the 2700's speed machinery is untouched. Backstop if a
hidden dependency appears: a hash-pinned boot-to-idle instruction-count
regression once the 3310 boots.

## 2. DCT3 boot recipe (what must be modeled for M3)

From djr's architecture-3310.md [H] and 2026-12-26-3310-hardware.md [M],
plus mad_reset.S [H — open reference asm, GPL-2 exception granted]'s 26-
instruction / 75-cycle reset sequence:

1. **Power-on:** fetch at 0x0 from the internal boot ROM (256-byte page
   mirrored across the first 64 KiB). mad_reset.S or a dumped bootrom
   page (both supported by djr) enters flash with config word
   `0x590F6520` (v5.79) written to the bus controller at 0x40000, mapping
   flash in at 0x200000.
2. **Flash reset vector:** 0x2000040; the first 64 bytes are config and
   identification data.
3. **DSP upload (the boot gate):** ping-pong copy of 1 KiB blocks to
   shared RAM (djr counted two loader uploads at 0f00 and ff80 entries, one
   resident init at 2c75 for the captured 8210; MAD2's DSP reset wiring is
   product-specific — 3410 needed `{0x53,0x04,0x01}` not `{0x53,0x04}`).
   The MCU polls shared words (0xfe/0x100) until the DSP clears them,
   then resets and re-releases the DSP; blank screen until self-test
   returns `0x0006` verdict with flag `0xc4` and command `0x0d` completes
   zero-fault [H bitplane rom6_dsp_bringup.md].
4. **Without a DSP model (HLE):** djr's "DSP responder" satisfies the
   handshake so the MCU proceeds; the phone boots to a UI. bitplane's
   cross-product trials (3310 v5.79 and v6.39 MCU images on the acquired
   8210 ROM6) reached idle, calls and SMS with a synthetic NVRAM/records
   base [H]. For M3 nemu HLEs the same minimal responder; ROM6 LLE is
   out of scope (mask ROM not dumped publicly; bitplane's is private).
5. **CONTACT SERVICE gates:** a checksum-ish verification of the flash
   header and the FAID computation (the flash-check XOR and the FAID are in
   2026-12-26-firmware-formats.md). The DSP self-test failure is the
   other gate (see 3).
6. **CCONT/RTC, LCD (PCD8544 via MAD2 SPI), keypad 4×5 matrix, buzzer/vibra
   PWM, charger/ADC:** all modeled faithfully by djr [H]; register maps
   are in 2026-12-26-3310-hardware.md [M]. The 3310's ADC channel map has
   a channel-dispute noted in the hardware doc (ch 2–6 agree across
   bitplane/blacksphere, ch 0/1/7 disputed) — needs one look at djr's
   model to settle, or a dump from a real phone.
7. **NVRAM:** 3310 stores the EEPROM area in flash at 0x1D0000 (192 KiB).
   bitplane documents a version-3 journal, base record 0x4800 for NHM-5
   (3350 uses 0x3800, 3410 0x1390), per-record header checksum of
   destination+payload, one uncommitted record skipped (`31ff`) [H].
   nemu plan: ship no EEPROM; synthesize a journal from the
   records grammar, or accept a user-supplied image. See section 5.

## 3. What the host needs

The de-facto `RapMachine` surface (`crates/nemu-family-rap/src/lib.rs`,
read 2026-12-27) covers everything DCT3 needs with only these generalizations
(auditable-phone-isms A3/A4/A5/A8 and D2/D3 confirmed, D1 dissolved: the
two files users supply make the "fixed firmware filenames" and "load
mcusw" paths disappear entirely for this family):

| DCT3 need | Current RapMachine shape | Change |
|---|---|---|
| 13 MHz clock | `CPU_HZ` hard-coded 235 MHz; `speed.rs` uses it directly | machine reports cycles→time, or family constant per-profile |
| 84×48 monochrome LCD | host `is_picture()` heuristic + panel-ID; 240×320×3 bytes/px hard-coded (A4) | generic frame sink: (w, h, format) + a frame buffer per profile |
| 2 MiB flash save | `Saved { flash: Vec<u8>, rtc: [u16;4] }`, 64 MB Nor assumed (A8) | size from profile (A8 fix benefits both families) |
| EEPROM data | n/a — 2700 stores settings in flash blocks | DCT3 CFG lives in the same 2 MiB flash save; no extra store. A synthesized or user-supplied journal section loads as a `FlashChunk` |
| Card/USB/BT absent; serial instead | plug_usb, insert_card, with_bluetooth | DCT3 machine simply lacks them (the 3310 has no USB); it has an FBUS serial cable. Decision (2026-12-27): `plug_serial` / `unplug_serial` in the take_outputs shape — the host takes bytes the phone sent and feeds bytes back between two runs, so input recording works; deterministic, no handle in the core. PTY/TCP endpoint is host-side. **Line-rate pacing (115200 baud ≈ 87 µs/byte) belongs to the family** — feeding all at once overflows the phone's buffer. A CTS/plug-detect line, if it matters, is part of plugging in. MBUS only when something asks for it. No code before the boot reaches the display. |
| DSP events | `take_outputs() -> VecDeque<dsp::Event>` | same pattern, same `dsp::Event` types (no second buzzer type; move the type to nemu-core when a second family needs it). DCT3 events: LCD frames, buzzer tones, vibra. Charger and keypad scan are not host outputs as far as seen — keypad comes in via set_key as today |

In `nemu-firmware`:
- **D2, fixed 2026-12-27:** `load_fls` gave the CPU's address as the offset; it is 0 now, and
  `load_fls_at` places an image of the EEPROM area alone.
- **D3:** `TooBig` rejects >2 MiB; 3330/3410 (4 MiB) rejected — make the
  cap a profile fact or bump to 4 MiB when those models come.

## 4. KDL profile sketch for NHM-5 (draft)

Mirrors rm561.kdl's density; every fact carries an evidence tag; several
values are placeholders pending targeted research (ADC dispute, PPM
anchor). Do not treat as final until the open items resolve.

```kdl
model name="NHM-5" family="dct3" alias="3310" firmware="5.79" {
    // Entry: flash mapped at 0x200000, code at 0x200040 after the boot ROM
    // (or mad_reset.S) hands off. First four bytes 20 65 0F 59.
    entry 0x200040 evidence="H"

    component "cpu" id="arm7tdmi" evidence="H" core="arm7tdmi" endian="big" {
        clock-hz 13000000 evidence="H"
    }

    component "nor-flash" evidence="H" size=0x200000 {
        base 0x200000 evidence="H"
        // EEPROM-in-flash
        eeprom-offset 0x1D0000 evidence="H"   // 192 KiB, MAME '3310 virgin eeprom 003d0000.fls'
    }

    component "dsp" evidence="M" {
        // MAD2's C54x, ROM6 mask not publicly dumped. HLE responder for M3.
        hle "boot-responder" evidence="I"
    }

    component "lcd" evidence="H" width=84 height=48 {
        controller "PCD8544" evidence="H"
        //SPI wiring via MAD2 — placement facts needed
    }

    component "keypad" evidence="H" rows=4 cols=5 evidence="H"
    component "buzzer" evidence="H" { pwm-reg 0x2001A evidence="M" }
    component "vibra" evidence="M" { pwm-reg 0x2001B evidence="M" }
}
```

## 5. Firmware and EEPROM sourcing

**Answered 2026-12-27.** Later that day the user had the images downloaded. They are
in `firmware/nhm5/`, which git ignores, with a list of sources and hashes. 5.13, 5.79,
6.07 and the empty EEPROM area have MAME's CRC32; 6.39 is there with all 22 language
packs. 5.79 is in a MAME set on archive.org, no longer at mobile-mp3.narod.ru.

**First program on our CPU:** MADos, a free operating system for the 3310 (LGPL, built
from [source](https://github.com/g3gg0/mados)), ran on `Cpu<Arm7tdmiBe>` in a throwaway
machine of 130 lines, up to its main screen with the battery voltage. It needed RAM, flash, the
LCD, FIQ 4 and 8, the CCONT's ADC, the slow counter (registers 4 and 5) and bit 7 of register
0x18 to clear itself, but no DSP and no EEPROM. That makes it a good first goal for the machine.
Its delays are counted loops that it calibrates with the slow counter. Stock 5.79
started there too, but showed nothing.

- **archive.org `Nokia_DCT3_firmwares` is alive, but its NHM-5 files are
  Windows `.exe` self-installers only** — `nhm5_579.exe`, `nhm5_mcu0639.exe`,
  `nhm-5_5.13.exe`, `nhm5_mcu0633.exe` and more; no plain `.fls` for the
  3310 in the full listing [H — listing read 2026-12-27].
- **cosconor.fr hosts raw `.fls` in a browsable index**: `3310 v6.39
  Converted MCU+PPM B.fls` (1.8 MB), `FuBu3310 v6.39 (PPM B).fls` (2.0 MB),
  `N3310 v6.39 [EDITED OPER. LIST].fls`, plus `Nokia 3310 v6.39 (MCU + all
  PPM).zip` [H — index read 2026-12-27].
- **A public 3310 virgin EEPROM exists**: `Nokia 3310 virgin EEPROM.pmm`,
  same site [H]. It is the image that MAME lists, in 24 records of 0x2000 bytes with a
  header of 9 bytes each (0x0B, three bytes of address, ...).
- **MAME driver re-verified from current source** (`src/mame/nokia/
  nokia_3310.cpp`, BSD-3) [H]: v5.79 CRC32 `26b4f0df` SHA-1 `649de05e…`;
  virgin EEPROM loaded at chip offset **0x1D0000**, 0x30000 bytes, CRC32
  `8393b1f7` — independent confirmation of the D2 fix (ROM_LOAD offsets
  are chip offsets). MAME marks the internal boot ROM and all three DSP
  ROMs `NO_DUMP` [H].
- **ROM6: still not public.** MAME's 3310 DSP ROMs are `NO_DUMP` [H];
  bitplane's capture is a private 8210 ROM6, its 3310 trials note "the
  NHM-5 mask is not acquired" [H]; djr boots with an HLE responder and no
  ROM6. Not a blocker for M3 (HLE path).
- Both indexes were online on 2026-12-27. Takedowns were not researched.
- djr's compiled-in factory EEPROM defaults are GPL-2-derived data — nemu
  ships nothing of them; it synthesizes its own template under the
  documented records grammar (version 3, base record 0x4800 for NHM-5,
  checksummed headers, one uncommitted record skipped) [H].
- **Bottom line:** a user can obtain a raw `.fls` today (cosconor.fr
  v6.39; a v5.79 rar of matching size exists at mobile-mp3.narod.ru [M])
  and a public virgin EEPROM reference exists. nemu's support path — raw
  `.fls` via `load_fls`, optional user EEPROM via `load_fls_at(path,
  0x1D0000)`, synthesized template otherwise — then needs nothing that
  nemu would have to ship [I: no template exists yet].

### What an image says about itself

A profile names no firmware version, so the family's crate has to read it from the image. All
numbers in the image are big-endian. All of this was checked with the images of 5.13, 5.79, 6.07 and
6.39, except where it says otherwise.

- **Version, date and model:** the word at flash offset 0x3C is the CPU address of a second word,
  which is the CPU address of the record: 32 bytes of text with the version, the date and the
  product type (`NHM-5`) on a line each. Subtract 0x200000 for the offset. In 3310 v5.79 the record
  is at 0x2001FC, as in all of ours [H, djr's [board-profiles.md](https://github.com/djr-747/nokia-dct3-emulator/blob/main/docs/board-profiles.md)].
  Without it, the image is not recognised.
- **Language pack:** it starts with `PPM` and a 0 byte, then at +4 text in the same form:
  version, date, product type, copyright. Its letter and a 0 byte are at +0x28
  [H, [source](https://nokiaport.de/RE/?p=ppm)]. Its version and date can differ from the program's.
  Modified images may have no mark: RetroHack 1.00 and ShadoW 8.1 have none at a 64 KB boundary,
  and their version records say `V 01.00` and `MOD 8.1`.
- **Where the language pack starts** depends on the version: 0x120000 before 3.24, 0x130000 from
  4.06, 0x140000 from 5.47 [H for 5.13 and later, [table](http://www.nokia-tuning.net/index.php?s=flashadress)]. It fits the two single addresses that we
  had. Look for the `PPM` at each 64 KB and do not rely on the table.
- **Settings:** at 0x1D0000 in all versions [H, the same table and MAME].

### Privacy rule

A real phone's EEPROM image carries its IMEI and phonebook: private. It
never goes in the repository and is never sent to any
service; it stays on the user's computer, read by nemu at boot only.
Only the synthesized template ships.

## 6. Decisions (2026-12-27)

1. **ARM core — direction chosen by the user, 2026-12-27:
   one core with compile-time variants**, ARMv4T
   beside ARMv5TE, **provided a small experiment shows it costs the 2700
   nothing**; the separate ngfxe-derived ARM7 crate is the fallback. The
   variant (instruction set, CP15 or none, byte order) is a type or const
   parameter of `Cpu` — no runtime switches on memory accesses or in
   handlers. Evidence bar for "the 2700 does not notice": state hashes
   unchanged, boot and gameplay timing within noise over ≥3 interleaved
   runs (with the hashes of the base
   commit as the reference). Overturning conditions: measurable slowdown, changed
   hashes, special cases spreading through handlers, or 3310 firmware
   depending on cycle timing (no case known, see section 1.5).
   nemu-jit may stay ARMv5TE-only and must refuse
   other variants by type. docs/architecture.md's separate-core entry changes,
   with the date, when the experiment settles it.
   **Result of the experiment, 2026-12-27**: the hashes of the
   2700 are unchanged, with and without the JIT. The interpreter runs 1.1 % fewer host instructions
   than before, the JIT about as many. In cycles, the JIT shows no difference beyond
   that between two copies of the old program; the interpreter alone needs about 3 % more at boot in the
   normal build, but 0.6 % fewer if all functions are aligned to 64 bytes and 4 % more at 32, which
   points to the place of the code, not to more work. All 2.25 million vectors of
   SingleStepTests/ARM7TDMI pass, except for 87 437 in which the architecture leaves the result open.
   The big-endian accessors needed one helper, and ARMv4T about 15 small conditions.
2. **EEPROM strategy: both, decided by the user, 2026-12-27.** nemu
   synthesizes its own journal template (version 3, base record 0x4800
   for NHM-5, checksummed headers; the public `.pmm` at cosconor.fr and
   MAME's hashes are references to validate against) so a new 3310 just
   starts, and loads the user's own image when supplied. djr's compiled-in
   defaults are GPL-2-derived data — nemu cannot ship them. User images
   are private: see the privacy rule at the end of section 5.
3. **DSP scope — settled by default.** HLE boot responder for M3; RF/
   speech later; ROM6 LLE research-only until a mask dump surfaces.
4. **ADC channel dispute (0/1/7)** — settle from djr's model docs or the
   user's real phone dump, before the profile lands.
5. **Serial cable — settled.** plug_serial/unplug_serial,
   take/feed bytes between runs, family paces at line rate, host owns the
   PTY/TCP. In the app it appears as the "Cable" card. FBUS PTY (gammu)
   becomes a slice after the boot reaches the display.

## 7. The machine, 2026-12-27

`crates/nemu-family-dct3` runs, all without a network:

| Firmware | How far, with Nemu's SIM card |
|---|---|
| MADos (without a card) | menu, keys, reboot, off |
| 5.13, 5.79, 6.07, 6.39, RetroHack 1.00, with Nemu's settings | standby after 10 s, in English |
| 5.79 with the settings in MAME's image | asks for time and date, then standby |
| the same with the public empty settings (CRC 8393b1f7) | asks for the security code and refuses 12345: they are locked to another IMEI |
| 6.07 Mod4, 6.33 Mod3, 8.1, all by ShadoW | start animation of their own, standby, menus, games; with their own settings, too. They wait at the start until register 0x2A of the keypad reads exactly 0x7F, so it has seven lines \[H\] |

**Settings of our own.** On an erased area the firmware formats the journal and the rest itself. It then only misses what
the factory writes. Five values over erased memory are enough (`settings.rs`), offsets in the EEPROM:

| Offset | What |
|---|---|
| 0x11C, 32 bits | sum of the bytes 0 to 0x11B; else "contact service" |
| 0x256, 16 bits | sum of 0x120 to 0x255 without 0x154 and 0x155; else "contact service" |
| 0x57C | 0 = Net Monitor off; 0xFF is on, with test 1 |
| 0x670 | wrong security codes so far; from 5 on every code is wrong |
| 0x672, 16 bits | sum of the IMEI as text, and 17 if the phone is not locked (0x2E7DEA in 5.79; 36 and 57 are kinds of lock); else it asks for the security code at each start |

With only these it runs, but everything that the user has not set is read from erased memory: Snake was faster than level 9
with a level that could not be changed, there was no ringing tone, and a picture message of 65535 letters went past the end of the
RAM. The user's part, 0x79C to 0x4357, has to be **0**, as in two used phones and in the public empty settings. Then:

| Offset | What |
|---|---|
| 0x687 | animation at the start: 1 = the hands, 2 = Orange, 3 = Itineris; 0 = none |
| 0x6A8, 0x6B0, 0x6B8, 0x6C0, 32 bits each | length of the last call, all, received and dialled calls: 0, as "Clear timers" writes them \[H, 5.79 and 6.39\]; erased, the phone shows 255255255. In the 3410 they are 24 bits each at 0x6B6, 0x6BC, 0x6C2 and 0x6C8, the alarm's time is at 0xB18 (hour, minute, 0) and the list of its reminders is 40 bytes at 0xB1C \[H, v5.06c\] |
| 0x758 | last service command, up to 0x1F bytes |
| 0x7A0, 0x7C5, 0x7EA | the user's text, the operator's text and the picture at the start |
| 0xC50 to 0xCAF, 0x34E0 | stay 0xFF. With 0 in the second, the keys are locked |
| 0x1534 | names of the profiles from "Silent" on, 5 of 0x14 bytes |
| 0x1598 to 0x166F | the games. 0x159A is the level of Snake, 0 to 8; 0x1660, 0x1661 and 0x1662 are lights, sounds and shakes. In a real phone that nobody had played on: off, on, on |
| 0x1670, 0x22F0 | picture messages, 8 of 0x190 and 6 of 0x100 bytes. A new phone from Nokia has some |
| 0x3B4C | how the 6 profiles sound, 12 bytes each, see `settings.rs`. "Restore factory settings" writes Nokia's own \[H\] |

All menus of 5.79 were tried that way, 1327 pictures. A new phone shows the same there as after "Restore factory settings", but for the T9 dictionary: at the
first start with a new SIM card the firmware takes the one of the card's language (0x685). The reset writes 6219 bytes; it
leaves out the games, the picture messages, the texts at the start and the SIM card. The profile in use is 0x682. The reading routine of 5.79 is
0x2EF2C4 (offset, address, size), the writing one 0x2EF294.

The code is stored at 0x66C, mixed with the last four digits of the IMEI, as bitplane found; the firmware makes 12345 if there
is none. The phone has no IMEI: `*#06#` shows question marks and the check digit 4. 0x67C and 0x68E are the language.

**A search for a network must be answered**, else the firmware starts the phone again on its check every 31 s: 0x55 with the
measurements (0x8B, 40 empty places), 0x56 with "not found" (0x8A) and the number of each channel asked for. The second was
found by trying.

What the DSP answers, the CCONT and the SIM reader are from bitplane's documents; its code is BSD-3-Clause, contrary to
djr's. The card is ours (`card.rs`, GSM 11.11): network 001 01, no PIN, 100 names, 15 messages, no secret key.

**The light** \[H, MADos' lights.c\]: bit 1 of register 0x33 for the display, bit 3 of 0x20 for the keys if the same bit of 0x24
is set. 5.79 switches both off 30 s after the last key.

**Sound.** Tunes and games play on the buzzer. For a rest its divider goes far above what one hears. The keys click in the
earpiece, through the DSP: the halfwords 0xAE and 0xB0 of the shared memory are two tones in quarters of a hertz, 0xB6 how
loud, taken over with the next command at 0x30000. The digits have the tones of any telephone, 5 is 770 and 1336 Hz; the
other keys 900 Hz \[H\].

**Calls** need a channel for speech, though Nemu sends no speech on it. The phone rings on the channel for signalling if the
setup has the element "signal", otherwise it waits for one for speech \[M, 6.39\]. It also answers there and talks, but then
counts the call as missed when the other side hangs up \[H, 3310, 3410 and 8210\]. So the cell assigns a full-rate channel
when the phone rings, or has dialled. The phone asks the DSP for channel 0xC1, wants a 0 in the confirmation (0x89), and
sends its messages with the kind 0xB0 from then on \[H, bitplane; H\]. When the call is answered, the firmware switches the sound on by
itself: command 8 of the DSP at 0xA8, 0x860B, with the bits 0x0201 \[H, bitplane; M\]. Nemu does not look at that, it
knows when a call is connected.

Register 0x1E is not a loudness but the width of the buzzer's pulses, in 256ths of a period: MADos plays samples of 8 bits
with it \[H\]. The firmware has five widths for each semitone, one for each volume (5.79: table at 0x32C9F8, 5 bytes a
note): 11, 17, 25, 34 and 71 for 2093 Hz, but 4, 7, 11, 16 and 92 or similar for others. They make up for the buzzer's
response, so that all notes are as loud \[M\].

How it sounds is measured \[M\], on ringing tones in videos of real phones (YouTube Dt7OxJWt5dA, Lu0NUlBtc_o, YJNySc2L8OU,
archive.org youtube-TOc84Z-y8g8), aligned with the notes that 5.79 plays here. Narrow pulses with the firmware's widths
through one curve explain 2070 harmonics of the first with a median error of 0.9 dB; a square wave misses by 9 dB. The
curve in `models/nhm5.kdl` is the mean of the three from YouTube: nothing much below 1.5 kHz, all from 2.2 to 6 kHz. A note
of 880 Hz is itself 30 dB quieter than its fifth harmonic. With this curve the notes of volume 4 differ by 1.2 dB (standard
deviation), which confirms it: the firmware's table was made for that. Rooms, microphones and phones differ by some 5 dB;
one's own phone, recorded close by, would be better.

**What the composer plays**, the same in 5.79 and 6.39, at the volume of a new phone \[M\]. At the default tempo 112 a whole
note takes 2075 ms, a quarter 511 to 519 and a sixteenth 124, each with 15.6 ms of silence at its end. The phone counts steps
of 7.74 ms as 8, so from tempo 45 to 225 a tune is about 3.2% faster than its number. A note starts for a fraction of a
millisecond up to 6% too high and then has its pitch, c5 = 523.0 Hz. The width of the pulses depends on the note: 11 of 256 at c5,
14 at c6, 34 at c7, 66 at a#7; `tune_pcm` has them all. So narrow, they have strong even harmonics, which a square wave lacks.

**Where a version keeps its settings.** The firmware has a directory of 18 of them: number, place and size in the EEPROM,
and 0, each 16 bits \[H\]. In 5.79 it is at 0x323852 and begins with 0x744; 0x74E are the profiles (0x3B4C, 12 bytes each),
0x751 the games (0x1660). In 6.39 all from 0x2EF0 on is 0x4C0 bytes further on, in Mod 8.1 some is 3 to 5 bytes before;
5.13 has no such directory. New phones got their profiles at the place of 5.79 and so were silent with 6.39.

5.13 plays no tunes and no sounds of games here, only the clicks of the keys. It has the profiles at 5.79's place and stays
silent after its own reset, too; why is not known.

**6.39 against 5.79:** the same menus (130 pages compared), the same tunes and the same speed of Snake.

**Language packs.** A firmware is a program and one pack (PPM). What each pack of 6.39 offers in "Phone settings",
"Language", next to English \[H, seen here in all 22\]:

| Pack | Languages |
|---|---|
| A | Danish, Swedish, Norwegian, Finnish |
| B, O | German, French, Italian, Dutch, Turkish |
| C | Italian, Spanish, Portuguese, Greek |
| D | Croatian, Serbian, Slovenian, Turkish |
| E | Russian, Bulgarian, Ukrainian |
| F, R | Chinese (traditional), Filipino, Indonesian |
| G | Chinese (traditional), Thai |
| H | Chinese (simplified), Vietnamese, Malay |
| I | Hebrew, Arabic, Russian |
| J | German, French, Arabic |
| K, Q | Spanish, French, Portuguese |
| L | Lithuanian, Russian, German |
| M | German, Czech, Slovak |
| N | Polish, Hungarian, Romanian |
| P | Hindi |
| S | Arabic, Persian, Urdu |
| T | French, Afrikaans, Swahili, Sotho, Zulu, Xhosa |
| W | Estonian, Russian, German |
| Y | Latvian, Russian, German |

Other versions may differ. B and O offer the same but are not the same files; neither are F and R, or K and Q.

Nokia's files for it, such as `NHM5NY06.390` (program) and `NHM5NY06.39B` (pack B), are records to the end of the file: `0B`,
address (3 bytes, big-endian, 0x200000 is the start of the flash), minus the sum of the data, length (3 bytes), the inverted
sum of the 7 bytes before, data. The two in 0x1D0000 bytes of 0xFF are exactly the converted .fls \[H\].

**Speed.** A step of Snake takes 635, 465, 364, 287, 217, 170, 131, 101 and 85 ms at the levels 1 to 9. The table of
github.com/oddurs/3310, made after the original, has 658, 478, 378, 298, 228, 178, 138, 108 and 88.

**The battery's bars** follow the voltage only at the start: 3.5 to 4.1 V are 1 to 4 bars. While the phone runs, 5.79 did not
take a change within 15 minutes.

**The network** \[H, 5.79 and 6.39\]. `radio.rs` answers the DSP's packets with the cell of nemu-gsm; what they mean is from
bitplane's documents. Both versions ask the same: 0x55 (all channels), 0x56 (is there a cell), 0x02 (tune), 0x0C (access
burst), 0x1B (block). They register about 7 s after the start and show four bars and "001 01": the phone takes names from a
table in its language pack, where the test network has none (244 07 is "NOKIA" there), and not from the network, nor from the
SIM card (6F46, 6F14 and 6F16 tried). Not done: neighbours (0x0F, 0x11), speech, calls.

**Messages** \[H, 5.79 and 6.39\]. A 3310 sends and gets them, with a number for the message centre on its SIM card (6F42).
A tune from its composer goes out to port 0x1581, an operator's logo comes in on port 0x1582; the 2700 classic plays the
tune. The sender's name is from the card's phone book (6F3A).

**Clock** \[H, 5.79 and 6.39\]. At every start the firmware compares the power chip's registers 0xB and 0xC (alarm), 0xD
and the upper half of 0xF (interrupt mask) with what it noted at 0x49C to 0x4A1 of its settings (5.79: 0x2CB8BC). If one
differs, the chip was without power, and the clock "needs to be set first". So these registers are saved with the time. The
date is at 0x498, in seconds before the year 2050, for day 0 of the chip. A new phone has date and time as if set by hand.
Whenever the clock is set, the standby shows it. "Auto update of date and time" is off; when on, the phone takes both from
the network.

The host runs it, saves it (flash, clock, SIM card) and imports its firmware. Not there yet: an IMEI, speech, and the settings of the user's own phone.

What Nokia's firmware 5.79 says about the hardware \[M\]: it switches off at the start if the ADC reads the battery's
type as something other than 0 to 140, 205 to 292 or 490 to 999 (0x2E0B26). A resistor of 75 kOhm falls in there only with
150 kOhm to 2.8 V and a reference of 1.5 V, bitplane's numbers for the 5510.

What MADos (LGPL-2.1, github.com/g3gg0/mados) says about the hardware \[M\]:

- It knows an "old" and a "new" 3310. In the new one the keys are wired as in the 8210: other places for all keys,
  and the power key pulls bit 4 of register 0x2A, not bit 1. Our matrix, which is MAME's, is the old one. How the
  phone or its firmware tells which it is, is not known.
- ADC channel 7 is the charge current (value * 1.893 mA), as Blacksphere has it, against bitplane.
- Without the power key held at the start, it switches off after 0.1 s, unless there is a charger.
- It loses a key that comes in the moment in which it switches interrupts on. A real contact bounces.

**Charger** \[H, 5.79 and 6.39\]. Putting one in or taking it out sets bit 3 of CCONT's status; input 5 of the ADC is its
voltage (present from 100 on), input 7 its current, register 1 the width of the pulses. The code has names for its states,
from 0x22A586 on in 5.79. It says "Charging", tries the current with 1 and without pulses (above 1500 mA it stops), and then
charges with 0xFF. For all of this it needs two parts of the factory's settings, which four and three real phones have alike:

- 0x264, 0x266 and 0x268: 634, 649 and 30. If one of the first two is 0 or erased, it takes every charger for a wrong one
  (0x22A054) and says "Not charging" after 4 s. The values at 0x258 to 0x263 have defaults in the firmware.
- 0x354 to 0x3A6: the current that each activity takes. The firmware has the same table for service shops (0x32E2A0). From it
  the phone reckons its own load every 31 s, and from load, charging current and 0.3 Ohm what the battery has without them.
  With erased memory that was 45 A; the bars could then only rise, and did, to four, with the first charge.

Bars before and after charging for 3 s to 10 min are the same now, from 0 to 100 percent. When full, after some 3 minutes at
4.1 V, the bars stand still; no message was seen. Phones that Nemu made before 2026-12-28 lack both parts. At its next
start such a phone gets them, 88 bytes and their sum, if its settings are otherwise as expected; decided by the user on
2026-12-28, first for the first part, then for both: with the first part alone the bars show full after a charge until
the next start \[M, 40 % of the battery\]. It is saved at once, and the phone as it was stays in `state.before-charging`.
One whose settings are not as expected is not told of a charger.

**Voltage** (6.39) \[M, run\]: at 3.2 V "Battery low" after ten minutes, at 3.1 V "Battery empty" and off after eight. At 3.2 V and below it does not start.

Its sources need two repairs for a compiler of today, both in our `firmware/nhm5/custom/MADos/build.sh`: alignment of
the address of the interrupt stack and of the memory for `malloc`.

## Sources

- djr-747/nokia-dct3-emulator — docs read only (GPL-2, no source read):
  architecture-3310.md, factory-eeprom.md —
  https://github.com/djr-747/nokia-dct3-emulator
- bitplane/nokia-dct3-re — docs read (license per repo, document only):
  rom6_dsp_bringup.md — https://github.com/bitplane/nokia-dct3-re
- MAME nokia_3310.cpp driver (BSD-3): src/mame/nokia/nokia_3310.cpp —
  https://github.com/mamedev/mame (bitplane 3410 section cites the
  file; recheck before relying)
- Local: docs/research/2026-12-26-3310-hardware.md,
  2026-12-26-dct3-prior-art.md, 2026-12-26-firmware-formats.md,
  crates/nemu-cpu-arm926/src
  (lib.rs, arm.rs, thumb.rs), crates/nemu-family-rap/src/lib.rs,
  crates/nemu-firmware/src/dct3.rs, models/rm561.kdl
- AlexD's listing of the boot ROM (via djr's doc): web.archive.org —
  http://nokix.sourceforge.net/help/blacksphere/.../sub_bootrom.htm
