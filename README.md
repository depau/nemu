# nemu — emulator for classic Nokia phones

nemu emulates classic Nokia mobile phones so their **real retail firmware** boots and runs unmodified. It exists for preservation and nostalgia. No firmware is or will be shipped with this project — supply your own dump (see docs/firmware-sourcing.md).

Initial targets:

| Phone | Year | Platform | SoC / CPU | Status elsewhere |
|---|---|---|---|---|
| **Nokia 3310** (NHM-5, DCT3) | 2000 | DCT3 | TI MAD2WD1: big-endian ARM7TDMI @ 13 MHz + TMS320C54x DSP | Solved publicly — djr-747/nokia-dct3-emulator boots 29 DCT3 profiles with calls/SMS |
| **Nokia 2700 classic** (RM-561, BB5) | 2009 | Series 40 5th Ed. FP1 | RAPGSM-class (RAP3Gv3 service family): ARM926EJ-S @ ~200 MHz, DSP in RAP | Unsolved publicly — furthest is lori47's fork reaching the date/time screen |

Core idea: **one emulator, phones as data** (memory maps, LCD geometry, keypad matrices, ADC defaults, firmware entry points per model profile), Rust implementation, high-fidelity Android haptics (physical-feeling button clicks; firmware-driven vibration rendered faithfully).

## Install

There is no release yet, so all packages have to be built.

- **Arch Linux:** `cd packaging/arch && makepkg -si`
- **Debian, Ubuntu, Fedora:** the workflow `packages` makes a `.deb` and an `.rpm`, for systems with glibc 2.39 or newer. By hand: `./gradlew :desktop:createDistributable` in `app`, then `packaging/linux/package.sh deb .`
- **Windows, macOS:** the same workflow makes an `.msi` and a `.dmg`. Nobody has tried them yet.

The phones stay in `~/.local/share/nemu` when a package is removed.

## Running the Nokia 2700 classic on a computer

Put a firmware package of the RM-561 anywhere under `firmware/` in this folder. Nemu was tested with 9.95, 9.97 and 9.98, and takes others too. It needs three files of the same version: the program (`.mcusw`), the languages (`.ppm_…`) and the content (`.image_…`). Then:

```sh
cargo run --release -p nemu-desktop
```

On Linux, building needs the headers of ALSA and udev (`alsa-lib` and `systemd-libs` on Arch, `libasound2-dev` and `libudev-dev` on Debian and Ubuntu).

- **Keys:** digits, arrows, Enter for the centre key, Q and E for the selection keys, C to call, Esc for the end key. F1 shows them all.
- **Saving:** the phone saves itself some seconds after each change, and when it is restarted, turned off or the window closes. If Nemu is killed, open apps and the last seconds are lost.
- **Time:** the phone's clock goes on while it is paused or off.
- **Where it is saved:** in `RM-561` in Nemu's data folder, on Linux `~/.local/share/nemu`. `--phone <folder>` opens another phone, or makes a new one there. Each window needs its own.
- **Memory card:** *Phone > Memory card* puts one in, 1 GB, kept as `card.img` with the phone. `--card <file>` uses another image.
- **USB cable:** *Phone > USB cable…* connects the phone to a virtual machine or to this computer, for example for Nokia PC Suite in a Windows guest. The window shows the text to copy for QEMU, libvirt and Linux. Only programs on this computer can connect.
- **Two phones with Bluetooth:** open a second window with `--phone <another folder>`. The phones in all windows of one user can reach each other over Bluetooth, so they can send files and play games for two, such as Snake III. Nothing outside this computer can reach them: this window has no page for linking other devices, only the new app will have one. At most eight phones on one computer can be reached; the line below the display says when a phone cannot. Phones that are connected stop together: if one is paused, the other one waits and offers to continue alone.
- **From the Android app:** give `--phone` a copy of the app's folder with `nor.bin` and `rtc.bin`. Nemu reads those two and saves to `state` beside them. To go back, copy the two files out of `state`.

On x86-64 and ARM64, Nemu translates the phone's code while it runs, which makes games about twice as fast. If a phone misbehaves, try `--no-jit`.

`nemu --help` has the rest. Tested on Linux. Windows was only tried with Wine, and macOS never.

## Docs

- docs/scope.md — which phones are in (DCT3 → BB5/S40 → Asha), which are out (Symbian/S60 = EKA2L1's turf, Linux experiments, Android era) and why
- docs/phones-as-data.md — a phone is a KDL file: how to write your own, and how to add a model
- docs/findings.md — synthesis of the 2026-12-26 prior-art research
- docs/architecture.md — architecture decisions
- docs/roadmap.md — what is still to do
- docs/android-haptics.md — haptics design (buttons + firmware vibra)
- docs/firmware-sourcing.md — where firmware comes from, legally
- docs/hardware-bringup.md — reviving your physical phones (batteries, cables, dumping)
- docs/research/ — raw research reports, each with sources, confidence levels and blocked URLs

## CI

`.github/workflows` is for GitHub Actions: tests for each change, on Linux, Windows, macOS and in Node, and packages without firmware for each tag. Tests that need firmware skip and say so.

## License

Code: GPL-3.0-or-later. What is from others, and thanks: docs/credits.md. Docs: CC-BY-SA-4.0. See docs/architecture.md for the reuse rules this implies (notably: djr's GPL-2-only emulator is documentation-only reference — no code copying).
