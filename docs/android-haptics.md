# Android (and iOS) haptics design

Sources + confidence tags: docs/research/2026-12-26-android-haptics.md. All numbers below traced there.

## Two independent channels

| Channel | What | Usage | Source of truth |
|---|---|---|---|
| **A — buttons** | Emulated keypad press feel | `USAGE_TOUCH` | Host event (finger down/up on rendered keypad) |
| **B — vibra** | The emulated phone's vibration motor | `USAGE_MEDIA` (API 33+) | Core event: vibra register change, raw values included (3310: reg 0x20015 bit 4, 0x2001B mode/freq; S40: message to the DSP with a signed level, 0x7FFF = 100 %, below 0 = brake) |

While B is active, suppress A (motor rumble dominates fingertip clicks) or re-fire B after the click.

## Channel A: button feel

Probe at startup, pick first available, **always let the user override in settings**, and ship a test button (probes lie — S26 Ultra "succeeds" silently):

1. API 37.2 `VibrationEffect.Builder`/`Preset`: CLICK press, TICK/LOW_TICK release. Automatic framework fallback. (Newest devices only, 2026.)
2. API 31 `Composition` primitives, only if `areAllPrimitivesSupported`: press CLICK scale 0.7–1.0, release TICK 0.3–0.5. One primitive unsupported silences everything — check all.
3. API 29 predefined: `EFFECT_CLICK` / `EFFECT_TICK`.
4. API 26 waveform with amplitude control: press = 12–20 ms pulse, release = shorter/weaker.
5. API 27 `HapticFeedbackConstants.KEYBOARD_PRESS`/`KEYBOARD_RELEASE` (vendor-tuned; release has no AOSP fallback → can be silently absent).
6. Click sound only.

Rules (from Google haptics UX guidance + Kaaresoja latency study):
- Press stronger than release.
- Pulses 10–20 ms; never long one-shots for keys ("like a nokia 3310 vibrating" — actual melonDS user complaint).
- Tactile latency budget 5–50 ms; zero too long is worse than consistent; no jitter (random latency = lowest satisfaction in study).
- Play the mechanical click sound with/just after the haptic for realism (dual-cue beats haptic-only in tap-typing study).
- Fire on `ACTION_DOWN` in the UI layer before the emulated keypad scan, and queue the emulated keypress across emulated-time scan cycles (firmware scans and debounces; a 1-frame pulse is missed — djr's keypad doc).

## Channel A: the slide of a slide phone

It is feedback to a touch too, so B comes first here as well, and Android's own switch for touch feedback counts. All numbers stand in `SlideFeel` in `Slider.kt`, with names, and the two primitives in `KeyHaptics`. They are chosen by hand and wait for a try on real phones.

| | With CLICK and TICK as primitives | Any other motor |
|---|---|---|
| While a finger moves the slide | faint TICKs, one for each 1/24 of the way, at least 20 ms apart, a little stronger when it is faster. Nothing while it is held still | nothing |
| At an end | one CLICK, stronger the faster the slide arrives. A slam has a weak THUD after it, if there is one | one vibration of 30 ms |

- TICK lasts 5 ms on a Pixel 9 Pro and LOW_TICK 12 ms: the short one smears less. THUD lasts 300 ms there, too long for the clack itself.
- The spring and the button bump as well. The button always does it in the same way.

## Channel B: firmware vibra

- Core emits `(on/off, raw mode/freq regs, timestamp)`; Kotlin maps to effects. Keep raw registers in the event so the mapping can evolve without core changes.
- On: looping waveform (or continuous effect). Off: `cancel()`. Amplitude 255 baseline; only map 3310's 0–31 freq value to amplitude after measuring against a real phone (motor ~9500 RPM ≈ 158 Hz ≈ near LRA resonance — a clever mapping target on envelope-capable devices).
- Merge toggles shorter than ~20 ms into an average level (motor rotor has inertia; emulating spin-up delay optional polish via basic envelopes on the ~1% of devices that support PWLE).
- Own toggle + minimum-strength floor. Stop on pause/focus loss/reset.

## What's actually on devices (2026 snapshot)

- No primitive is CDD-mandatory; ERM-class motors (what Nokia had) still common → don't assume anything.
- Pixel: all 8 composition primitives; Samsung: unreliable primitives (S26 Ultra compose() silent at low scales), constants sometimes silenced by One UI; OnePlus/Xiaomi: `supportedPrimitives = []`.
- Envelopes/PWLE: ~1.3% of devices. Use waveform+amplitude as the workhorse everywhere.
- Ground truth per device: `adb shell dumpsys vibrator_manager`.

## iOS (later)

Core Haptics AHAP: press = sharp transient (rigid impact style), release = weaker transient, vibra = `HapticContinuous` with live intensity control. No new API 2025–26.

## Fearless fidelity option (future)

Record real-3310 button acceleration/vibra current with the user's revived phones (see docs/hardware-bringup.md), build per-register-vibration amplitude curves from measurements — beats guessing, and the data is a preservation artifact worth publishing on its own.
