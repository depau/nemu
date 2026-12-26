# nemu — emulator for classic Nokia phones

nemu emulates classic Nokia mobile phones so their **real retail firmware** boots and runs unmodified. It exists for preservation and nostalgia. No firmware is or will be shipped with this project — supply your own dump (see docs/firmware-sourcing.md).

Initial targets:

| Phone | Year | Platform | SoC / CPU | Status elsewhere |
|---|---|---|---|---|
| **Nokia 3310** (NHM-5, DCT3) | 2000 | DCT3 | TI MAD2WD1: big-endian ARM7TDMI @ 13 MHz + TMS320C54x DSP | Solved publicly — djr-747/nokia-dct3-emulator boots 29 DCT3 profiles with calls/SMS |
| **Nokia 2700 classic** (RM-561, BB5) | 2009 | Series 40 5th Ed. FP1 | RAPGSM-class (RAP3Gv3 service family): ARM926EJ-S @ ~200 MHz, DSP in RAP | Unsolved publicly — furthest is lori47's fork reaching the date/time screen |

Core idea: **one emulator, phones as data** (memory maps, LCD geometry, keypad matrices, ADC defaults, firmware entry points per model profile), Rust implementation, high-fidelity Android haptics (physical-feeling button clicks; firmware-driven vibration rendered faithfully).

## Docs

- docs/scope.md — which phones are in (DCT3 → BB5/S40 → Asha), which are out (Symbian/S60 = EKA2L1's turf, Linux experiments, Android era) and why
- docs/phones-as-data.md — the KDL profile format exploration (phones described as hardware trees, dts-style)
- docs/findings.md — synthesis of the 2026-12-26 prior-art research
- docs/architecture.md — architecture decisions and roadmap
- docs/android-haptics.md — haptics design (buttons + firmware vibra)
- docs/firmware-sourcing.md — where firmware comes from, legally
- docs/hardware-bringup.md — reviving your physical phones (batteries, cables, dumping)
- docs/research/ — raw research reports, each with sources, confidence levels and blocked URLs

## License

Code: GPL-3.0-or-later (embedded MPL-2.0 files attributed, e.g. the ngfxe-derived ARM7 core). Docs: CC-BY-SA-4.0. See docs/architecture.md for the reuse rules this implies (notably: djr's GPL-2-only emulator is documentation-only reference — no code copying).
