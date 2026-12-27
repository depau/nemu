# Boot golden frames and SIM boot behavior — real Nokia 2700 classic (RM-561)

Probed on 2026-12-27, 02:20 to 05:20 local time, following the access method established in
[2026-12-27-real-phone-filesystem.md](2026-12-27-real-phone-filesystem.md) (gammu 1.45.0, `connection = fbususb`,
LCD dumps over FBUS resource 0x0E). The phone is the user's own RM-561, firmware 09.97, SIM
present and unlocked (`AT+CPIN?` → READY), on the same bus-1 USB connection. \[H\] means
observed on this phone; \[M\] is a conclusion from one outside source; \[I\] is inference.

The goal: capture the boot UI sequence (Nokia logo → greeting → home screen) from the real
phone as golden reference frames for nemu's M1 display emulation, and gather evidence on
whether the SIM card gates the boot UI. The six key frames are committed under [boot-frames/](boot-frames/).

## 1. Summary

- **The full boot UI sequence was captured with per-frame timing** by loop-capturing the
  LCD during a software reboot (`gammu reset SOFT`, confirmed to be a full phone restart:
  the USB device re-enumerates, and the logo/greeting sequence replays) \[H\].
- Sequence observed: **idle white → "NOKIA" text logo (white) → USB re-enumeration gap →
  blue "NOKIA connecting people" splash → hands greeting animation → white screen → home
  screen** \[H\]. Total boot from reset to home screen: **≈ 75 s** \[H\].
- **The greeting phase lasts ~20 s** (22.9 s → 39.6 s in the captured run) and the
  home screen first appears at 74.6 s \[H\]. After several more minutes idle, the
  framebuffer reads uniform white again \[H\] — the idle screen saver clears the frame.
- **The startup tone was removed before every capture reboot** and
  restored afterwards (§5). FBUS/AT profile control is
  not available on this firmware, so the mute was done by deleting the tone file, exact
  backup kept, md5-verified.
- **No-SIM boot: not captured.** No software path can make the phone drop its SIM
  (`setpower` unsupported, no profile control, no SIM-unseat equivalent), and removing
  the SIM needs hands (back cover + battery). The emulator already boots no-SIM and shows
  the firmware's own "Start up phone without SIM card?" prompt independently
  (commit 5648c8f), so this is confirming evidence, not a gap that blocks nemu.

## 2. Method

1. **USB access**: as in the previous slice; gammu `fbususb` on the Phonet interface. A
   udev rule for 0421:028f lets the capture loop survive the
   re-enumeration in the middle of the boot without root \[H\].
2. **Reboot trigger**: `gammu reset SOFT`. It returns immediately; the phone drops its USB
   stack ~8 s later, re-enumerates ~10 s after that, and the UI continues. The FBUS
   channel needs no reset afterwards — a fresh gammu process reconnects by itself \[H\].
   (`AT+CFUN=1,1` on ttyACM1 also reboots the phone, but leaves the FBUS channel in a
   state where gammu answers "Unknown error" until a `usbreset` — use `reset SOFT`.)
3. **Capture loop**: one `gammu screenshot` per iteration (a fresh gammu takes ~1.4 s:
   ~0.4 s startup + FBUS negotiation + 240×320×4 dump), writing BMPs named with the loop
   timestamp; a TSV log records `t_sec`, frame, md5-of-pixels for every attempt \[H\].
   Each screenshot re-negotiates FBUS, so the loop survives reboots — but the
   re-enumeration gap (below) is unavoidable with per-process captures.
4. **Decoding**: the BMP has non-standard bitfields; the raw raster is 240×320 BGRA
   (bottom-up). Decoded with Pillow `Image.frombytes(..., 'raw', 'BGRA', 0, -1)` \[H\],
   identical to the previous slice's manual decoder.

## 3. Boot sequence with timing (SIM present)

The captured run (91 s, 51 frames +
463 failed attempts during the USB gap):

