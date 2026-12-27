# nemu architecture & roadmap

Status: proposal, no code yet. Informed by docs/findings.md. Decisions marked **[decision]** are decided (2026-12-26, user).

**[decision]** Target 2 confirmed **RM-561 / 2700c-2** (user-verified).
**[decision]** License: **GPL-3.0-or-later**, docs CC-BY-SA. Same-license code (c3emu, lori47, Taurus) may be copied directly; ngfxe's MPL-2.0 core files usable with attribution; **djr's emulator is GPL-2-only — reference as documentation only, never copy code**. No Unicorn (GPL-2-only, incompatible).
**[decision]** Greenfield nemu, not a fork. c3emu/lori47's single-device architecture conflicts with multi-phone phones-as-data + event-sourced core; GPL-3 means we can still lift their ARM926 core and lori47's memfd AArch64 JIT wholesale.

## Guiding shape

```
+----------------------------------------------------------------+
| frontends: one Compose app for Android and desktop / headless   |
+----------------------------+-----------------------------------+
                             | core API (wasm-compatible, no I/O)
+----------------------------v-----------------------------------+
| nemu-core                                                      |
|  phones-as-data: model profiles (memory map, LCD, keypad,      |
|  ADC defaults, firmware entry, per-model quirks)               |
|  + CPU core        + DSP (HLE default / LLE later)             |
|  + MAD2/RAP, CCONT/AVILMA+BETTY, PCD8544/LCD, flash (NOR),     |
|    keypad matrix, buzzer, vibra PWM, FBUS/MBUS                 |
+----------------------------+-----------------------------------+
                             | event stream out (frame, audio sample,
                             | vibra on/off with raw regs, key scan in)
+----------------------------v----------------------------------+
| peripherals on host: screen, cpal audio, Android haptics,     |
| SIM/network stub (synthetic cell), GDB stub (gdbstub crate)  |
+---------------------------------------------------------------+
```

