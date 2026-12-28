# JIT architecture

Status: approved by the user on 2026-12-27, after an outside review whose findings are
worked in. Steps 1 to 6 and 8 of the order of work are built: the JIT runs on x86-64 and AArch64,
on Linux and Android, and in browsers, and is off unless a caller attaches it. Decisions marked **[decision]** are the user's.

Evidence tags: **measured** means on RM-561 v09.98 firmware, in the scripted
Snake III run (10.7 G instructions), unless a line says otherwise. **[I]** means
inferred.

## What the JIT is for

The interpreter was slow for reasons that had nothing to do with a JIT. With
those fixed, the Pixel 9 Pro runs boot and menus above real time, and gameplay
at 135 MIPS against the phone's nominal 235. The JIT is for gameplay on phones,
for browsers, where the interpreter is about half as fast as on a desktop, and
for battery life.

Like HotSpot, it interprets first and compiles only hot code **[decision]**. The
interpreter's run then also tells the compiler where jumps go.

## Overview

```mermaid
flowchart TD
  RUN[Cpu::run loop] -->|poll point| POLL{poll due?}
  POLL -->|yes| DEV[devices, interrupts]
  POLL -->|no| LOOK{translated?}
  LOOK -->|no| INT[interpreter runs the block]
  LOOK -->|yes| CODE[host function]
  CODE -->|call through a cell| CODE
  CODE -->|next pc| RUN
  CODE -->|cannot do this instruction| INT
  INT -->|hot| FORM[find the function]
  FORM --> LIFT[lifter]
  LIFT --> CL[Cranelift backend]
  LIFT --> WA[wasm backend]
  CL --> CACHE[code cache]
  WA --> CACHE
  CACHE --> LOOK
```

The interpreter stays the full definition of the CPU. Generated code only
handles the common case and otherwise hands over **before** the instruction it
cannot do, with exact state. The interpreter does that instruction.

## Modules

| Part | Crate | Knows about |
|---|---|---|
| Run loop, interpreter, TLB, block heat, `trait Jit` | `nemu-cpu-arm926` | no backend |
| Finding functions, lifter, code cache, `trait Emit` | `nemu-jit` | ARM and Thumb, no host |
| Cranelift backend (x86-64, AArch64) | `nemu-jit`, feature `cranelift` | `Emit` only |
| wasm backend (browsers) | `nemu-jit`, feature `wasm` | `Emit` only |

There are two places to plug in an experiment:

- **`trait Jit`**, coarse: "run from this pc", and one call for every event that can
  make code stale, see "What can change under running code". An implementation may
  do everything its own way. lori47's AArch64 emitter
  would fit here. **[decision]** It waits until Cranelift disappoints on real
  firmware.
- **`trait Emit`**, fine: about a dozen operations (register get and set,
  arithmetic, compare, load, store, branch, call, exit). A new code generator that
  implements it gets the whole ARM and Thumb lifter.

The backend is chosen at run time: `off`, `cranelift` or `wasm`. It is `off` by
default until the checks below pass on the target.

The spike showed that one lifter can drive both backends: the same Thumb code
gave the interpreter's results under Cranelift (x86-64 and Pixel) and as wasm in
V8 and JavaScriptCore.

## Unit of translation: a guest function

The approach is the user's idea: translate guest functions to host
functions, and guest calls to host calls.

### Why

How often execution leaves generated code, per 1000 instructions, without memory
exits. The last row is a bound: it assumes that every direct branch, call and
return stays in host code.

| | Boot | Menus | Gameplay |
|---|---|---|---|
| single blocks | 207 | 173 | 118 |
| regions in one page, 128 instructions | 102 | 53 | 61 |
| **functions with host calls** | **11** | **5** | **26** |

- Returns are predictable: at least 99.7% go to an address on a stack of the last
  64 calls.
- What remains is jumps through registers. In gameplay most of it is two places:
  one with 2 targets, and the Java VM's bytecode dispatch with 149.
- **Loops matter most.** 59% of the time in boot, 70% in menus and 78% in gameplay
  is spent in a loop of one function. For about a third of that, the loop
  contains a call. Registers can only stay in host registers around a loop if the
  whole loop is in one unit, so units must not be split without need.
- Time is concentrated. In gameplay, 3 functions take half of it and 40 take 80%.

The spike has host calls too. Same loop, one call every 14 instructions or so,
all registers written back around the call, results equal to the interpreter's:

| MIPS | Interpreter | Single blocks | Functions, host calls | Call merged into one region |
|---|---|---|---|---|
| Cranelift, desktop | 256 | 1455 | 2400 | 4563 |
| Cranelift, Pixel | 240 | 1563 | 2492 | 5379 |
| wasm, V8 | 110 | 434 | 1284 | 2360 |
| wasm, JavaScriptCore | 159 | 789 | 1640 | 2431 |

That is about 3 ns for a call and its return natively, and 5 ns in V8. It is a
small loop with everything in cache. Firmware will be slower.

### Finding functions

Finding functions before anything runs would need a symbolic analyzer, because returns
can look like any other branch through a register. Here the interpreter runs first and can simply
keep track of **which function it is in**:

- A **call** is any jump that leaves the address behind it in lr. It pushes that
  address and the current function on a small shadow stack. The target becomes the
  current function.
- A **return** is any jump to the address on top of that stack, whatever the
  instruction. It pops it.
- When the kernel switches tasks, a return goes to an address that is not on the
  stack. The stack is then set aside, and the one that has the address is taken
  up again. The same goes for interrupts.

Measured, this names the function for all but 0.01 to 0.07% of the execution. Hot
functions cover 99.4 to 99.8% of it. An earlier version of this document searched
statically from call targets and reached only 43 to 78%.

Going by the effect and not by the instruction matters: 58 places in the firmware
return through another register, such as `mov r1, lr` and later `bx r1`. Taken for
plain jumps, they would glue the caller to its callee. No call in disguise was
seen.

Each function keeps a **profile**: its blocks, how often they ran, and the targets
of its jumps through registers. When the function is hot, by calls or by rounds of
a loop, it is compiled from its entry, with the blocks in the profile.

**What to compile beyond the profile** **[decision]**: a little, within bounds.
Code behind wrong jump targets would only cost time. Here every jump through
a register has only targets the guest really took, so guesses can only follow
direct branches, which cannot be wrong, only useless.

- Blocks that ran are compiled, except those that ran only a few times. Three
  quarters of the blocks seen in boot ran fewer than 64 times.
- From there the compiler may go on into blocks that never ran, where that is
  likely to save a second compilation, for example the other side of a branch
  inside a loop. It stops at calls and at jumps through registers.
- The bound is on **estimated compile time**, not on instructions, see below. To
  begin with, code that never ran may add a quarter to the estimate of the
  function.
- Everything else becomes an exit.

- **Sizes:** the median is 25 to 29 hot instructions, 95% have fewer than 190.
  The largest is the Java VM's interpreter with about 6,500.
- **Shared tails** are duplicated, so that each copy is optimised for its
  function. It costs 5 to 6% more code.
