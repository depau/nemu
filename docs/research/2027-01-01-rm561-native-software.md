# How the Nokia 2700 classic runs native software

Research: 2027-01-01. Evidence grades: **[H]** seen on our hardware or read out of our firmware files (reproducible from this repo); **[P]** primary reverse-engineering documentation of real Nokia firmware by an emulator project; **[W]** public web/documentation; **[I]** inference. The phone is the 2700 classic, RM-561, RAPGSM SoC, firmwares 07.15→09.98 (all checked; identical where not noted).

This page answers the questions the modding community will ask first: *what is the OS, what are the system services, is there a native executable format and a way to launch executables, is there a shell, and how would one extend the system at a deeper level?*

## Summary

1. The OS is Nokia's in-house RTOS ("Nokia OS", **NOS**; the firmware calls its software stack **ISA**, its kernel layer **BSE**). It is not Symbian, and it is not Nucleus on this phone. **[P+H]**
2. There are **no ELF files and no runtime loader on the 2700c**. Every piece of native code is baked, at build time, into fixed-address flash partitions. The only dynamic-loading S40 hardware (an `ISA+DYNSW` partition with ELF `.so`s, e.g. X3-00) came one platform generation later and never on this model. **[H+P]**
3. The "system services" are **~69 kernel tasks hosting named server objects**, talking **asynchronous ISI messages** routed by resource number through a name service. No RPC boundary is exposed to third parties: Java (J2ME) is the only sanctioned app model. **[P+H]**
4. The only "launch an executable" API on the phone belongs to the **secure ROM in silicon** (gateway `0xFFFF0808`, service 0x12), and it only runs Nokia-signed protected applications from the PASUBTOC partition. **[P+H]**
5. There is **no shell, no console, no NetMonitor, and no debug monitor** on a stock BB5 S40 phone. What exists: dial codes, the FBUS/Phonet service channel over USB, and Nokia-internal trace/coredump machinery that retail units never expose. **[W+H]**
6. On real hardware, deep extension means **reflash** (whole partitions; MCUSW is RSA-signed) or a **Java VM exploit** (s40homebrew's `Image.getRGB` chain — the only proven native homebrew route). In nemu, both barriers are gone: firmware images can be patched and run at will, and the whole task/ISI layer is inspectable live. **[P+W]**

## 1. The OS: Nokia's own RTOS

- Publicly the platform is "Nokia OS" (NOS) — in-house, no public API, basis of Series 40/30/20; J2ME is the only sanctioned programming interface. [W]
- The firmware self-declares the lineage: `ISA AUDIO SERVER (DCT4/4.5/5).Copy right (c) NMP` — the server framework is shared from DCT4 through BB5 — plus a dozen `… server, (c) NMP` strings (MTC server, Monitor server, Keyboard server, Time server, Java server, GSM SMS/SS Server, Content Dispatcher Server, ADL Server, Call Server, FM Radio control server, Light/Sensor server…). [H]
- The same stack appears in BB5 Symbian phones as the modem-side "ISASW"/ENOS partner OS (qembian, rapuyama-linux RE). [P]
- **Kernel identity, decisive local check**: grepping every RAP-family firmware we hold (rm561 07.15/07.80/09.95/09.97/09.98, 5130, 6303c, 2730c) for the Nucleus banner (`Nucleus PLUS`, `Copyright (c) 1993-1998 ATI`) returns **zero hits in all of them**, while the in-house kernel API strings are present in each (`kernel_allocate`, `KERNEL_DEFAULT_PAGE_SIZE`, `KERNEL_COREDUMP_BINARY`, `BSE_KERNEL_HEAP_BEGIN`…). The kernel's log prefix is **BSE** ("base software environment" — the loaders hand over to it: `BSE: bse_pre_init(...)`, `BSE: MMU switched on, R/O offset 0xC0000000`). **Nucleus PLUS 1.7 is the kernel of Broadcom-BCM21351 S40 phones** (C3-00, X2-01 — c3emu documents its TCB layout); the kernel tracks the SoC vendor, not the S40 edition. [H+P]
- Platform release tags in our 09.98: `ICPR72_09w21/09w27/09w30/09w37` — Nokia's baseband platform release line (ICPR72 = S40 5th Ed FP1 generation; the X3-00's is ICPR91_09w39). [H+P]
- One ARM926EJ-S runs everything — kernel, cellular stack, S40 UI, Java VM — with a DSP for Layer-1/audio reached only by mailbox/ISI. On the X3-00, 60 of 64 PhoNet name-service entries live on the main CPU: a single-chip design. [P]