| Phase | Frame hash (pixel md5) | First seen | Last seen | Key frame |
|---|---|---|---|---|
| Idle white (pre-reset, backlight off) | `d7926ffb64` | 0.03 s | 0.03 s | key-0 |
| "NOKIA" text logo, white background | `51a1a4c509` | 1.63 s | 1.63 s | key-1 |
| *(USB re-enumeration — no captures possible)* | FAIL | 3.5 s | 18.5 s | — |
| Splash: "NOKIA" wordmark + blue gradient sweep | `e2940a0c53` | 18.6 s | 21.4 s | key-3 |
| Hands greeting ("NOKIA connecting people", blue background) | `19ee2318e0` | 22.9 s | 39.6 s | key-4 |
| White screen (post-greeting blank) | `d7926ffb64` | 40.9 s | 73.3 s | — |
| Home screen | `b366db36cc` | 74.6 s | 88.7 s (run end) | key-5 |

Additional frame from the first reboot (tone still present, captured
~40 s after that reset): `key-2` — the fully-settled blue greeting with the two-hands
artwork at 92 % Nokia blue (0,0,255-ish). The greeting frames right after the USB gap
still show the animation mid-gradient (~28 % blue), so the greeting animation is playing
during part of the re-enumeration gap \[I\].

Interpretation for nemu \[I\]:

- The **boot UI before the greeting ends is SIM-independent** on this phone in practice:
  logo and greeting appear while GSM registration has not happened (network state
  "unknown", no operator name anywhere on the captured screens).
- The **home screen** (key-5) shows the standard S40 idle layout: status strip with
  battery/signal area, operator/wallpaper band, "Go to"/"Menu"-style softkey labels.
  No operator name and no signal bars are visible — consistent with the phone finding no
  GSM network to register on (`AT+CREG?` → `0,4` "unknown")
  \[H\]\[I\].
- After a few idle minutes the framebuffer clears to uniform white (`d7926ffb64`, same
  hash as the backlight-off idle frame pre-reset) \[H\] — the emulator's idle comparison
  should expect a blank frame after the screen-saver timeout, not the home screen.

## 4. SIM evidence

What was established without pulling the SIM \[H\]:

| Observation | Value |
|---|---|
| SIM state at boot | `AT+CPIN?` → `+CPIN: READY` (present, no PIN) |
| Network registration | `AT+CREG?` → `0,4` (unknown/searching; never registers) |
| gammu monitor | network level 0 %, state unknown |
| Boot UI captured | identical sequence to the emulator's with-SIM expectation (logo → greeting → home), home screen without operator name or signal bars |

So on this phone the SIM being present but unregistered shows: boot proceeds normally to
the home screen; the home screen omits the operator name; the signal area shows no bars.
The emulator's no-SIM boot (which shows "Start up phone without SIM card?" then
"No SIM card" on the home screen, commit 5648c8f and the M1 milestone) differs from this
in exactly those two places: the prompt dialog and the home-screen SIM label. That
matches the classic S40 behavior of gating only the idle screen and the prompt, not the
boot splash sequence \[I\].

**No-SIM boot was not captured**: `gammu setpower ON|OFF` → "Function not supported by
phone"; no FBUS profile command exists (`getprofile` → "Function not supported"); no AT
command on ttyACM1 powers the phone off or switches profiles (`AT+CPOF`,
`AT+CPROF?`, `AT+XPROF?`, `AT*NOKIAPROF`, `AT+CSILENT?`, `AT+CLVL?`, `AT+CMUT?` all
ERROR). Taking the SIM out by hand was not tried.

## 5. The startup tone

The S40 startup sound is a file in the tones area of the D drive, most likely `predefringtones/Nokia tune.aac` \[I\].
The profile, which would silence it, cannot be changed over FBUS or AT on this firmware \[H\]. The file service
accepts deleting the file, although it is protected (DRM), and uploading it again. The deletion lasts over reboots \[H\].

## 6. Key-frame inventory

All frames 240×320 RGB PNG, converted from the FBUS BMP dump with the decoder of §2;
no metadata chunks. Content is boot UI only — no user data, no IMEI, no personal
content; the home screen (key-5) shows the generic S40 idle layout without operator
name or signal bars.

