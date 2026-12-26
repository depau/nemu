# Phones as data — profile format exploration

Status: exploration, 2026-12-26. The decision recorded in architecture.md stands: hardware as declarative data, behavior in component code. This doc explores the format and, more importantly, the data/code boundary.

## Why not just Rust

ngfxe's 467-product catalog and djr's 29 profiles both prove the model works, but both bake it into compiled code/data. Costs: adding a phone needs a rebuild; users can't inspect what a "phone" is; mistakes in hardware facts are invisible in diffs. A text format gives us: reviewable PRs per phone ("this is what we believe NHM-5 is, with evidence tags"), loading without compiling, and eventually end-user phone customization. dts proved a tree-structured hardware description language can carry an entire industry; we want that idea at emulator scale.

## Candidate formats

| | TOML | KDL | DTS/dts |
|---|---|---|---|
| Hierarchy | flat tables only; arrays-of-tables simulate trees painfully | native nodes-with-children, like a document tree | native, purpose-built for hardware |
| Types | strings/ints/floats/dates | strings/ints/floats/bools/idents + properties | C-preprocessor + labels/cells |
| Tooling in Rust | best-in-class (`toml` crate) | good (`kdl` crate, actively maintained; used by niri, zellij) | `devicetree` crates exist but DT bindings pull in phandles/`#address-cells` ceremony |
| Comments/annotations | yes | yes, plus node-scoped properties | yes, plus C macros (we do NOT want the preprocessor) |
| Familiarity | everyone | config crowd (niri, zellij, kata) | kernel/embedded folks |
| Reuse potential | — | — | could eventually *import* real vendor dts for phones that have one in mainline Linux (mostly the Linux-capable ones we excluded, so low value) |

**Working pick: KDL.** Native hierarchy without dts's C preprocessor or phandle ceremony, mature Rust parser, node+properties maps 1:1 onto `Component` instances with config, and it reads like the dts the idea comes from. TOML loses on nesting; raw dts loses on tooling. Revisit only if we hit a wall — the profile *schema* matters more than the syntax; a converter between KDL/TOML/JSON is cheap because the data model is the same tree.

## The real design question: the data/code boundary

Data (goes in the profile): what components exist, how they're wired (address ranges, IRQ lines, buses), their *static parameters* (LCD geometry, keypad matrix, flash chip IDs/sizes, memory maps, oscillator frequencies), evidence tags, firmware load addresses/entry.

Code (component crates, shared across phones): how each component *behaves* (an LCD controller's register semantics, a power chip's ADC protocol).

A component definition in the profile names a Rust type + hands it config. If a phone needs behavior no existing component has, that's a new component (code), not more profile data. This keeps profiles honest: they can't smuggle in logic, so they stay reviewable and diffable as pure facts.

Escape valve: named `quirk` flags on component instances (`quirk "timer0-skips-3-of-128"`), each backed by code in the component + a doc entry. Never free-form expressions in profiles.
## References, buses, and family import (proposed 2026-12-26)

Linux devicetree's three wins, mapped to KDL (names instead of phandles —
those exist for binary DTB size; a text format doesn't need them):

```kdl
component "rap-intc" id="intc" base=0x40000000 { ... }
component "i2c" id="i2c0" base=0x... { clock-hz 2650000 }

component "timers" id="timers" base=0x20040000 {
    irq "intc" line=44 edge="rising" evidence="M"
}
component "avilma" id="power-i2c" bus="i2c0" addr=0x48 { ... }
```

- `id` = unique string; `irq`/`bus` reference by id; unknown id is a load
  error. The machine builder resolves wires after parse — IRQ line
  assignments become data, not hardcoded Rust.
- Buses are components with an attach API; children carry `bus=` +
  bus-local `addr` (DT address cells become typed KDL properties).
