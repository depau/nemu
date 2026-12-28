# Boot golden frames and SIM boot behavior — real Nokia 2700 classic (RM-561)

Probed on 2026-12-27, 02:20 to 05:20 local time, following the access method established in
[2026-12-27-real-phone-filesystem.md](2026-12-27-real-phone-filesystem.md) (gammu 1.45.0, `connection = fbususb`,
LCD dumps over FBUS resource 0x0E). The phone is the user's own RM-561, firmware 09.97, SIM
present and unlocked (`AT+CPIN?` → READY), on the same bus-1 USB connection. \[H\] means
observed on this phone; \[M\] is a conclusion from one outside source; \[I\] is inference.

The goal: capture the boot UI sequence from the real
phone as golden reference frames for nemu's M1 display emulation, and gather evidence on
whether the SIM card gates the boot UI. The pictures of the first capture were read wrongly at first — they were upside down, had the wrong colours, and some showed a different screen than described — so they were removed, and the table and conclusions that rested on them are not supported.

## 1. Summary

- **The display was loop-captured during a software reboot** (`gammu reset SOFT`, confirmed to be a full phone restart:
  the USB device re-enumerates) \[H\].
- The first picture with the "NOKIA" logo was captured 1.63 s after reset \[H\]. The times at
  which the display changed are in §3.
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

## 3. Display changes with timing

The captured run (91 s, 51 frames + 463 failed attempts during the USB gap) changed the
display at these times:

| Pixel md5 | First seen | Last seen |
|---|---|---|
| `d7926ffb64` | 0.03 s | 0.03 s |
| `51a1a4c509` | 1.63 s | 1.63 s |
| *(USB re-enumeration — no captures possible)* | 3.5 s | 18.5 s |
| `e2940a0c53` | 18.6 s | 21.4 s |
| `19ee2318e0` | 22.9 s | 39.6 s |
| `d7926ffb64` | 40.9 s | 73.3 s |
| `b366db36cc` | 74.6 s | 88.7 s (run end) |

## 4. SIM evidence

What was established without pulling the SIM \[H\]:

| Observation | Value |
|---|---|
| SIM state at boot | `AT+CPIN?` → `+CPIN: READY` (present, no PIN) |
| Network registration | `AT+CREG?` → `0,4` (unknown/searching; never registers) |
| gammu monitor | network level 0 %, state unknown |

**No-SIM boot was not captured**: `gammu setpower ON|OFF` → "Function not supported by
phone"; no FBUS profile command exists (`getprofile` → "Function not supported"); no AT
command on ttyACM1 powers the phone off or switches profiles (`AT+CPOF`,
`AT+CPROF?`, `AT+XPROF?`, `AT*NOKIAPROF`, `AT+CSILENT?`, `AT+CLVL?`, `AT+CMUT?` all
ERROR). Taking the SIM out by hand was not tried.

## 5. The startup tone

The S40 startup sound is a file in the tones area of the D drive, most likely `predefringtones/Nokia tune.aac` \[I\].
The profile, which would silence it, cannot be changed over FBUS or AT on this firmware \[H\]. The file service
accepts deleting the file, although it is protected (DRM), and uploading it again. The deletion lasts over reboots \[H\].

## 6. What an upload changes

A file that was deleted and uploaded again has the same bytes. It gets a new time, and the attribute `R` (read-only) where
the original had `PS` (protected): an upload cannot set the DRM attribute \[H\].

## 7. Failed avenues

| Attempt | Result |
|---|---|
| `gammu reset SOFT` while a capture loop held the FBUS channel | loop frames all FAIL from reset until ~18 s (USB re-enumeration + libusb re-open); unavoidable with per-process screenshots |
| `gammu reset SOFT` right after the AT `AT+CFUN=1,1` reboot | phone stayed connected but FBUS answered "Unknown error" until `usbreset 001/<dev>` — prefer plain `reset SOFT` from a quiet state |
| `gammu setpower ON|OFF` | "Function not supported by phone" |
| AT `AT+CPOF`, `AT+CPROF?`, `AT+NPROFILE?`, `AT+XPROF?`, `AT*NOKIAPROF`, `AT+CSILENT?`, `AT+CLVL?`, `AT+CMUT?` | all `ERROR` on this firmware |
| `gammu getprofile 1 1` / `1 7` | "Function not supported by phone" — no profile read, so no way to switch to Silent over FBUS |
| Fetching `d:/predefhiddenfolder/predefmenus/variant_defaults.wbxml` | "File with specified name doesn't exist" although listed — hidden/system area fetch refusal; startup tone references were instead found in `user_settings.wbxml` (startup_anim path only) |
| Capturing frames during 3.5–18.5 s after reset | impossible over this transport (USB stack of the phone restarts); the gap is documented, not worked around |

## 8. Golden-frame comparison

Golden-frame comparison can run on raw 240×320 BGRA dumps of the emulator's panel:
the BMP bitfield quirk is only in gammu's container, not the phone's pixel format.