Internal source-tree strings (`sa1corsa#1/csrc/…`, `sa_ui`, `sa1core`) name **audio/multimedia** source trees (`tr_audio_*.c`, `trackrec_*.c`, `demux_isi.c`), not the UI framework; the `Keyboard server sli-rd_2007w31` / `Light Server sli-MCL_07w41` strings similarly carry team/date tags. [H]

## 2. Flash layout: where all native code lives

The chip's table of contents sits at flash offset `0x40000` — 32-byte entries (`offset, size, load_addr, entry_point, flags, name[12]`, `0xFF`-terminated). The 09.98 container TOC lists exactly ten partitions [H]:

| Partition | Role | Source |
|---|---|---|
| SWBL | Loader area (all boot stages) | [P+H] |
| NOLO | Bootloader proper ("Nokia LOader"): boot-mode decision (Normal/Local/Update/Test/FOTA), SDRAM/NOR init, image **authentication**, HW-config block (tag list handed to the kernel in r2), MMU on, jump to MCUSW | [P+H] |
| KEYS | Public keys the ROM/loader verify images against | [P] |
| PRIMAPP | First-stage stub (Thumb function pointers into the boot ROM) | [P] |
| PASUBTOC | **Protected Applications**: 12 signed secure-world apps — `PA_ESN, PA_SD, PA_OTI, PA_SIMLOC30, PA_SWD, PA_DIV, PA_DRM, PA_CCC, PA_CRYPT, PA_ECCKP, PA_RSAKP, PA_FOTA` (IMEI, simlock, DRM, device-key crypto, RSA/ECC keypairs, FOTA authorization) | [P+H] |
| PAPUBKEYS | Keys that verify the PAs | [P] |
| UPDAPP | The update agent — an alternative firmware the loader boots in update mode; contains the RedBend-style whole-image/delta flashing engine (`UA: ** Congratulations!! UpdateAgent is up'n running...`) | [P+H] |
| SUSD | Boot-flag/update-state area | [P+H] |
| DSP0 | **The DSP's firmware** (not ARM) — downloaded to the DSP during boot over the MCU↔DSP mailbox/ring interface | [P+H] |
| MCUSW | The monolithic OS+apps image (~20 MB): kernel (BSE), all servers, S40 UI, KVM — executes **in place** from NOR at VA `0xF0100000` (entry `+0x3D0`) through an MMU window | [H+P] |

Plus data images flashed alongside: **PPM** (strings/fonts/themes — data, not code), **image/CNT** (factory content of the user filesystem, FAT16), per-device data (**NPC** IMEI certificate, **CCC**, **HWC**, **PMM** permanent settings store), and the **`.vpl`** variant manifest that maps product codes to file sets. [P+H]

### The executable "format"

The `.mcusw`/`.ppm`/`.image` files are **raw partition dumps, not loadable executables**. Header blocks (decoded from our retail images): `B2` magic, build date, then tagged records — `BB5`, `BB5 ALGORITHM`, security-partition inventory (NPC/CCC/HWC/VARIANT/R&D), flash geometry — and the build stamp **`06.02.002 / Elf2flash 09.07.000`**. [H]

**"Elf2flash" is a Nokia build tool, not a runtime loader**: the MCUSW is linked as a normal ELF at Nokia, then `elf2flash` flattens it into the fixed-address image. No relocations, no symbol tables, no dynamic loader — ELF never reaches the device (the one `.qElfF`-looking string in the 9.97 image sits inside compressed data; a false positive). [H+I]

### What loads what