- `model ... extends="families/rap"`: shared family peripherals live in a
  family file; model nodes with the same id merge field-by-field, model
  wins, arrays replace wholesale. **Every overridden field restates its
  evidence tag** — provenance survives the merge; nothing inherits [M]
  silently. This kills the copy-paste drift between same-family models
  (3310/DCT4 later, RM-561's siblings first).

## Sketch: RM-561 as KDL

```kdl
// docs/models/rm561.kdl — Nokia 2700 classic (2700c-2)
// evidence tags: [H] confirmed 2+ sources, [M] single source, [I] inferred from firmware
model "RM-561" family="rap" alias="2700c-2" {
    ram-size 0x2000000  // 32 MB SDRAM [M]

    cpu "arm926ej-s" clock=235_000_000 {  // [M] 203 vs 235 MHz unresolved
        entry 0xF01003D0   // [M] lori47 boot report
        jazelle "bxj-as-bx"
    }

    // Flash offsets are NOR-relative; VAs come from the image table
    // (VA = 0xC0000000 + (type8_base - type0_base) per the c3emu porting
    // inventory): MCUSW 0x140000 XIPs at 0xF0100000 (entry 0xF01003D0),
    // DSP0 0x1380000 -> 0xC1380000, NOR window itself at 0xC1000000 [M].
    // The earlier base=0xF0000000 in this sketch was wrong (corrected
    // 2026-12-26): 0xF0000000+0x140000 is NOT the MCUSW VA.
    flash "nor-intel" size=0x4000000 manid=0x0089 devid=0x8982 {  // [H] manid/devid from ATF log
        area "NOLO"     offset=0x00000
        area "KEYS"     offset=0x01000
        // ... PASUBTOC/PAPUBKEYS/UPDAPP/DSP0/MCUSW per TOC @ 0x40000 [M]
        image "MCUSW" offset=0x140000 va=0xF0100000  // [H] entry 0xF01003D0 = header+0x1C
        image "DSP0"  offset=0x1380000 va=0xC1380000  // [M]
        toc 0x40000
    }

    component "rap-intc" base=0x40000000 {  // [M] lori47: +0x88/+0x8C/+0x90 global-mask twist
        irq-count 32
    }

    component "lcd" base=0x20022200 width=240 height=320 {  // [M] panel ID unknown
        // controller type TBD from the firmware's init
    }

    component "dsp-mailbox" base=0x20036704 ack-addr=0xFFD36600 {  // [M] lori47
        handshake-timeout-ms 3000
    }

    component "avilma" bus="i2c" {  // power/ADC/RTC/vibra [M] encodings unknown
        battery-voltage-mv 3900
        battery-temp-c 22
    }
    component "betty" bus="i2c" {  // companion chip [M]
    }

    keypad matrix-rows=5 matrix-cols=5 {  // [I] matrix unknown — to be learned from the firmware
        // key "1" row=0 col=0 ... to be filled from the firmware or a schematic
    }

    peripheral "bcm2048" {  // BT/FM [M]
        hci-init "respond"
    }

    usb "dku2" {  // composite CDC-ACM device [M]
    }
}
```

Note what this sketch surfaces: every `[M]`/`[I]` tag is a to-do: study the firmware or find a schematic — the profile *is* the research gap tracker.

## Loader mechanics

- `nemu-models` = KDL files + `load(path) -> Machine` compiler. Each component name maps through a registry (family crates register types; `nemu-core` assembles).
- Validation on load: address overlap check, IRQ line sanity, required-component check per family. Fail loud, never default silently.
- One profile per model revision where hardware changed (djr has separate profiles per flash chip variant — we follow that).
- Profiles are facts with provenance; committing an incorrect fact is a normal, revertable mistake.

## Open questions

- Expression needs: do any static parameters want arithmetic (e.g. `base + 0x88` for derived registers)? KDL has no expressions; either spell derived addresses out (preferable — they're then evidence-tagged individually) or allow a tiny numeric-constant layer. Prefer spelling out.
- Versioning: profiles will evolve as more is known; a `schema-version` property from day 1.
- Whether golden-test fixtures (LCD frames per firmware milestone) live beside profiles — leaning yes: `models/rm561/tests/`.
