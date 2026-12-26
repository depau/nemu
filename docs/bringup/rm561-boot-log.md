# RM-561 boot log

What the retail v09.98 `mcusw` does in nemu, from observed runs. Newest attempt
first. Evidence tags as in [phones-as-data.md](../phones-as-data.md).

Reproduce with `cargo run --example nemu-boot-rm561` (needs your own
`rm561__09.98.mcusw`; pass its path if it is not in `firmware/`).

## 2026-12-26 (night): boot info in SDRAM; past the mapper assert, stops at the 0x20040204 poll

**Result:** with the image table in SDRAM the mapper no longer asserts. All 53
mapping calls match lori47's harness (same PA, size, VA, attributes and order).
The MMU is on, BSE hands over to the main firmware, and the boot stalls
at 0xF03D35C4..0xF03D35D0, waiting for register 0x20040204 to read at least 1.

### Root cause of the assert

The mapper chooses its path at 0xF0103AEC \[M, its code\]:

- `tag4.base < image table < tag4.base + tag4.size`: the image table is in
  SDRAM. The NOR gap walk is skipped (branch at 0xF0103DE4) and the image span
  is identity-mapped (from 0xF0103FEE).
- Otherwise the table is taken to be in NOR. The mapper then identity-maps each
  part of the type-0 bank that no type-8 subregion covers. The first gap is
  `[0, 0x1000000)`, which hits the static section at VA 0 and asserts at
  0xF010368C.

So only the address of the image table (tag 0x0A) decides this. IRAM was never a
valid place for it. Confirmed on lori47's harness: its own layout passes, and
the same harness with our old IRAM addresses asserts at 0xF010368C and parks at
0xF010331A, as nemu did.

### What changed

`rm561_boot_info` in `crates/nemu-family-rap/src/bootinfo.rs` now builds
lori47's `default_cfg` layout. The tag payloads are the same as before.

| Block | Address | Size | Source |
|---|---|---|---|
| PASUBTOC | 0x18001000 | 0xEA40 | flash 0x492C0 |
| PAPUBKEYS | 0x1800FB00 | 0x600 | flash 0x582C0 |
| NOR_DATA_CF | 0x18010100 | 0x4C0 | flash 0x592C0 |
| Image table | 0x18010800 | 6 entries of 0x20 | MCUSW, the three copies, DSP0 (0xC1380000, 0x18B480), terminator |
| Tag list (`r2`) | 0x18020000 | 0xC4 | order: 0x0D, 0x0A, 5, 4, 7, 0x10, 0, 8, 8, 2 |

The boot example starts with IRAM and SDRAM mapped, because the boot info must
be in SDRAM before the first instruction. It is now one run, not a loop
that adds RAM windows. Its instruction limit went from 1 M to 100 M.

### Reference mapping sequence (lori47 harness, retail 09.98)

Calls to the mapper at 0xF01037A2: r0 = PA, r1 = size, r2 = VA, r3 = pointer to
the attribute word. The harness has the `MAP` print, but its code hook does not
cover that address by default; add 0xF01037A2 to the `UC_HOOK_CODE` address
list. lori47's instruction count is an estimate (block bytes / 2), so only the
order and arguments are comparable, not the counts.