- Boot ROM (in silicon, `0xFFFF0000` region) reads the TOC, loads and verifies NOLO/stages against KEYS, and exposes the **secure gateway** at `0xFFFF0808` (descriptor UUID `ab0fbd96 af2ac271 d26264af`; service 0x14 = image authentication). [P+H]
- NOLO authenticates MCUSW, builds the HW-config tag list (r2), switches the MMU on, and jumps to `0xF01003D0`. MCUSW then XIPs from NOR for the rest of the phone's life. [P+H]
- The only "exec" API in the system: **secure-ROM service 0x12**, which runs a protected application from PASUBTOC by flash address. Our boot traces show MCUSW calling it repeatedly (`r2=0x4A040/0x4BEF0/0x4F320` = PA_ESN, `0x501D0` = PA_CRYPT). It accepts only PA images verified against PAPUBKEYS, and is reachable only from ROM-privilege firmware code. It exists to protect per-phone secrets, not to run software. [P+H]
- **DSP0** is loaded by the MCU during boot over the DSP mailbox (the first M2D message carries the DSP-space base); afterwards the DSP is an ISI peer (device `0x7C`), never code-swapped. [P+H]

### No dynamic native loading on this model

The 2700c has **no MCUSW1, no ISA/DYNSW partition, and no ELF files anywhere** in its flash. Dynamic native loading does exist in the S40 family — the X3-00 (S40 6th ed) has an `ISA+DYNSW` partition holding eight ELF shared libraries (`libc, libdl, libsystem, …, libwebkits40`) for its WebKit browser, and the C3-00 splits code across MCUSW+MCUSW1 XIP windows — but the 2700c predates/omits all of it: **one monolithic XIP image, no module loader to emulate or reimplement**. [P+H]

FOTA/updates don't change this: the Update Agent (UPDAPP), the SUSD boot flags and PA_FOTA implement whole-partition replacement via re-booting into update mode — never code loading into a running system. Operator variants (e.g. our Orange Euro3 files) are data-only: different PPM/CNT images and per-device simlock/product codes, never native code. [P+H]

## 3. The "system services": tasks, objects, ISI

Everything below is documented **for this exact firmware** (RM-561, 09.97) by lori47's boot-research harness, and corroborated on the X3-00 (Taurus) and C3-00 (c3emu). [P]

