# JIT engines for nemu: reusing the interpreter's handlers

Research date: 2026-12-26.

**Confidence**
- **H**: read in a primary source, or measured or read in the firmware for this report.
- **M**: an author's own claim, or one secondary source.
- **[I]**: my inference, not verified.

Most of this is desk research. Three questions could not be settled from documents, so I ran throwaway probes outside the repository (method in the [appendix](#appendix-probe-method)). They are micro-benchmarks on one x86-64 desktop, **not** Android or whole-firmware results.

## Executive summary

**Recommendation:** keep the interpreter until M2. If profiling then shows it is too slow, build a **Cranelift block JIT that calls the existing handlers for everything, then re-emits the hot few in CLIF** with guest registers and flags held in host registers. Keep **LLVM ORC as an optional background or cached tier**, not as the first-execution compiler.

Findings that change the picture:

1. **The user's idea, to inline the interpreter's own handlers, works on nemu's handlers today.** `--emit=llvm-ir` on the unmodified CPU crate gives usable IR. Inlining eight Thumb handlers with constant instruction words removed all decoding and the dead flag updates. (H, measured)
2. **ORC's cost is still milliseconds per block:** 3.6 ms for 8 guest instructions and 7.9 ms for 32 with the default `-O2` pipeline. That suits a background tier, not first-touch compilation. (H, measured)
3. **"Cranelift cannot inline" is only half true.** It cannot inline native code or LLVM IR. Since 2025 it can inline CLIF into CLIF, and rustc's Cranelift backend can produce CLIF from our Rust handlers. I got one real handler through that route. (H, measured)
4. **Inlining alone bought nothing in Cranelift.** 2.4 ns per instruction, against 2.5 ns for plain handler calls. The gain comes from keeping registers and flags out of memory: 0.1 to 0.4 ns. LLVM does that clean-up itself; in Cranelift we must do it. (H, measured, ALU-only)
5. **Self-modifying code is a small problem.** The RM-561 v09.98 linker table copies one code region to RAM, 7,900 bytes. The instruction-cache maintenance I could trace in the Java VM patches *bytecode*, not ARM code. (H for the table, M for the conclusion)
6. **We already have the shadow bitmap.** `Cpu::code_lines` holds one bit per 256-byte physical line. It misses writes that do not come from the CPU.

**Decision to confirm:** `docs/architecture.md` records a 2026-12-26 decision to lift lori47's AArch64 JIT when Android speed matters. This report ranks Cranelift ahead of it for a shared desktop and Android backend. That is a proposal; the decision stands until the user changes it (section 6).

---

## 1. Engines that can compile or link our existing Rust handlers

### 1.1 Overview

Versions and dates are from the crates.io API on 2026-12-26 (H).

| Engine | Rust API, status | Calls our handlers | Inlines our handlers | Verdict |
|---|---|---|---|---|
| **Cranelift** | [`cranelift-jit`](https://crates.io/crates/cranelift-jit) 0.139.1, 2026-12-22 | Yes, by address | Only if they exist as CLIF | **First choice** |
| **LLVM ORCv2** | [`llvm-sys`](https://crates.io/crates/llvm-sys) 231.0.6, 2026-12-14; [`inkwell`](https://crates.io/crates/inkwell) 0.11.0, 2026-10-20 | Yes | **Yes, from rustc's IR** | Second tier or cache |
| **ORC + TPDE** | [TPDE](https://github.com/tpde2/tpde), C++, pushed 2026-12-21; no Rust crate found | Yes | Yes (LLVM passes do it) | Watch |
| **Wasm + wasmtime** | [`wasmtime`](https://crates.io/crates/wasmtime) 52.0.1, 2026-12-22 | Yes, as wasm functions | Only if copied into each guest module | Only for a web build |
| **Copy-and-patch** | [`patchouly`](https://github.com/gudzpoz/patchouly), pushed 2026-04-17, 11 stars | Handlers *are* the templates | No cross-handler optimisation | Watch |
| **libgccjit** | [`gccjit`](https://crates.io/crates/gccjit) 9.0.0, 2026-12-17 | Yes | No | Reject |
| **sljit** | [`sljit`](https://crates.io/crates/sljit) 0.4.0, 2025-06-11, "placeholder" for high-level bindings | Yes | No | Reject |
| **dynasm-rs** | [`dynasmrt`](https://crates.io/crates/dynasmrt) 5.1.0, 2026-07-22 | Yes | No, hand-written assembly | Per-host emitters only |

### 1.2 Cranelift

- **Calling Rust:** register the address with `JITBuilder::symbol`, declare an import, emit `call`. simulans does this with `extern "C"` helpers.
- **Inlining:** Cranelift offers ["inlining as a library"](https://github.com/bytecodealliance/wasmtime/blob/main/cranelift/codegen/src/inline.rs). For each direct call the embedder returns `KeepCall` or a callee body of type `ir::Function`. It landed in [Wasmtime 36](https://fitzgen.com/2025/11/19/inliner.html). (H)
- **So "inline the handlers" means one of three things:**
  1. Leave them native and call them. No inlining.
  2. Re-emit them by hand in CLIF.
  3. Get CLIF for them from a compiler, then inline that (section 2.3).
- **Decode folding works.** Rules that fold `brif` and `br_table` on constants are in [v52](https://github.com/bytecodealliance/wasmtime/blob/v52.0.1/cranelift/codegen/src/opts/skeleton.isle). They are absent from v40, so older write-ups understate this. (H)
- **State clean-up is weak for our layout.** Cranelift has store forwarding and dead-store elimination, but it reasons per declared [alias region](https://github.com/bytecodealliance/wasmtime/blob/v52.0.1/cranelift/codegen/src/alias_analysis.rs). All `Cpu` fields fall into one unlabelled region unless we tag them. (H for the mechanism; [I] that this explains the probe result)
- **Maturity:** production use in Wasmtime, but the `cranelift-jit` README calls that crate ["extremely experimental"](https://github.com/bytecodealliance/wasmtime/blob/main/cranelift/jit/README.md).
- **Eviction:** its memory provider frees a whole module at once. That matches how `block.rs` already drops its whole arena.

### 1.3 LLVM ORCv2

The user's idea fits directly:

1. Build the handler crate to LLVM IR.
2. At run time, emit a function that calls the handlers with constant instruction words.
3. Mark the handlers `alwaysinline`, run passes, and link through ORC.

**Rust bindings (H, read in the crate sources)**
- `llvm-sys` has `LLVMOrcCreateLLJIT`, `LLVMOrcLLJITAddLLVMIRModule`, `LLVMOrcLLJITAddObjectFile`, `LLVMOrcIRTransformLayerSetTransform` and `LLVMRunPasses`.
- `inkwell` 0.11.0 contains no ORC code. We would write unsafe `llvm-sys` calls or a small C++ shim.
- `LLVMRunPasses` takes a pipeline string. Custom passes need C++. [I]

**Compile latency.** Real nemu handlers, Ryzen 7 5800X, one thread, median per block (H):

| Configuration | 8 guest instr. | 32 guest instr. | × 28,388 blocks of 8 |
|---|---|---|---|
| (a) inline + default `O2`, normal codegen | 3.6 ms | 7.9 ms | 104 s |
| (b1) inline + short pass list, FastISel | 2.0 ms | 3.4 ms | 57 s |
| (b2) inline only, no optimisation | 1.3 ms | | 38 s |
| (b3) calls only, no inlining | 1.0 ms | 1.2 ms | 29 s |

- The block count is lori47's figure for an [RM-709 boot to the home screen](https://github.com/lori47/nokia-series40-emulator/blob/main/docs/jit-dynarec.md). It stands in for RM-561, which has not booted that far. (M)
- About 0.65 ms of each row is my probe re-reading the handler bitcode per block. A real design would avoid some of that.
- Larger units are cheaper per instruction: 256 instructions took 44 ms with (a), or 0.17 ms each, against 0.46 ms each for blocks of 8.

**Is that liveable?**
- **Not per block on the emulation thread.** A 60 Hz frame is 16.7 ms, so four or five new blocks at (a) use all of it. A phone core will be slower still. [I]
- **Yes in the background.** The interpreter keeps running until the code is ready.
- **Yes as a cache (c).** MCUSW is fixed for a firmware version. Compiled objects can be stored under a hash of firmware, engine and CPU features, then loaded with `LLVMOrcLLJITAddObjectFile`. They derive from Nokia's code, so build them on the user's machine and never ship them. [I]

**Literature agrees that latency is the main problem**
- Machine code generation with LLVM takes ["tens of milliseconds"](http://vldb.org/pvldb/vol14/p2691-funke.pdf) per database query. (H)
- Edinburgh's LLVM-based ArcSim moved compilation to [worker threads](http://mux.9lab.org/pub/papers/iboehm-phd-thesis-final.pdf). Going from one worker to several gave a further 1.17× on average. (H)
- [Kristien et al. (VEE 2019)](https://dl.acm.org/doi/10.1145/3313808.3313818) report that background compilation alone is not enough for a commercial LLVM-based translator; better scheduling gave 1.32× on average. (H, abstract)

**TPDE** replaces LLVM's code generator inside ORC.
- It claims [10 to 20 times faster](https://docs.tpde.org/tpde-llvm-main.html) than LLVM `-O0`, for x86-64 and AArch64 ELF. (M)
- It would shrink the code generation column, not the optimisation passes. In (a) those passes take about half the time.
- A 2025 write-up shows the [ORC integration](https://weliveindetail.github.io/blog/post/2025/09/30/tpde-in-llvm-orc.html) and lists LLVM 19 and 20. Our rustc uses LLVM 23. I did not find support for 23.

### 1.4 Wasm route

- The CPU crate already compiles for `wasm32-unknown-unknown`. (H, tested)
- Guest blocks would become wasm functions that call handler functions in a shared linear memory.
- **Attraction:** the engine is swappable, and the same code could run in a browser.
- **Costs:** CPU state and guest RAM must live in linear memory, and each block goes through wasm encoding, validation, Cranelift and instantiation. It ends in the same Cranelift back end, with extra steps.
- **[weval](https://cfallin.org/blog/2024/08/28/weval/)** is the closest idea to "derive the compiler from the interpreter". It specialises a wasm interpreter for a given bytecode program. SpiderMonkey reports [3 to 5 times](https://github.com/bytecodealliance/weval/blob/main/README.md) over its generic interpreter. It works ahead of time on a snapshot, so it is not a drop-in run-time JIT.
- **Precedent:** [ngfxe](https://github.com/defteame/ngfxe/blob/main/docs/architecture/processors-and-dsp.md) has one guest-independent IR with a Cranelift executor for desktop and a wasm executor for browsers. (H)

### 1.5 rustc's own output, dyngen and copy-and-patch

**Baseline.** Handlers compiled ahead of time are machine code. A JIT can call them but not optimise across the call. Link-time optimisation does not help, because the guest program is unknown at link time.

**dyngen** was QEMU's answer before TCG.
- GCC compiled small C micro-operations to an object file. dyngen turned them into `memcpy` templates and used [relocations against dummy symbols](https://www.usenix.org/legacy/event/usenix05/tech/freenix/full_papers/bellard/bellard.pdf) to find the constants to patch. (H)
- The paper itself lists its weakness: it "depends very much on the exact GCC version". In 2008 Bellard objected to fixes ["likely to break with every new GCC version"](https://lists.gnu.org/archive/html/qemu-devel/2008-01/msg00495.html) and announced the replacement. (H)

**Copy-and-patch** is the modern form, with explicit tail calls and a register-friendly calling convention instead of parsing function epilogues.
- [CPython](https://peps.python.org/pep-0744/) uses it for its experimental JIT, with LLVM needed only at build time. [PEP 836](https://peps.python.org/pep-0836/) puts the gain at roughly 4 to 12%. (H)
- **Rust equivalent:** patchouly, self-described as experimental. It needs two unstable features, [`explicit_tail_calls`](https://github.com/rust-lang/rust/issues/112788) and [`rust_preserve_none_cc`](https://github.com/rust-lang/rust/issues/151401). (H)
- **Fit:** compilation is nearly free, but flags would still be computed for every instruction. By finding 4 that forfeits most of the gain. [I]

`cranelift-module` and `cranelift-object` are not equivalents. They link or write code that Cranelift generated; they do not extract templates from rustc objects.

### 1.6 Close prior art

**[simulans](https://pitsidianak.is/blog/posts/2025-08-25_emulating_aarch64_in_software_using_JIT_compilation.html)** (Rust, AArch64 guest, Cranelift, EUPL-1.2, last push 2026-04-27)
- Loads all guest registers into variables at block entry, stores them at exit, and calls `extern "C"` helpers for memory.
- Does not chain blocks. The author names that as what QEMU does better.
- Every instruction is written again in CLIF. It shares no code with an interpreter.
- **Lesson:** the block shape is right for us. All memory through helpers is not, because nemu needs a TLB fast path.

**[The xkev.io thesis](https://xkev.io/thesis.pdf)** (ARM7TDMI guest, inkwell and Cranelift; the site timed out, so I read the [archived copy](https://web.archive.org/web/2025/https://xkev.io/thesis.pdf)). **It does not contain the comparison its title promises.** (H, read in full text)
- It is a bachelor thesis from Magdeburg, 2024, not an MSc thesis.
- Section 5.2.2 says: "No working LLVM implementation currently exists due to time constraints."
- The Cranelift side covers a 25-instruction demo ROM. Compile time "could not be accurately measured".
- **Do not cite it as evidence for either engine.** Its preference for Cranelift is an argument, not a measurement.

**[Wennborg's thesis](https://www-new.llvm.org/pubs/2010-01-Wennborg-Thesis.pdf)** (2010, LLVM JIT emulating a video-engine processor) is better evidence. (H)
- The JIT cut a software decoder from 2,589 s to 188 s of execution, with 11 s of compilation.
- Function inlining needed a custom pass, because LLVM's own pass works on whole modules and the emulator adds functions gradually.

**[QEMU helper-to-tcg](https://lists.nongnu.org/archive/html/qemu-devel/2024-11/msg04035.html)** is the nearest living relative of the user's idea. (H)
- At **build time** it compiles C helpers to LLVM IR, optimises them, and generates code that emits TCG operations. Run time stays fast.
- It translated 1,270 Hexagon instructions. A 50-patch second version was [posted in July 2026](https://patchwork.ozlabs.org/project/qemu-devel/patch/20260730031025.12926-27-anjo@rev.ng).
- **Lesson:** use LLVM to *derive* the translator, and a fast engine to run it.

---

## 2. API and inlining implications in Rust

### 2.1 The fork

| | Same-engine code | Cross-engine inlining |
|---|---|---|
| Idea | Handlers exist in the JIT's own IR | The JIT reads what rustc produced |
| Cranelift | Hand-written CLIF, or CLIF from rustc's Cranelift backend | Impossible for native objects and LLVM IR |
| LLVM | Emit IR by hand (no reason to) | **Works: rustc emits LLVM IR** |
| One source of semantics | Lost for hand-lifted handlers, kept for generated CLIF | Kept |
| Compile speed | Tens to hundreds of µs | Milliseconds |

**ORC on stable Rust is the only mature route to the whole of the user's idea:** same source, true inlining, and an optimiser that cleans up the result. Cranelift can reproduce the inlining, but not yet the clean-up.

### 2.2 Is `--emit=llvm-ir` a realistic build step?

**Yes, with pinning.** `--emit=llvm-ir` and `llvm-bc` are [stable rustc options](https://doc.rust-lang.org/rustc/command-line-arguments.html).

What I observed on `nemu-cpu-arm926` with stable rustc 1.100.0 (H):
- `cargo rustc --release --lib -- --emit=llvm-ir -C codegen-units=1` produced 1.3 MB of IR without source changes. As bitcode it is 311 kB.
- It also worked for `aarch64-linux-android`.
- Handlers survive as separate functions, because their addresses are taken in the decode table.
- LLVM had already inlined the small `#[inline(always)]` helpers into them.

In the optimised eight-instruction block:
- register numbers and immediates were constants;
- only the last flag update before the memory access remained;
- the calls to `load_slow` and `store_slow` remained, as they must.

**Requirements before relying on it**

| Issue | Consequence |
|---|---|
| **LLVM version match** | rustc's guide says the [LLVM major versions should match](https://doc.rust-lang.org/rustc/linker-plugin-lto.html). Every rustc update can force an `llvm-sys` and LLVM update. rustc 1.100.0 has 23.1.5; system LLVM 23.1.7 read its output |
| **Private symbols** | Handlers and slow paths are `internal`. The JIT needs exported names or an address table |
| **Unstable ABI** | `R<()>` became an `i8` with −1 for success in this build. Rust does not promise that. Use an `extern "C"` wrapper returning an explicit status code |
| **Field offsets** | IR from the same compilation agrees with itself. A hand-written JIT should use `core::mem::offset_of!`, which avoids forcing `repr(C)` |
| **Two builds** | The IR must come from the same compiler, features and target as the shipped crate, or `Cpu` layouts can differ |
| **Panics** | Bounds checks leave panic paths. Constant register numbers remove most of them |

### 2.3 The third route: rustc to CLIF

[`rustc_codegen_cranelift`](https://github.com/rust-lang/rustc_codegen_cranelift) is a rustc backend, distributed with nightly. It lowers Rust to CLIF. The probe (H):

1. Built the CPU crate with it. It wrote CLIF for every function, including all handlers.
2. Took the unmodified `t_addi` handler, removed comments and settings, and parsed it with stock `cranelift-reader` 0.139.1.
3. Inlined four copies with constant instruction words.

Result: **no calls and no bounds checks left**, but all 8 loads and 16 stores remained. Decoding vanished; the state traffic did not.

**Not ready to depend on**
- Nightly only, and the CLIF files are a debugging dump, not an interface.
- The build ended with an error ("File name too long") after writing the files.
- Symbol names appear only in comments, so relocations need separate handling.
- The CLIF text must suit the Cranelift version that reads it.

It is worth another look if Cranelift gains a supported way to export CLIF from Rust, or if we tag alias regions.

### 2.4 Measured cost of each choice

ALU-only block of Thumb `ADDS Rd,#imm`, same machine. "Compile" excludes the final `mprotect`, which adds 2 to 5 µs. (H)

| Approach | Compile, 8 / 32 instr. | Run, per guest instr. (32) |
|---|---|---|
| Interpreter-shaped loop | none | 2.6 ns |
| Cranelift, handler calls, fastest settings | 59 / 148 µs | 2.5 ns |
| Cranelift, handler calls, optimised | 116 / 324 µs | 2.5 ns |
| Cranelift, handlers inlined as CLIF | 365 / 1,219 µs | 2.4 ns |
| **Cranelift, hand-lifted** (registers and flags as SSA values) | **89 / 225 µs** | **0.11 ns** (0.43 for 8) |
| LLVM ORC, real handler, inlined, `O2` | not run / 6.3 ms | 0.08 ns |

- Most of the time in the slow rows is probably each instruction reading and rewriting the flags word in memory. [I]
- **This is a best case.** The block repeatedly adds to the same registers, so an optimiser folds most of it. Expect far smaller gains on real code, which is full of loads, stores and branches.
- The loop always calls the same handler, so it hides the cost of mispredicted dispatch. Handler calls may do better on real code than shown here. [I]
- Lifting by hand compiles *faster* than inlining, because less IR reaches the compiler.

---

## 3. Self-modifying code on S40 / BB5

### 3.1 What runs from RAM

I scanned the RM-561 v09.98 MCUSW partition (local `rm561__09.98.mcusw`, SHA-256 `f19e2558a01e4b5f53179c3630fadaa8c5a259676fa2ab52ee629ee711be4960`) with nemu's own FPSX loader. MCUSW runs in place from NOR at `0xF0100000`.

**The linker's start-up table at `0xF1218D48` has three entries (H):**

| Source | Destination | Size | Action |
|---|---|---|---|
| `0xF1218DD8` | **`0xFE000000`** | `0x1EDC` (7,900 bytes) | copy: **code** |
| `0xF121ACB4` | `0xD800120C` | `0x36E10` | copy: initialised data [I] |
| | `0xD803801C` | `0xA614B8` | zero fill |

- The first region starts with a normal Thumb function prologue. All 2,719 `ldr pc` long-jump veneers in the image target either flash (2,710) or this region (9). (H)
- Its purpose fits its size. lori47 found the [NOR driver running at `0xFE000000`](https://github.com/lori47/nokia-series40-emulator/blob/main/docs/reports/rm561-boot-attempt.md). NOR generally [cannot be read while it is being programmed](https://www.segger.com/products/file-system/emfile/add-ons/flash-translation-layer-nor-flash). On the X3-00, Taurus found the [FIQ handler there too](https://github.com/thorstenduval/Taurus/blob/HEAD/docs/firmware.md). (M)

**Other executable RAM**

| Region | Evidence | Behaviour |
|---|---|---|
| Exception vectors, `0xFFFF0000` | X3-00: [RAM written by the kernel](https://github.com/thorstenduval/Taurus/blob/HEAD/docs/hardware.md) | Written at start-up, then stable [I] |
| Java VM handler table | X3-00: one RAM page mixes a branch stub with [constantly written VM variables](https://github.com/thorstenduval/Taurus/blob/HEAD/docs/jit.md) | **The hard case**, see 3.3 |
| Loaders before MCUSW | X3-00: copied to on-chip RAM and SDRAM | Run once; nemu starts after them |
| Loadable libraries | X3-00 has ELF libraries in flash, but [no loading was observed](https://github.com/thorstenduval/Taurus/blob/HEAD/docs/kernel.md). RM-561 MCUSW: no ELF header or `dlopen` string found | None seen |
| DSP program | Separate `DSP0` partition | DSP code, never run by the ARM |

### 3.2 Does it patch code at run time?

The ARM926 caches are not coherent, so software that writes code must [clean the data cache and invalidate the instruction cache](https://support.arm.com/documentation/ddi0198/e/instruction-memory-barrier/imb-operation). Those instructions are easy to find. MCUSW has seven candidate sites (H):

| Sites | Use |
|---|---|
| `0xF0104AA0`, `AD4`, `B60` | Boot code. The range version has 8 direct callers, all in the boot area |
| `0xF0DA0054` | Kernel "sync this range" function. I found one wrapper and no direct callers of it |
| `0xF0DA0008` | Whole-cache invalidate. No reference found |
| `0xF0D2A3F8`, `0xF0D2A404` | **Java VM**, called from four Thumb sites and one ARM site, plus one address used by VM assembly |

**The Java VM sites patch bytecode, not ARM code.**
- The four Thumb callers write one or three bytes and sync that range. One restores `0xB6`, the `invokevirtual` opcode, over `0xDE`–`0xE0`. That is bytecode quickening, or inline caching. (H for the code, M for the reading)
- The cache maintenance is needed because the VM is built on ARM's Jazelle kit. The image contains "JTEK/Jazelle version mismatch" and well over 200 `BXJ` instructions. With Jazelle active, bytecodes are instruction fetches. [I]
- nemu treats `BXJ` as `BX`, so bytecode is plain data to it. These writes need no ARM code invalidation.
- I found no "HotSpot" or "compiler" string, and no sign of a Java JIT. This rests on reading only, not on runs.
- Taurus first believed the X3-00 generated drawing loops at run time, then [corrected itself](https://github.com/thorstenduval/Taurus/blob/HEAD/docs/jit.md): it was the VM handler table.

### 3.3 How heavy must invalidation be?

**Light. A write-watch on RAM lines that hold translated code is enough.** A separate shadow map of all memory is not needed, because `block.rs` already has a compact one:

- `code_lines`: one bit per 256-byte line, 2 MiB for the whole 4 GiB space.
- A store into a marked line bumps the page generation and leaves the current block.

Keep that and add three things:

1. **Cover writes that do not come from the CPU.** `smc_check` is called only from `store_slow`. DMA, high-level stand-ins and loaders writing through `bus_mut()` do not trigger it. This is a gap **in today's interpreter** too.
2. **Handle NOR through its command model.** Treat flash code as immutable until an erase or program completes, then drop blocks in that sector. This costs nothing per store.
3. **Plan for mixed code and data.** A page holding both a stub and busy variables would be recompiled endlessly under page-level invalidation. Taurus switches such pages to blocks that check their own source words. For us, the 256-byte lines may suffice; otherwise leave that page interpreted.

Do **not** rely on guest cache instructions alone as the trigger. That is architecturally valid, but the bitmap also catches our own stand-ins, and it already exists.

---

## 4. Function lifting or translation blocks?

### 4.1 Can we find functions?

Yes, well enough. Static scan of RM-561 MCUSW (H for counts):

| Measure | Value |
|---|---|
| Thumb `BL` sites | about 399,000 |
| Distinct `BL` targets | about 68,000 |
| Targets starting with `push {…, lr}` | 75% |
| Targets with a single call site | 54% |

- The scan includes constant data, so some hits are false. By chance alone I expect up to about 9,000 false sites. [I]
- Call targets are a better signal than prologues. A quarter of targets are leaf functions, veneers or ARM code without the usual prologue.
- Missing from this set: function pointers, C++ style tables, task entry points and interrupt handlers. Those can be learned at run time.

### 4.2 Value against complexity

| | Translation blocks with chaining | Lifted functions |
|---|---|---|
| Discovery | None: start at the current PC | Call targets plus control-flow recovery, including `switch` tables |
| Entry points | One | One, plus resume points after interrupts, faults and task switches |
| Compile cost | Small, spread out | Large bursts |
| Gain | Removes dispatch and most register traffic | Registers stay live across blocks and loops |
| Suits | Cranelift | LLVM |

**Evidence**
- QEMU has used [direct block chaining](https://www.usenix.org/legacy/event/usenix05/tech/freenix/full_papers/bellard/bellard.pdf) since its first design. Blocks are short: a 2026 patch series measured [6 guest instructions on average](https://lists.nongnu.org/archive/html/qemu-devel/2026-08/msg07146.html) in a large program and halved retired instructions mainly by cutting dispatch cost. (M)
- [Instrew](https://home.cit.tum.de/~engelke/pubs/2104-vee.pdf) lifts whole functions with LLVM. Lifting across calls, together with a better calling convention, cut overhead from 96% to 53%. Average translation time rose from 782 s to 1,881 s. On the code-heavy 602.gcc benchmark it became a net loss. (H)

**S40 resembles the gcc case, not the loop-heavy ones.** The firmware is 18 MB with tens of thousands of functions and a preemptive kernel. Execution is probably spread widely, with hot spots in copy loops, drawing and the Java VM. [I]

Two nemu details reduce the value of lifting:
- **Return addresses are guest-visible.** The kernel switches stacks, so a lifted call cannot simply become a host call.
- **Exact instruction counts are our clock.** Every loop and call needs a budget check and an exact exit point.

### 4.3 Recommendation by milestone

| Stage | Unit |
|---|---|
| **M1 to M2** | Interpreter. Record block heat, successor edges and call targets; they are cheap and answer most open questions |
| **First JIT** | Blocks as `block.rs` cuts them today, keyed by physical address, virtual address and Thumb state. No chaining |
| **Second step** | Chain within a page, then compile self-loops natively |
| **Only if profiling asks** | Regions: join hot blocks inside one function. The call-target set bounds the region |
| **Only with a cached LLVM tier** | Whole functions keyed by entry address, compiled offline for a known firmware |

A "function" should be a compilation hint, never a correctness assumption. If control enters somewhere unexpected, start a normal block there.

---

## 5. Cost of each realistic path

### 5.1 Do we need a JIT?

The current interpreter ran a synthetic Thumb loop at **355 MIPS** for ALU code and **180 MIPS** with three memory accesses in every eight instructions. MMU off, plain RAM, Ryzen 7 5800X. (H)

- The phone runs at 203 to 235 MHz (sources disagree) and completes fewer than one instruction per cycle. **Desktop is probably fast enough already.** [I]
- Android is the real driver. lori47 found the c3emu interpreter below real speed on a phone. (M)
- **Cheaper first step:** every load and store goes through `Box<dyn Bus>`, even on a TLB hit. Storing a host pointer in the TLB entry would speed up the interpreter, and every JIT needs it anyway.

### 5.2 Paths

Sizes are my estimates from comparable projects, not commitments. [I]

| Path | New code | Reuses handlers | Expected speed-up over interpreter [I] | Main risk |
|---|---|---|---|---|
| **0. Host-pointer TLB** | 100–200 lines | All | 1.2–2× on memory-heavy code | Low |
| **1a. Cranelift, handler calls only** | 600–900 lines | All | 1–1.5× | Little gain by itself |
| **1b. + hot subset lifted, inline TLB** | + 1,500–2,500 lines | All the rest | 3–8× | Second copy of hot semantics |
| **2. Lift lori47's JIT** | About 3,150 existing lines to port | As fallback | Similar to 1b on AArch64 | AArch64 only, raw encodings |
| **3. ORC background or cached tier** | 1,000–1,500 lines + LLVM build | All | 4–10× on compiled code | Latency, LLVM on Android, version pinning |
| **4. Wasm** | 1,500+ lines | All | Below 1b | State layout, extra layers |

**Reference points**
- [Taurus](https://github.com/thorstenduval/Taurus/blob/HEAD/docs/jit.md), hand-written x86-64 JIT for the same guest CPU: first 1 G instructions in 4.2–4.5 s instead of 32–35 s, about 7–8× for the whole system. One 1,455-line file. (M)
- [lori47](https://github.com/lori47/nokia-series40-emulator/blob/main/docs/jit-dynarec.md): 11–19× on a benchmark loop under QEMU. Over the first 2 G firmware instructions only 47% ran as JIT code, and the README says full speed is **not** claimed under load. (M)
- Bellard put the cost of a software MMU at a further [factor of 2](https://www.usenix.org/legacy/event/usenix05/tech/freenix/full_papers/bellard/bellard.pdf). (H)

By my probe, compiling 28,388 eight-instruction blocks costs 2.6 s with lifted Cranelift code and 104 s with ORC `O2` on this desktop.

### 5.3 Android and AArch64 hosts

**Executable memory**
- AOSP policy grants normal apps [`execmem`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/app.te), so anonymous memory can go from writable to executable. (H)
- `cranelift-jit` works that way: write, then change protection. It should therefore work in an app. [I] It accepts a custom `JITMemoryProvider` if not.
- lori47's memfd double mapping avoids changing protection on live pages. One project reports SELinux denying [`execveat` on a memfd](https://github.com/Meapri/android-on-linux/blob/main/docs/architecture/execution-backend.md) on Android 16. That is a different operation from mapping it executable, but test it on a device. (M)
- Finalising code per block costs a system call and page-sized memory. Compile in batches into an arena.

**Engine support**
- Wasmtime lists `aarch64-linux-android` in [tier 3](https://docs.wasmtime.dev/stability-tiers.html), missing CI and a maintainer. (H)
- A 2026 [Android crash](https://github.com/bytecodealliance/wasmtime/issues/12778) was in Wasmtime's fiber switching, not in Cranelift's output. We would not use fibers. (H)
- For LLVM we would cross-compile and ship our own library. [AdaptiveCpp](https://github.com/AdaptiveCpp/AdaptiveCpp/blob/develop/doc/install-android.md) does this and warns that the dependencies may be prohibitive for real mobile use. (H) The desktop `libLLVM.so` here is 155 MB with all targets; an AArch64-only static build would be smaller, but I have no figure.

**Other hosts**
- **Apple Silicon** needs `MAP_JIT` and per-thread write protection. `cranelift-jit` 0.139.1 contains no `MAP_JIT` code, so we would supply a memory provider. macOS only matters if we ship there.
- **AArch64 caches** need explicit maintenance after writing code. `cranelift-jit` does it.

**Licences:** Cranelift, LLVM and TPDE are Apache-2.0 with the LLVM exception, usable from GPL-3.0-or-later. ngfxe's translator is MPL-2.0. lori47 and Taurus are GPL-3.0-or-later.

---

## 6. Recommendation

### 6.1 Ranking

**1. Interpreter to M2, then Cranelift blocks with handler calls and a lifted hot subset.**
- Handlers stay the single full definition of the CPU. Any instruction not lifted calls its handler, so the JIT is complete on day one.
- Lift only what profiling shows is hot: probably Thumb ALU, load/store, compare and branch.
- Check every lifted instruction against its handler with random inputs. That contains the main drawback, the second copy.
- One backend serves x86-64 and AArch64.
- Compile on another thread if needed, but never let arrival time change guest-visible state. ngfxe states [this rule](https://github.com/defteame/ngfxe/blob/main/docs/architecture/processors-and-dsp.md).

**2. Lift lori47's AArch64 JIT.** This is the currently recorded decision.
- Proven on Android, for a core with the same ancestor.
- Prefer it if Android is the only slow platform and time matters more than sharing a backend.
- It needs the host-pointer TLB that our copy of the core removed.

**3. LLVM ORC as a second tier or local cache.**
- The only mature way to keep one handler source *and* optimise across handlers.
- Its latency problem disappears when results are cached for a fixed firmware image.
- Consider it only after path 1 or 2 exists and is still too slow.

**4. Watch list:** ORC with TPDE, CLIF generated from Rust, and copy-and-patch on stable Rust.

**5. Rejected:** wasm (unless a browser JIT becomes a goal), libgccjit, sljit.

**Reuse candidate for path 1:** ngfxe already has a translator with Cranelift and wasm executors and ARM/Thumb front ends for ARM7TDMI and two TI ARM9 cores. Read it before writing our own. I did not check ARMv5TE coverage or how easily it separates from ngfxe.

### 6.2 What would change this

| Evidence | New conclusion |
|---|---|
| Interpreter with a host-pointer TLB reaches real time on the target phone | **No JIT** |
| Profile is flat: no small set of handlers covers most execution | Path 1b loses value; ORC with cached whole functions rises |
| Fewer than about 2,000 hot blocks cover nearly all execution | ORC in the background is affordable; its single-source advantage may win |
| Lifted subset gives less than 2× on recorded firmware traces | Memory access dominates; fix that before adding more lifting |
| Desktop needs no JIT at all | Path 2 beats path 1 |
| Cranelift blocks fail or run slowly on a real Android phone | Path 2 for Android |
| TPDE supports rustc's LLVM version, and a short pass list costs under 0.3 ms per block | ORC becomes a first-tier candidate |
| Cranelift gains a supported Rust-to-CLIF export, and region tags let it remove dead state | Generated CLIF replaces hand lifting |
| A trace shows RM-561 executing freshly written RAM outside the regions in 3.1 | Revisit section 3 |

### 6.3 Before any JIT work

1. Reach a repeatable firmware workload. The [current boot](../bringup/rm561-boot-log.md) stops after 1,122 instructions, so no profile exists yet.
2. Record handler frequency, block heat and length, slow-path rate, TLB flush rate and executed RAM lines.
3. Add the host-pointer TLB path to the interpreter and measure again on a phone.

### 6.4 Proposed changes to the "JIT strategy" invariants

For the user to accept or reject. `docs/architecture.md` has only gained a pointer to this report.

| Current text | Proposed |
|---|---|
| A JIT must be able to call **and inline** the handlers as they are | It must be able to **call** them. Only LLVM can inline them on stable Rust; Cranelift needs CLIF |
| LLVM is probably too slow; a Cranelift-style backend would replace it | LLVM is too slow *per block on first execution*. It stays open as a background or cached tier |
| The current lift satisfies the first invariant | Partly: handlers are plain functions, but private, Rust ABI, returning `Result`. Add an `extern "C"` status-code wrapper **when the JIT starts** |
| All memory access goes through a thin accessor | Add: the accessor must offer a **host pointer per page**. `PhysBus` centralises access, but the CPU still calls it through `Box<dyn Bus>` |
| The interpreter keeps an instruction-count contract | Add: a block charges its exact count and exits at an instruction boundary. After any handler call it checks `jumped`, `brk` and the error result |
| *(missing)* | **All writes to code memory are reported**, including DMA, stand-ins and flash programming |
| *(missing)* | **Handlers are the reference.** Lifted instructions are tested against them |
| *(missing)* | **TLB flushes should be precise.** Each flush bumps `world` and breaks every block link. Taurus saw a TLB operation or domain change about every [4,000 instructions](https://github.com/thorstenduval/Taurus/blob/HEAD/docs/jit.md) on the X3-00 |

Two of these help the interpreter now and need no JIT: reporting non-CPU writes to code, and precise TLB flushes.

---

## Open questions and limits

**Unknown**
- What RM-561 executes in practice. Section 3 comes from reading MCUSW only, plus X3-00 observations.
- Whether the 224 KiB initialised-data region contains any code.
- Who, if anyone, calls the kernel's range-sync function through a pointer.
- Real speed on any Android phone, for every path.
- Size of an AArch64-only LLVM build for Android.

**Limits**
- Probes ran once each on a desktop that was not idle (load average about 2.8). Treat differences under about 10% as noise.
- The ORC probe links slow-path calls to a dummy. The mixed blocks were compiled, never run. Only the ALU block was executed.
- The instruction-cache scan covers ARM-state, word-aligned code in MCUSW. The other partitions were not scanned.
- Speed-ups in 5.2 are judgement, not measurement.

## Appendix: probe method

Nothing here is in the repository.

- **Host:** Ryzen 7 5800X, Linux, stable rustc 1.100.0 (LLVM 23.1.5), system LLVM 23.1.7. Processes pinned to one core.
- **ORC:** a C++ program loaded a bitcode module with eight real Thumb handlers (`t_movi`, `t_addi`, `t_subi`, `t_addsub`, `t_shift`, `t_cmpi`, `t_ldr_imm`, `t_str_imm`). Per block it built a caller with constant instruction words and an exit check after each call, ran the passes, added the module to `LLJIT` and looked up the symbol. 60 to 200 repetitions, first fifth discarded.
- **Cranelift:** 0.139.1, verifier off, 300 repetitions, first 60 discarded. The handler was a copy of `t_addi`'s semantics. Each variant's registers and flags were asserted equal to the Rust version.
- **Generated CLIF:** nightly rustc 1.103.0 with its Cranelift backend. The nightly toolchain was installed for this and removed afterwards.
- **Firmware:** 32-bit word scan for cache instructions, `BXJ`, veneers and pointers; halfword scan for `BL` pairs; then the code around each hit was read.
