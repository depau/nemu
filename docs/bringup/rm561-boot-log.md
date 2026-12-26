# RM-561 boot log

What the retail v09.98 `mcusw` does in nemu, from observed runs. Newest attempt
first. Evidence tags as in [phones-as-data.md](../phones-as-data.md).

Reproduce with `cargo run --example nemu-boot-rm561` (needs your own
`rm561__09.98.mcusw`; pass its path if it is not in `firmware/`).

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