- **Constant targets** need no profile: the linker's long-jump veneers, and
  `bx pc`, the switch from Thumb to ARM at the start of assembly functions.

### Compile time

Measured with the spike's lifter and Cranelift on a desktop, over 53 synthetic
functions of 9 to 6,800 instructions (median error 14%, worst 44%):

```text
0.11 ms + 46 us x guest blocks + 38 us x memory instructions with a check
        + 6 us x other instructions
```

So a branch costs as much as eight simple instructions, and a memory access six,
because its check is a branch too. This is the unit for all budgets, and it has
consequences:

- **When to compile.** With basic blocks of about 5 instructions and the measured
  share of checks, an instruction costs about 18 us [I, from the formula]. The hot
  functions have 188,000 instructions in boot, 94,000 in menus and 87,000 in
  gameplay. Compiling all of them would take about 3.7, 1.9 and 1.7 s [I]. (The real lifter needs 1.2
  to 2 times what the formula says.) Compiled
  code saves 3 to 4 ns each time an instruction runs, so it pays after about 5,000
  runs, and not after 64. The threshold compares the runs of a function with its
  estimated cost.
- **Another thread** for compiling is worth having early, and saved code is worth
  more than it seemed.
- **Shared checks** save compile time as well as run time.
- **Paths must join.** An interpreter block goes on past branches that are not taken,
  so blocks overlap. A lifter that translates them one by one copies the code after
  each branch target, and its output grows with the square of the function: the
  first version of the spike made 40,000 host blocks from 200 guest blocks. The
  lifter cuts the function at every branch target instead. Deadline checks then
  belong to the taken branch and not to the block, because a branch that falls
  through is no poll point.
- **One shared exit** was expected to save a third of the code. In the real lifter it
  saved nothing, see "Results".
- **Fewer deadline checks**, see "Exactness": forward branches need none.
- **What the compiler reads** is copied by the emulation thread when it asks for a
  function: the guest bytes and the facts about windows. The compiler never walks
  page tables or reads guest memory itself, which could race with the guest, and
  the interpreter's own table walk records faults.

### Growing incomplete functions

A path that has not run yet is compiled as an exit. The exit writes its number to
the CPU state before it returns, on the cold path, and the run loop counts it.
The number leads to the function copy, the place in it and, with the current pc,
the missing target. This makes the owner clear also for shared tails.

- The missing blocks and targets are added to the **profile of the owner**. They
  never start a new unit. Only a call does that.
- An exit that is not a finished guest jump sets the **unwind bit**. Otherwise a
  caller that holds its own copy of the same shared tail would take the address for
  one of its blocks and poll where the interpreter does not.
- When an exit is hot, the function is compiled again. Profiles only grow, so a
  new version is never worse. The number of times is limited, with a rising
  threshold. At the limit the last version stays. Code that
  reaches it should be rare and not worth more effort [I].
- Until then the interpreter runs the missing part. It knows the function, so it
  goes back into compiled code at the next call, or at a loop entry, see below.

### Bytecode interpreters

The hot part of the Java VM is one piece of about 6,500 instructions around a
single jump with 149 targets, one for each bytecode it met. Compiled whole, every
register is live at that jump, compile time grows faster than size, and
JavaScriptCore never optimises functions above 100 KB.

So a jump through a register ends the unit if its targets would make the unit **too
expensive to compile**, and each target then becomes a unit of its own. A `switch`
with 20 cases in a loop stays inside, as a jump table. The jump goes through the lookup table. It is
duplicated into every handler, which gives the host's branch predictor one jump
for each bytecode instead of one for all.

This costs little. A handler runs about 18 instructions, and there are 7.8 such
jumps in 1000 instructions. At 3 ns each that is about 0.02 ns an instruction.

Going further would mean compiling the Java bytecode itself, by following the
handlers of a hot Java loop. The VM takes 14% of the time in Snake, which is the
most that could be gained there. Other games may differ.

### What must not split a function

- **Instructions that are not translated**, such as coprocessor and status
  register access and banned words. The compiled function calls the interpreter
  for **one instruction** and goes on if pc is where it should be and nothing
  else happened. This is the user's idea for modified instructions. In
  this firmware, coprocessor access and SWI alone are 3 to 5 in 1000
  instructions in boot and gameplay, many of them in tiny functions.
- **Slow memory accesses**: device registers and TLB misses. The same helper does
  them.
- **Device polls.** A loop calls a poll helper on its cold path and goes on, unless
  an interrupt is due.
- **Page ends and sizes.** A function may cover several pages. The size limit is
  only a safety net, large enough for the Java VM's interpreter.

### Getting back into compiled code

After an interrupt, a task switch or an exit to a missing block, all host frames are
gone. The rest of each guest function on the stack then runs in the interpreter,
until it calls something. Simulated on the firmware, as the share of instructions
that run compiled, if functions count as hot after 1000 runs (after 64 in brackets):

| | Boot | Menus | Gameplay |
|---|---|---|---|
| instructions in hot blocks, the most possible | 96% (99%) | 91% (98%) | 96% (99%) |
| entry only at the start of a function | 71% (85%) | 37% (59%) | 58% (69%) |
| **also at loops** | **95% (99%)** | **90% (98%)** | **95% (99%)** |
| also after calls | 96% (99%) | 90% (98%) | 95% (99%) |
| entry at the start, calls go to the run loop | 47% (56%) | 28% (40%) | 23% (28%) |

- **Entries at loops are part of the first version** and not a later addition. The
  firmware has long loops that call things, and one lost frame leaves such a loop in
  the interpreter for a long time.
- Each is a **second version** of the function that starts at the loop, as in
  HotSpot. An extra entry in the same version would make the loop irreducible, which
  wasm cannot express.
- Nothing more is needed. Entries after calls, exits that cost only their own frame,
  and interrupt handlers run on top of the interrupted frames gain 0.2% or less.
- Not simulated: the split Java VM, SWI, and code dropped by stores.

### Inlining

Small functions without calls of their own are candidates for inlining: 43% of
calls in boot go to ones of up to 16 instructions, 34% in menus, 14% in gameplay.
The size alone decides, which is the user's idea. It removes the register traffic around
the call. The guest still sees a correct lr
and the return is still compared, so nothing changes if the callee does something
unusual. The shadow bitmap marks the callee's words for the caller too. To be
decided after host calls work.

### Calls and returns

A host function takes the CPU state and returns the **next guest address**, with
the Thumb bit and an "unwind" bit.

```text
call:    write changed registers back, set lr
         next = cell[callee](state)
         if next != the address after the call:
             if next is another block of this function: go there
             return next
         reload the registers still needed
return:  write changed registers back, return lr (or the address loaded into pc)
```

One comparison with a constant covers everything. After a normal return it holds.
After anything else, each caller passes the address on to its own caller, until
one expects it or the run loop gets it:

| Case | What happens |
|---|---|
| normal return | equal, go on |
| return of a tail-called function | the same, it returns to our caller's address |
| guest `longjmp` | callers in between pass the address on, the right one takes it |
| `switch` helper that jumps back behind the call | another block of this function |
| task switch in the kernel | nobody expects the address: all return, the run loop goes on in the other task |
| interrupt, code dropped, exception | the unwind bit is set, so nobody takes it: all return |

