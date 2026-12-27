# Firmware sourcing & legality

Not legal advice. Working position shared by every surveyed project; nothing here has been tested in court.

## Position

- **Nemu links to places that have firmware** (user, 2026-12-27; architecture.md, decision 14). Stores may refuse such an app; it is not meant for one.
- **nemu ships no firmware, ever.** Users run dumps of their own devices or firmware update packages they lawfully obtained, converted with our tooling into a loadable image. Same as virtually all preservation-oriented emulator projects.
- Firmware remains Nokia copyright; there is no known Nokia/HMD takedown against emulators or firmware archives, but do not rely on that. All target firmware is unencrypted (DCT3 was checksums-only; S40-era `.mcusw` never encrypted).
- Dumping your own phone's flash over its service port is standard device-owner maintenance (backup), akin to ripping your own game cartridges — done with user-owned hardware, outside nemu.

## Per-target sources

### Nokia 3310 (NHM-5)

- Firmware update packages: archive.org `Nokia_DCT3_firmwares` (v5.03–6.39 `.exe` installers). Reference image: **v5.79** — MAME CRC32 `26b4f0df` / SHA-1 `649de05ed88205a080693b918cd1295ac691dff1`. Full 2 MB dumps of v5.79 and v4.18 also circulate (cosconor.fr "original FuBu").
- Best: dump your own unit (docs/hardware-bringup.md) — a dump carries the IMEI and personal data (an argument *for* sourcing from the public reference image instead of your own).
- All 22 language packs of 6.39: Nokia's own files, in a `.zip` of 7.7 MB (cosconor.fr; seen 2026-12-27). `NHM5NY06.390` is the program, `NHM5NY06.39B` and so on are the packs. Nemu makes a firmware from the program and each pack that the user chooses; the languages are in `models/nhm5-installers.txt`.
- DSP ROM6 is not in any package. HLE DSP mode needs none. If we ever ship LLE DSP, the dump must come from a real handset.

### Nokia 2700 classic (RM-561)

- archive.org `Nokia_BB5_firmwares` → `non-Symbian/2700c RM-561.zip` (2.8 GB, free IA account required; seen 2026-12-27). Final firmware 09.98 (2010-06-09). Files: `rm561__09.98.mcusw`, `.ppm_mh`, `.image_mh_blac`; unencrypted.
- Without an account: archive.org `n_2700-rm-561-9.98.zip`, 9.98 for India (36 MB; seen 2026-12-27).
- What is in each of the 55 installers of the 2.8 GB: `models/rm561-installers.txt`. One is damaged.
- Official Nokia download backend shut down ~April 2013 (NaviFirm/Care Suite era); no official channel exists.
- A dump from the user's own dead unit (once revived) would also carry the per-unit RPL certificates (IMEI, product code).

## Formats we'll need to load

- DCT3: raw `.fls` (MCU+PPM or full 2 MB), WinTesla/FIASCO `.exe` packages, EEPROM images. Checksums documented (MCU 16-bit sum @0x22, PPM per-block 32-bit BE sums, flash-check XOR at end) + FAID — all implementable in an import tool (djr's ESP32 service tool has a complete GPL-2 reference implementation).
- S40: `.mcusw`/`.ppm`/`.image` triplets; BB5 flash areas NOLO→MCUSW with TOC at 0x40000. Loader references: EKA2L1 `fpsxdump`, Taurus `firmware.md`.
