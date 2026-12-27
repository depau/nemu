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
several cycles for many instructions. Reviewed 2026-12-28, no code [H
unless noted]:

- djr runs stock firmware on a cycle-approximate mGBA core (GBA waitstate
  numbers, empirically calibrated to ~2.7 cycles/instruction) and calls
  the result "faithful-relative, approximate-absolute" — the full UI runs
  [H, architecture-3310.md].
- The 3310 firmware's absolute-time dependencies go through devices, not
  instruction counts: MAD2 programmable timer (MAME models 33055/256 Hz
  and 1057 Hz), the 1 kHz FIQ8, CCONT RTC, watchdogs, LCD serial rate
  [H, MAME driver]. In nemu those advance by icount deltas — same
  machinery as the 2700's timers. Delay loops against them stay
  deterministic under any effective-CPI constant.
- Only counter-example found: bitplane's LLE-DSP stall at a provisional
  13 MHz rate — native ROM6 code, out of M3 scope (HLE responder) [H].
- ngfxe times instructions differently per core (ARM9TDMI cycle classes
  in eighths for its arch core, mGBA `cycles`/`nextEvent` for its mGBA
  core) and phones run on both: the CPI is a family-layer modeling
  constant, not a core property [H].

Answer: nothing in M3 scope depends on instruction-level cycle counts,
and the question is identical for both cores. The DCT3 family converts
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
    // Entry: flash mapped at 0x200000, code at 0x2000040 after the boot ROM
    // (or mad_reset.S) hands off. First four bytes 20 65 0F 59.
    entry 0x2000040 evidence="H"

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

**Answered 2026-12-28.**

- **archive.org `Nokia_DCT3_firmwares` is alive, but its NHM-5 files are
  Windows `.exe` self-installers only** — `nhm5_579.exe`, `nhm5_mcu0639.exe`,
  `nhm-5_5.13.exe`, `nhm5_mcu0633.exe` and more; no plain `.fls` for the
  3310 in the full 4000-line listing [H — listing read 2026-12-28].
- **cosconor.fr hosts raw `.fls` in a browsable index**: `3310 v6.39
  Converted MCU+PPM B.fls` (1.8 MB), `FuBu3310 v6.39 (PPM B).fls` (2.0 MB),
  `N3310 v6.39 [EDITED OPER. LIST].fls`, plus `Nokia 3310 v6.39 (MCU + all
  PPM).zip` [H — index read 2026-12-28].
- **A public 3310 virgin EEPROM exists**: `Nokia 3310 virgin EEPROM.pmm`,
  192 KB (`0x30000` bytes — exactly the EEPROM area size), same site [H].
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
- **Takedown climate: none found.** Both indexes verified live 2026-12-28;
  no takedown reports surfaced.
- djr's compiled-in factory EEPROM defaults are GPL-2-derived data — nemu
  ships nothing of them; it synthesizes its own template under the
  documented records grammar (version 3, base record 0x4800 for NHM-5,
  checksummed headers, one uncommitted record skipped) [H].
- **Bottom line:** a user can obtain a raw `.fls` today (cosconor.fr
  v6.39; a v5.79 rar of matching size exists at mobile-mp3.narod.ru [M])
  and a public virgin EEPROM reference exists. nemu's support path — raw
  `.fls` via `load_fls`, optional user EEPROM via `load_fls_at(path,
  0x1D0000)`, synthesized template otherwise — is fully reproducible
  from public sources without shipping anything [H].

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
   runs (the four hashes of main are the
   reference). Overturning conditions: measurable slowdown, changed
   hashes, special cases spreading through handlers, or 3310 firmware
   depending on cycle timing — the last reviewed and answered 2026-12-28
   (see section 1.5). nemu-jit may stay ARMv5TE-only and must refuse
   other variants by type. docs/architecture.md's separate-core entry changes,
   with the date, when the experiment settles it.
2. **EEPROM strategy — both.** nemu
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
  docs/reviews/2026-12-27-phone-ism-audit.md, crates/nemu-cpu-arm926/src
  (lib.rs, arm.rs, thumb.rs), crates/nemu-family-rap/src/lib.rs,
  crates/nemu-firmware/src/dct3.rs, docs/models/rm561.kdl
- AlexD's listing of the boot ROM (via djr's doc): web.archive.org —
  http://nokix.sourceforge.net/help/blacksphere/.../sub_bootrom.htm