Another idea of the user is to let both sides check their own targets, with `setjmp` and
`longjmp` as the fallback. Neither Cranelift's frames nor wasm offer that, and
this scheme does not need it.

- **Cells.** Each callee has one cell, like the entries of a GOT. Generated code holds
  the cell's **number** and reads the start of the table from the CPU state at each
  call, as the spike does. Another address space or privilege level is then another
  table, without new code. It holds the
  compiled function, or the **interpreter in the form of a host function**: it runs
  the callee until it returns, counts, and gives back the next guest address like
  any other. So a compiled loop keeps running when it calls a function that is not
  compiled. Dropping a function resets its cell. Nothing else needs unlinking.
- **Deadline.** The start of the callee and the address after the call are block
  heads, so both check for a due poll.
- **The interpreter as a callee** ends when the guest function returns, by the shadow
  stack, or when anything sets the unwind bit. It then returns the pc it reached.
- **Depth.** Host calls nest at most 64 deep, interpreted ones included. Beyond
  that, a call unwinds and the run loop starts at the callee with an empty host
  stack. Without this, guest code that never returns would fill it.
- **Calls through registers** compare with the targets seen and then use their
  cell. Otherwise they use the lookup table.
- **After an unwind**, the run loop continues in the interpreter or at the start of
  a compiled function. The callers' host frames are gone, but nothing is lost: all
  registers were written back before each call.

### What can change under running code

Compiled functions make **no check that they are still valid**, neither at the
start nor after a call. This is safe because of one rule: whatever can invalidate
code happens inside one of the calls back into Rust, which then answers with the
unwind bit. All callers return at once, and stale code is never entered again.

| Event | How it is noticed | In the Snake run |
|---|---|---|
| store into translated code | bitmap | 0 |
| store into a page table word that maps translated code | the same bitmap, which has these words marked too | 0 |
| new page table, MMU on or off, access rights of the domain that holds code, process ID if code lies below 32 MB | coprocessor write, by the helper | 7, all while booting |
| switch between user and privileged mode | status register write, by the helper | 0 |
| DMA into code, flash erase or program | poll helper, or flash store | not counted |
| a flash block switched to status reads and back | the store that does it: functions that read this flash directly are dropped | not counted |
| memory written from outside: `write_ram`, the secure-ROM answer, a loaded state | reported like a store | - |
| hooks set by a frontend or a debugger | a hooked address is never translated, and a new hook drops the code there. Memory hooks and range hooks turn the JIT off | the app uses one |

Dropping and parking both unwind. Freed code and a full arena are only cleaned up in
the outermost run loop.

Only 20 page table words map all the code that ran. The firmware changes other
page table words about 72,000 times and flushes TLB entries all the time, but that
only concerns data. So a TLB flush does not affect compiled code at all.

A small difference to real hardware remains: a changed mapping takes effect at the
store and not at the TLB flush that should follow. Software must not depend on
either.

### Later: fewer writes around calls

Around a call, all changed registers are written and all used ones are read again.
If that shows up in profiles, a bounded analysis can help, which is the user's
idea: for each function, **which registers it and its callees read and
write**.

- Start with the function's own registers, add those of its callees, and repeat
  until nothing changes. Recursion and call cycles need nothing special. The
  sets only grow, so it ends.
- Below a few levels of calls, and for calls through registers, assume all
  registers. That is always safe.
- A caller then writes back only what the callee reads, and reloads only what it
  writes. The rest is written if the call does not come back as expected, on the
  cold path. This is possible because callers see every bail-out, which
  `longjmp` would have skipped.
- If a function is compiled again and needs more registers than its callers
  assumed, it gets a new cell. The old one leads to a stub that returns the callee's
  address with the unwind bit and runs nothing, because the caller has left some
  registers unwritten. Callers of a dead cell must be compiled again without counting
  towards their limit.
- Calls to functions that are not compiled, tail calls through the table and helpers
  that can change the mode always need all registers.

## Code cache

### Key

In memory: `(virtual address, Thumb bit, physical page)`.

- The **virtual address** is in the key because pc-relative values and branch
  targets are baked into the code.
- The **physical page** is compared when a function is found through the table. The
  cells need no comparison, see "What can change under running code".
- **TLB flushes do not touch the cache.** The firmware causes one about every
  280 instructions (measured, 13.2 M in the run).
- **CPU mode is not in the key**, because the firmware never uses user mode. A phone
  that does needs a second table of cells for it. Until then, a switch to user mode
  leaves compiled code, and nothing compiled runs in it.

### Lookup

Direct calls use their cell. The run loop and jumps through registers use a table
indexed by a hash of the virtual address. If returning to the run loop for the
latter is expensive, generated code can do the lookup itself and tail-call.
Cranelift supports that, and so do Chrome 112, Firefox 121 and Safari 18.2.

### Invalidation

**[decision]** The rule is to ban the **write target**, at word level. It is
not to ban the page.

The write check is a shadow bitmap, the user's idea: a bit is set where
translated code lies, and code generated into every store tests it. Write-protected
pages and faults would be far too slow once a hot path modifies code. One bit per
two bytes, the shortest instruction, would be the finest. Here it is **one bit per four-byte word**: an aligned store then
always tests a single bit, and the bit matches the word that would be banned.

For accesses that use the TLB, it only costs something on pages that hold code. For
the RAM window the test is part of every store, see "Memory accesses":

1. A TLB entry has a write pointer. For a page without code the store goes
   straight through it, with no extra work.
2. For a page with code the write pointer is empty and the entry points to the
   page's bitmap instead (128 bytes a page). The generated store tests its bit.
   If it is clear, it stores and goes on.
3. If the bit is set, the function calls the interpreter for this one instruction. It
   does the store and drops the functions that contain the word. Only if it dropped
   something, the frames unwind. This also covers a function that writes to itself.
4. **Ban** **[decision]**: a word is banned when code there was dropped several
   times, counted in a sparse table by word, not at the first write. A banned word
   does not end the function. The function calls the interpreter for that one
   instruction, then checks where it is, as described above. The first writes are
   free because of code that the phone generates, see below: if it reuses memory,
   a ban at the first write would hit the hottest loop.
5. Bulk changes (DMA, flash erase and program) drop the functions they overlap
   and ban nothing. Bans are forgotten when the whole cache is flushed.

**What counts as a rewrite [decision, 2026-12-27]:** only one made by the **function
itself or one of its callers**. That is code that patches itself on a hot path, the
case bans were made for. A game that regenerates code in one buffer would otherwise
hit old functions every time, and the ban would hit the new hot loop. Generated code
is written by a generator that is done before the code runs.

The interpreter already uses this bitmap for its decoded blocks. It must keep its own
marks apart from those of the JIT, see "Exactness".

Measured:

- 5.4 M stores went to pages with code, 5.2 M of them in gameplay: 7.0 in every
  1000 instructions. **None** hit code.