Event-sourced boundary: the core emits timestamped events (LCD frame, audio, vibra toggles with raw register values) and consumes timed input (key matrix states). Keeps haptics/audio mapping Kotlin-side, keeps core testable/deterministic/replayable (ngfxe's trace-and-diff model).

## Target order — 2700 first (user decision, 2026-12-26)

**[decision]** **RM-561 / 2700c-2 first**, 3310 second. Rationale (user's): it's the phone that matters most to them; publicly unsolved (bigger win); NOR flash keeps its memory model simple. Accepted tradeoffs vs the 3310-first path: less prior art (nobody reached its home screen), secure-ROM gateway must be HLE'd from day one, and its register maps are only partially known (lori47 report + Taurus proxy). The 3310 stays in scope as second target and as a cross-check of the multi-target core; its ecosystem (djr reference behavior, free reference firmware, four working emulators to diff against) still anchors our validation tooling.

**[decision]** **Modular + pluggable against phone architectures**: crates split by architectural layer (CPU, DSP, machine bus, peripherals, model profiles), never per-phone projects. The 2700 and 3310 instantiate the same `Machine` from different profile data; shared DCT3/BB5 components live in families (`family/rap`, `family/dct3`) only where they're actually shared silicon (e.g. an LCD driver used by both, the NOR flash model). A phone = config data + at most a thin profile crate.

## Platform A: Nokia 2700 classic (S40/BB5) — first target

**[decision]** Rust, and reuse proven cores (below) — we are not writing a CPU core from scratch.

**[decision]** Architecture = Taurus model: full-system LLE with HLE at three pain points. Evidence: Taurus boots X3-00 S40 to home screen + Java + sound with (1) secure-ROM gateway stubbed, (2) DSP/modem HLE (firmware decodes/mixes audio on ARM; DSP just plays PCM from a ring buffer), (3) SIM/network stubbed. lori47's RM-561 boot report gives a starting map (entry 0xF01003D0, IRQ controller 0x40000000, LCD 0x20022200; its "DSP mailbox" 0x20036600 turned out to be the USB controller).

Scope (RM-561), ordered:
1. ARM926EJ-S interpreter + MMU/CP15 (c3emu-derived, differential-fuzzed against reference until clean).
2. Secure-ROM gateway HLE at 0xFFFF0808 (Taurus pattern: image-auth returns 1, no crypto), boot chain into MCUSW running in place at 0xF0100000 (entry 0xF01003D0).
3. Machine bus + linear 64 MB Intel NOR model (clear-bits-only programming semantics).
4. AVILMA + BETTY power/ADC/RTC (register encodings unknown — to be learned from the firmware, cross-check Taurus/lori47) reporting sane battery/temperature; wrong values make firmware power itself off.
5. Interrupt controller 0x40000000: per-source + global mask semantics (lori47 found the +0x88/+0x8C/+0x90 global-mask twist the hard way).
6. Timers + watchdog; DSP message-link HLE (doorbell 0x20040280; 0x20036600 is USB) — answer before the handshake timeout resets the phone.
7. LCD at 0x20022200 (240×320, panel ID unknown — study the firmware's init sequence).
8. Keypad matrix (schematic or a study of the firmware needed), vibra via AVILMA.
9. Peripheral stubs: BCM2048 BT/FM must answer HCI init or boot blocks; SIM/network stubs.
10. Cap: home screen + menus; keypad-driven Java games later (M5).

CPU: ARM926EJ-S with VMSAv5 MMU, CP15, FCSE PID (needed — X3-00 kernel writes it), BXJ-as-BX. **[decision]** copy c3emu's proven ARM926 interpreter (`cpu/`, GPL-3) into nemu as a starting core, and lift lori47's memfd AArch64 JIT when Android speed matters; differential-fuzz our copy against Unicorn as reference until divergence-free (Taurus method, minus its two documented Unicorn quirks). `rsemu-cpu-arm` (MIT) stays a watch-list alternative if the c3emu lineage stalls.

NOR (linear 64 MB, not NAND) makes the 2700 flash model simpler than the X3-00's — one genuine advantage of this device.

Performance note: interpreter alone may be too slow on Android (c3emu ~100 MIPS against a 208 MHz phone). JIT from day one on AArch64 is not needed for bring-up; add before shipping Android (lori47's memfd dual-mapping JIT proves it works inside Android apps).

## Platform B: Nokia 3310 (DCT3) — second target

Scope of the DCT3 core, ordered:
1. ARM7TDMI BE32 interpreter + 2.25M SingleStepTests suite.
   **[decision]** (the user, 2026-12-27) **One ARM core with compile-time variants**, `Cpu<Arm926>` and `Cpu<Arm7tdmiBe>` in `nemu-cpu-arm926`, instead of a second core taken from ngfxe, which is not needed. The condition was that it costs the 2700 nothing, and an experiment settled it: the same state hashes with and without the JIT, 1.1 % fewer host instructions in the interpreter, and no difference in time with the JIT. The interpreter alone took about 3 % more cycles at boot, which comes and goes with the alignment of the code; accepted. All 2.25 million vectors pass except for 87 437 whose result the architecture leaves open. Numbers: [3310 research](research/2026-12-27-3310-implementation-research.md), section 6.
2. Memory map + boot at 0x200040 (djr's open `mad_reset.S` sequence = known-good landing zone).
3. PCD8544 LCD, keypad matrix, CCONT (power/ADC: report a sane battery, else firmware powers off; watchdog), timers (incl. the 125/128 Timer0 divider quirk measured on real phones).
4. **DSP HLE** (reference: djr's default mode — his own C54x interpreter exists as LLE escalation path; ROM6 dump can also come from the user's phone via his ESP32 tool or DSP bench).
5. Buzzer/vibra PWM events; EEPROM-in-flash emulation (djr ships 10 I²C EEPROM templates as reference data).
6. Model profiles: 3310 first, then 3330/3210/3410/8210 (one core covers all — done before, differences are page-level data).

## Phones as data

Model profile = declarative data (address map, LCD type, keypad matrix, ADC defaults, NVRAM location, firmware entry point, quirk flags), never code — the ngfxe approach (facts.yaml with per-fact evidence tags). This is also good preservation: the catalog itself documents the phones.

Concrete workspace shape for the two decided targets:

```
nemu/                    (workspace)
  crates/
    nemu-core/           # Machine: bus, scheduler, events, replay; family-agnostic
    nemu-cpu-arm926/     # ARM926EJ-S + MMU + CP15 (c3emu-derived), and ARM7TDMI BE32 as a variant
    nemu-bluetooth/      # Bluetooth for the firmwares that speak HCI: a controller without a radio, and what may pass to a real adapter
    nemu-group/          # groups of emulators: who is in Bluetooth range, over the network
    nemu-gsm/            # GSM network of one cell without a radio; gives IP packets to the host
    nemu-family-rap/     # BB5/RAP bits: secure-ROM HLE, IRQ ctl, AVILMA/BETTY, DSP mailbox HLE, NOR
    nemu-family-dct3/    # MAD2, CCONT, COBBA-stub, PCD8544, DSP HLE, EEPROM-in-flash
    nemu-profile/        # reads the profiles in models/, which are part of it
    nemu-host/           # what every frontend needs: phones, storage, pace, keys, picture, sound; no UI
    nemu-jni/            # nemu-host for the app, on Android and desktop
    nemu-desktop/        # egui window; goes when the app replaces it
    nemu-firmware/       # loaders/converters: FIASCO/DCT3 .fls, S40 mcusw/ppm/image
  app/                   # Gradle project, Kotlin, Compose Multiplatform: shared/, android/, desktop/
  android/               # the first app, plain Java; goes when app/ replaces it
  models/                # one KDL file for each model of phone
  docs/                  # this documentation
```

Rule: a family's crate makes its machine from a profile (`nemu_family_rap::Board`) and names no model. A new phone = a new file in `models/` (+ a new family crate only for genuinely new silicon). See [phones-as-data.md](phones-as-data.md).

## DSP strategy

Default HLE everywhere (proven to reach full UI on both platforms). LLE (real C54x code) is stretch accuracy work, not a blocker; lori47/djr prove HLE suffices for UI/games.

## Host platform

- One user interface for Android and desktop (Linux, Windows, macOS): Kotlin with Compose Multiplatform, over `nemu-host` through JNI. See item 13 of "User sequencing".
- Android: AArch64 JIT (interpreter is the oracle, Taurus pattern). ngfxe's Cranelift translator is an alternative for desktop JIT.
- Deterministic core, wall-clock pacing outside; trace/diff format from day one for regression testing (ngfxe pattern) + golden LCD frames (bitplane pattern).

## Lockup discovery (until real hardware arrives)

Bring-up on an unsolved phone is a find-the-stall loop, formalized:

1. **Run until quiescence**, dump PC trace, watchpoint log of MMIO reads returning garbage.
2. **Hypothesis-driven stubbing**: at the spin-wait, study the code around it to see *what the firmware waits for* — a mailbox value, an IRQ flag, a magic ID read from a chip. Stub that with the value the code compares against (lori47's method for reaching RM-561's date/time screen).
3. **MMIO fuzzing**: when expectations are unknown, fuzz the return values at watchpoints (mutation or symbolic ranges) until the state predicate advances.
4. **State predicates over raw runs**: `ALIVE_ns` = taken IRQs within the last N cycles / PC histogram inside MCUSW / LCD-register touches — latency-triggered detect, no manual staring.
5. Every settled stub becomes a component register with evidence, moving from `[I]`/`[M]` to `[H]` when the real phone arrives or a closer study confirms.

## USB & host-tool interop goal

North-star interaction (user's): plug nemu into a Windows VM running **Nokia PC Suite**, watch it connect to the emulated phone. Two layers:

- **EMU TODAY / phase A (cheap)**: the DKU-2-era device presents CDC-ACM serial over USB; the OBEX/service protocols (PC Suite, Oxygen) run over that serial stream. So: emulate the phone-side serial protocol directly against a host pty or TCP socket long before USB exists. Same trick as djr's FBUS PTY (Gammu connects today on 3310).
- **Phase B (full USB)**: emulate the phone-side USB device controller + descriptors (composite device: serial/modem/OBEX), expose to host as a virtual USB device via **USB/IP** (`vhci_hcd` on Linux; usbredir into QEMU/VMware for the Windows VM). The 3310's FBUS/MBUS service lines get the same treatment over a socket or pty trivially.
- Unknown to research when we get there: which USB controller RM-561 has (likely MUSB/OTG-class or NXP ISP-derived).
- **Corrected 2026-12-27 by live-phone probe** ([live 2700 probe](research/2026-12-27-live-2700-probe.md)): the phone does NOT multiplex services over one serial stream. It exposes a CDC-WHCM composite with **seven separate channels**: AT modem, three OBEX, vendor serial, Phonet, and one unidentified (15 USB interfaces; VID `0421:028f`, bcdDevice 9.97). Phase A therefore means emulating each service protocol *on its own channel*, each mapped to a host pty or TCP socket. Same trick as djr's FBUS PTY (Gammu connects today on 3310), just per-channel.
- Phase A note: the DKU-2-era single-stream description above is kept for history; it was wrong for RM-561.
- **Settled 2026-12-27** ([USB report](research/2026-12-27-rm561-usb.md)): the controller is TI's OMAP USB device controller with its OTG block. With it modelled in a probe, the unmodified firmware served all channels itself to a Linux guest. So full USB (phase B) comes first and is cheaper than one stand-in per protocol (phase A). The bullets about an unidentified controller are kept for history.
- **USB controller still unidentified, constrained**: needs 9 IN + 7 OUT endpoints, which makes ISP1362 unlikely; MUSB/OTG-class or TI's OMAP full-speed controller remain candidates. Cheap next probe: find the descriptor strings in the MCUSW image and trace the code that sends them.

## Decisions

Other documents refer to these numbers.

1. **DSP firmware download**: accept into RAM if the target is RAM the firmware writes anyway (log length only); a separate sink region only for register/port targets. Tag acks [M] where driver code shows what it checks, else [I]. "0x7C = DSP" stays lori47's claim until the driver code confirms it.
2. **LCD and frame DMA**: minimal model — accept frames, complete the DMA path (replaces the firmware's 80 ms timeout path with the real one), dump the last frame at exit as PPM (~10 lines, no new dependency; pixel format [I] until panel init is read). Nothing on the boot path needs a live view.
3. **New secure-ROM services**: standing policy (return 1, log, fill nothing). Split if a caller misbehaves on an unfilled buffer: value derivable from the caller's own code → fill it, tag [I], cite the address; value that would be invented device identity/keys/certificates → never fabricate, document. Precedent: BD_ADDR empty fill → firmware used its own default.
4. **icount cap**: CLI arg already accepts an override — pass 4B only on runs ending at the cap with no stop; change the default only if a clean boot truly ends past 2B, wall-time cost noted.
5. **DRM key (PA_CRYPT, 16 bytes at group 24) — recorded 2026-12-28, opt-in**:
   an exception to 3: a named, documented, clearly
   nemu-synthesized constant is allowed as an OPT-IN profile setting, off by
   default — it is never presented as a real device secret, and real-phone DRM
   content stays unreadable by design. Preference order: first probe the caller
   (0xF0750834) for a non-asserting PA_CRYPT error path; only model a key if
   boot truly needs one. Anything the firmware persists under the synthetic
   key (NVRAM/NAND images, golden frames) must be marked "synthetic DRM key"
   since it won't survive a key change. Queued for the user to confirm or
   revert — including whether the opt-in should become the default.
   **Result of the probe:** no non-asserting path exists. A missing PA_CRYPT, a
   bad status and an empty answer all end as length 0, and 0xF0750830 accepts
   nothing below 16 \[M\]. The setting is `synthetic-drm-key` in the profile
   (`#false`); the boot example turns it on and marks its frame.

6. **Java games, 2026-12-27.** The first one is the last open line of M2.
   **Result:** reachable. Snake III from the content image starts and can be
   played, with no model change; it makes no sound.
   See the boot log.

7. **User sequencing, 2026-12-27 (user).** After the skinned Android app,
   the next slices in order: (1) an emulator-management UI — a side panel
   always shown (collapsible) on desktop/tablet folds, collapsed by default
   on phones; the skin/face switch moves there, because the end key's
   long-press is the power menu on the real phone and cannot be reused for
   app functions. (2) audio and firmware-driven vibration (haptics channel
   B). (3) modem emulation far enough that the phone reaches the internet —
   only after a checkpoint and a written plan (explicit user stop). Later
   milestone: the emulated USB cable — PC Suite filesystem browsing, SD
   card exposure. Inputs to (1), same date: the sleeping phone renders a
   white screen (expected: black, or a sleeping indicator); the end key
   sends no key and its long-press currently switches the face — remove
   that behaviour when the panel exists.
8. **Same date, user.** The management UI also selects and loads device
   profiles and their firmware — as a screen of its own, not necessarily
   inside the running emulator: a profile list (today only RM-561; the
   concept must show), firmware status per profile, and a per-profile
   state slot. This generalizes the app's hardcoded firmware paths.
9. **Same date, user — mockup-review pushback, design-direction decisions:**
   skins and device profiles are both DATA. The skin selector must list
   loadable skins (user-supplied included, e.g. via SAF), so the skin
   package gets a real schema: manifest (name, author, license, supported
   models), semantic key map (regions bound to key semantics, not matrix
   codes; absent keys like end are marked optional), and artwork layers.
   Shipping skins ship per model; the two-tile selector in the running
   panel is replaced by a skins screen. The running-session panel keeps
   only session-relevant rows; vibration moves to a global settings
   screen. USB-cable consequences (PC-Suite filesystem browsing, SD card,
   later an Android content provider for copying to/from other apps) get
   their own section/screen in the IA — not rows in the session panel.
   The UI becomes Material Design with Nokia flavor allowed through a
   legally usable near-Nokia typeface (Nokia Sans/Pure themselves are
   proprietary); future features stay unwired but the IA reserves space.

10. **2026-12-27, user — connectivity and identity** (evidence and plans:
    the [internet](research/2026-12-27-rm561-internet.md),
    [Bluetooth](research/2026-12-27-rm561-bluetooth.md) and
    [feature](research/2026-12-27-rm561-feature-inventory.md) reports).
    - Order: sound and vibration, memory card, Bluetooth between emulators,
      then SIM and network. This approves work on the network, which item 7
      had put behind a checkpoint.
    - A fake SIM is on by default, for every phone, with a switch: it avoids
      the question at the start, and the 3310 needs a card. Phones saved before
      it existed keep it off, because its first start deletes the call log.
    - Bluetooth between two nemus runs over the network. The proxy on
      Android's own Bluetooth is dropped for now, not forbidden; the report
      keeps what was found, in case it is explored later. A real Nokia is
      reached through a USB adapter.
    - Identifiers (Bluetooth address, serial number, IMEI and the like) are
      random, kept with each saved phone, and can be reset in the settings of
      that phone. This replaces the rule against invented device identity in
      item 3, for these values. The synthetic DRM key stays
      a separate decision.
    - An HTTPS proxy inside nemu is acceptable if it is optional and off by
      default.
    - Emergency calls: nemu never places real calls, and says so.
    - Memory card: if nemu is killed while the phone writes, that is the same
      as pulling the battery.
    - nemu does not start a phone for an alarm. Whether a phone goes on running
      while the app is not in front is a setting, on by default, through a
      foreground service that runs until the user stops it. With the device's
      screen off the phone is paused by default, because it would otherwise keep
      the processor awake. Going home from a running phone shows its display as
      picture-in-picture and the phone goes on: a setting, on by default.
    - Emulators form groups over Wi-Fi or on one computer: after joining once,
      the members see each other as if in Bluetooth range.
    - The link between emulators is encrypted, with keys exchanged through the
      QR code or link. Tests against the user's real 2700 are allowed.
    - Risks that a real phone has as well, such as open access over the USB
      cable, are not to be overstated in the app.
    - Order: USB comes right after the memory card, before Bluetooth.

11. **Same date, user — several phones, and the structure of the app.**
    - A user can have any number of phones, also several of the same model. Each
      has a name, and its own storage, skin, identifiers and settings. If it is
      easy, the name is also the phone's Bluetooth name.
    - The skin is chosen per phone, in that phone's settings. Installing and
      removing skins is separate from choosing one.
    - The start page is called Home. The side panel leads to Home and to Phone
      settings; global settings are reached from Home.
    - No Cable tab until there is a use for it.
    - Identifiers can be typed in freely. Invalid values are allowed after a
      warning, and values known to trigger reactions of the firmware, such as
      "Phone restricted", are offered for trying out.
    - Words: "fake SIM", and Android's own term "picture-in-picture". The
      notification can also pause and resume.

12. **Same date, user — cable, touch, desktop.**
    - The user plugs the cable in from the side panel; Nemu never does it by
      itself. What Nemu offers follows from the mode it sees on the phone.
    - Android's content provider is normally empty. It has a folder for each
      phone whose cable is connected to Nemu, and nothing for others.
    - System folders are shown behind a visible warning, as Windows XP did.
    - Gestures on the phone's display stand for the scroll key.
    - Large keys is a generic skin, built from the keys that a phone has.
    - The bar that leads back to a running phone shows on every page, Home
      included.
    - A desktop window comes now, simple at first.
    - The mockups for phone settings, leaving Nemu, Home and several phones are
      approved, and a swipe up moves the selection up.
    - Alarms of a paused phone: if the firmware shows when the next one is due,
      Nemu sets an Android alarm for it, with the permission that needs. This
      replaces the decision in item 10 to do nothing about them.

13. **2026-12-27, user — one user interface.** "i thought desktop would have the
    same ui as android ... can we use compose multiplatform or something like
    that", then "ok for compose multiplatform (or something else if you think
    it's better)". So the apps for Android and desktop become one, with Compose
    Multiplatform. This replaces egui for the desktop, and the plain Java
    without Gradle in which the Android app was first written.
    - The approved designs hold for both; a computer gets the layout of the
      tablet.
    - What does not draw belongs in Rust, in `nemu-host`: phones and their
      storage, firmware, pace, sound mixing, card, cable. Kotlin has the
      screens, the skins, and what only the platform can do (Android's service,
      notifications, vibration, picture-in-picture).
    - He knows the costs: a rewrite of the Android screens, a desktop app of
      perhaps 60 to 100 MB because Java comes with it, XWayland instead of
      native Wayland at first, and a build that downloads libraries.
    - Both old frontends stay until the new one does what they do; then they
      are deleted.
    - The mockups for a computer are approved. The phone fits the window; no
      fixed display sizes.
    - Several phones may run at once, each in its own window, on a computer
      from the start. On Android too, with several windows of the app, but that
      is not urgent; picture-in-picture shows only one there. So nothing below
      the screens may assume that there is one running phone.
14. **2026-12-27, user — firmware links, distribution, backups.** "i'm not
    publishing the app to any store, just obtainium. i'm planning to add a
    public page anyway, so i'd actually do both a and b (i was thinking the
    website could have a catalog of the phones and the hardware)", and
    "backups: yes, export/import only works".
    - The profiles that come with Nemu carry links to places that have
      firmware, and so may a user's own file. "Add firmware" shows them, and a
      link to the phone's page on the website.
    - **2026-12-27, later, user:** "i'd separate the downloads out of the kdl
      into a common index, which we can keep shipped in the app for now, to
      revisit later". So the links of all models are in `models/downloads.json`
      with what is in the files, and no longer in the profiles that come with
      Nemu. Later the index can come from the website. A user's own file may
      still have links.
    - The website has a catalog of the phones and their hardware, made from
      the profiles.
    - Nemu itself still contains no firmware (firmware-sourcing.md). A build
      with `nemu.firmware` is private and never becomes a release.
    - Android does not back up the app's data to the user's Google account.
      Phones leave the device only by export.
      Built in `nemu-host`, `phones/export.rs`: a ZIP file with the ending `.nemu`, with
      the flash (so the firmware, contacts and messages, too), the clock, and the card if
      wanted. A phone of a model that this Nemu does not know is refused by the model's name.
15. **2026-12-27, user — in which networks phones find each other.** On whether
    Nemu opens itself in every Wi-Fi, or only in networks that he allowed: "i'd
    do b, and make the location permission required, unless we want to do it
    with wifi direct. why not a vpn?"
    - Nemu uses a network only if he has allowed it. The one in which a device
      is added counts as allowed; about any other he is asked once, and there
      is a list to remove from. Before the answer nothing listens there.
    - On Android a Wi-Fi is recognised by its name, which needs the permission
      for the precise location, and location switched on. It is asked for only
      when he adds a device. Without it nothing is opened, and phones on the
      same device still see each other. Nemu stores no position.
    - On a computer: a Wi-Fi by its name from NetworkManager, others by the
      hardware address of the router. What cannot be recognised is asked about
      after each change.
    - A VPN counts as a network that he is asked about, with the hint that
      others in it can see that Nemu runs.
    - No Wi-Fi Direct: in practice only between Android devices, with another
      permission, and it does not reach a computer.
    - One switch closes Nemu to all networks and keeps the devices added.
      Built in `nemu-host`, `sharing.rs` and `network.rs`; the design is in
      section 8 of `docs/research/2026-12-27-rm561-bluetooth.md`.


## Validation plan

1. CPU: ARM926 SingleStepTests; interpreter is the oracle for any later JIT. ARMv4T suite for the 3310 core (adapted BE).
2. Bring-up: golden frames per firmware milestone (boot logo → date/time → home screen → menu → app).
3. Real-hardware reference: the user's own 2700c (once revived — docs/hardware-bringup.md) for vibra/buzzer/battery measurements; the two 3310s for DCT3. Logic-analyzer trace capture is a possible future escalation; prior art mostly did fine without.
4. Gammu/gnokii against the FBUS virtual serial port as an external conformance harness (djr pattern).

## Milestones

1. **M1 — 2700 boots.** ARM926 interpreter + MMU + bus + NOR + secure-ROM HLE + IRQ controller + DSP mailbox HLE; RM-561 v09.98 running from MCUSW to the date/time screen (parity with best public prior art), then past it to the home screen.
2. **M2 — 2700 usable.** Keypad, LCD, audio path, vibra events, saved NVRAM; menus and settings navigable; first Java game if reachable. Android APK with interpreter, AArch64 JIT added.
3. **M3 — 3310 boots.** ARM7 BE32 variant of the core + bus + PCD8544 + keypad + CCONT + HLE DSP; firmware reaches standby screen; deterministic replay; v5.79 reference image. Proves the multi-target `Machine` abstraction with the second family.
4. **M4 — 3310 usable.** Menu/Snake II/composer, buzzer+vibra events, FBUS PTY (Gammu harness), Android build. Haptics channels A+B live.
5. **M5 — multi-model expansion.** 2–3 more profiles per family from profile data alone.

## JIT strategy (recorded 2026-12-26, the user's idea)

**The design is in [jit.md](jit.md)** (2026-12-27, for review). Engine survey: [JIT engine investigation](research/2026-12-26-jit-engine-investigation.md).

**[decision 2026-12-27, user]** The JIT is modular, so that implementations can
be compared, and at least one should work in browsers. The design follows the
firmware profile that M2 made possible. It replaces the two paths recorded on
2026-12-26:

1. Cranelift stays the first engine, for x86-64 and Android AArch64. Hot guest
   functions become host functions and guest calls become host calls, which is
   the user's idea. Common instructions are translated directly, instead of calling
   the interpreter's handlers block by block.
2. The AArch64-only dynarec (Rosetta-2 style, prior art: lori47's memfd JIT)
   waits. It can be added as another implementation.

LLVM ORC is **rejected** despite being the only engine that can inline
rustc-compiled handlers: 1.0–3.6 ms/block measured, llvm-sys pins a system LLVM
version, and the payload is a poor fit for an Android APK. Inlining alone is
not the win anyway — speedup comes after constant propagation, DCE and
register promotion of CPU state across a block (the user's idea, confirmed by
the report's probes); a block JIT gets that without cross-engine inlining.
Register budget: ARM926 needs ~17 live values (15 GPRs + PC + CPSR) vs ~13
usable host GPRs on Android AArch64 → partial promotion, serialize at block
boundaries.

Self-modifying code, **corrected 2026-12-27 (user)**: ban the write target, at
word level, never the page. The check is a shadow bitmap, the user's idea, with one bit
per word, tested in the generated store. An earlier version of this section
rejected it as overkill because a look at the image had found a single RAM code
region. A trace shows otherwise: 30% of gameplay time runs from RAM, and the
Java VM keeps variables on the same pages as code.

The architectural invariants to keep while interpreter-only:

- Per-instruction semantics live in plain functions over a `CpuState`-style
  struct + a memory accessor, not in closures, traits, or generics — a JIT
  backend must be able to call them as-is (inlining across rustc codegen is
  off the table with LLVM rejected).
- All memory access goes through a thin accessor layer (one `ld/st` family),
  never through scattered `Box<dyn Bus>` calls, so a JIT can swap in a direct
  host-memory pointer + MMU check.
- The interpreter keeps an icount contract so a JIT block's exit conditions
  (count, pc, interrupts) are expressible without interpreter-specific state.
- All writes to code memory are reported to the block cache — including ones
  that do not come from the CPU (DMA, device stand-ins, flash programming). Known gap
  today; fix at the bus/machine layer.
- Handlers are the reference: any lifted instruction is tested against them.
- Translated code does not depend on the TLB epoch. The firmware flushes the TLB
  about every 280 instructions on average, but only changes the mapping of data.
  Page table words that map code are watched like code.

The current c3emu lift satisfies the first and third; the `dyn Bus` dispatch
inside `Cpu` is the known gap to close at the nemu-family-rap layer (wrap the
bus behind the accessor before boot work, not after).

## Backlog

Wishes of the user in his own words, in no order. What is open, and what comes
first: [roadmap.md](roadmap.md).

- **Microphone** (2026-12-27): "at some point in the backlog can you add
  microphone support?" A probe has shown that it works: a test tone went
  through the voice recorder into an AMR file. What is needed is in the
  [feature report](research/2026-12-27-rm561-feature-inventory.md), section
  3.4: samples as an input of the machine, answer 0x37 to the DSP's client,
  and Android's microphone permission, asked for when the phone first wants
  samples. Refused = silence.
- **Website** with a catalog of the phones, made from the profiles (decision
  14). Needs a place first.
- **Optional proxy for https** (decision 10), after the internet connection.
- **Text messages between phones** (2026-12-27): "3310s have the amazing
  composer, and composer music as well as pictures for the home can be sent to
  other phones via sms. should we extend the bluetooth over wifi functionality
  to also allow sending SMS, MMS and other stuff between paired phones? this
  should apply to the 2700 too as it can play 3310 composer tunes it receives.
  maybe we could have a special number that is always received by nemu so that
  it can store the messages, maybe even display them, and forward them to any
  installed phones. and finally, what about allowing SMSs to get through?"
  In this order: phones on one device and Nemu's own number; a network for the
  3310; added devices; MMS (only the 2700, over its data connection). Messages
  are passed on as they are, so tunes and pictures need nothing of their own.
  Nemu's number is 6368. Each phone's number may come from its key or the like,
  so that phones of different devices do not clash. With this it is no longer
  called "Bluetooth range".
  The phone book of the SIM card comes with Nemu's number, the other phones and
  those of linked devices. Each phone has an inbox and history of its own; the
  messages to 6368 do not go onto the SIM card ("i'd prefer each phone to have
  its own inbox/history").
  **Real messages of the device's SIM, decided 2026-12-27, for later:** they come
  in and go out by themselves, "with toggles for allowing it in the settings,
  maybe an optional confirmation message before actually allowing anything
  through. android does ask for confirmation for expensive SMSs anyway". Known
  to him: they cost money, Java programs on the phone can send them, and Nemu
  then sees all of the user's messages, codes of banks too. So it is off by
  default, and incoming and outgoing are two switches.
- **"Copy apps from my phone"**, with their saved games: facts in
  `android/design/panel-discovery.md`.

## Deferred, not current decisions

- Add more phones later (other S40 editions, DCT4) via ngfxe-style profile data.
- Whether to upstream shared improvements (ARM926 core fixes, RM-561 register maps) back to c3emu/lori47/Taurus after they are proven here.
- When to build the JIT (which of the two recorded paths, and only once a
  firmware workload profile exists) — see "JIT strategy" above.
