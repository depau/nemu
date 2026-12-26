# RM-561 boot log

What the retail v09.98 `mcusw` does in nemu, from observed runs. Newest attempt
first. Evidence tags as in [phones-as-data.md](../phones-as-data.md).

Reproduce with `cargo run --example nemu-boot-rm561` (needs your own
`rm561__09.98.mcusw`; pass its path if it is not in `firmware/`).

## 2026-12-26 (evening): interrupt controller + timer modeled; the 0xF01031E0 "stall" came from reading the wrong bytes

**Result:** boot now runs through the whole boot-info consumer, allocates and
zeroes the L1 page table in SDRAM, builds every MMU window (static table,
IRAM, reserved SDRAM, the MCUSW XIP window at VA 0xF0100000 and the NOR window
at VA 0xC1000000) and then parks in the firmware's reset driver after a failed
assertion in the mapper. IRQs are wired end-to-end (INTC, timer 44, vector
fetch) but not exercised yet: the firmware has not reached interrupt setup.

### Correction to the previous iteration

The 2026-12-26 morning entry claims the loop at 0xF01031E0 polls RAM at
0x080030F8 via `ldr r0, [sp, #0x1d8]`. That listing was made from the
raw FPSX bytes instead of the built NOR image, so every instruction after the
wrong first word was garbage. With the correct flash mapping
(`VA 0xF0100000 = flash 0x140000`, verified against the entry word
`0xE24F4008` at 0xF01003D0), 0xF01031CC is an **image-table name search**:
0x20-byte entries, name at `+0x14`, terminator = name byte 0xFF, `strcmp`
against the entry name, and `find_image` returns `table + entry->offset`.
r0 pinned at 0x4E was `strcmp("NOR_DATA_CF", "")` against zero-filled RAM
past our table. There was never a mailbox at 0x080030F8.

### What was fixed (boot-info payloads against the firmware walkers and the
working lori47 `default_cfg`, research/rm561-2700/boot.py [M])

