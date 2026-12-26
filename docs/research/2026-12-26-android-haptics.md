# Android haptics for nemu: key feel and firmware vibration (iOS notes included)

Research date 2026-12-26. Confidence: **H** = primary source read, **M** = single or secondary source, **L** = weak or untested claim. `[INFERENCE]` = my deduction. I tested nothing on a device.

## 1. Executive summary

**Corrections to earlier assumptions**
- Amplitude control arrived in **API 26**, not 29. API 29 added predefined effects.
- Public service documents for the 2700 classic call it **RM-561 (2700c-2)**. I found nothing linking RM-409 to it. Check this before sourcing firmware.

**Android**
- No haptic primitive is guaranteed on any device. The Android 16 CDD only says SHOULD.
- **Probe capabilities, then let the user override.** Probes can mislead:
  - A Galaxy S26 Ultra HAL accepted 51 `compose()` calls with 0 failures and no felt vibration.
  - OnePlus 13/13R and Xiaomi MIX Flip 2 report `supportedPrimitives = []`.
- `HapticFeedbackConstants` are vendor-tuned and need no permission. They are reported silent on some Samsung and Tecno devices, so they cannot be the only path.
- The newest API is `VibrationEffect.Builder` / `Preset` (API 37.2, "26Q4"). It has automatic framework fallback, and Google prefers it over `Composition`.
- Envelopes (PWLE, API 36) reached only **1.29%** of Hapticlabs' devices (Dec 2026).

**Key feel**
- Press should be stronger than release. Pulses should be 10–20 ms.
- Latency targets: tactile 5–50 ms, audio 20–70 ms.
- Random latency hurts satisfaction. I found no evidence supporting deliberate jitter.
- Avoid long one-shots. melonDS's 100 ms pulse got the complaint "like a nokia 3310 phone vibrating".

**Firmware vibra (3310)**
- Enable is MAD2 `0x20015` bit 4.
- `0x2001B` bits 6..5 are the mode (0 = off), bits 4..0 a 0–31 "frequency" value.
- The motor is rated **1.3 V, 115 mA, 9500 RPM**, which is about 158 Hz. That is close to a phone LRA's resonance.

**Recommendation**
- Use two independent channels: (A) UI keys with `USAGE_TOUCH`, (B) firmware vibra with `USAGE_MEDIA`.
- For B: start a long or looping effect on "on", `cancel()` on "off".

## 2. Findings

### 2.1 Android API timeline

| API | Added | Notes | Conf. |
|---|---|---|---|
| 1 | `vibrate(ms)`, patterns, `cancel()` | Needs `VIBRATE`; stops if the process exits [V] | H |
| 26 | `createOneShot`, `createWaveform` with 0–255 amplitudes, `hasAmplitudeControl()` | Without amplitude control, any non-zero value plays at one fixed strength [VE] | H |
| 29 | `createPredefined`: CLICK, DOUBLE_CLICK, TICK, HEAVY_CLICK | Generic fallback if there is no hardware version [VE] | H |
| 30 | `Composition`: CLICK, TICK, QUICK_RISE, SLOW_RISE, QUICK_FALL; support queries | Scale 0.0 is minimum perceivable, not off [VE] | H |
| 31 | THUD, SPIN, LOW_TICK; `getPrimitiveDurations`; `VibratorManager`; `HapticGenerator` | Per-primitive checks are reliable only from here; API 30 returns true for every ID if composition exists [HA] | H |
| 33 | `vibrate(effect, VibrationAttributes)`, `USAGE_MEDIA`, `createForUsage` | [VA] | H |
| 34 | `getResonantFrequency()`, `getQFactor()`, more feedback constants | [V] | H |
| 36 | `BasicEnvelopeBuilder`, `WaveformEnvelopeBuilder`, `createRepeatingEffect`, frequency profile, relative-start delays | Envelope devices must offer ≥16 points and ≤20 ms minimum steps [PW] | H |
| 37.2 | `VibrationEffect.Builder`, `Preset` (CLICK, TICK, LOW_TICK), `isPresetSupported()` | Automatic fallback for presets and basic envelopes, not for waveform envelopes [B][CH] | H |