| # | lori47 count | nemu icount | PA | Size | VA | Attributes |
|---|---|---|---|---|---|---|
| 1 | 32842 | 32808 | 0x00000000 | 0x100000 | 0x00000000 | 0xC4 |
| 2 | 33023 | 32985 | 0x20100000 | 0x100000 | 0xFFB00000 | 0x185 |
| 3 | 33204 | 33162 | 0x40000000 | 0x1000 | 0xFFC00000 | 0x405 |
| 4 | 36088 | 36042 | 0x20010000 | 0x1000 | 0xFFD10000 | 0x5 |
| 5 | 38975 | 38925 | 0x20020000 | 0x3000 | 0xFFD20000 | 0x405 |
| 6 | 39347 | 39293 | 0x20030000 | 0x7000 | 0xFFD30000 | 0x405 |
| 7 | 39947 | 39889 | 0x20040000 | 0x4000 | 0xFFD40000 | 0x405 |
| 8 | 40376 | 40314 | 0x20050000 | 0x3000 | 0xFFD50000 | 0x405 |
| 9 | 40748 | 40682 | 0x14000000 | 0x1000 | 0xFFE00000 | 0x405 |
| 10 | 43632 | 43562 | 0xFFFF0400 | 0xFC00 | 0xFFFF0400 | 0x244 |
| 11 | 56892 | 56818 | 0x00000000 | 0x100000 | 0xFF100000 | 0x40D |
| 12 | 57073 | 56995 | 0x04000000 | 0x100000 | 0xFF200000 | 0x40D |
| 13 | 57254 | 57172 | 0x00000001 | 0x100000 | 0xE0004000 | 0x105 |
| 14 | 60734 | 60648 | 0x08000000 | 0x4000 | 0xFF000000 | 0x605 |
| 15 | 73149 | 73059 | 0x19F00000 | 0x100000 | 0xE0800000 | 0x405 |
| 16 | 73795 | 73701 | 0x30100000 | 0x1152000 | 0xF0100000 | 0x44 |
| 17 | 83156 | 83014 | 0x00000000 | 0xB000 | 0xC0000000 | 0x4 |
| 18 | 86646 | 86500 | 0x01000000 | 0x3000000 | 0xC1000000 | 0x44 |
| 19 | 92235 | 91991 | 0x00000000 | 0xB000 | 0xC0000000 | 0x4 |
| 20 | 94517 | 94269 | 0x18001000 | 0x10000 | 0x18001000 | 0x544 |
| 21 | 98354 | 98102 | 0x18100000 | 0x1D6B000 | 0xD8000000 | 0x5C5 |
| 22 | 173276 | 172950 | 0x1800A000 | 0x6000 | 0xE1002000 | 0x1C4 |
| 23 | 176411 | 176081 | 0x18011000 | 0xEF000 | 0xE1101000 | 0x1C4 |
| 24 | 191494 | 191132 | 0x19E6B000 | 0x95000 | 0xE1203000 | 0x1C4 |
| 25 | 202017 | 201633 | 0x18000000 | 0x4000 | 0xD0000000 | 0x101 |

Calls 26 to 53 each map one 4 KB page with attributes 0x101, at PA 0x1800N000
and VA 0xD000N000 (lori47 count 208513 to 286615, nemu icount 208125 to
286119). N, in order: `8 8 9 8 6 9 9 9 8 7 4 4 4 5 8 8 9 8 6 9 9 9 8 7 4 4 4 5`.

Call 20 is the image-span identity map that replaces the failing
`{0, 0x1000000, VA 0}` call.

### Iteration

| Item | Value |
|---|---|
| Stop | stall, pc 0xF03D35CA (Thumb), loop entered at icount 1307460, reported at 1500000 |
| Loop | `ldr r0, [r1, #4]; cmp r0, #1; blt` with r1 = 0xFFD40200 (PA 0x20040200) |
| Caller | 0xF03D2B9A in 0xF03D2B72, which then writes 0xFFD30704 and 0xFFD3072C (PA 0x20030704, the CBUS block) |
| Before it | the firmware wrote 1 to 0x20040204..0x20040218 (six words) |
| Interrupts | none delivered; the global mask registers 0x40000088/8C are now in use |

**Why it stalls:** the register is unmodelled and reads 0.

**Hypothesis \[I\]:** 0x20040204..0x20040218 are hardware semaphores. A read of
1 means the lock was free and is now taken; the release routine at 0xF03D35D4
writes 0xFFFFFFFF. The CBUS driver takes number 0 before each transfer. lori47
answers 1 to every read in 0x20040200..0x2004021F and gets past this point
\[M, lori47\].

**Next fix:** model the six semaphores (or return 1, as lori47 does), then
expect the CBUS registers at 0x20030700 to be the next missing block.