- **Tasks**: the OS creates 69 tasks (table at `0xd80ac048`, 0x14 bytes/entry) with names straight out of the firmware strings: `OS_IDLE_TASK`, `MTC_CTRL_TASK`, `MTC_WD_TASK`, `ENERGY_TASK`, `FILE_TASK`, `UI_TASK`, `JAVA_TASK`, `AUDIO_TASK`, `SMS_TASK`, `SIMSON_SERVER_TASK`, `BTCS_TASK`, `MONITOR_TASK`, `USB_MGR_TASK`, `OBEX_TASK`, `FBUS_TASK`, `XTI_RECEIVE/SEND_TASK`, … Tasks are threads with priorities and per-task mailboxes, blocking in `sig_recv`-style receive loops. [H strings, P semantics]
- **Signals**: tasks receive numbered signals; **timer expiries arrive as signals `0xC0 + timer-id`** (two delta-queue timer lists; the scheduler tick runs in IRQ44's handler — this is why the tick rate is boot-critical for emulators). [P]
- **Objects (the "servers")**: every service is an object inside a task's handler table (descriptor: `+0 self, +4 base, +8 handler list, +0xc counts, +0x10 name`). The handler list maps internal message ids to handlers: `c009` = ISI receive dispatch, `c012` = init, `c011` = ISI send. Decoded examples: `MONServer` (object 0x30), `MTCServer` (0x3a), `ConnLayer` (the router, with `CLProxy` for remote objects). The "Menu server", "NVD Server", "Perm Server", "Provisioning server", "Nokia File Server" strings in our firmware are exactly these objects. [P+H]
- **ISI messages**: `[0] media, [1] receiver device, [2] sender device, [3] resource, [4..5] length, [6] receiver object, [7] sender object, [8] transaction id, [9] message id, [10…] payload`. Own device is `0x00`; the DSP/modem is `0x7C`; a connected PC is `0x10`. Handlers dispatch on `(resource << 8) | msgid`. [P]
- **Routing**: a ConnLayer router resolves resource → device+object via a **name service** (resource 0xDC on the RM-561), with a resource-presence bitmap and per-resource routing tables; subscriptions/broadcasts exist. Well-known resources: 0x15 = PN_MTC (boot control), 0x02 = PN_SMS, 0x09 = PN_SIM, 0x0A = PN_NETWORK, 0x1B = PN_PHONE_INFO, 0x38 = monitor, 0x6D = filesystem (what gammu talks to over FBUS), 0x0E = LCD framebuffer read. [P, wire formats H]
- **Boot as protocol**: MTC_CTRL broadcasts startup phases 0x80/0x82/0x84 to every local server object and requires acks 0x81/0x83/0x85 (identical on X3-00 and in Symbian phones' modems — qembian). Then the startup self-tests run (STServer; failures → "Contact service"), and the MTC watchdog owns the shutdown-order registry and the sleep-eligibility poll (all sleep callbacks must agree before WFI). [P]

**This is the same protocol family the modem in every BB5 Symbian phone speaks** (ISI over Phonet), which is why open-source ISI knowledge (oFono/libisi resource maps) applies directly to the 2700c. [W+P]

## 4. The hidden filesystem: data, not code

The D drive (`predefhiddenfolder` and friends, fully indexable over FBUS resource 0x6D — see our real-phone-filesystem research) holds **only data**: Java registries (`.jmr*`), SQLite databases (`mmdb.db` media DB, `cds.db`, `landmarks.db` — full `CREATE TABLE` schemas are in the MCUSW strings), UI transition definitions (`predeftransitions/*.kml`), the OMA-DM tree, certificates, operator provisioning (220+ `.wbxml`), and placeholders for flash partitions (`core`, `upgradable`, `vss`). **No executables, no ELFs, nothing loadable.** [H]

The only sanctioned third-party code is **J2ME bytecode**: Sun CLDC/KVM inside MCUSW's `JAVA_TASK`, bridged to native services via `com.nokia.mid.impl.isa.*` classes (our firmware carries the full `com/nokia/mid/impl/isa/ui/gdi` graphics bridge, among others), plus Flash Lite content (`FLASHLITE_TASK`). [H]

## 5. Shells, consoles, debug interfaces

**There is no shell on a stock BB5 S40 phone.** No NetMonitor, no hidden CLI, no JTAG-by-software, no interactive debug monitor. Concretely: [W]

- **Dial codes**: `*#06#` (IMEI), `*#0000#` (firmware/RM), `*#0010#` (firmware content label — reveals operator branding), `*#7780#`/`*#7370#` (factory resets). The long folklore code lists are DCT3-era leftovers; most do nothing on S40.
- **NetMonitor** was real on DCT3 (activated by FBUS command — LogoManager, gnokii `--netmonitor`), already software-locked on DCT4 (byte-patch only), and **gone on BB5**: the MCUSW RSA signature blocks the byte-patch route, and no activation method is attested anywhere.
- **The actual service channel is FBUS/Phonet** over the USB cable (our phone: Phonet data interfaces, FBUS2-over-Phonet framing; see the real-phone-filesystem research for the wire format). What it exposes on S40: filesystem access including hidden/system areas, LCD framebuffer dumps (screenshot service), hardware self-tests (service tools invoke SelfTest/ADC/display/keyboard test in LOCAL/TEST mode), product-profile read/write, PM/ASK/RPL service data, and the flash loader itself. Service tools converse as a dedicated bus peer (device `0x10`), and flashed phones come up in TEST mode until restored to Normal.
- **How Nokia debugged it**: compile-time kernel trace hooks ("permanent trace hooks inserted in the operating system kernel", NRC paper, AADEBUG 2003) and a kernel coredump facility (`KERNEL_COREDUMP_BINARY/TEXT`, "Core dump follows" — the strings are in our firmware). Neither is exposed on retail units; no public tool pulls a core dump from an S40 phone.

## 6. Extending the system

On **real hardware**, deepest-to-shallowest:

1. **Java (the sanctioned route)** — MIDlet suites; AMS/JSR implementations live in the firmware. Everything the platform "adds" post-factory (games, apps) is this.
2. **Product-profile flags (the "OS crack")** — flipping PP lines (e.g. 48→2 on S40v5) over the FBUS service channel enables dormant firmware features like background/minimized Java apps (`Nokia-MIDlet-no-exit: true` in the JAD). Not code modification: feature flags.
3. **Resource "cooking"** — PPM (strings/fonts/startup graphics/animations/ringtones via TEXT/ANIM/TONE blocks) and CNT (factory content, FAT16) are unsigned and freely reflashable; this is the entire "cooked firmware" culture. MCUSW is RSA-signed and effectively unpatchable — a documented attempt to change even the `*#0000#` version string produced a phone that no longer boots.
4. **Reflash** — whole partitions of official images via Phoenix/JAF/Infinity BEST (dead-USB or FBUS); this is how variants and firmware updates work. No BB5-S40 MCUSW patching scene ever existed.
5. **Native code, the real way** — the s40homebrew project proved the only route to native ARM/Thumb execution on stock S40: an `Image.getRGB` integer-overflow bug chain (S40 2nd–6th ed — the 2700c is in the vulnerable range) escapes the KVM, after which native code runs *on the launcher's own OS task* (no new tasks/threads; must pump messages), calling firmware services directly — ports of Doom/TyrQuake/Gnuboy and even a Linux takeover on a 6303 exist. A PC Bridge installs native debugging over PC Suite. This is a bug chain, not a sanctioned loader — and it is the current state of the art.
6. **Takeover-grade remote attack** — Security Explorations (2008) demonstrated full S40 device takeover through J2ME vulnerabilities (including SMS-only auto-deploy of a Java backdoor with a command shell); SMS-o-Death (2011) showed mass DoS via flash SMS in the lower stack. Neither is a modding route, but they confirm where the soft surfaces are: the Java VM and the message parsers.

In **nemu**, the hardware-level barriers are gone by design: patched MCUSW images can be flashed and run at will (no RSA check to fail — the secure gateway is HLE'd, as all three predecessor emulators do), and the whole task/ISI layer is live-inspectable (task tables, signals, message routes — the structures lori47 decoded are the same ones nemu boots). Emulator-side services (USB Phonet, OBEX, screenshot, virtual filesystem) are how tooling reaches the phone, and adding emulated hardware extends the platform in ways the real phone never allowed.

## Sources

Primary reverse-engineering documentation (emulator projects):

- lori47/nokia-series40-emulator — `docs/reports/rm561-boot-attempt.md` (~4000-line boot research on **this exact phone/firmware**: BSE, boot tags, timers/signals, task/object tables, MTC phases, DSP mailbox, shutdown registry) and companion reports
- thorstenduval/Taurus — `docs/` (kernel.md, firmware.md, boot.md, device-probe.md): X3-00, same OS one release later (ICPR91), incl. the ISA+DYNSW ELF-libraries partition
- androettop/c3emu — C3-00 (BCM21351/Nucleus PLUS): nucleus.rs, isi.rs, seccall.rs, layout.rs
- s40homebrew/s40 — the KVM `Image.getRGB` native-homebrew chain, native SDK constraints, PC Bridge
- emgfc/qembian, fluffleswaffles/rapuyama-linux — the NOS/ISASW modem stack shared with BB5 Symbian phones

Public documentation: gammu/gnokii protocol docs (FBUS/Phonet, NetMonitor), oFono/libisi-derived ISI resource maps, Security Explorations 2008 press materials + CVE-2008-3553, Mulliner et al. USENIX Sec 2011 (SMS-o-Death), Metz & Lencevicius AADEBUG 2003 (Nokia kernel trace hooks), gtrxac.fi wiki (secret codes, flashing, S40 content dumping), Infinity BEST manual.

Local evidence (reproducible): `firmware/rm561/…` (07.15→09.98 containers, strings, TOC), `.private/2700/old-7.15`, Orange Euro3 variant files, the FBUS filesystem index of the real phone ([2026-12-27-real-phone-filesystem.md](2026-12-27-real-phone-filesystem.md)), and nemu's own boot traces ([bringup/rm561-boot-log.md](../bringup/rm561-boot-log.md)).
