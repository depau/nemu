# Porting inventory: c3emu ARM926EJ-S core and lori47 fork AArch64 JIT

Date: 2026-12-26
Confidence: **H** (all facts read directly from cloned sources at the cited paths/URLs; reported line counts exact at time of research) unless tagged otherwise.

Both repos are GPL-3.0-or-later, written in Rust, and contain no firmware — users supply firmware. The lori47 fork adds a `NOTICE.md` clarifying authorship split and warning that the optional `unicorn` Cargo feature links GPL-2.0-only Unicorn Engine, so such builds must not be redistributed (default builds exclude it) — nemu will not use Unicorn, but this forbids copying any unicorn-gated glue if we ever look at it.

- Upstream: https://github.com/androettop/c3emu (branch `main`)
- Fork: https://lori47/nokia-series40-emulator (branch `main`), commits span through at least 2026-12-20; fork README says the RM-561 harness reaches the date/time set screen (~90% modelled).

---

## 1. c3emu crate/module structure

Root: https://github.com/androettop/c3emu → `crates/c3emu/`. Workspace crates: `c3emu` (the emulator) and `c3emu-web` (wasm driver). The CPU core is a **module inside the c3emu crate**, not a separate crate: `crates/c3emu/src/cpu/`.

Per-file inventory (upstream `main`), lines exact:

| File | LoC | Role |
|---|---|---|
| `crates/c3emu/src/cpu/mod.rs` | 1301 | Cpu struct, CP15, MMU walk, TLB, hooks, memory (physical+virtual), emu_start, uc-API surface |
| `crates/c3emu/src/cpu/arm.rs` | 692 | Full ARM (32-bit, ARMv5TE) decode: one handler fn per instruction format |
| `crates/c3emu/src/cpu/thumb.rs` | 428 | Thumb (16-bit) decode: one small handler per format |
| `crates/c3emu/src/cpu/block.rs` | 333 | Decoded-block cache, block run loop, SMC detection, chaining |
| `crates/c3emu/src/mmu.rs` | 82 | Independent guest-VA→PA walker for the machine layer (reuses CP15 via uc API) |
| `crates/c3emu/src/bus.rs` | 84 | SoC MMIO dispatch: fixed windows, sparse backing store, fan-out to device modules |
| `crates/c3emu/src/uc.rs` | ~45 | Backend switch: `unicorn` feature vs built-in `Cpu`; both expose the same Unicorn-like API subset |
| `crates/c3emu/src/clock.rs` | 73 | Wall-clock/sleep abstraction (native `std::time`; wasm imports) |

Supporting machine-level files (same directory, relevant to integration): `machine.rs` (`State`), `layout.rs` (address constants), `soc.rs`, `dmac.rs`, `gptimer.rs`, `gpio.rs`, `lcd.rs`, `rtc.rs`, `dsp.rs`, `keypad.rs`, `sim.rs`, `i2c.rs`, `storage.rs`, `boot.rs`, `bootinfo.rs`, `fpsx.rs`, `seccall.rs`, `nucleus.rs` (HLE), `patches.rs`, `fxhash.rs` (vendored FxHashMap).

### 1.1 Architectural shape

- **The core deliberately mimics the Unicorn/QEMU API** (module doc, `cpu/mod.rs:1-14`): register IDs matching Unicorn's, `uc_error`, `HookType`, `MemType`, `emu_start`, `mem_map`, `mmio_map`, code hooks, interrupt hooks. This was done so the same machine code runs on Unicorn (native `unicorn` feature) or the interpreter (wasm / no feature) — see `uc.rs`. Consequence for nemu: the API *is* a proven bus/timer abstraction, and lifting the core means either keeping this API as the crate API or renaming it; the machine layer above is written against it, which argues for keeping it.
- **Not a bus-trait design**: memory is owned by the Cpu. `mem_map(base, size, prot)` marks 4 KB physical pages RAM; `mmio_map(base, size, read_cb, write_cb)` (max 250 windows, `cpu/mod.rs:655-676`) registers closure pairs that receive `(&mut Cpu, offset, size)`. RAM is `Vec<Option<Box<[u8;4096]>>>` lazily allocated (`cpu/mod.rs:691`). MMIO callbacks are `Rc<RefCell<dyn FnMut>>`.
- **Hooks** (`cpu/mod.rs:137-143`): code hooks (per-address and range), block hooks, interrupt (SWI/BKPT/abort, *without* architectural exception entry — a Unicorn/QEMU behaviour choice), invalid-instruction hooks, unmapped-memory hooks (which can map memory and retry), virtual-address read/write hooks. Hook alignment: per-page bitmaps (`hook_l1`/`hook_bits`) for O(1) per-instruction hook checks.
- **Cycle/timer model**: no cycle-accurate model, by design. `icount` is the exact retired-instruction count and doubles as the deterministic clock ("Deterministic: the emulated time is the exact instruction count" — README). `insn_limit` bounds a `emu_start`; `irq_request(pending)` stops the run when IRQs unmask; WFI (`mcr p15,0,rd,c7,c0,4`) ends `emu_start` with pc at next insn (`cpu/mod.rs` doc + `cp15_write` `(7,0,4)`).