- Image-table entries: name at `+0x14` (the old table put it at `+0x10`),
  all-0xFF terminator, entry `offset` is **relative to the table** (lori47's
  DSP0 target 0xC1380000 = table + offset), so the table must live in RAM;
  ours sits in IRAM at 0x08014000 with RAM copies of PASUBTOC/PAPUBKEYS/
  NOR_DATA_CF below it (negative offsets, like lori47's SDRAM layout).
- Tag 0x00 payload is seven words `[size, base, manid, devid, 0, 0, 0]`
  (shorter and NOR init reads the ids from the next tag [M, lori47]);
  the map walker reads it as a region `{size, base}` like every other tag.
- Tag 0x08 payload is six words `[size, base, 0, 0, 0, 0]`.
- Tag 0x07 `{0x100000, 0x19E00000}` is required (absent: alloc assert
  lr 0xF01C2DFD [M, lori47]).
- NOR chip answers at **PA 0** (flash offset = physical address) and MCUSW
  also at **PA 0x30100000** (the constructed type-8 base of the VA formula);
  the MMU-on maps translate VA 0xCxxxxxxx to those PAs [M, lori47 physical map].
- `0x20050014` bit 1 and `0x20032D80` bit 0 answer "ready" (bounded polls
  followed by a deliberate `b .` park; the second is lori47's clock-ready
  bit [M]).

### Interrupt plumbing (delivered, not yet exercised by boot)

- `RapIntc` at PA 0x40000000: pending IRQ number at `+0x08` (0xFFFFFFFF =
  none), global masks `+0x88/+0x8C/+0x90` (bit set = enabled, reset 0),
  ack pair 0x20101000 (word, latches in-service) / 0x20100800 (byte 3).
  Evidence: the firmware's dispatcher at 0xF02A9584: it reads
  pending, writes the number to the ack, byte 3 to the byte-ack, calls the
  handler table at 0xD80A8EE4, re-reads pending. Unit tests cover pending
  read, mask gating, ack semantics, lowest-line-wins.
- Timer 44 at PA 0x20040128 (compare [M, lori47]): icount-driven counter,
  periodic, line held until reprogrammed; `RapMachine::run` ticks it per chunk
  and mirrors pending into `interrupt_assert`.
- IRQ delivery: the c3emu-derived core only *stops the run* on an asserted
  line (no exception entry), so `RapMachine` performs the architectural entry
  (SPSR_irq/LR_irq/mode switch, pc = vector). The vector page is a 4 KB
  read-only stand-in at 0xFFFF0000: IRQ vector branches to the observed
  handler 0xF0100C58 [M, lori47], other slots self-loop [I].

### Path

| Step | Where | What happened |
|---|---|---|
| 1 | 0xF01003D0 | Entry, magic 0x067308CA stored at 0x08002800 |
| 2 | 0xF0102A56 | Tag scan passes with the corrected tag list |
| 3 | 0xF0102B08 | Image-table consumer finds NOR_DATA_CF (entry lookup now works) |
| 4 | 0xF0104432 | First SDRAM touch: L1 table region, needs SDRAM window |
| 5 | 0xF0103474 | Mapper builds all static + tag windows, incl. VA 0xF0100000 |
| 6 | 0xF010368C | **Assert**: mapper's coarse-table check, then hw_reset_generate(13) parks |

### Why it stops

The mapper's bank-gap map: with the type-0 bank {0x40000000, 0} and type-8
subregions MCUSW {0x1152000, 0x30100000} + NOR {0x3000000, 0x1000000}, the
walker maps the uncovered bank prefix `[0, 0x1000000)` **identity at VA 0**
(observed split-map call `{base 0, size 0x1000000, va 0}` from 0xF0103E6E).
The static MMU table already mapped VA section 0 (`0x00000000/1M -> 0x00000000`,
a section), and the gap map's adjust path expects a coarse page table and
asserts (site 2 = the L1 type bits, lr 0xF0103691). The fatal-assert helper
(0xF010281C, "Failed assertion @ 0x%08X") calls `hw_reset_generate(13)`
(0xF01032CC, prints "hw_reset_generate(%d)"), which parks in `b .` at
0xF010331A — the observed stop.

**Next iteration hypothesis:** lori47's working config places the image table
inside tag-4 SDRAM (0x18010800, boot info 0x18020000), and their report notes
"BSE identity-maps the image span" when the table is there — a different early
mapping sequence that may change the VA-0 state before the bank walk. Move the
boot info to SDRAM and compare the mapper call sequence (their harness runs on
the same retail firmware; its `MAP pa/size/va/attrs` hook output is the
reference). Alternatively make the boot-info type-0/type-8 set produce no
uncovered bank prefix below the first subregion.

### Transcript

```text
boot info: 232 bytes of tags + 192 bytes of image table + 3 RAM image copies
iteration 1: reset, entry 0xF01003D0, 0 RAM window(s)
  stop: fault WRITE_UNMAPPED
  pc 0xF010041A (Thumb, Flash), icount 22
  access: 4-byte store of 0x67308CA at 0x08002800 (Unmapped)
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  fix: map RAM 0x08000000+0x100000 ([M] IRAM, porting inventory 2.2 boot tag 5 (1MB max)

iteration 2: reset, entry 0xF01003D0, 1 RAM window(s)
  boot info written to IRAM: tags at 0x08023800, image table at 0x08014000
  stop: fault WRITE_UNMAPPED
  pc 0xF0104432 (Thumb, Flash), icount 3943
  access: 4-byte store of 0x0 at 0x18000000 (Unmapped)
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  recent blocks: F0102A56 F0102A64 F0102A76 F0104386 F010439A F01043D2 F0104410 F010339C F0103434 F01033A6 F01033BC F0104514 F0104522 F01033C8 F0103424 F010441E
  fix: map RAM 0x18000000+0x2000000 ([I] SDRAM, porting inventory 2.2 boot tag 4)

iteration 3: reset, entry 0xF01003D0, 2 RAM window(s)
  boot info written to IRAM: tags at 0x08023800, image table at 0x08014000
  icount   100000  pc 0xF010331A
  icount   200000  pc 0xF010331A
  stop: stall: a full chunk in a tight loop
  pc 0xF010331A (Thumb, Flash), icount 200000
  r0-r12: 20032D00 2 20050000 F01032E1 27FF 0 0 F01054E8 0 0 0 0 0
  sp 08002E28 lr F01032EF cpsr 000001FF sctlr 0009117C
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  recent blocks: F010331A
  Flash 0xF0100000+0x1152000: 5282 loads, 0 stores
  Ram 0x08000000+0x100000: 10828 loads, 65583 stores
  Ram 0x18000000+0x2000000: 99 loads, 7976 stores
  registers touched: 4
    0x20032D14 write x1, last 0x2
    0x20050014 read  x1, last 0x2
    0x201EF000 write x58, last 0x0
    0x201FD800 write x4, last 0xEF
  no documented fix, stopping here
```

The park at 0xF010331A is `hw_reset_generate`'s deliberate `b .`; the reset
reason was 13 (failed assertion) — under tracing the assert fires at the
mapper's 0xF010368C with the `{base 0, size 0x1000000, va 0}` split-map call
right before it.

## Boot-info tag list format

The firmware expects a tag list in RAM, pointed to by `r2` at entry. Each tag
has the format:

```
+0: type (u32 little-endian)
+4: size (u32, includes header)
+8: payload (size - 8 bytes)
```

Known tag types from the porting inventory and code analysis:

| Type | Name | Payload | Evidence |
|---|---|---|---|
| 0x00 | NOR bank | size, base, manid, devid, 0, 0, 0 (seven words; read as a region `{size, base}` by the map walker) | [M] |
| 0x02 | End of list | (none) | [I] |
| 0x03 | Link to next list | next_ptr (u32) | [I] |
| 0x04 | SDRAM region | size (u32), base (u32) | [I] |
| 0x05 | IRAM region | size (u32), base (u32) | [I] |
| 0x08 | NOR subregion | size (u32), base (u32) | [I] |
| 0x0A | Image table pointer | ptr (u32) | [I] |
| 0x0D | Power-on reason | reason (u32) | [I] |
| 0x10 | Reserved region | size (u32), base (u32) | [I] |

The VA formula for NOR regions: `VA = 0xC0000000 + (type8_base - type0_base)`.

### Image table format

The image table (pointed to by tag 0x0A) has 0x20-byte entries:

```
+0x00: offset (i32, relative to the table base; the lookup returns table + offset)
+0x04: size (u32)
+0x08: (u32)
+0x0C: (u32)
+0x10: (u32)
+0x14: name (12 bytes, null-padded)
```

The name search (0xF01031CC) ends when an entry's name byte 0 is 0xFF; the
offset field is relative to the table base (tag 0x0A payload), so the table
lives in RAM and small images may sit next to it as RAM copies [M, lori47
default_cfg].

Required images: MCUSW, PASUBTOC, PAPUBKEYS, DSP0, NOR_DATA_CF.

## 2026-12-26: boot with synthetic tag list

**Result:** the firmware now passes the tag-list scan and runs for ~200,000
instructions before entering a polling loop. The MMU is still off. No LCD,
interrupt controller, timer, DSP mailbox or secure-ROM access happened.

### Setup

- NOR contents built from the FPSX data records and certificates.
- NOR visible at `0xC0000000 + flash offset`, and MCUSW (flash `0x140000`) at
  `0xF0100000` [M].
- IRAM: 1 MB at `0x08000000` [I] (increased from 16 KB after observing stack
  accesses beyond the initial window).
- Boot-info tag list and image table written to IRAM, `r2` set to tag list.
- Known peripheral blocks log accesses and read as 0.

### Path

| Step | Where | What happened |
|---|---|---|
| 1 | `0xF01003D0` | Entry code compares its address with its link address and passes |
| 2 | `0xF010041A` | Sets `sp = 0x08004000`, stores to `0x08002800` |
| 3 | `0xF0104AEC` | Cache clean loop finishes |
| 4 | `0xF01045EC` | `bse_pre_init` starts. Writes to `0x201EF000` and `0x201FD800` |
| 5 | `0xF0102A46` | Tag list scan begins (r2 now points to our synthetic list) |
| 6 | `0xF0102A56` | **Passes** - tag 0x0A found, image table pointer valid |
| 7 | `0xF0102B08` | Image table consumer runs |
| 8 | `0xF01031E0` | Enters polling loop (stall) |

### What this shows

- The synthetic tag list is correctly formatted and the firmware accepts it.
- The image table with MCUSW, PASUBTOC, PAPUBKEYS, DSP0, and NOR_DATA_CF is
  found.
- The firmware progresses to `0xF01031E0` and enters a tight loop, likely
  polling for hardware status (LCD, DSP mailbox, or timer).
- The unmodelled register writes to `0x201EF000` and `0x201FD800` continue
  (debug trace port).

### Why it stalls

**Evidence from tracing:** The loop at `0xF01031E0` does **not** poll any peripheral
registers directly. The "registers touched" output shows only the debug trace port
writes at `0x201EF000` and `0x201FD800` (from `bse_pre_init`, unrelated to the loop).

The loop's code reads from **RAM at `0x080030F8`** (via
`ldr r0, [sp, #0x1d8]` with sp=0x08002F20). The value at this location never
changes, causing the infinite loop.