- **One unsupported primitive silences the whole composition.** (H) [CH]
- An out-of-range frequency in a waveform envelope also plays nothing. (H) [CH]
- Google's guide labels the newest API "Android 16 (26Q4)", while the reference says 37.2. (H)
- A "HapticTemplate" API: not found.
- Audio-coupled haptics (OGG haptic channels) give sample-level control. Hapticlabs reports recurring bugs and little or no output with Bluetooth headphones connected. (M) [HL]

Sources:
- [V] https://developer.android.com/reference/android/os/Vibrator
- [VE] https://developer.android.com/reference/android/os/VibrationEffect
- [HA] https://developer.android.com/develop/ui/views/haptics/haptics-apis
- [VA] https://developer.android.com/reference/android/os/VibrationAttributes
- [PW] https://source.android.com/docs/core/interaction/haptics/haptics-pwle
- [B] https://developer.android.com/reference/android/os/VibrationEffect.Builder
- [CH] https://developer.android.com/develop/ui/views/haptics/custom-haptic-effects
- [HL] https://www.hapticlabs.io/showcase/four-android-haptics-apis-compared-which-one-should-you-pick

### 2.2 AOSP primitive targets (H)

Source: https://source.android.com/docs/core/interaction/haptics/haptics-constants-primitives

| Primitive | Duration | Peak | Fit for nemu |
|---|---|---|---|
| CLICK | 12 ms (<30) | 2 G | Key press |
| TICK | 5 ms (<20) | 1 G | Key release |
| LOW_TICK | 12 ms (<30) | 0.25 G | Soft release |
| THUD | 300 ms | 0.25 G | Too long for a key release `[INFERENCE]` |
| QUICK_FALL / QUICK_RISE | 100 / 150 ms | 1 G for QUICK_FALL | Too long for keys `[INFERENCE]` |

### 2.3 HapticFeedbackConstants

- `KEYBOARD_PRESS`, `KEYBOARD_RELEASE` and `VIRTUAL_KEY_RELEASE` are API 27. `performHapticFeedback` needs no permission and follows the user's touch setting. (H) https://developer.android.com/reference/android/view/HapticFeedbackConstants
- AOSP defaults, which OEMs can override (H):
  - `KEYBOARD_PRESS` → CLICK.
  - `KEYBOARD_RELEASE` → TICK, with **no fallback**, so it is silent if unsupported.
  - `VIRTUAL_KEY` → CLICK; `VIRTUAL_KEY_RELEASE` → TICK, also with no fallback.
  - https://raw.githubusercontent.com/aosp-mirror/platform_frameworks_base/master/services/core/java/com/android/server/vibrator/HapticFeedbackVibrationProvider.java
- **Usable without own effects?** Yes as a tuned default, no as the only path. Strength cannot be set.

Reported silent cases:

| Device | Report | Conf. |
|---|---|---|
| Galaxy S23, One UI 9 | Keyboard constants silent; app moved to the vibrator with `USAGE_TOUCH`. The first fix alone did not restore it, because of an extra settings check. No final on-device confirmation seen. https://github.com/anomalyco/hex/pull/2699 | M |
| Galaxy Tab S9 Ultra | Light tick, confirm and reject dropped; predefined effects used instead. A later issue calls the buzzes too strong. https://github.com/ivanDsky/PuzzleBox/pull/1706 | M |
| Tecno Pova 7, Android 16 | `VIRTUAL_KEY` silent, and still silent after a switch to `KEYBOARD_TAP`. https://github.com/hrydgard/ppsspp/issues/23519 | M |
| Galaxy A07, Android 16 | RetroArch overlay haptics silent after two fixes, while Lemuroid works. https://github.com/libretro/RetroArch/issues/19791 | M |

### 2.4 Device support