### 1.2 ISA surface (confidence H, from `arm.rs`/`thumb.rs`)

- ARMv5TE 32-bit: full data-processing incl. barrel shifter and carry semantics, MUL/MLA, UMULL/UMLAL/SMULL/SMLAL, SWP/SWPB, LDM/STM incl. user-mode `^` forms (`user_reg`/`set_user_reg`, `mod.rs:442-466`) and LDRT/STRT (`ld_user`/`st_user`), MSR/MRS with SPSR forms, CLZ (`arm.rs:335`), SMLAxy/SMLAWy/SMULWy/SMLALxy/SMULxy with Q flag (`arm.rs:369-391,690` — QADD saturating helpers `sat_add`/`sat_sub` at `arm.rs:11-23`), BXJ implemented as plain BX ("no Jazelle", `arm.rs:342`).
- Thumb (ARMv5T profile): all 16-bit formats; BL/BLX suffix pair; BX/BLX; pop-pc interworking; `ends_block()` list in `thumb.rs:22-31` doubles as the decode boundaries.
- Not implemented (by design, routed to invalid-instruction hooks / UNDEF): LDRD/STRD (ARMv5TE — **an actual gap for a retail-firmware core**), PLD, coprocessors other than p15, CP14/CP15 trace registers UNDEF (fork found firmware loops on CP14 config unless the invalid hook advances PC — see §2.3). Unaligned loads are not rotated, intentionally matching QEMU's ARMv5 model (`mod.rs` doc).

### 1.3 CP15 / MMU surface (`mod.rs:549-635`, walk at `758-805`)

Implemented CP15: c0 ID codes (Main ID `0x41069265`, cache type `0x01dd20d2`), c1 SCTLR (only M and A bits honored: `sctlr & 1` enables MMU, `& 2` alignment checking), c2 TTBR, c3 DACR, c5 DFSR/IFSR, c6 FAR, c7 cache maintenance as no-ops + test-and-clean reads bit 30 ("cache is clean"), c8 TLB ops flush, c9/c10 lockdown registers stored, c13 FCSE PID (`fcse = v & 0xFE00_0000`, applied to VA < 0x02000000) and Context ID, c15 reads 0. Everything else UNDEF.

MMU walk: full ARMv5 2-level — sections (1 MB), coarse (256-entry) and fine (1024-entry) L2 tables; large 64 KB / small 4 KB / tiny 1 KB pages; domain checks via DACR (client/manager); AP bits with SCTR R/S fallback; per-4 AP subpage semantics on small pages; FSR encoding in QEMU's simplified format (fault codes 0x1,0x5,0x7,0x9,0xB,0xD,0xF with domain in bits 7-4). Caches and write buffer: **not modelled** — cache ops are no-ops, memory is coherent by construction; this is fine for S40 firmware but must be noted as a divergence for timing-sensitive code.

TLB: direct-mapped, `TLB_N = 4096` entries, split `Tlb` (full) + `#[repr(C)]`-in-fork 16-byte `TlbFast { rtag, wtag, host }` for read/write fast paths that dereference host pointers directly; write tags cleared for pages decoded as code (SMC safety). SMC: blocks mark 256-byte physical lines; stores into marked lines bump page generation and end the current block (`block.rs` header + `mem_write` `smc_check`).