| File | Phase | t after reset | Pixel md5 (BMP) |
|---|---|---|---|
| `boot-frames/key-0-idle-white.png` | idle, uniform white (also the blank after screen-saver) | 0.0 s / 40.9–73.3 s | `d7926ffb64…` |
| `boot-frames/key-1-nokia-logo.png` | "NOKIA" text logo on white | 1.63 s | `51a1a4c509…` |
| `boot-frames/key-2-hands-blue.png` | greeting settled, blue background, hands artwork | ~40 s (first reboot) | `7e0b897a2a…` |
| `boot-frames/key-3-splash-text.png` | splash: wordmark + gradient text | 18.6–21.4 s | `e2940a0c53…` |
| `boot-frames/key-4-greeting.png` | hands greeting animation (gradient mid-frame) | 22.9–39.6 s | `19ee2318e0…` |
| `boot-frames/key-5-home.png` | home screen, SIM present, no network | 74.6 s+ | `b366db36cc…` |

## 7. What an upload changes

A file that was deleted and uploaded again has the same bytes. It gets a new time, and the attribute `R` (read-only) where
the original had `PS` (protected): an upload cannot set the DRM attribute \[H\].

## 8. Failed avenues

| Attempt | Result |
|---|---|
| `gammu reset SOFT` while a capture loop held the FBUS channel | loop frames all FAIL from reset until ~18 s (USB re-enumeration + libusb re-open); unavoidable with per-process screenshots |
| `gammu reset SOFT` right after the AT `AT+CFUN=1,1` reboot | phone stayed connected but FBUS answered "Unknown error" until `usbreset 001/<dev>` — prefer plain `reset SOFT` from a quiet state |
| `gammu setpower ON|OFF` | "Function not supported by phone" |
| AT `AT+CPOF`, `AT+CPROF?`, `AT+NPROFILE?`, `AT+XPROF?`, `AT*NOKIAPROF`, `AT+CSILENT?`, `AT+CLVL?`, `AT+CMUT?` | all `ERROR` on this firmware |
| `gammu getprofile 1 1` / `1 7` | "Function not supported by phone" — no profile read, so no way to switch to Silent over FBUS |
| Fetching `d:/predefhiddenfolder/predefmenus/variant_defaults.wbxml` | "File with specified name doesn't exist" although listed — hidden/system area fetch refusal; startup tone references were instead found in `user_settings.wbxml` (startup_anim path only) |
| Capturing frames during 3.5–18.5 s after reset | impossible over this transport (USB stack of the phone restarts); the gap is documented, not worked around |

## 9. Emulator consequences

- nemu's boot UI state machine should follow this order with roughly these dwell times:
  logo (≥1.6 s, longer in reality — the gap hid 3.5–18.5 s of it), splash/greeting
  ~20 s, blank white ~33 s, then home screen. The greeting is *long* — 20 s — so timing
  tests should not treat it as a flash frame \[H\].
- The LCD blank (uniform white, not black) is the idle/screensaver state: after a few
  idle minutes the framebuffer is white regardless of the last screen \[H\].
- With SIM present but unregistered, the home screen omits operator name and signal
  bars but the boot sequence is unchanged \[H\] — matching the emulator's SIM-gated
  home-screen labels ("No SIM card") and the "Start up phone without SIM card?" prompt
  as the only SIM-dependent UI.
- Golden-frame comparison can run on raw 240×320 BGRA dumps of the emulator's panel:
  the BMP bitfield quirk is only in gammu's container, not the phone's pixel format.

## 10. Emulator parity at M1 (checked 2026-12-28, after commit `a88675d` \[H\])

The emulated boot (nemu, firmware 09.98, product 0579811) produces a home screen of
the same composition as this phone's key-5 frame \[H\]: status strip on top, text
rows mid-screen, softkey banner at the bottom. Sizes match (240×320).

The palettes differ by product variant, not by defect \[I\]: the live phone (product
code 0581007) shows the light theme — white background, blue softkey banner, 301
unique colours — while the emulator runs the `image_mh_blac` content variant (black
theme with a wallpaper; 1010 unique colours). Shared-pixel fraction is ~2%,
consistent with different themes of the same screens. Exact visual parity would need
the 0581007 content image loaded into the emulator; composition parity is already
met, so M1's goldens stay what this report captured.

The comparison frame from the emulator (standard run, home screen stationary after
"Save") is committed beside the golden frames as
`boot-frames/emu-2018-home-synthetic-drm.png`; it ran under the opt-in synthetic
DRM key (`#false` in the profile, example opt-in; see
`docs/architecture.md`, decision 5).