- They are nearly all the hard cases of gameplay. Without the inlined test,
  generated code would exit 7.6 times in 1000 instructions for memory, with it 0.6.
- The interpreter's old tracking, by 256-byte line, dropped a whole page of
  blocks 175 k times for nothing. With a bit per word the state hashes are the
  same and nothing is dropped.
- A word is also the coarsest size that works. The busiest variable of the Java
  VM, at 0x18101868, lies directly before a piece of code at 0x1810186C.
- 30% of gameplay time is spent in 39 hot blocks in RAM. They are not a copy of
  anything in flash. The hottest is the inner loop of a 3D renderer, with depth
  test and texture lookup, and looks like the output of a code generator [I]:
  the phone has a small JIT of its own.

Memory protection and fault signals are no alternative: the Java VM keeps
variables on the same pages as code, and browsers have neither.

### Hot, cold and disk

There are three layers, the user's idea, because different code can be at the
same address at different times:

- **Hot:** functions whose guest code is in place now. Cells and the lookup table
  lead only to these.
- **Cold:** functions that were dropped, by contents. Their host code stays in the
  arena. When a function gets hot, its guest code is looked up first, and a match in
  the cold cache is put back instead of compiled. This is for code the phone
  generates, and for flash that is mapped away and back.
- **Disk:** see "Between sessions". It has the same key, so the cold cache is what
  is written to disk and read from it.

The Snake run never dropped anything, so the cold cache would have had nothing to
do. The comparison is with the guest bytes kept beside the cold function, which costs
no more than a hash and cannot be wrong. Code in RAM and paged code get an **arena of
their own**, so that a game that keeps generating code cannot push out the system's.

### Size and eviction

The hot code of a phase is 84 k to 179 k guest instructions, so a few MB of host
code [I]. Host code goes into a fixed arena. When it is full, everything is
dropped and hot code is translated again. There is no eviction one by one.

wasm code lives in modules, which have a fixed cost of about 0.1 to 0.4 ms and
20 KB each in published measurements. Functions are therefore compiled in
batches, and a module is released when its last function is dropped.

### Between sessions

**Profiles are saved** **[decision]**. A profile holds, for each function, its
entry, its blocks, the targets of its jumps, and a hash of the guest code. It is
saved with the phone's state, a few hundred KB at most [I].

- The next session compiles known functions early, on another thread, and
  completely. It skips most of the growing.
- A profile is only a hint. Every jump is still checked, and an entry whose hash
  does not match is dropped. A wrong profile costs time, never correctness.
- It works for every backend, also in browsers, and it is not executable, so a
  modified file is no way into the process.
- A new firmware version has other hashes and starts afresh. The profile of a
  known firmware could even be shipped with nemu: it contains addresses and
  hashes, no Nokia code.

**Host code** is saved as well, of all compiled functions in flash and not only the
hottest **[decision, 2026-12-27]**: nothing counts how often compiled code runs, and all
of it is about 15 MB for each phone. Most of it is the phone's operating system, which is the same in every
session and for every phone with that firmware.

- **Key:** a hash of the guest code of the function and of everything inlined into
  it, its virtual address, the memory windows it relies on, the guest core, the
  layout of the CPU state, the backend, its version and options, the build of nemu,
  and the CPU features. A checksum covers the host code itself. Any difference is a miss.
  The firmware runs from flash at fixed addresses, so the hash is enough.
- **No host addresses** in generated code, from the first version on. Everything is
  reached through the CPU state. The numbers of cells and places are constants in the
  code. They stay the same from session to session, and their tables are saved too, so
  there are no relocations. Loading is then a copy into the arena.
- **Gain:** with profiles alone, compiling these again takes up to a few seconds on a
  background thread. See "With what an earlier session learned". The cache also allows
  slower and better compilation of the hottest functions, with more inlining.
