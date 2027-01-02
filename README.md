# Nemu - Nokia emulator

<p align="center"><img src="packaging/logo.svg" alt="Nemu: a human hand and a green mitten shaking hands" width="240"></p>

nemu emulates classic and S40 Nokia mobile phones so their **real retail firmware** boots and runs unmodified. It exists for preservation and nostalgia. No firmware is or will be shipped with this project — supply your own dump, or follow a link that Nemu gives you to a place that has firmware (see docs/firmware-sourcing.md).

Website and downloads: [depau.github.io/nemu](https://depau.github.io/nemu/)

Found a fault, or missing something? [Tell us](https://github.com/depau/nemu/issues).

**Made with AI:** AI agents wrote Nemu's code, tests and docs, and drew much of its artwork. Davide Depau decides what they build and tries the results. Nemu is tested with automatic tests and by using the emulated phones.

<img src="docs/pictures/2700-classic.png" alt="Nokia 2700 classic in Nemu" width="260"> <img src="docs/pictures/3310.png" alt="Nokia 3310 in Nemu" width="260"> <img src="docs/pictures/3410.png" alt="Nokia 3410 in Nemu" width="260">

Targets:

| Phone | Year | Platform | SoC / CPU | What works in Nemu |
|---|---|---|---|---|
| **Nokia 8210** (NSM-3, DCT3) | 1999 | DCT3 | TI MAD2WD1: big-endian ARM7TDMI @ 13 MHz + TMS320C54x DSP | Boots with sound, calls, messages, clock, alarm and its four games. Infrared between phones in Nemu: Snake for two, and names |
| **Nokia 3310** (NHM-5, DCT3) | 2000 | DCT3 | TI MAD2WD1: big-endian ARM7TDMI @ 13 MHz + TMS320C54x DSP | Boots with sound, calls and messages |
| **Nokia 3330** (NHM-6, DCT3) | 2001 | DCT3 | TI MAD2WD1: big-endian ARM7TDMI @ 13 MHz + TMS320C54x DSP | Boots with sound, calls, messages, clock, alarm, its five games and internet |
| **Nokia 3410** (NHM-2, DCT3) | 2002 | DCT3 | TI MAD2WD1: big-endian ARM7TDMI @ 13 MHz + TMS320C54x DSP | Boots with sound, calls, messages, clock, alarm, its five games, Java apps and internet |
| **Nokia 5300 XpressMusic** (RM-146, BB5) | 2006 | Series 40 3rd Ed. | RAPGSM V1.1: ARM9, DSP in RAPGSM | Boots with calls, messages, internet, Bluetooth, sound, camera, slider, music keys and radio |
| **Nokia 6300** (RM-217, BB5) | 2007 | Series 40 3rd Ed. FP2 | RAPGSM v1.1: ARM926EJ-S, DSP in RAPGSM | Boots with calls, messages, internet, Bluetooth, sound, camera, video and radio |
| **Nokia 5310 XpressMusic** (RM-303, BB5) | 2007 | Series 40 5th Ed. | RAPS V3.01: ARM926EJ-S, DSP in RAPS | Boots with calls, messages, internet, Bluetooth, sound, camera, music keys and radio. Restarts after a video recording |
| **Nokia 5130 XpressMusic** (RM-495, BB5) | 2009 | Series 40 5th Ed. FP1 | RAPS V3.03: ARM926EJ-S, DSP in RAPS | Boots with calls, messages, internet, Bluetooth, games, sound, music keys and radio |
| **Nokia 2700 classic** (RM-561, BB5) | 2009 | Series 40 5th Ed. FP1 | RAPGSM-class (RAP3Gv3 service family): ARM926EJ-S @ ~200 MHz, DSP in RAP | Boots with calls, messages, internet, Bluetooth, games and sound |

Core idea: **one emulator, phones as data** (memory maps, LCD geometry, keypad matrices, ADC defaults, firmware entry points per model profile), Rust implementation, high-fidelity Android haptics (physical-feeling button clicks; firmware-driven vibration rendered faithfully).

## Install

- **Android** (10 or newer, 64-bit ARM): [add Nemu to Obtainium](https://apps.obtainium.imranr.dev/redirect?r=obtainium://app/%7B%22id%22%3A%22eu.depau.nemu%22%2C%22url%22%3A%22https%3A%2F%2Fgithub.com%2Fdepau%2Fnemu%22%2C%22author%22%3A%22depau%22%2C%22name%22%3A%22Nemu%22%2C%22additionalSettings%22%3A%22%7B%5C%22includePrereleases%5C%22%3Afalse%2C%5C%22fallbackToOlderReleases%5C%22%3Atrue%2C%5C%22apkFilterRegEx%5C%22%3A%5C%22%5Enemu-%5B0-9.%5D%2B%5C%5C%5C%5C.apk%24%5C%22%2C%5C%22versionDetection%5C%22%3Atrue%7D%22%7D), or take the APK from the [releases](https://github.com/depau/nemu/releases). [Obtainium](https://obtainium.imranr.dev) also brings the updates.
- **In a browser**, without installing anything: [depau.github.io/nemu/app](https://depau.github.io/nemu/app/)

For computers, the [releases](https://github.com/depau/nemu/releases) have packages from 0.5.0 on:

- **Linux:** a `.flatpak`, an AppImage, and a `.deb` and an `.rpm` for systems with glibc 2.39 or newer, for x86-64 and ARM64. By hand: `./gradlew :desktop:packageAppImage` (also `packageDeb`, `packageRpm`, `packageTar`) in `app`.
- **Windows:** an `.msi` and a `.zip`. By hand: `./gradlew :desktop:packageMsi` in `app`.
- **macOS:** a `.dmg` and a `.zip`, for Apple Silicon and Intel. By hand: `./gradlew :desktop:packageDmg` in `app`.

The phones stay in `~/.local/share/nemu` when a package is removed.

[Nemu Nightly](https://github.com/depau/nemu/releases/tag/nightly) has the newest changes, and can break. It is installed beside Nemu, on every system, and has its own phones. On Android, [add Nemu Nightly to Obtainium](https://apps.obtainium.imranr.dev/redirect?r=obtainium://app/%7B%22id%22%3A%22eu.depau.nemu.nightly%22%2C%22url%22%3A%22https%3A%2F%2Fgithub.com%2Fdepau%2Fnemu%22%2C%22author%22%3A%22depau%22%2C%22name%22%3A%22Nemu%20Nightly%22%2C%22additionalSettings%22%3A%22%7B%5C%22includePrereleases%5C%22%3Atrue%2C%5C%22fallbackToOlderReleases%5C%22%3Atrue%2C%5C%22filterReleaseTitlesByRegEx%5C%22%3A%5C%22%5ENemu%20Nightly%24%5C%22%2C%5C%22apkFilterRegEx%5C%22%3A%5C%22%5Enemu-nightly%5C%5C%5C%5C.apk%24%5C%22%2C%5C%22useLatestAssetDateAsReleaseDate%5C%22%3Atrue%2C%5C%22releaseDateAsVersion%5C%22%3Atrue%2C%5C%22versionDetection%5C%22%3Afalse%7D%22%7D).

## Running it

The app for Android and computers is in [app/](app/); [app/README.md](app/README.md) says how to build it. From this folder:

```sh
cd app && ./gradlew :desktop:run
```

It also runs in a browser: it is published at [depau.github.io/nemu/app](https://depau.github.io/nemu/app/). To build it yourself, `./gradlew :web:wasmJsBrowserDistribution` in `app`, and [crates/nemu-jni/web/README.md](crates/nemu-jni/web/README.md) says how to serve it.

On Linux, building needs JDK 21, the Android SDK, Rust, the headers of ALSA and udev (`alsa-lib` and `systemd-libs` on Arch, `libasound2-dev` and `libudev-dev` on Debian and Ubuntu), `rsvg-convert` and `resvg`.

- **Firmware:** the app asks for it. For the Nokia 2700 classic it needs three files of the same version: the program (`.mcusw`), the languages (`.ppm_…`) and the content (`.image_…`). Tested with 9.95, 9.97 and 9.98.
- **Keys:** digits, arrows, Enter for the centre key, Q and E for the selection keys, C to call, Esc for the end key. F1 shows them all.
- **Saving:** a phone saves itself some seconds after each change, and when it is turned off or its window closes. Its clock goes on while it is off.
- **Recordings:** the panel's red-dot button records the display and stereo sound as MP4. Choose the destination before recording starts. Stop with the same button; turning off or closing the phone also finishes and saves it. Recording continues off the page and in Android's background service. Recordings follow the phone's clock, pause with it, and stop after ten minutes. Computers need `ffmpeg` on `PATH`.

On x86-64 and ARM64, Nemu translates the phone's code while it runs, which makes games about twice as fast. If a phone misbehaves, try `--no-jit`. `nemu --help` has the rest. Tested on Linux, tried on macOS, and on Windows only with Wine.

## Docs

- [docs/scope.md](docs/scope.md) — which phones are in (DCT3 → BB5/S40 → Asha), which are out (Symbian/S60 = EKA2L1's turf, Linux experiments, Android era) and why
- [docs/phones-as-data.md](docs/phones-as-data.md) — a phone is a KDL file: how to write your own, and how to add a model
- [docs/findings.md](docs/findings.md) — synthesis of the 2026-12-26 prior-art research
- [docs/architecture.md](docs/architecture.md) — architecture decisions
- [docs/android-haptics.md](docs/android-haptics.md) — haptics design (buttons + firmware vibra)
- [docs/firmware-sourcing.md](docs/firmware-sourcing.md) — where firmware comes from, legally
- [docs/hardware-bringup.md](docs/hardware-bringup.md) — reviving your physical phones (batteries, cables, dumping)
- [docs/research/](docs/research/) — raw research reports, each with sources, confidence levels and blocked URLs
- [docs/os](docs/os/README.md) — how the phones' systems work, a handbook

The [website](https://depau.github.io/nemu/handbook/) has them too, with search. How it is made: [site/README.md](site/README.md).

## CI

[.github/workflows](.github/workflows) is for GitHub Actions: tests for each change, on Linux, Windows, macOS and in Node, Nemu Nightly for all systems when the tests have passed, the website and the web version for each change, and by hand the release. Tests that need firmware skip and say so.

## License

Code: GPL-3.0-or-later. What is from others, and thanks: [docs/credits.md](docs/credits.md). Docs: CC-BY-SA-4.0. See [docs/architecture.md](docs/architecture.md) for the reuse rules this implies (notably: djr's GPL-2-only emulator is documentation-only reference — no code copying).

Names, logos and pictures from the phones' software belong to Nokia and are not under Nemu's licences; that includes the logos on the drawn phones.