Block engine (`block.rs`): block = straight-line code to the first flow change/page end/hook address; decoded to `Op { f: OpFn, raw }`; 64K-entry cache keyed by VA validated against PA + page generation + `world` epoch counter (bumped on TLB flush/SMC/hook change); successor chaining via patchable pointer. Bench in-repo: Thumb loop ~MIPS counter test (`mod.rs` `#[cfg(test)] mod bench`).

Upstream own-test coverage: **no** vendored ARM SingleStepTests / no ISA test corpus — only the micro benchmark in `mod.rs` and boot-based validation in practice (confidence H: repo tree has no `tests/` dir, no fixtures).

### 1.4 Known limitations / TODOs

- No `TODO`/`FIXME` markers anywhere in `src/cpu/` (confidence H).
- Doc-comment-documented QEMU-compat quirks (entry hook skipped, exception entry without architectural vectoring, WFI as emu_start exit, unaligned non-rotating loads) — these define *the* contract the machine relies on; nemu must replicate or consciously break.
- LDRD/STRD absent (found by inspection of decode arms; ARMv5TE includes them). CP14 trace UNDEF (bit firmware in fork).
- Physical address space fixed 32-bit, RAM page = exactly 4 KB Box, no memory-mapped-file or dynamic mapping API beyond the two above.

---

## 2. lori47 fork additions

Repo: https://lori47/nokia-series40-emulator (NOTICE.md: fork of c3emu GPL-3.0-or-later; fork work by "Aleph Yod", GPL-3.0-or-later). Diff vs upstream `main` (measured, `git diff --stat`): +4431/−110 across 18 files; CPU-side: `cpu/jit.rs` **new +1554**, `cpu/jit_arm.rs` **new +1595**, `cpu/mod.rs` +80/−? , `cpu/block.rs` +201, `cpu/thumb.rs` +47. Machine-side large changes: `soc.rs` +457, `lcd.rs` +258, `audio.rs` +155 (not in my scope, listed for completeness). Reports in `docs/reports/*.md`; harness in `research/rm561-2700/` (Python + Unicorn).

### 2.1 The JIT (facts for lifting CPU+JIT into a crate)

Files:
- `crates/c3emu/src/cpu/jit.rs` (1554 LoC) — Thumb→AArch64 dynarec: own emitter, "no Unicorn/QEMU code".
- `crates/c3emu/src/cpu/jit_arm.rs` (1595 LoC) — ARM-mode→AArch64 companion emitter, deliberately self-contained (helpers duplicated "on purpose so this file can be integrated without touching it" — i.e. **jit_arm.rs is designed to be extractable standalone**).
- `docs/jit-dynarec.md` — design document, the single best reference for the whole JIT.
- `crates/c3emu/examples/jit_boot.rs` — boot smoke example.

Design facts:
- Host register map: guest r0–r7 in w20–w27, NZCV shadow in w14, x16=&guest regs, x28=TLB fast array, w17=TLB tag base, x19=`JitCtx*`, w13/w15 retired/budget accumulators. No calls out of generated code. A64 flags semantics match ARM's for add/sub/adcs and condition codes 0..13 align with ARM's — the core trick that keeps the emitter small.
- `#[repr(C)] JitCtx { regs*, cpsr*, tlbf*, tag_base, budget, scratch, world_ptr }` — layout is ABI with emitted code; JIT reads interpreter `TlbFast` at fixed offsets (the fork makes `TlbFast` `#[repr(C)]` in `mod.rs` for this).
- **Interpreter-as-oracle**: every unsupported op, every TLB miss, MMIO access, fault, hook, SMC-risk store, and non-AArch64 hosts fall back to the interpreter with a *resume* exit (bit 63 of the packed u64 return: next_pc with the instruction there not yet executed). Semantics are the interpreter's wherever the JIT is unsure; the interpreter *is the spec*.
- Memory: inlines the interpreter TLB fast path (tag compare + host pointer); stores take the fast path only when the write tag is set, which already excludes code pages (SMC-safe).
- Block chaining (v1.3): static exits branch through patchable slots into the successor body; state stays in host registers across blocks; body validity checked against a baked `world` 64-bit epoch (bumped on TLB flush/SMC/hook change) — exits STALE on mismatch. `jit_bodies: HashMap<(va, thumb), usize>` + `jit_patch_wait` for lazy patching.
- Hot threshold 4 executions (v1.3, was 32); 32 MB bump-allocated code arena; stats (`stat_jit_*`, `stat_jit_reject`) exposed on Cpu.
- **Execmem**: `memfd_create` (MFD_CLOEXEC|MFD_EXEC, retry without MFD_EXEC) with dual `MAP_SHARED` mappings — RW alias to emit, RX alias to execute, true W^X, fd closed after mmap (both aliases keep the file alive, avoiding fd exhaustion). Fallback 1: anonymous RW→mprotect RX. Fallback 2: no JIT. Probe compiles+runs a trivial block before first use (`jit.rs:982-1236`, `probe_kind_cached()`; kind 0/1/2 = none/memfd/anon). Icache flush honors CTR_EL0 IDC/DIC (`dc cvau`/`dsb ish`/`ic ivau`/`isb`). Env switches `C3EMU_JIT`, `C3EMU_JIT_MEMFD`, `C3EMU_JIT_CHAIN`.
- Performance evidence: interpreter ~15 MIPS vs JIT 180–230 MIPS under qemu-aarch64 (11–19×); on firmware, 84% of first 200M insns in JIT code, 47% over 2B insns to home screen, framebuffer byte-identical to interpreter (docs/jit-dynarec.md, "Verification").
- **Tests**: differential tests inside `jit.rs` (`#[cfg(test)] fn differential`, `differential_suspects`, `differential_fuzz` — interpreter vs JIT compare regs, flags, icount and 256 bytes of memory; fuzz generates random safe Thumb bodies with an xorshift PRNG, 40 cases, deterministic seed) plus `differential_arm`. This is the fork's de-facto ISA test corpus — the closest thing either repo has to SingleStepTests (confidence H: no external corpus in either repo).