- **Browsers** do not let a page store a compiled module: that was
  [taken out of the specification](https://github.com/WebAssembly/spec/issues/821).
  The generated wasm can be saved, which saves only the smaller part. Chrome keeps
  machine code by itself, but only for modules
  [streamed from a URL](https://v8.dev/blog/wasm-code-caching).
- **Security [decision, 2026-12-27]:** this is executable content in a file, so
  whoever can change the file can run code as nemu. The user accepts this on the
  condition that it stays in the app's private cache directory, and is never part
  of a phone that is exported, imported or shared.
  Built in `nemu-host`, `code.rs`: one file for each phone, named by its id, in a folder with
  mode 0700 that the frontend gives (Android's `codeCacheDir`, `~/.cache/nemu`). It is read
  through a handle of that folder and without following links, and refused if it is somebody
  else's, if others may write it, or if it has a second name. It is deleted when it is read and
  written again when the phone is closed or the app leaves the screen, so code that ends the
  process does so once.
- **Start of a saved phone** until it is awake, quick start on the desktop, 8 runs in turns,
  medians: 2.4 s with nothing, 1.9 s with the profile, 1.6 s with the code. CPU time of all threads: 3.9,
  3.6 and 1.5 s.

Code the phone generates on its heap is not saved. If a game generates the same
code again within a session, or at other addresses, it can be keyed by contents
alone, where it is position independent.

## Generated code

- **State layout:** `Cpu` gets a fixed layout (`repr(C)`) for the part that generated
  code uses. The spike had a state of its own.
- **State:** guest registers and flags are host values inside a function. A
  function reads only the registers it uses, and writes back those it changes
  before a call or an exit. Flags are computed without packing, and unused ones
  disappear in the backend's own dead code removal.
- **Memory:** see the next section.
- **Three calls back into Rust**: interpret one instruction, poll, and interpret a
  function that is not compiled. Registers are written back before and read again
  after. All return the next guest address, like a guest function. Code that such
  a call drops is not freed before the run loop has control again.
- **Done by the interpreter at first:** coprocessor access, status register
  writes, user-mode block transfers, swaps. SWI and other exceptions leave.
- **What loops gain:** mainly registers that stay in host registers. Cranelift
  does little else for loops. Browser engines do somewhat more.
- **Registers used by a loop**, as a share of all time in loops:

  | | Boot | Menus | Gameplay |
  |---|---|---|---|
  | up to 8 | 50% | 39% | 8% |
  | 9 to 12 | 33% | 19% | 31% |
  | 13 to 15 | 19% | 42% | 61% |

  AArch64 has room for all of them, so phones are fine. On x86-64, with about 12
  registers to give, the large loops of gameplay keep some values on the host
  stack.
- **Time:** a loop keeps one counter, the instructions left until the deadline,
  instead of the count and the deadline. A poll point then costs a subtraction and
  a branch. The count follows from it wherever it is needed.

## Memory accesses

About one instruction in four or five reads or writes memory, so the check before
each access is the largest cost left.

### Where accesses go

The firmware sets its page table once. Measured, as a share of all loads and
stores:

| Virtual address | What | Boot, first part | Boot to home | Menus | Gameplay | Remapped? |
|---|---|---|---|---|---|---|
| 0xD8000000, 29 MB | main RAM, one piece | 78% | 88% | 84% | 93% | never |
| 0xF0100000, 17 MB | firmware in flash, one piece | 6% | 8% | 8% | 7% | never |
| 0xC1D00000, 35 MB | flash as data | 9% | 1% | 6% | 0% | write access, 72,000 times |
| all else | page tables, small pages, devices | 6% | 3% | 1% | 0% | no |

No access was misaligned in the whole run.

### The window check

A **window** is a run of 1 MB sections with one offset, one domain and the same
rights. Its address and size are constants for the compiler. Its place in host memory is read
from the CPU state.
A load from main RAM is then:

```text
i = rotate_right(address - 0xD8000000, 2)   ; misaligned bits go to the top
if i >= 29 MB / 4: helper                   ; outside, or misaligned
value = ram[i]
```

A store also tests bit `i` of the code bitmap, which is one flat array for the
window (928 KB). Here `i` is already the bit number.

- **The first guess is RAM.** Noting where every access goes would slow the
  interpreter everywhere. Instead the helper on the cold path counts what it gets,
  and the next version uses the other window, calls the helper at once for device
  registers, or uses the TLB lookup: tag compare, then the host pointer. The TLB is
  also the answer for an instruction that meets both RAM and flash, as in `memcpy`.
- **Windows can give up.** One that changes several times is not used again, and its
  functions take the TLB lookup. Running the 2700 with windows off shows early what
  a phone without them would get.
- **Page table words that describe a window are watched** like those that map code.
  If one changes, all functions that use the window are dropped. So there is
  nothing to check at run time, and TLB flushes do not matter.
- **Constant addresses need no check.** Literals in flash become constants. Their
  words are marked in the code bitmap, or in the list that flash programming
  goes through.
- **Checks are shared.** What is known about a pointer belongs to its *value* and
  not to the register, so it survives moves, which is
  the user's idea, too. Since a window never changes while a function runs, a value that
  was checked once stays checked. One check covers all accesses at small constant
  offsets from the same value, if the window is narrowed at both ends by the smallest
  and largest offset and the strictest alignment of the group is tested. A `push` or
  `ldm` needs one check for all its words.

Within single blocks alone, 28 to 38% of the memory instructions then need no check
of their own, and there is about one check for every two words moved. Over whole
functions it will be better.

The spike compares both checks on its small loop, where the TLB is always in the
first-level cache and never flushed. The window version includes the bitmap test:

| MIPS | Functions, TLB check | Functions, window | One region, TLB check | One region, window |
|---|---|---|---|---|
| Cranelift, desktop | 2402 | 2823 | 4591 | 5647 |
| Cranelift, Pixel (median of 6) | 2435 | 2719 | 5410 | 5622 |
| wasm, V8 | 1289 | 1432 | 2352 | 2329 |
| wasm, JavaScriptCore | 1661 | 1770 | 2386 | 2710 |

On firmware the difference should be larger [I]: the TLB does not fit in the
first-level cache, and refilling it after flushes is most of the 11 to 12 slow
accesses per 1000 instructions in boot.

### Mapping guest pages into host memory

Instead of a check, the host's MMU could do the work: reserve 4 GB, map guest memory
at `base + address` and catch faults. This is not planned:

- Browsers cannot do it.
- It saves a compare and a branch that are predicted well. The bitmap test for
  stores stays, and misaligned addresses would go unnoticed.
- Every access to a device register would be a signal, or need code patching.

Host pages of 16 KB on newer Android versions would not be in the way. The window
is one contiguous piece, so guest pages of 4 KB never have to be mapped one by one.
It can be added later as another kind of check, on hosts that support it.

## Other phones

Every phone in [scope](scope.md) has a 32-bit ARM. None is AArch64: that only
appears here as a host.

| Phones | CPU | Architecture | Needs a JIT? |
|---|---|---|---|
| DCT3 (3310) | ARM7TDMI, 13 MHz, big-endian | ARMv4T | no |
| DCT4 | ARM7 and ARM9 | ARMv4T, ARMv5TE | hardly |
| BB5 (2700) | ARM926EJ-S, about 235 MHz | ARMv5TE | yes |
| later BB5, Asha | ARM11 | ARMv6 | yes |

Later architectures mostly add to earlier ones, so one lifter can serve all of
them with a description of the core: architecture version, byte order, MMU or not,
and the few behaviours that differ, such as interworking on loads to pc and
misaligned loads. An instruction the core does not have must stay undefined.

This needs one CPU state and one interpreter for all cores as well, because the
JIT works on that state and is checked against that interpreter. That is so since
2026-12-27: `Cpu` has the core as a type parameter, a `Variant`, and the ARM7TDMI is
one of them. A `Jit` is for one variant. The translator is for the ARM926 and can not
be attached to another; the 3310 does not need it. Its lifter gets the description
when a second fast phone comes up.

### What must not be taken from the 2700

The measurements here come from one phone and one firmware. They may choose
defaults, never correctness. No address, window or mapping is written into the
code or the profile of the phone: the compiler reads them from the page table, and
what it relied on is watched. If nothing suits, everything still works with the TLB
lookup and more dropped functions.

The Nokia X3-00 is known from the [Taurus](https://github.com/thorstenduval/Taurus)
documentation. It is an ARM926 like the 2700, with the same system, and differs in
exactly the points that are so convenient there:

| On the 2700 | On the X3-00 | What the design needs |
|---|---|---|
| all code in NOR flash, mapped once | part of the code is **loaded from NAND on demand**, to 0xF3000000, 4 KB for each flash command | see below |
| process ID and context ID registers never written (measured) | written **at every task switch** | it only changes addresses below 32 MB: unwind only if code or a window lies there. The context ID changes nothing on an ARM926. On ARM11 it selects the address space [I] |
| RAM is one 29 MB window | not known | windows are found, not assumed. Several per function, smaller, or none |

**Code that comes and goes.** When the system replaces a page of code:

- The function is not dropped but **parked**: running frames unwind, its cell goes back to the interpreter,
  which takes the abort that makes the system load the page again [I: how the X3-00
  replaces pages is not known yet]. When the page is
  back, the function's guest bytes are compared at the first call, and the cell is set
  again. Not at the change of the page table: the system may map a page before it
  fills it.
  This is the cold cache at work.
- Calls inside such code go through cells like all others, so nothing needs
  unlinking. A function that spans two pages is parked if either goes.
- Filling a page with other code writes over many translated words at once. That is
  not self-modifying code. **Bans are counted by virtual address**, and writes to a
  page that is not mapped as code at that time do not count.

**Page tables for each task** are possible on ARM11 [I, not seen yet]. Switching
them would unwind anyway, as a task switch does. But cells and the lookup table must
then exist once for each page table, chosen at the switch, instead of being
emptied. Nothing of this is built before a phone needs it. The code keeps the hot
table behind one name so that it can be done.

## Exactness

The instruction count is the machine's clock, so the JIT must be exact, not only
correct.

**One deliberate timing change** came before the JIT, with new reference hashes
**[decision, 2026-12-27]**. It made the rules ones that generated code can follow cheaply:

| | Before | Now |
|---|---|---|
| Devices are polled at the first ... after the deadline | block head, also after 64 instructions in a row and at hooked addresses | **backward branch taken, call, return or jump through a register** |
| A device register sees the time of | the head of the current block | **the instruction itself** |
| `run(n)` stops | exactly there, also inside a block | **at the first poll point after it** |

- Joined paths have no single "head of the block" any more, so the second rule is
  needed for exactness and not only simpler.
- With the third, one counter covers the deadline and the limit, and the result no
  longer depends on how a frontend slices its runs.
- The time between two polls stays bounded, because every loop has a backward branch.
- The same change fixed a bug: a decoded block could run past the end of its 4 KB
  page, although the next virtual page may map to other memory.

**Guest time is separate from the instruction count** **[decision, 2026-12-27]**.
`RapMachine::set_cpu_speed` says how many percent of its normal instructions the CPU runs
in the same guest time. Timers, clocks, sound and the display follow guest time. At 200%
the firmware's own work is done twice as fast and Snake keeps its pace. A slow host can
lower it, down to about 50%, and sound stays in pitch. It only changes between two runs
and is an input like a key press. For generated code nothing changes: it knows the
instruction count and the deadline, and only polls and device accesses convert.

A CPU that waits for an interrupt lets time pass until the next poll, and that counts as
instructions, like skipped idle loops.

Further rules:

- When the interpreter takes over in the middle of a block, it goes on without a poll.
  The same holds after a store that hits translated code. The JIT marks more words than the interpreter, so what is
  marked must never influence time.
- Whenever compiled code ran, the run loop tells the idle skip that something may have
  changed. Otherwise a loop that calls a compiled function would look idle, and what
  that function counts in memory would be lost.
- The idle loop skip stays in the run loop. A block head where it succeeded is
  never translated, so control always returns there.
- With these rules, when code becomes ready never changes guest state, so compiling on
  another thread can be added later without risk to determinism.

## Executable memory

| Host | How |
|---|---|
| Linux, Android | write, then switch to executable, in batches. `cranelift-jit` does this. The memfd double mapping is the fallback if an Android version refuses it |
| Windows | the same with `VirtualAlloc`, `VirtualProtect` and `FlushInstructionCache`. Tried under Wine: all tests pass, and the state hash of the 2700 at its home screen is that of Linux |
| macOS | a `MAP_JIT` mapping. On ARM it is always writable and executable, and a switch of each thread (`pthread_jit_write_protect_np`) allows one of the two; on Intel as on Linux. **Only compiled so far:** a Mac has to run `exact.rs` first |
| Browsers | `WebAssembly.Module`, instantiated on the emulator's own memory and called through its function table |
| Neither available | the JIT turns itself off at start-up, after a test function fails |

Tested with the spike on 2026-12-27:

- **Android 17 on the Pixel**, inside an app's sandbox (target SDK 34): Cranelift code
  runs, at the same speed as from `adb shell`.
- **Chromium 159 and Firefox 162**, on the main thread of a page: a batch compiles
  synchronously in about 1 ms and gives the interpreter's results. Chromium refuses
  synchronous compilation above 8 MB, far more than a batch.
- Functions with host calls reach 750 to 950 MIPS in Chromium and about 1,400 in
  Firefox, against 96 and 104 for the interpreter. Chromium is slower than Node in
  all modes, so it is not the price of calls. The cause is not known.

## Checks

1. **Per instruction:** every translated form against the interpreter with
   random registers, flags and memory.
2. **Random programs:** blocks, branches and stores into code, same comparison
   at every exit.
3. **Firmware:** the state hash (registers, RAM, flash, frame, interrupt count)
   at the five checkpoints of the Snake run, for each backend.
4. **Forced trouble.** The Snake run never drops code, so the state hashes say nothing
   about it. A test mode drops functions, empties the cache, parks pages and sets the
   unwind bit at fixed instruction counts. The hashes must stay the same. The random
   programs get a timer and interrupts, and the list of polls is compared.
5. **Bisecting:** compile only functions whose number is in a given range.
6. **Counters:** share of instructions interpreted, exits and unwinds by cause,
   compile time.
7. **Shadow mode** for debugging: run a function, then the interpreter from the
   same state, and stop at the first difference. Compiling without optimisation
   is an option too.

## Order of work

1. Interpreter fixes, with reference hashes from the old core. **Done:** the
   Snake run takes 27 s instead of 199 s on a desktop, with the same state.
2. Two short tests that could have removed a backend: Cranelift code inside an Android
   app, and the wasm backend on the main thread of a browser page. **Done:** both work.
3. The timing change, and fewer TLB flushes. **Done.**
4. Function tracking and profiles in the interpreter. **Done:** it names hot functions
   that cover 99.4 to 99.8% of the execution. It slows the interpreter by 10 to 20% in
   menus and gameplay and by a third early in boot, while the JIT is on.
5. The layout of the CPU state, cache and lifter with Cranelift on the desktop, with
   host calls, entries at loops, growing functions and the forced-trouble tests. **Done,
   and the gate is passed**, see "Results".
6. What step 5 left out and costs time: compiling on another thread and shared
   checks. **Done.** One shared exit gave nothing.
7. The same on the Pixel. **The backend is done**, see "Results". Next, behind the switch
   in the app, with sound and the display.
8. wasm backend, in a browser page. **Done**, see "Results", and `crates/nemu-jni/web/README.md` for the web version of the app.
9. Saved profiles: **done in the translator**, and so is saved host code. The host has to store both.
10. As measurements ask: inlining, lookups in generated code, register sets of
    callees.

## Results

Measured on a desktop on 2026-12-27, four pairs of runs of the script with other work on
the machine. State hashes are equal in all of them, and also when all compiled code is
dropped every 3 M instructions.

| Phase | Interpreter | JIT |
|---|---|---|
| boot, first part | 4.1 to 5.7 s | 1.6 to 2.4 s |
| boot to home | 12.9 to 19.3 s | 7.4 to 9.7 s |
| menus | 2.2 to 2.8 s | 0.9 to 1.3 s |
| starting the game | 2.6 to 3.3 s | 1.4 to 1.9 s |
| **gameplay** | **5.9 to 7.6 s** | **2.5 to 3.2 s** |

- About 90% of the instructions run compiled.
- Compiling takes 3 to 4 s in all, a third of the time of gameplay. The next section
  removes most of that.

Where the code differs from this document for now:

- Stores through the TLB call the helper on every page with code. Only the RAM window has
  the bitmap test in generated code, and that is where such pages are on this phone.
- A change of any mapping that code relies on drops all code, not only what it concerns.
- Not built: bans, the cold cache and parking, windows that
  give up, a second arena, and tables of cells for other address spaces.
- "Unwind" is a return value that is no address, and not a bit.
- Compiled loops can hide an idle loop from the idle skip. So a poll that finds the same
  state twice lets the interpreter run for one tick, which then sees the idle loop.

### With another thread

The thread of the guest reads the guest's code and translates it to Cranelift's form.
Another thread generates machine code from that, and the first one makes it executable. So
the other thread never sees guest memory, and a function whose guest code changes in the
meantime is thrown away when it arrives. A function that is compiled again runs in its old
version until the new one is there. Tests can turn the thread off.

| Phase | Same thread | Another thread |
|---|---|---|
| boot, first part | 1.7 to 2.6 s | 1.2 to 1.3 s |
| boot to home | 8.0 to 9.0 s | 5.0 to 5.1 s |
| menus | 1.0 to 1.1 s | 0.6 s |
| starting the game | 1.6 to 1.7 s | 0.9 s |
| **gameplay** | **2.8 s** | **1.4 to 1.5 s** |
| longest pause until the home screen | 81 ms | 15 ms |

About half of the gain comes from compiling earlier, which is right when it does not stop
the phone: 32 ns count as saved for each instruction instead of 8. Generating code takes
6 s of the other thread for the whole script. The interpreter alone has pauses of 11 ms.

### With shared checks

One window check now covers what the same value reaches later, also through moves, pointers
that advance, and loops. If it fails, the interpreter does that one access and compiled code
ends behind it, so nothing is ever moved. Measured on top of the other thread, three pairs
of runs: 30% less host code (14.9 instead of 21.4 MB for the script), 20% less time to
generate it, gameplay 1.4 to 1.5 s instead of 1.5 to 1.8 s.

One exit shared by all cold paths was tried and gave nothing: the paths have too little in
common. Constant addresses without a check would concern 2% of the accesses.

### On the Pixel 9 Pro

The same code runs on AArch64. Only the arena differs: pages of 4 or 16 KB, and the
instruction cache has to be flushed. State hashes are the same as on the desktop. All tests
ran on the phone, and random keys on two saved phones for 8 G instructions each.

| Phase | Interpreter | JIT |
|---|---|---|
| boot, first part | 3.5 s | 1.5 s |
| boot to home | 11.2 s | 6.7 to 7.3 s |
| menus | 2.0 s | 0.9 s |
| starting the game | 2.4 s | 1.2 s |
| gameplay | 5.1 s | 2.2 to 2.4 s |

Generating code takes 12 s of the other thread, more than twice as long as on the desktop.
Without Cranelift's optimiser it would be 10 s, but settled play about 5% slower [one
comparison, two runs each]. It stays on.

**Snake at normal speed**, screen off, started from `adb shell`, 150 s of the phone after 30 s
to settle. Doing nothing draws 225 mA in the same state.

| | Interpreter | JIT, two runs |
|---|---|---|
| Time needed for 150 s | 279 s | 149 and 150 s |
| CPU time | 192 s | 94 and 87 s |
| Current above doing nothing | 741 mA | 76 and 75 mA |
| Battery temperature at the start and end | 34.8 and 33.7 °C | 34.8 and 34.8, 33.7 and 33.7 °C |

With the JIT there were still moments when it was up to 0.8 s late. They are not nemu's:
in slices of 300 ms the thread used 2 to 17 ms of the CPU and did not wait for a core, and a
program that only counts and sleeps is stopped for about 280 ms just as often. Android does
that to a phone with its screen off, probably while it tries to suspend [I].

What does concern nemu: at normal speed Android keeps the cores at about 1 GHz, and there it
runs 200 to 280 M instructions a second of those that are not skipped. A slice of 10 ms then
takes 4 to 6 ms in the middle and 20 to 28 ms at worst, so sound needs a buffer of more than
30 ms.

**In the app** (2026-12-27, in front, screen on, release build from before the display was
copied in rows): the JIT works in the app's sandbox. Snake over 40 s after about 15 s in the
game, one run each, keys through `adb`:

| | Interpreter | JIT |
|---|---|---|
| CPU time of the phone's thread | 107% of a core | 74% |
| CPU time for generating code | none | 6% |
| Speed in two samples | 80 and 101% | 99 and 99% |
| Current of the whole Pixel, median | 1880 mA | 296 mA |

The CPU times compare badly, because Android clocked a big core at 3 GHz for the
interpreter and stayed far lower for the JIT. The current shows the difference. A run of 95 s
with the JIT gave the same: 291 mA. Android counted no gaps in the sound, but the scripted
snake soon dies and the sound stops there, so sound over a long game is still open.

**Saved code on the Pixel** (2026-12-28, started from `adb shell`): the scripted session up to 14 G instructions, with
Snake. The state is the same as with the interpreter at all 7 points, in every run.

| | Time, two runs | Time of the other thread |
|---|---|---|
| Interpreter | 40.2 s, one run | |
| JIT, nothing saved | 14.9 and 15.0 s | 12.4 and 12.3 s |
| with what was learned | 12.2 and 12.7 s | 10.6 and 11.8 s |
| with the saved code as well | 9.3 and 9.4 s | 3.8 and 4.7 s |

Slices of more than 8 ms fell from about 370 to about 17. Reading 13 MB of code takes 12 ms.

**Version 0.1.9 in the app** (2026-12-28, screen on, on battery, all at 100% speed): the whole Pixel draws 256 mA in
Snake (60 s, median) and 294 mA in Rally 3D at 23 pictures a second (3 minutes). The screen stayed on for these 3
minutes without a touch, with Android's limit at 15 s. Rally 3D has no sound in the race, so sound over a long game is
still open.

### What is left in settled play

After some 30 s of Snake 97.7% of the instructions run compiled, and a desktop plays about
ten times as fast as the phone. A profile then showed 25% of the time in copying the picture
to the display byte by byte. It is copied in rows now and takes less than 1%.

Of the rest, half is generated code. About a fifth goes to the last 2 to 3% in the
interpreter and to following functions there: handlers of the Java VM that were first seen
after its function had been compiled for the last time, the idle loop, and a long tail. More
recompilations (12 instead of 6) change nothing. The larger loss is at the start of
something new, where only 85 to 92% runs compiled. Saved profiles are for that.

### With what an earlier session learned

`Cpu::learned` returns the profile and `Translator::learn` takes it. `Cpu::compiled_code` and
`Translator::take_code` do the same with host code. They are separate bytes, because only the
profile may leave the computer.

Measured on a desktop on 2026-12-27, five interleaved runs each, medians, with much other work
on the machine:

| Phase | Nothing saved | Profile | Profile and host code |
|---|---|---|---|
| boot, first part | 1.44 s | 1.40 s | 0.88 s |
| boot to home | 7.2 s | 4.7 s | 4.0 s |
| menus | 0.79 s | 0.61 s | 0.58 s |
| starting the game | 1.21 s | 0.72 s | 0.64 s |
| **gameplay** | **1.64 s** | **0.86 s** | **0.78 s** |
| all | 12.2 s | 8.6 s | 6.7 s |
| compiled, by phase | 92, 91, 94, 93, 94% | 94, 95, 95, 95, 98% | 97, 97, 95, 96, 99% |
| longest pause of about 4 ms of the phone's time until the home screen | 11 to 16 ms | 10 to 13 ms | 8 to 12 ms |
| time of the other thread | 6.4 s | 5.8 s | 0.3 s |

- **Size:** the profile has 70 KB, saved in 5 ms and loaded in 0.5 ms. Host code has 15 MB, at
  most 24, saved in 9 ms and loaded in 3 ms without the file, and stays in memory.
- **A phone** generates code more slowly. With an other thread made 1.7 times slower the script
  took 20.5 s with nothing saved, 16.5 s with the profile and 11.9 s with host code (three
  runs). Not measured on a phone yet.
- **Another session** gains nearly as much: Snake for longer, with the profile of the script,
  took 9.3 instead of 14.2 s, and 9.0 s with host code (three runs). In one of those there was
  a pause of 51 ms before the home screen, which is not explained.
- **When to compile:** at the first use, those first that the interpreter has spent most time
  in since. When none waits, the functions that came next in the earlier session, up to 200
  ahead. That gains nothing while booting, when the other thread is always busy, and 15 to 20%
  in gameplay. The other thread has two functions at most, so an urgent one does not wait long.
- **What accesses met** is saved as it was when the function was last compiled. Saving
  everything made later sessions worse: one odd access was then enough to give up a window.
- Code in RAM is not saved: the guest puts something else there the next time. That costs
  nothing measurable.
- The profile is ordered by first use, with what was not used behind it. If it gets larger than
  256 KB, the end is forgotten.
- **Wrong profiles** cost time only: bytes changed at random, and used without comparing the
  code, gave the same states on random programs and on the firmware.

### In browsers

The wasm backend (feature `wasm`, on `wasm32-unknown-unknown`) with the script, on a desktop on
2026-12-27: medians of three interleaved runs each, with much other work on the machine. State
hashes are those of the native interpreter in all runs, interpreted and compiled, also with a
profile that Cranelift's sessions made, without tail calls, with every fifth module refused, and
when all code is dropped every 3 M instructions (the last four in Node only).

| Phase | Chromium 159: interpreter | JIT | with a profile | Firefox 162: interpreter | JIT | with a profile |
|---|---|---|---|---|---|---|
| boot, first part | 6.8 s | 2.3 s | 1.8 s | 7.8 s | 2.6 s | 2.3 s |
| boot to home | 21.4 s | 7.8 s | 6.3 s | 26.5 s | 9.5 s | 8.5 s |
| menus | 3.3 s | 1.1 s | 0.9 s | 4.4 s | 1.3 s | 1.1 s |
| starting the game | 4.0 s | 1.4 s | 1.1 s | 4.7 s | 1.8 s | 1.3 s |
| **gameplay** | **8.5 s** | **2.0 s** | **1.6 s** | **9.3 s** | **2.2 s** | **1.6 s** |
| all, three runs | 43.8 to 49.7 s | 14.1 to 19.9 s | 11.5 to 13.8 s | 50.5 to 62.2 s | 15.5 to 20.8 s | 13.6 to 16.2 s |

| All phases | Interpreter | JIT | with a profile |
|---|---|---|---|
| Node 22, three runs | 40.7 to 42.0 s | 16.8 to 24.3 s | 12.3 to 16.5 s |
| JavaScriptCore (Bun 1.5), one run | 39.8 s | 14.9 s | 12.1 s |

- **Compiled**, by phase: 93, 93, 94, 94, 96%, and with a profile 96, 96, 95, 95, 98%.
- **How it stops the guest:** 2,976 modules for 4,500 functions, 1,371 with a profile, and 12 MB of
  wasm. Translating takes 0.5 to 0.7 s in all and the engine 0.3 to 0.8 s. The longest single stop
  was 1 to 9 ms in most runs. In two of twelve runs in Chromium one module took 34 and 87 ms, on a
  busy machine. Why is not known.
- **Longest 4 ms of the phone's time** (medians of the runs, worst phase): Chromium 37 ms
  interpreted, 48 ms with the JIT, 44 ms with a profile; Firefox 33, 36 and 38 ms. The start of
  the phone is the worst. Now and then 15 ms are the interpreter's, which drops all decoded blocks
  when there are 2^18 [I].
- **Memory:** the emulator's own grows from 196 to 228 MB. Chromium's largest process has about
  390 MB instead of 270 MB, Firefox's is about the same with and without the JIT.
- **Size:** the emulator with the script is 821 KB instead of 465 KB, compressed 283 KB instead of 172 KB.

How it works, and where that differs from this document:

- **A module** has up to 16 functions or 32 KB, and does not wait for more than 2,000 lookups of
  the interpreter, a fraction of a millisecond. So most have one or two functions. That is right for
  browsers of today, where a module costs 0.05 to 0.1 ms and hardly any memory until it runs.
- **Older engines** copy the whole function table for each module and never free one. That was seen
  in Node 22 (V8 12.4), where an instance takes 0.3 ms with 2,000 others there, and growing the
  table up to 8 ms.
- **Eviction:** a slot of the function table is empty as soon as its function is dropped, and the
  engine frees a module with its last function. Above 16 MB of wasm all is dropped.
- **Costs:** a function takes 100 us, a block 12 us, a memory instruction 10 us and others 1.5 us
  on the thread of the guest. That is about a quarter of Cranelift's, so functions are compiled
  earlier. The engine's optimising compiler works on other threads.
- **Known functions** are compiled one after another. In between the interpreter runs, longer if the
  function is only a guess for later. Without that the start had 4 ms of the phone's time that took 137 instead of
  42 ms [one run].
- **Any control flow** becomes nested blocks and loops along the tree of dominators. A loop with
  several entries gets one block before it that passes on all jumps to them. All others stay loops.
- **Without tail calls** a jump to another function goes through the run loop. Gameplay then takes
  40 to 70% longer [one run].
- **If the engine refuses** a function, the interpreter keeps it. If it refuses the first test, there
  is no translator.
- **The backend** is chosen by the target when nemu is built, not at run time.
- A **panic** in a device or hook ends the emulator: this target cannot catch them.

What it needs:

- Chromium 112, Firefox 121 or Safari 18.2 for tail calls. Older ones work without. Safari itself was
  not tested, only its engine in Bun.
- The functions of `crates/nemu-jit/js/nemu_jit.js`, given to the emulator as the module `nemu_jit`,
  and `connect` with its exports before the first translator is made.
- Linking with `--export-table` and `--growable-table`.
- With a content security policy, `'wasm-unsafe-eval'`, which the emulator needs as well.
- The phone's thread must return to the browser now and then, or modules are never freed.
- One instance of the emulator for each page or worker, and no shared memory.

**Panics** in devices and hooks are caught where compiled code calls Rust, and go on when
all compiled code has returned. So they end one phone and not the process.

## Looked at and not used

- **ngfxe's translator** (MPL-2.0) has the same split: one intermediate form, a
  Cranelift and a wasm executor. It is a good reference, especially for browser
  limits. Its engine and executors are about 15,000 lines and built around its
  DSP.
- **`rsemu-jit`** (MIT) has x86-64, AArch64 and wasm backends. The wasm one calls
  out for every memory access and reaches 1.5 times its own interpreter.
- **LLVM ORC** stays rejected, see the
  [engine investigation](research/2026-12-26-jit-engine-investigation.md).