This RAM location is likely a **mailbox or completion flag** that would be written
by:
- A DMA transfer completion (DMA controller not modeled)
- An interrupt handler (interrupt controller not modeled)
- A timer callback (timer device not modeled)

The lori47 porting inventory notes that IRQ 44 (timer at PA `0x20040128`) and
the DSP mailbox (PA `0x20036704` bit 2) are polled later in boot, but those
accesses would happen through the interrupt controller or direct peripheral
reads, which we don't see here.

**Root cause:** The loop at `0xF01031E0` reads from **RAM at `0x080030F8`** (via
`ldr r0, [sp, #0x1d8]` with sp=0x08002F20). This location is a **mailbox or
completion flag** that should be written by hardware (DMA, interrupt controller,
or timer callback) that is not modeled.

The loop does **not** poll any peripheral directly - all memory accesses are to
RAM or flash. The "registers touched" output confirms no MMIO accesses from the
loop itself.

**Evidence:**
- The code has `ldr r0, [sp, #0x1d8]` at 0xF01031DE, reading from 0x080030F8
- Register state at stall: r0=0x4E (value never changes)
- No peripheral reads in the 0x200xxxxx range during the stall window
- Calibration timer model at PA 0x20040480 did not affect the loop (confirmed:
  loop doesn't access this peripheral)

**What would unblock this:**
1. Model the interrupt controller at PA 0x40000000 and timer IRQ 44 at PA 0x20040128,
   allowing timer callbacks to update RAM mailboxes
2. Model the DMA controller (if present) that writes completion status to RAM
3. Identify the specific firmware function that should initialize 0x080030F8 and
   HLE its expected behavior

**Iteration summary:**
- Iteration 1: Mapped 1MB IRAM at 0x08000000 (per boot tag 5 evidence)
- Iteration 2: Stall at 0xF01031E0, icount=200,000, polling RAM mailbox 0x080030F8
- Added calibration timer model at PA 0x20040480 (did not affect this stall)

**Next iteration hypothesis:** The mailbox at 0x080030F8 is written by an interrupt
handler or DMA completion. Model the INTC at PA 0x40000000 and timer at PA 0x20040128
to generate the expected interrupt, or HLE the initialization of this mailbox.

### Transcript

```text
boot info: 128 bytes of tags + 192 bytes of image table
iteration 1: reset, entry 0xF01003D0, 0 RAM window(s)
  stop: fault WRITE_UNMAPPED
  pc 0xF010041A (Thumb, Flash), icount 22
  access: 4-byte store of 0x67308CA at 0x08002800 (Unmapped)
  r0-r12: 0 0 0 0 67308CA 8002800 0 0 0 0 0 0 0
  sp 08004000 lr 00000000 cpsr 200001FF sctlr 00090078
  recent blocks: F01003D0 F0100410
  Flash 0xF0100000+0x1152000: 46 loads, 0 stores
  registers touched: 0
  fix: map RAM 0x08000000+0x100000 ([M] IRAM, porting inventory 2.2 boot tag 5 (1MB max)

iteration 2: reset, entry 0xF01003D0, 1 RAM window(s)
  boot info written to IRAM: tags at 0x080000C0
warning: unmodelled register 0x201EF000 [irq-ack]: write 0xC7
warning: unmodelled register 0x201FD800 [irq-ack]: write 0xEF
  icount   100000  pc 0xF0102A10
  icount   200000  pc 0xF01031E0
  stop: stall: a full chunk in a tight loop
  pc 0xF01031E0 (Thumb, Flash), icount 200000
  r0-r12: 4E 0 4E 0 80468A0 F0102E84 0 0 0 0 0 0 0
  sp 08002F20 lr F01031DF cpsr 200001FF sctlr 0009117C
  recent blocks: F0102A10 F01031E6 F01031D4 F0102A08 F0102A0E F01031DE
  Flash 0xF0100000+0x1152000: 18859 loads, 0 stores
  Ram 0x08000000+0x100000: 27154 loads, 476 stores
  registers touched: 2
    0x201EF000 write x19, last 0x0
    0x201FD800 write x1, last 0xEF
  no documented fix, stopping here
```

## 2026-12-26: first boot, stops at the missing boot-info tag list

**Result:** the firmware runs 1,122 instructions from `0xF01003D0` and then
needs data that the boot loader normally hands over. The MMU is still off. No
LCD, interrupt controller, timer, DSP mailbox or secure-ROM access happened.

### Setup

- NOR contents built from the FPSX data records and certificates.
- NOR visible at `0xC0000000 + flash offset`, and MCUSW (flash `0x140000`) at
  `0xF0100000` [M].
- All registers 0 at entry. No RAM mapped at first.
- Known peripheral blocks log accesses and read as 0.

### Path

| Step | Where | What happened |
|---|---|---|
| 1 | `0xF01003D0` | Entry code compares its address with its link address and passes |
| 2 | `0xF010041A` | Sets `sp = 0x08004000`, stores `0x067308CA` to `0x08002800`: unmapped |
| fix | | Mapped 16 KB RAM at `0x08000000` ([M], boot tag 5 in the [porting inventory](../research/2026-12-26-c3emu-core-porting-inventory.md)) and restarted |
| 3 | `0xF0104AEC` | Cache clean loop finishes |
| 4 | `0xF01045EC` | `bse_pre_init` starts. It writes bytes to `0x201EF000` (19 times) and `0x201FD800` (once) |
| 5 | `0xF0102A56` | Tag search for type `0x0A` loads from address 0: unmapped. **Stop** |

### What this shows

- The tag list pointer is the **third entry argument, `r2`** [I]. The value
  the search receives is loaded from the stack slot where `bse_pre_init` pushed
  `r2`, and we enter with `r2 = 0`.
- A tag starts with a type word and a size word. Type 2 ends the list; type 3
  continues at the pointer in its third word [I, code at `0xF0102A46`]. This
  agrees with the porting inventory.
- `0x201EF000` and `0x201FD800` look like a debug trace port [I]. The writes
  happen inside the call that formats
  `BSE: bse_pre_init(0x%08X, 0x%08X, 0x%08X, 0x%08X)`, and `0xEF` is that call's
  first argument.
- The entry code lies in the MCUSW *certificate*, not in a data record. The FPSX
  loader used to start certificate data one byte early, which corrupted it. This
  run needed that fix.

### Why it stops here

Mapping RAM at address 0 would only turn the fault into a search through zeros.
The firmware needs a real tag list, and the notes do not fully define one:

- Tag `0x0A` must point to an image table. The inventory gives its entry size
  and some fields, not all of them.
- The physical bases in tags 0 and 8 are described there as constructed to fit a
  formula, not as known hardware addresses. The SDRAM base in tag 4 is inferred.

**Next step:** read the image-table consumer (`0xF0102B08` onwards) to get the
full entry layout, build the tag list as a boot-loader stand-in, and pass it in
`r2`.

### Transcript

```text
iteration 1: reset, entry 0xF01003D0, 0 RAM window(s)
  stop: fault WRITE_UNMAPPED
  pc 0xF010041A (Thumb, Flash), icount 22
  access: 4-byte store of 0x67308CA at 0x08002800 (Unmapped)
  r0-r12: 0 0 0 0 67308CA 8002800 0 0 0 0 0 0 0
  sp 08004000 lr 00000000 cpsr 200001FF sctlr 00090078
  recent blocks: F01003D0 F0100410
  Flash 0xF0100000+0x1152000: 46 loads, 0 stores
  registers touched: 0
  fix: map RAM 0x08000000+0x4000 ([M] IRAM, porting inventory 2.2 boot tag 5)

iteration 2: reset, entry 0xF01003D0, 1 RAM window(s)
warning: unmodelled register 0x201EF000 [irq-ack]: write 0xC7
warning: unmodelled register 0x201FD800 [irq-ack]: write 0xEF
  stop: fault READ_UNMAPPED
  pc 0xF0102A56 (Thumb, Flash), icount 1122
  access: 4-byte load at 0x00000000 (Unmapped)
  r0-r12: 0 A 0 8003FE0 0 0 A 0 0 0 0 0 0
  sp 08002F50 lr F0104643 cpsr 400001FF sctlr 0009117C
  recent blocks: F010460E F010498C F0104990 F0104994 F0104612 F0104998 F010499C F01049A0 F0104622 F010462C F0102A22 F0102A2C F0102A28 F0104634 F0102A46 F0102A56
  Flash 0xF0100000+0x1152000: 621 loads, 0 stores
  Ram 0x08000000+0x4000: 23 loads, 138 stores
  registers touched: 2
    0x201EF000 write x19, last 0x0
    0x201FD800 write x1, last 0xEF
  no documented fix, stopping here
```