- **CDD Android 16 §7.10**: SHOULD NOT use an ERM motor; SHOULD implement constants, predefined effects and feasible primitives. (H) https://source.android.com/docs/compatibility/16/android-16-cdd
- **Pixel**:
  - The CS40L26 HAL's default list has all 8 primitives, restrictable per device. (H) https://android.googlesource.com/platform/hardware/google/pixel/+/273097e5d6a42f03ab06e2af292bf6bcfaf698dd
  - Google's WHC 2025 tutorial says Pixel implements `composePwleV2`, with factory calibration. It names no models. (H) https://2025.worldhaptics.org/wp-content/uploads/2025/07/WHC2025_tutorial1.pdf
  - "Pixel 9 class" for envelopes comes from a developer who had no such device. (L) https://github.com/erykkruk/flutter_vibration_animation/pull/10
- **Samsung**:
  - S26 Ultra HAL reports capabilities `0x3c`. `compose()` with LOW_TICK/LIGHT_TICK at 0.07–0.45 was accepted but not felt; timed `on()` plus `setAmplitude()` worked. This was a direct HAL client, not the public API. (M) https://github.com/akshaynexus/OneiOS/pull/401
  - The low scales may partly explain the lack of feel `[INFERENCE]`.
  - Stock One UI primitive lists: not found.
- **Xiaomi MIX Flip 2** (API 37): amplitude control yes, primitives none. (H for this device) https://github.com/Droid-Deck/DroidDeck/pull/3401
- **OnePlus**:
  - 13R (Android 15) reports no primitives. Short waveform pulses all play as one tick at varying strength and were barely felt, while predefined effects are distinct (44–90 ms). (M) https://github.com/igawa6/peanuts-native/pull/3680
  - The LineageOS HAL on the OnePlus 13 also reports none. (M) https://github.com/LineageOS/issues/issues/1291
- **Google's 2020 test, 28 devices** (H): `EFFECT_CLICK` worked on 85.7% and a 20 ms one-shot on 89.3%. A 50% vs 100% amplitude difference showed on only **32.1%**. https://source.android.com/docs/core/interaction/haptics/compare
- Ground truth per device: `adb shell dumpsys vibrator_manager`.

### 2.5 UX research

| Topic | Finding | Conf. |
|---|---|---|
| Duration | Good keyclick is 10–20 ms, and actuators may ring 20–50 ms more. Google prefers no haptics over buzzy ones. [P] | H |
| Press vs release | A press has higher perceived energy than a release, so make press stronger. [D] | H |
| Release cue | Kim & Lee (UIST 2013) add feedback before and after the click point, following force-displacement curves. Abstract only read. [K] | M |
| Real key signature | Cherry MX Clear snap captured at **239 Hz, 16 ms**; a full press and release takes about 100 ms. [F] | H |
| Latency | Tactile 5–50 ms, audio 20–70 ms, visual 30–85 ms. Quality drops between 70 and 100 ms for tactile and audio. [KA] | H |
| Audio-haptic sync | Cited thresholds: −25/+42 ms (Levitin 1999), 24 ms average (Adelstein 2003). [KA] | M |
| Timing jitter | A keyboard with random per-key latency got the lowest satisfaction. [KA] | H |
| Amplitude jitter | No supporting study found. | – |
| Benefit | Haptic keyclicks raised flat-keyboard speed from 29–33 to 36.5–38.5 WPM. Adding audio gave no further gain, but audio lagged by 107 ms. [M] | H |
| Recorded clicks | Vibration derived from recorded button acceleration was matched to the right button 83% of the time. [S] | H |

Sources:
- [P] https://developer.android.com/develop/ui/views/haptics/haptics-principles
- [D] https://source.android.com/docs/core/interaction/haptics/haptics-ux-design
- [K] https://dl.acm.org/doi/10.1145/2501988.2502041
- [F] https://arxiv.org/pdf/2001.04352
- [KA] https://www.dcs.gla.ac.uk/~stephen/papers/TAP%20-%20kaaresoja.pdf
- [M] https://www.microsoft.com/en-us/research/wp-content/uploads/2015/06/Ma_etal_WHC2015.pdf
- [S] https://arxiv.org/pdf/2103.16518

### 2.6 How emulators do it

