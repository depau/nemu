# Scope — which phones nemu targets

Status: decided with user, 2026-12-26.

## The line

nemu emulates **Nokia feature-phone platforms from DCT3 through BB5/S40 (and Asha)** — the era of direct-hardware-access firmware, where no stable OS API boundary exists and retail firmware must be booted as raw machine code.

**In:**

| Generation | Years | Examples | Emulation shape |
|---|---|---|---|
| DCT3 | 1998–2002 | 3310, 3330, 3410, 8210, 6210 | MAD2 ASIC: big-endian ARM7TDMI + C54x |
| DCT4 / DCT4+ | 2002–2008 | 6310i, 1100, 1110, 6230 | ARM7/ARM9 (TI OMAP-adjacent), some TI ASIC families |
| BB5 / Series 40 | 2005–2014 | 2700 classic, 6300, C3-00, X3-00, 5130 | RAP-family ARM926EJ-S, ARM11 (later), NOR or OneNAND |
| Asha (S40-derived) | 2013–2015 | Asha 501, 230 | stretch, full-touch S40 derivative |

The generations share enough architecture (serial-attached radios, keypad-IRQ scanning, LCD-as-framebuffer or -command stream, FBUS/USB service protocols) that component reuse is high once the first two targets land.

**Out (and why):**

- **S60 / Symbian** — not a values choice but a division of labor: **EKA2L1 already boots S60v1–v3 to UI with kernel HLE**, exploiting the EKA2 API boundary that doesn't exist on the platforms we target. Renavigating that is duplicating a mature project.
- **Linux-based experiments** (N900, N9, 770) — genuinely fascinating (and linux-dts imports would even help them) but a totally different emulation problem (full SoC + userspace, closer to qemu-user than to a firmware emulator) with strong existing coverage (qemu N900, maemo-lepas, etc.).
- **Android era Nokia (N1 onwards, HMD phones)** — different company in all but name; stock Android emulation.
- **Ages before DCT3** (2110 etc.) — little firmware survives publicly, tiny audience; revisit only if the catalog pulls us.

## Consequence for architecture

- Everything built so far (CPU cores, families, profiles) is generation-agnostic: a DCT4 target reuses `nemu-cpu-arm926` with the variant for its core, adds `nemu-family-dct4`, adds a KDL profile, done — the 3310 family work mostly carries over since djr proved 29 phones boot from profile-per-model data.
- The 2700's NOR advantage (docs/findings.md) is a first-target convenience only; OneNAND modeling lands in `nemu-family-rap` when a OneNAND BB5 phone (e.g. X3-00, 6300) is profiled, using Taurus's documented XSR/NAND translation layer as blueprint. Nothing in the current plan locks out NAND phones.
- Phones are added by KDL profile + (if novel silicon) one component crate — see docs/phones-as-data.md. The catalog growing is *the point*: it doubles as a preservation artifact.