### Evidence updates

- "BSE identity-maps the image span" when the table is in SDRAM: proven, call 20.
- SDRAM at PA 0x18000000 stays \[I\]. The firmware accepts it, but it reads the
  address from our own tag, so this is no proof of the real one.
- The `0x20050014` and `0x20032D14` accesses of the previous entry belong to
  `hw_reset_generate`; this run does not touch them.
- The IRAM-layout note that lori47's image table has no terminator was wrong. It
  has one (name byte 0xFF), and ours has one again.

### Transcript

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount   100000  pc 0xF01034C0
  icount   200000  pc 0xF01036DA
  icount   300000  pc 0xF01044FE
  icount   400000  pc 0xF0101C02
  icount   500000  pc 0xF0104BC8
  icount   600000  pc 0xF01049C8
  icount   700000  pc 0xF01023AC
  icount   800000  pc 0xF0102852
  icount   900000  pc 0xF0101BEA
  icount  1000000  pc 0xF0101C04
  icount  1100000  pc 0xF0104BCC
  icount  1200000  pc 0xF01049CC
  icount  1300000  pc 0xF0101C24
  icount  1400000  pc 0xF03D35C4
  icount  1500000  pc 0xF03D35CA
  stop: stall: a full chunk in a tight loop
  pc 0xF03D35CA (Thumb, Flash), icount 1500000
  r0-r12: 4 FFD40200 F 2000 40 1 10 F 0 0 0 0 55555555
  sp E0007F30 lr F03D2B9F cpsr 800001FF sctlr 0009317F
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  recent blocks: F03D35C4 F03D35C6
  Flash 0xF0100000+0x1152000: 6706 loads, 0 stores
  Flash 0x00000000+0x4000000: 8 loads, 0 stores
  Flash 0x30100000+0x1152000: 7740 loads, 0 stores
  Ram 0x08000000+0x100000: 26333 loads, 8571 stores
  Ram 0x18000000+0x2000000: 1165622 loads, 232417 stores
  registers touched: 33
    0x20031C10 write x1, last 0xAAAA80F0
    0x20031C20 write x1, last 0x52825555
    0x20031C30 write x1, last 0x0
    0x20031C40 write x1, last 0x1400C00
    0x20031C50 write x1, last 0x1520
    0x20031C60 write x1, last 0x100
    0x20031C70 write x1, last 0x155555
    0x20031C90 write x1, last 0xF4C0
    0x20031CB0 write x1, last 0x0
    0x20031CC0 write x1, last 0x800000
    0x20031CD0 write x1, last 0x1
    0x20031CD4 write x1, last 0x6
    0x20031CE0 write x1, last 0x2000000
    0x20031CF0 write x1, last 0x20005780
    0x20031D00 write x1, last 0x8
    0x20031D10 write x1, last 0xFD00BBFF
    0x20031D20 write x1, last 0xE7DFB87F
    0x20031D30 write x1, last 0x397
    0x20032CB0 write x1, last 0x3AC
    0x20032CB8 write x1, last 0x8
    0x20032CD8 write x1, last 0x1ED
    0x20040204 read  x6877, last 0x0
    0x20040204 write x1, last 0x1
    0x20040208 write x1, last 0x1
    0x2004020C write x1, last 0x1
    0x20040210 write x1, last 0x1
    0x20040214 write x1, last 0x1
    0x20040218 write x1, last 0x1
    0x20040400 read  x2, last 0x0
    0x201EF000 write x34, last 0xC0000000
    0x201FD800 write x2, last 0xEF
    0x40000088 write x3, last 0x1
    0x4000008C write x1, last 0x1
```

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

**Resolved in the night entry above:** the gap walk runs only when the image
table is outside the tag-4 SDRAM. Moving the boot info to SDRAM avoids it.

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
offset field is relative to the table base (tag 0x0A payload). The table must
lie inside the tag-4 SDRAM region (check at 0xF0103AEC) [M]; small images sit
next to it as RAM copies [M, lori47 default_cfg].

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