| Project | Approach | Reception | Conf. |
|---|---|---|---|
| **Dolphin** PR #13220 (still open at last check) | Constants by default (`VIRTUAL_KEY` / `VIRTUAL_KEY_RELEASE`). Optional direct mode: press QUICK_FALL→CLICK, release QUICK_RISE, else waveform 100 ms@180 / 70 ms@128. Separate press, release and strength settings. [1] | Under review | H |
| **Dolphin 2609** rumble | `USAGE_MEDIA`; 10 s vibration on "on", `cancel()` on "off". Replaced a fixed 100 ms. [2] | Shipped | H |
| **RetroArch** | Touch: 30 ms default-amplitude one-shot. Rumble: looping 1000 ms waveform with cached effects, `cancel()` at 0. [3] | Silent on Galaxy A07; strength slider reported ignored (#16896) | H |
| **melonDS** | `TouchVibrator`: **100 ms** one-shot with strength 1–255. Another handler uses `LONG_PRESS` / `CLOCK_TICK`. [4] | The version before adjustable strength felt "like clicking a real button"; after, "very cheap… like a nokia 3310 phone vibrating" (#1323) | H |
| **Skyline** #2278 | Changed `EFFECT_CLICK` to `EFFECT_TICK`. [5] | "Toned down" | H |
| **Lemuroid / PadKit** | Modes: none, press, press+release. Underlying Android call not found. [6] | Silent on A52s (#691); strength setting requested (#919) | M |
| **PPSSPP** | View constants. | Silent on Tecno (see 2.3) | M |
| **DroidDeck** #3401 | TICK primitive → one-shot → `EFFECT_TICK` → `VIRTUAL_KEY`. Per-button strength and 2–40 ms duration. Rumble remapped to 51–255. | Merged | H |

Sources:
- [1] https://github.com/dolphin-emu/dolphin/pull/13220
- [2] https://dolphin-emu.org/blog/2026/09/24/dolphin-progress-report-release-2609/
- [3] https://raw.githubusercontent.com/libretro/RetroArch/master/pkg/android/phoenix-common/src/com/retroarch/browser/retroactivity/RetroActivityCommon.java
- [4] https://raw.githubusercontent.com/rafaelvcaetano/melonDS-android/master/app/src/main/java/me/magnum/melonds/common/vibration/TouchVibrator.kt , https://github.com/rafaelvcaetano/melonDS-android/issues/1323
- [5] https://github.com/skyline-emu/skyline/pull/2278
- [6] https://github.com/Swordfish90/PadKit , https://github.com/Swordfish90/Lemuroid

### 2.7 Nokia side: 3310 (DCT3)

**Registers**

| Address | Meaning | Conf. |
|---|---|---|
| `0x20015` bit 4 | Vibra enable | H |
| `0x20015` bit 5 | Buzzer enable | H |
| `0x2001B` bits 6..5 | Vibra mode 0–3, 0 = off | H |
| `0x2001B` bits 4..0 | "Frequency", 0–31 | H for layout; physical meaning unknown |
| `0x2001C` / `0x2001D` | Buzzer divider high/low; frequency = 13 MHz / divider | H |
| `0x2001E` | Buzzer volume | H |

- MADos and the bitplane notes agree on the `0x1B` layout. MADos' vibra test app uses mode 2 and sweeps 0–31.
  - https://raw.githubusercontent.com/fandigunawan/Nok-MADos/master/hw/vibra.c
  - https://raw.githubusercontent.com/bitplane/nokia-dct3-re/master/docs/hardware_atlas.md
  - https://raw.githubusercontent.com/djr-747/nokia-dct3-emulator/main/src/hw/mad2/bus.c
- The electrical waveform for each mode/parameter pair is listed as unresolved. (H) https://raw.githubusercontent.com/bitplane/nokia-dct3-re/master/docs/mad2_fidelity.md

**Hardware**
- Motor M400, part 6800049: **1.3 V, 115 mA, 9500 RPM**, listed for 3310/3330. (H) https://www.mobilgyujtemeny.hu/letolt/Service%20manual/Nokia/nokia_5510_servicemanual_en.pdf
- 9500 RPM is about 158 Hz of rotation.
- Drive path: `vibra_cnt` on N400 pin 19, output on pin 16, VB 3.6 V. (H) https://www.manualslib.com/manual/2298777/Nokia-3310.html?page=32
- The 3210 manual describes a PWM signal adjustable by pulse width or frequency, but elsewhere calls it a logical high/low. (H, self-contradictory) https://manualmachine.com/nokia/3210/8179317-service-manual/
- A 2026 modified 3310 firmware adds a vibration strength setting, so strength is software-controllable. (M) https://retrohack.eu/gsm/nokia-3310-retrohack-firmware

**Buzzer audio**
- djr-747 models it as narrow-pulse excitation plus a 3-biquad resonance fitted to a recording. It latches edges so sub-frame beeps are not lost. (H) https://github.com/djr-747/nokia-dct3-emulator

### 2.8 Nokia side: 2700 classic (S40)

- The motor is driven differentially by VibraP/VibraN on the RM-561 schematic. (H) https://usermanual.wiki/Document/nokia2700c2rm561serviceschematicsv10.1437052576/html
- The PMIC is AVILMA (N2200). (M, from a search snippet of that schematic.) The N81 manual describes the same AVILMA outputs as PWM. (H) https://www.manualslib.com/manual/1144021/Nokia-N81.html?page=224
- Nokia's Phoenix service tool sets vibra intensity as a percentage, e.g. 53%, on the RM-392. (H for RM-392) https://www.manualslib.com/manual/3239011/Nokia-Rm-392.html?page=60
- Java `DeviceControl.startVibra(freq 0–100, ms)`: non-blocking, a new call replaces the old one, duration may be clamped. (H) https://nikita36078.github.io/J2ME_Docs/docs/Nokia_UI_API_1_1/com/nokia/mid/ui/DeviceControl.html
- MIDP 2.0 `Display.vibrate(ms)`: no strength control. (H) https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/Display.html

### 2.9 iOS map

- `UIImpactFeedbackGenerator` styles: light, medium, heavy, soft, rigid; intensity 0–1; `prepare()`. (H) https://developer.apple.com/documentation/uikit/uiimpactfeedbackgenerator
- Core Haptics / AHAP: `HapticTransient` and `HapticContinuous` events with intensity and sharpness 0–1, plus parameter curves and synced audio. (H) https://developer.apple.com/documentation/corehaptics/representing-haptic-patterns-in-ahap-files
- Mapping `[INFERENCE]`: press = rigid impact or a sharp transient; release = the same, weaker; firmware vibra = continuous event with live `HapticIntensityControl`.
- New in 2025–26: no new Core Haptics API found. A claim that `init(style:)` is deprecated in iOS 27 is not shown on Apple's page. (L)

## 3. Capability matrix

| Path | Min API | Strength | Fallback | Main risk | Key press/release | Firmware vibra |
|---|---|---|---|---|---|---|
| `performHapticFeedback` | 27 for release | No | OEM-defined | Silent on some Samsung/Tecno | Good default | No |
| `createPredefined` | 29 | No | Generic pattern | Feel varies | **Best broad option** | No |
| `Composition` | 31 in practice | 0–1 scale | **None** | Missing on OnePlus/Xiaomi; S26 anomaly | Best where it works | No |
| `Builder` + `Preset` | 37.2 | 0–1 scale | Automatic | Few devices yet | Best long term | Partly |
| One-shot | 26 | If amplitude control | Fixed strength | Buzzy; short pulses get lost | Last resort | OK, long + cancel |
| Looping waveform | 26 | If amplitude control | On/off | Restarts on level change | No | **Baseline** |
| Basic envelope | 36 | Yes, plus sharpness | Only via 37.2 Builder | About 1% of devices | Overkill | Best ramps |
| Waveform envelope | 36 | Yes, plus Hz | None | Out-of-range Hz = silence | No | Optional, about 158 Hz |

## 4. Recommended implementation

The design and numbers here are `[INFERENCE]` from section 2. Tune them on real devices.

**Channel A: keys (`USAGE_TOUCH`)**
1. Fire on `ACTION_DOWN` in the UI layer, before the emulated keypad scan. Fire release on `ACTION_UP`.
2. Build effects once at startup.
3. In "Auto" mode, choose the first path that passes its probe:
   - API 37.2+: presets, CLICK for press and TICK or LOW_TICK for release.
   - API 31+: `Composition`, only if `areAllPrimitivesSupported`. Press CLICK 0.7–1.0, release TICK 0.3–0.5.
   - API 29+: `EFFECT_CLICK` / `EFFECT_TICK`.
   - API 26+ with amplitude control: one-shot of 12–20 ms for press, shorter and weaker for release.
   - Otherwise: `KEYBOARD_PRESS` / `KEYBOARD_RELEASE`, or click sound only.
4. Settings: Auto / System haptics / Direct vibrator / Off, a separate release toggle, a strength slider, and a **test button**. The test button is what catches devices that report success but stay silent.
5. Hide or label the strength slider when the chosen path ignores it.
6. Add no timing jitter. Leave amplitude jitter out unless your own tests favour it.
7. Play the click sound with the haptic or slightly after it, inside 20–70 ms from touch.

**Channel B: firmware vibra (`USAGE_MEDIA` on API 33+)**
1. The core emits timestamped `(on, mode, param)` events. For the 3310, `on` = `0x15` bit 4 set and mode ≠ 0.
2. On: start a looping waveform. Off: `cancel()`.
3. Start with a fixed amplitude. Map `param` to strength only after measuring a real phone.
4. Merge on/off toggles shorter than about 20 ms into an average level, so the motor does not restart constantly.
5. Where envelopes exist, add short ramps to imitate motor spin-up and spin-down.
6. Give it its own toggle and a minimum-strength floor, as DroidDeck does.
7. Stop it on pause, focus loss and emulator reset.

**Conflict rule:** a new vibration replaces the running one. While channel B is active, skip key haptics, or restart B after the click.

**Architecture:** keep haptics in the Kotlin layer and have the Rust core export vibra state changes. Keep the raw register values in the event, so the mapping can change later.

## 5. Open questions, unknowns, dead ends

**Nokia**
- What each `0x1B` mode and parameter does electrically. An oscilloscope on a real 3310 would settle it (WinTesla has a Testing/Vibra function).
- 3310 motor spin-up and spin-down times, and the stock alert pattern timing: not found.
- S40 vibra registers, PWM frequency and real duration limits on the 2700c: not found. The service manual's vibra page is only a flowchart image.
- Whether RM-409 is a real 2700c variant.

**Android**
- Stock Samsung primitive and envelope support by model.
- Which specific models report envelope support.
- Measured touch-to-vibration latency on 2025–26 phones: no reliable source found.
- Controlled studies of press+release versus press-only on phones: not found.

**Prior art seen in passing**
- `bialasik/nokia-3310-emulator`: Rust; its README says it boots v6.39 to the PIN screen. https://github.com/bialasik/nokia-3310-emulator
- `djr-747/nokia-dct3-emulator`: C, GPL-2, with an Android front-end. I found no haptics in it.
- `bitplane/nokia-dct3-re`: MAME-based, 3210 focus.

## 6. Blocked or failed URLs

**Worth opening in a browser**
- https://www.manuallib.com/download/pdf0/NOKIA-UI-API-PROGRAMMER-GUIDE.PDF (403, Cloudflare)
- https://www.manualslib.com/manual/3279573/Nokia-2700c-2.html?page=79 (page loads, but the vibra flowchart is an image)
- https://web.archive.org/web/20160119222139/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x.htm (503, Blacksphere 331x hardware page; retry)

**Other failures**
- https://api.github.com/repos/djr-747/nokia-dct3-emulator/git/trees/HEAD?recursive=1 (403)
- https://usermanual.wiki/Nokia/NOKIA2112RH5710.1346709831.pdf (404). A search snippet says this Nokia 2112 manual describes vibra control by both frequency and pulse width.
- https://raw.githubusercontent.com/LineageOS/android_hardware_xiaomi/lineage-23.0/vibrator/effect/Vibrator.cpp (404)
- https://android.googlesource.com/platform/hardware/google/pixel/+/refs/heads/main/vibrator/cs40l26/Vibrator.cpp (404)