Fork change worth taking independently of the JIT: **O(1) TLB flush** — TLB generation folded into the tag bits (`tlb_tag_base = tlb_gen << 20`, full fill only every 4095 flushes) replacing upstream's full 2×4096-entry fill; comment cites ~41k flushes/1B firmware insns ≈ 5 GB of fill writes avoided.

### 2.2 Facts from `docs/reports/rm561-boot-attempt.md` (RM-561 = nemu's first target)

All within the report (4005 LoC, https://lori47/nokia-series40-emulator/blob/main/docs/reports/rm561-boot-attempt.md). Confidence H that the report says these; the *hardware facts* themselves carry the report's own caveats (several model assumptions are labelled inferred/unproven there — I mark those).

**Firmware/images**: BB5 FPSX NOR variant, 16 KiB erase blocks; MCUSW flash offset 0x140000 len 0x1151B00; DSP0 flash 0x1380000; PPM 0x1520000; content 0x2160000. Each image name appears 3× in the file **with only a 1 KiB header first** — a largest-match FPSX loader is required. MCUSW is NOR XIP linked at VA 0xF0100000, **entry 0xF01003D0** (header +0x1C = +0x148 = 0x3D0, direct PIC code, no vector table); early stack 0x08004000.

**Boot-info tag list** (BSE pre-init walker 0xF0102A46; region payload `{+8=size, +0xC=base}`):
- 2 = end, 3 = link to next list. 0x0D power-on reason. 0x0A image-table pointer (required).
- 5 (exactly one): IRAM ≤1 MB, mapped VA 0xFF000000 (static map at 0xFF100000); harness {0x4000, 0x08000000}.
- 4 (exactly one): main SDRAM free-list, page tables/heap carved; harness {0x02000000, 0x18000000} → VA 0xD8000000. **SDRAM PA 0x18000000 is inferred** (image-table span behavior), not proven.
- 9/0x10/0x1A: optional reserved ranges; 0x10 → VA 0xE0800000, 0x1A → VA 0xEF000000; 0x10 needed later (alloc assert f0453c43 without it; with {0x100000, 0x19F00000}). 0x0C/0x19 optional.
- **0 (physical bank) + 8 (subregion): the missing piece** — VA = 0xC0000000 + (type8_base − type0_base); type8 MCUSW {0x01152000, 0x30100000} → VA 0xF0100000; type8 NOR {0x03000000, 0x01000000} → VA 0xC1000000 (NOR partition records at flash 0x1DC0000/0x2160000/0x3FC0000/0x3FE0000 must fall inside a type-8 VA range or 0xF01030FA asserts). **Type-0 base 0 and MCUSW PA 0x30100000 are constructed to satisfy the VA formula, not proven RAPGSM addresses** (report's own caveat). 1 KiB-aligned required.
- 0x0F/0x1C synthesized from PMM_CONF/VECTORS and NOR_DATA_CF if absent. NOR ids for type-0 tag: mfr 0xEC, device 0x220C (Samsung) — needed or NOR init fails.
- Image table: 0x20-byte entries `{s32 offset, size, …, name[12] @+0x14}`, 0xFF terminator; must contain MCUSW, PASUBTOC, PAPUBKEYS, NOR_DATA_CF (copied from flash 0x592C0), DSP0 ("DSP0", 0xC1380000, 0x18B480) — DSP0缺失 causes data abort ~59.5M.

**Static MMU table** (MCUSW +0x5500, entries {PA,size,VA,attrs}): 0x0/1M→0x0; 0x20100000/1M→0xFFB00000; 0x40000000/4K→0xFFC00000; 0x20010000/4K→0xFFD10000; 0x20020000/12K→0xFFD20000; 0x20030000/28K→0xFFD30000; 0x20040000/16K→0xFFD40000; 0x20050000/12K→0xFFD50000; 0x14000000/4K→0xFFE00000; 0xFFFF0400→identity (vectors); 0→0xFF100000; 0x04000000→0xFF200000; PA 1/1M→0xE0004000 (mapped literally). L1 table VA 0xD0000000; kernel stack VA 0xE0007xxx; heap VA 0xE1xxxxxx.

**Peripherals observed** (report's PA/VA semantics — the meat for nemu's SoC):
- **LCD controller** VA 0xFFD22200 / PA 0x20022200: +8 status (bit 3 = ready, polled), +4 config (0x05500000), +0x10 data/command, +0x14 data, +0xC=0x67. Panel ID commands 0xDA/0xDB/0xDC echoed (real panel ID unknown), after GPIO pin-mux 0xFFD31C24=0x5555, 0xFFD31C28=0xFFFF at PA 0x20031Cxx. LCD frame writes go to PA 0x20022214 (data) with cmd 0x2A/0x2B/0x2C; "LCD POWER ON and REFRESH record 97 in use!" at ~5.6M insns.
- **INTC**: **VA 0xFFC00000 / PA 0x40000008 = pending IRQ number (0xFFFFFFFF = none)**; ack VA 0xFFB01000 / PA 0x20101000; byte ack PA 0x20100800. Vector base 0xFFFF0000: IRQ 0xFFFF0018 → handler 0xF0100C58, dispatcher 0xF02A9578, handler table VA 0xD80A8EE4. Hook range must include PA 0x40000000. Register descriptions of candidates 0xFFD40100/0xFFD40180/0xFFD40300/0xFFD40380 remain partly unproven ("which is the real INTC not yet proven" appears multiple times — later sections prove the 0xFFC00000 identity). Registered IRQs: 44 timer (compare PA 0x20040128, reprogrammed to 0x29), 23 DSP, 33/32, 36 (CBUS), 123, 139, 153/154 (DSP mailbox/status handler 0xF01A795A), 200, 204, 216, 217, 111/112.
- **Timers**: calibration timer VA 0xFFD40480 / PA 0x20040480, counter +0x10, latch +0x14. Timer IRQ-44 device PA 0x20040128 (counter/compare). GPT-ish block 0xFFD40400 also touched early.
- **DSP mailbox / modem handshake**: mailbox PA 0x20036704 polled for bit 2; mailbox block VA 0xFFD36600: +4 channel/arg select (ch, ch|0x10, ch|0x30, 0x40), +0x30 IRQ status/ack (W1C, handler 0xF01A795A), +0x34/+0x38 channel-id regs. 0xFFD36700 is *not* the mailbox (init 0xF01A7C8C writes/polls +4 bit 2). DSP status read returns hardcoded-read=4 model; real protocol (DSP_STATUS channel presets, request/response sequences) extensively traced in the report — read the "DSP mailbox / modem handshake" section before modelling.
- **Clock/power**: write 0x2F50 to 0xFFD32D80, poll bit 0 (modelled ready). GPIO/pin-mux block VA 0xFFD31C00 stride-0x10 config.
- **CBUS (RETU/TAHVO candidate, not proven)**: transaction engine VA 0xFFD30700 / PA 0x20030700: args <8 in /<0x20: +0x1C=(a<<6|b), +0x20=data, +0x2C=len, +4 start/status, +8 status; register-file model used for charger/BSI: dev1 reg 0x16 = 0x100 (charger present), CBUS read cmd +0x18, write cmd +0x1C, data +0x20.
- **NOR**: driver is RAM code at VA 0xFE000000, AMD CFI sequence AA/55/80/AA/55/30, poll 0xFE00096C, erased state 0xFF, erase block ops queued with 0xFFFF restore; write-buffer words 0x25..0x29 AND-into data, count write word is a count not data. Content-partition erase buf 0xC2160000 len 0x20000 at ~13M insns.
- **Watchdog / reset reasons**: `hw_reset_generate(N)` is the firmware's reset driver — observed reasons: 13 = mapping/alloc/assert failures, 9 = DSP-alive watchdog (resource 0xDA), 7 = group-5 (CM_CAMERA 0x0F/0x83, I2C slave 0x10 probe) watchdog, 22 = group-14, MTC watchdog as hard deadline. Boot tag 0x0D power-on reason (value 1). f029A260(0) = power-off halt (idle-loop misread); battery-check f015F7B8 → startup mode via CBUS charger-present bit + ADC HLE (ch1 3800 mV, BSI 0x400, 500).
- **Secure gates**: 0xFFFF0808 gate = ROM/PA secure call (PAPUBKEYS, service 0x1F) — HLE return advances past the abort at 5.73M ("Continuation 2"; context: blx through struct+4 function pointer). Invalid-insn hook must advance PC for CP14 trace config at 0xF0DAB144 or firmware loops forever. ASIC-id struct getter 0xF03D1AF2 requires byte4 = 0x0B/0x0D without bootloader.
- Boot milestones with real code: MMU on ~341k, kernel init ~1.16M, NOR_DATA_CF ~1.37M semaphore/mailbox 0xFFD40204..18, LCD ON ~5.6M, NOR erase ~13M, IRQ wait ~10M, and in later dated sections (12-17 → 12-19) the harness marches past keypad/SIM/audio to the date/time set screen. The report is a goldmine of exact addresses; anything above maps to specific sections — cite the report once, not re-paste every line.

**Related fork reports** (same dir, for nemu research, out of my scope but noted): `rm561-soc-diff.md` (SoC deltas), `rm561-analysis.md`, `rm217-boot-attempt.md` (6300 series), `rm709-boot-report.md` (X2-01), `v16`/`v17`/`v18` pacing notes. Fork `docs/c3emu-evaluation.md` documents its loader offsets (RM-709 examples).

---

## 3. Test assets

- **Neither repo vendors any external ISA test corpus** (no ARM SingleStepTests, no `tests/` directory, no fixtures). Confidence H — full repo trees inspected.
- What exists: (a) upstream's Thumb micro-benchmark (`mod.rs` `#[cfg(test)] mod bench`, MIPS counter); (b) fork's differential/fuzz tests in `jit.rs` (deterministic xorshift seed, interpreter vs JIT; runs under qemu-aarch64 per docs); (c) fork's `examples/jit_boot.rs`; (d) upstream's real-firmware boot as the de-facto end-to-end test. For nemu lifting the interpreter, the differential fuzz harness is the pattern to port first, since it needs no external corpus — but it only cross-checks the JIT against the interpreter, i.e. an interpreter bug passes silently. nemu should plan to bring in a real corpus (e.g. the arm SingleStepTests) as a new test asset; none is available to lift from these repos.

## 4. Helper crates relevant to a CPU core

`crates/c3emu/Cargo.toml` (upstream) dependencies, full list: `png 0.18`, `serde_json 1`, optional `minifb 0.28`, `cpal 0.15`, `capstone 0.14` (disasm feature), `unicorn-engine 2.1.5` (optional, GPL-2 hazard — never enable in nemu). Fork adds **`libc 0.2` (unix targets)** for `memfd_create`/`mmap`/`mprotect` syscalls. **Nothing else.** No bitflags in the CPU core (bitflags appears only transitively in Cargo.lock via optional deps) — the interpreter uses raw bitmasks throughout. No num-traits, no arrayvec. The CPU core is effectively dependency-free stdlib Rust; that is its strongest argument as a lift source. The only vendored utility is `fxhash.rs` (FxHashMap, ~60 LoC) used for the hook map.

## 5. What must be rewritten vs copied

License frame: both projects GPL-3.0-or-later, same as nemu — **copying is permitted** (with attribution preserved/derived-work notice) and, for nemu, cheaper than rewriting. The Unicorn-API-shaped surface and the interpreter-as-oracle differential discipline are the valuable design decisions; the interpreter opcode handlers are the valuable code.

**Copy (with attribution headers preserved and a fork notice):**
- `cpu/arm.rs`, `cpu/thumb.rs` opcode tables/handlers — pure ISA semantics, no machine coupling.
- `cpu/block.rs` block cache/SMC logic.
- The fuzz/differential test approach from fork `jit.rs` (rewrite against nemu's API).
- For a future JIT phase: fork `jit.rs` + `jit_arm.rs` + the TLB-generation trick + `TlbFast` repr(C) approach + memfd dual-map execmem pattern — designed to be lifted (`jit_arm.rs` says so explicitly). Only if nemu targets AArch64 hosts.

**Adapt (copy then reshape):**
- `cpu/mod.rs` Cpu/MMU/CP15 core: keep internals, strip the Unicorn mimicry (rename `uc_error`, `emu_start`, register-ID numbering, `HookType`/`MemType`) into a nemu-native API — or keep it as a compatibility shim if we want the fork's machine layer (`soc.rs`, `lcd.rs`, …) to be liftable too, which the RM-561 work would suggest doing. Decision point for nemu.
- `mmu.rs` guest-VA walker: mostly upstream logic done twice (it re-implements the walk outside the core) — fold into the core.
- `bus.rs` MMIO fan-out: simple and generic but currently a fixed call-chain of `crate::*::read/write` — adapt into nemu's device-plug architecture.

**Rewrite from scratch:**
- `clock.rs` (thin, trivial).
- The RM-561 SoC models: the fork's are RM-709/RM-561-harness-specific and partly Python-harness-side (in `research/rm561-2700/*.py`); the *addresses and semantics* from the report (§2.2) are facts to implement fresh, not code to lift — the actual Rust side still boots RM-709, not RM-561.

Must-fix gaps when copying the interpreter for nemu:
1. LDRD/STRD missing (ARMv5TE) — retail firmware may use them.
2. Unaligned loads not rotated — matches QEMU ARMv5, verify against real-hardware traces if firmware misbehaves.
3. No cycle counting/dual-timer semantics — icount-as-clock is fine (proven to boot S40) but nemu's timers layer must be built on the same contract.
4. CP14/missing-cpreg UNDEF behavior must carry the "advance PC in the invalid hook" lesson from the fork.

## Source URLs

| Fact area | File | URL |
|---|---|---|
| c3emu repo, tree, license | repo | https://github.com/androettop/c3emu |
| Fork repo, tree, license, NOTICE | repo | https://lori47/nokia-series40-emulator |
| CPU core (all facts §1) | `crates/c3emu/src/cpu/{mod,arm,thumb,block}.rs`, `src/{mmu,bus,uc,clock}.rs`, `crates/c3emu/Cargo.toml` | https://github.com/androettop/c3emu/tree/main/crates/c3emu/src/cpu |
| Fork JIT (§2.1) | `crates/c3emu/src/cpu/{jit,jit_arm}.rs`, `docs/jit-dynarec.md`, `NOTICE.md`, `examples/jit_boot.rs` | https://lori47/nokia-series40-emulator/tree/main/crates/c3emu/src/cpu |
| RM-561 facts (§2.2) | `docs/reports/rm561-boot-attempt.md` (+ sibling reports), `research/rm561-2700/` | https://lori47/nokia-series40-emulator/blob/main/docs/reports/rm561-boot-attempt.md |

## Open questions

- Is SDRAM PA really 0x18000000 and MCUSW physical base 0x30100000 on RAPGSM, or only harness constructions that satisfy the VA formula? (Report's own caveat; unresolved there.)
- Real INTC register file semantics beyond pending-at-0x40000008/ack pairs — candidate blocks 0xFFD401xx/0xFFD403xx unpinned.
- Real LCD panel ID for RM-561 (harness echoes 0xDA/0xDB/0xDC).
- CPLD watchdog reason register address (reasons observed as `hw_reset_generate(N)` arguments, source register not identified in sections read).

## Blocked URLs

None — all research was done via full clones (`gh repo clone`), no blocked pages.
