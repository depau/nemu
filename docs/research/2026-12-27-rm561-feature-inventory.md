# What a Nokia 2700 classic could do that nemu cannot yet (RM-561)

Firmware 09.98, 2026-12-27. An inventory and a plan to decide on. Nothing is implemented.

Tags: \[H\] seen by running the firmware, or documented; \[M\] read in the firmware at the address given, or a single source; \[I\] inference. **"Probe"** means a throwaway copy of nemu, outside the repository, with small extra device models and the unmodified firmware (section 9). Addresses are virtual unless they start with 0x08 or 0x20; code is Thumb.

Internet, Bluetooth and USB have reports of their own ([internet](2026-12-27-rm561-internet.md), [Bluetooth](2026-12-27-rm561-bluetooth.md), `2026-12-27-rm561-usb.md`). Here they appear only as dependencies.

## 1. Summary

> **Know this before you decide**
>
> - **New Android permissions**, one for each feature: microphone (recorder, calls), camera, exact alarms and notifications (alarms while nemu is closed), internet (calls, messages between phones). Sound, memory card, headset, battery, clock and screenshots need **none**.
> - **Emergency calls.** With a network model the phone will offer them, but nemu cannot reach an emergency service. It must refuse those numbers and say so on the screen.
> - **Data loss.** The phone writes to its memory card. If Android kills nemu during a write, the card's file system can be damaged, as when a real card is pulled out. The plan gives the phone a card image of its own, never your folders.
> - **A battery level taken from the host can switch the phone off**, which loses unsaved text. The plan stops above that level.
> - **An alarm while nemu is closed** means that nemu starts the phone by itself, with your saved state.

**The surprise: most of the media functions are close.** Each item below was shown with an unmodified firmware in the probe \[H, probe\]:

| Function | What was seen |
|---|---|
| **Sound** | the start-up tune, AAC ringing tones, MP3, Snake III's sound and the alarm come out as clean PCM |
| **Alarm note** | "Alarm! 12:36, Snooze, Stop". It was missing only because the tune could not start |
| **Memory card** | the phone lists a card, shows a JPEG, plays an MP3, and **starts Java games from it without installing**. Two free games were played |
| **Voice recorder** | records from a microphone buffer. A 440 Hz test tone came back as 440 Hz from the AMR file in flash |
| **FM radio** | opens, asks for the headset, then offers to search for stations |
| **Clock** | moving the saved clock forward moves the phone's date and time |
| **Contacts** | "Create backup" writes them to the card as vCards in a ZIP file |

**Recommended first step: sound** (section 6, step 1). It is already next in the order (architecture.md, section 7), needs no permission, and the alarm, music, games, recorder and radio screens build on it. The memory card is second.

**Expensive:** calls and messages, which wait for the synthetic cell of the internet report. The camera is the worst bargain: it also needs a tuning record that the firmware package does not contain.

## 2. The inventory

Cost is relative: **S** a few registers or host code only, **M** one device model, **L** several parts or open protocol questions, **XL** needs the synthetic cell. It covers what is left to do for that row once its dependency exists.

| Function | Today | Firmware needs | Depends on | Android permission | Cost |
|---|---|---|---|---|---|
| Ringing tones, tunes, alerts | silent | DSP answers to 0x30, 0x32, 0x34, 0x3B, 0x3F, 0x51 | - | none | **M** |
| Key tones | decoded, silent | nothing more; nemu makes the tone | host sound output | none | S |
| Game sound | silent | as tunes | sound | none | in sound |
| Music player | opens, empty | as tunes, plus the playing position | sound; card for own music | none | S |
| Memory card | no card | MMC controller, card, DMA, detect pin | - | none | **M** |
| Install Java apps and games | built-in ones only | nothing more | card | none | S |
| Pictures, themes, video | built-in only | nothing more; theme and video files not tried | card | none | S |
| Alarm | beeps; no note | tune playback | sound | none | in sound |
| Alarm while nemu is closed | no | normal start shortly before | alarm, clock, test SIM | exact alarm, notifications | M |
| Date and time from the host | stands still while closed | nothing: AVILMA registers 3 and 4 | - | none | **S** |
| Screenshots | no | nothing | - | none | **S** |
| Battery level from the host | follows the host, or by hand | - | - | none | done |
| Charging | follows the host, or by hand | - | a calibration that the factory writes | none | done, see 3.9 |
| Headset | no | AVILMA status bit 7 and interrupt bit 7 | sound, to be useful | none | **S** |
| Voice recorder | records the host's microphone | - | sound | microphone | done, see 3.4 |
| FM radio | "Select" does nothing | tuner at I2C 0x22, headset | headset; a source of sound | none; internet for web radio | S to M |
| Contacts and calendar to the host | no | nothing more | card, or USB, or Bluetooth | none for files; contacts or calendar for a direct link | S |
| Contacts and calendar from the host | no | backup trailer, or USB or Bluetooth | as above | as above | M |
| Operator name, signal bars | "No SIM card" | SIM and cell | test SIM, cell | none | XL, shared |
| SMS | writes, cannot send | SMS over the cell | cell | none inside nemu; internet between phones | L after the cell |
| Calls | flight mode | call control and a speech channel over the cell | cell, sound, microphone | microphone, internet | L after the cell |
| MMS | composes, cannot send | packet data and a message centre | cell, packet data, SMS | internet between phones | L after SMS |
| Camera, video recorder | photos and videos with sound work, see 3.13; was: "Camera on standby" | sensor, camera interface, **tuning record** | a record from a real phone | camera | done |

Not listed because they are only software and already open: calculator, stopwatch, countdown timer, notes, to-do list, calendar, profiles, equaliser, themes \[H for the menus; not all were used\]. Vibration is already decoded in `dsp.rs`; only the Android side is left.

## 3. Findings by function

### 3.1 Sound

**Where the work is done.** The ARM decodes and mixes everything: AAC, MP3, MIDI, AMR, game sound. The DSP only plays finished samples from a ring and says how far it is. [Taurus](https://github.com/thorstenduval/Taurus) found this on the X3-00 (`docs/kernel.md`, `src/boot/hle_dsp.cpp`, GPL-3.0-or-later, so its code may be used). **The same messages work on the 2700** \[H, probe\]:

| To the DSP, resource 0xF3 | Meaning | Answer |
|---|---|---|
| 0x30 | start; the boot already sends it, unanswered | 0x31: places and sizes of four buffers (0xF011F81A reads no fifth) |
| 0x32 | open (2) or close (0) | 0x33 |
| 0x34 | samples written: buffer, position, number of blocks | 0x35 with the position, **when they have been played** |
| 0x36 | wants microphone samples | 0x37 with the position |
| 0x3B, 0x3D | connect, disconnect | 0x3C, 0x3E |
| 0x3F, 0x51 | stream settings, effects | 0x40, 0x52 |

- Music is 48 kHz stereo, in blocks of 0x780 bytes (5 ms): 240 left samples, then 240 right, 24 bits in 32.
- Taurus also sends message 0x6A of resource 0x0B after each 0x35. Here it made no difference \[H, probe\].
- The answer 0x31 is longer than 14 bytes, so the DSP needs long messages: section 3.4 of the internet report. **Both features share this piece.**
- The playing position comes from the table at 0x08000000, which nemu writes empty today. Read at 0xF045404A and 0xF04540A8 \[M\]: a version (5 is the highest used; 0 allows only number 0), the number of entries, then 8 bytes for each: number << 16, and the value itself. With numbers 2 to 8 set to milliseconds, the player's time runs \[H, probe\]. Without them it shows a wrong time but plays.

**Is it fast enough on Android?** Load of the emulated CPU, idle time taken out \[H, probe\]:

| Activity | Million instructions per second |
|---|---|
| Home screen | 2 |
| Voice recorder | 33 |
| MP3, 192 kbit/s stereo | 82 |
| AAC ringing tone | 116 |
| Snake III without and with sound | 122 to 136, 124 to 139 |

[jit.md](../jit.md) gives 135 for gameplay on a Pixel 9 Pro with the interpreter. So MP3 should fit there, AAC and games are at the limit, and slower devices will stutter until the JIT exists \[I\]. The answer 0x35 sets the pace in the phone's time, so a slow emulator gives gaps, never wrong notes.

**Host:** an output stream, no permission. While nemu is in the background, Android needs a foreground service of type `mediaPlayback` and a notification.

### 3.2 Memory card

- **Controller:** PA 0x20032700, line 139 (0x8B), with the registers of TI's OMAP MMC block as in Linux's [omap.c](https://github.com/torvalds/linux/blob/v6.6/drivers/mmc/host/omap.c), one every 4 bytes: +0x00 command, +0x04 and +0x08 argument, +0x10 status, +0x14 interrupt enable, +0x20 data, +0x24 and +0x28 block size and count, +0x40 to +0x5C response \[M, 0xF0184C70 to 0xF0185BF0; H, probe\]. Linux's file is GPL-2.0-only: use the facts, do not copy it.
- **Detection:** pin 0x2E of GPIO bank 1, high = card in (0xF0185B7C) \[H, probe\]. The firmware listens for changes (0xF0185B50). A card inserted while the phone ran appeared in Gallery; after taking it out the phone went on without an error \[H, probe\]. So the app can change files by taking the card out and putting it back.
- **DMA:** a one-shot channel with 0x20032720 as source or target. `dma.rs` serves only Bluetooth and the display today.
- **Card:** a 64 MB image with a partition table and FAT16 was accepted. It answered CMD0, 2, 3, 7, 8, 9, 13, 16, 17, 18, 24, 25 and ACMD6, 23, 41, 42. Cards over 2 GB and FAT32 were not tried.
- The phone writes to the card at every start. It made the folders `nokia_unprocessed_images_` and, later, `Backup files`.

**Host:** no permission. Keep the image in the app's storage; add and take out files with Android's file picker. Do not show a live folder of the host to the phone: that needs an invented file system, and the phone may delete your files. Other apps could later see the card through a content provider, as planned for the cable screen.

**Save:** the image changes separately from the flash, so it needs its own safe writing, like `nor.bin`.

### 3.3 Java apps and games

A JAR on the card shows its own name and icon in Gallery, and "Open" starts it. Tried with [Wall Kick](https://github.com/agneay/j2me-100-games) (MIT) and [2048 for J2ME](https://github.com/jsmucr/2048-for-J2ME) \[H, probe\]. No JAD, no signature and no install step was needed.

- An app may ask for permission before it uses files or the network. That is the phone's own dialog.
- Most games of the time were sold. nemu ships none, as with firmware.
- Moving an app into the phone's own Apps menu was not tried.

### 3.4 Voice recorder and microphone

- The firmware asks with 0x36 for buffer 3 and encodes AMR itself. One block is 20 ms: 160 samples, 16 bit, 8 kHz, one channel \[H, probe\].
- Without an answer it waits at 00:00, as nemu did at first \[H\].
- **Built 2026-12-28:** `RapMachine::wants_microphone` and `RapMachine::hear`, 8 kHz and one channel. A tone of 440 Hz into the recorder is 439.9 Hz when the phone plays its file, which has frames of 12.2 kbit/s \[H\]. The phone listens only while it records, not while the recorder is open or paused.
- On a computer nemu uses the default microphone in that time. Sound that comes late makes one gap and is late by that from then on.
- **Host:** `RECORD_AUDIO`, asked for only when the phone first wants samples. If refused, give silence, so the recorder still runs. Android allows the microphone only while the app is in use, or in a foreground service of type `microphone`.
- Video recording uses it, too, see [rm561-camera.md](2026-12-27-rm561-camera.md).

### 3.5 Headset

- AVILMA status register 0x16, **bit 7** = headset in, bit 6 = its button (0xF02A5412), with interrupt bits 7 and 6 (0xF02A5494, 0xF02A54A4) \[M\]. The names match Retu's "head" and "hook" in QEMU's [cbus.c](https://github.com/qemu/qemu/blob/v8.0.0/hw/misc/cbus.c). This also names two interrupts the [end-key report](2026-12-27-rm561-endkey.md) left open.
- With bit 7 set and its interrupt raised, the radio stopped asking for a headset \[H, probe\].
- Pin 0x2C belongs to the same driver (0xF011C6FC). nemu reads it as low; what a real phone reads is unknown.
- **Host:** Android tells an app about headphones without a permission. Sound follows Android's own routing.

### 3.6 FM radio

- **Tuner:** the Bluetooth chip's second half, at I2C address **0x22**, with the registers of Linux's [radio-bcm2048.c](https://github.com/torvalds/linux/blob/v4.19/drivers/staging/media/bcm2048/radio-bcm2048.c) (GPL-2.0-only: facts only) \[H, probe\].
- It writes 0x5BCC to registers 0x0A and 0x0B, which is 87.5 MHz above a base of 64 MHz, then 1 to register 0x09. Bit 0 of register 0x12 must then report "tuned". Its interrupt is pin 0x3D, active low (0xF013E8C2).
- With that, the radio opened at 87.50 MHz, "Stereo", and offered to search \[H, probe\].
- **Built 2026-12-28** (`tuner.rs`). The search begins 100 kHz above each station and goes upwards (register 0x07 = 0xE2, mode 2) until the tuner reports that it has found nothing (bits 0 and 1 of register 0x12 together; 07.80 waits for ever if bit 0 is missing); then "Saved stations: 4". RDS is off until the user chooses "RDS on" in the radio's settings; then the name shows after a second \[M\]. A call that comes in switches the radio off (register 0x00).
- **The volume** was not found: neither the DSP, the amplifier at 0x60 nor CBUS hears of the volume keys while the radio plays. Message 0x1B to the DSP has it, but comes only when the way of the sound changes.
- **Sound does not pass through the ARM.** Register 5 is set to 0x1C, which Linux calls the chip's own analog outputs \[M\]. nemu must play the station itself.
- **Host:** Android gives apps no FM tuner. A "station" can be a music file or a web stream, chosen for each frequency. The first needs no permission, the second needs `INTERNET`. The rest is honest silence or noise.

### 3.7 Alarms

- The alarm clock works in the running phone once sound works (section 1).
- **While nemu is closed:** AVILMA register 5, saved in `rtc.bin`, holds the time as hours and minutes; minute 61 means none. The app can read it when it saves, and set an alarm in Android a little earlier. Then it starts the phone, which rings by itself.
- The start stops at "Start up phone without SIM card?" until a key is pressed \[H\]. **The alarm does not ring over that question** \[H, probe\]: a start with the alarm due after 71 seconds stayed silent past the time. The built-in test SIM removes the question (internet report), so this feature needs it.
- A start with "alarm" as the reason exists in the firmware (bit 1 of boot tag 0x0D, state 3; the names are those of oFono's [mtc.h](https://github.com/DynamicDevices/ofono/blob/master/drivers/isimodem/mtc.h)) \[M\]. In the probe the firmware reset 0.7 s after such a start, so the plan uses a normal one.
- **Host:** `USE_EXACT_ALARM` for alarm clock and calendar apps, or `SCHEDULE_EXACT_ALARM`, which Android 14 [denies until the user allows it](https://developer.android.com/about/versions/14/changes/schedule-exact-alarms); `POST_NOTIFICATIONS`; to light the screen, `USE_FULL_SCREEN_INTENT`, which the Play Store [takes away](https://source.android.com/docs/core/permissions/fsi-limits) from apps that are not for calls or alarms; `RECEIVE_BOOT_COMPLETED` to survive a restart of the device.
- **Unknown:** whether calendar reminders use register 5 as well.

### 3.8 Date and time

- The saved clock is AVILMA's registers 3 to 6. Adding 3 days, 4 hours and 10 minutes to `rtc.bin` gave 16:44, 28-12-2010 after the next start, instead of 12:34, 25-12-2010 \[H, probe\]. The firmware adds the days to its own date.
- So at each start nemu can add the time since the last save. Two limits: the firmware refuses day 255 and up (`cbus.rs`), so stop at 254; and two runs from one state then differ, so tests must keep the old behaviour.
- **The first setting** of the date is a form that only the user or a network can fill. The firmware has `nitzApplication`, for time sent by the network \[M\]; that needs the cell.
- If the emulator runs slower than the phone, the clock falls behind while it runs. Correcting it then would mean writing the registers under the firmware; not planned.

### 3.9 Battery and charger

**Level** \[H, probe\], ADC channel 8 of AVILMA:

| Value | Voltage by the model's formula | Bars |
|---|---|---|
| 440 and less | 3.73 V | 1, red |
| 450, 460 | 3.76 to 3.78 V | 2 |
| 470, 480 | 3.81 to 3.83 V | 3 |
| 490 and more | 3.86 V | 4 |

- A change while the phone runs shows up slowly; it was visible after less than 3 minutes.
- **Built 2026-12-27** as `RapMachine::set_battery`. Exact steps when the phone starts with that value \[H\]: 1 bar up to 442, 2 from 444, 3 from 462, 4 from 482. A change shows after 2 to 3 minutes, down as well as up. In 15 minutes at 441, and also at 370, the phone neither warned nor made a sound.
- Below 3.3 V the phone switches off ([profile](../../models/rm561.kdl)). Keep the host's level inside 440 to 506.

**Charger, built 2026-12-28** as `RapMachine::set_charger` \[H\]: "Charging", then the bars in the status line run; with a full battery, after a
minute, "Battery full. Save energy and remove charger from wall socket."; without the charger the bars stand still again. In steps \[M\]:

| Step | What the firmware looks at |
|---|---|
| plugged in | AVILMA status bit 12, interrupt bit 1 (0xF01649F8) |
| may it charge? | **was there a calibration at the start** (0xF01623C0, flag at 0xD803BA00). If not: "Charger not supported". This was the unknown measurement |
| temperature | charges from 0 to 60 degrees, waits outside of that (0xF0163664) |
| kind of charger | ADC channel 3, `12.98 * input - 90` mV: up to 4.6 V none, up to 5.25 V USB, up to 9.55 V without much ripple one of Nokia's, else "not supported" (0xF0162832, 0xF01621CE) |
| what it can give | BETTY measures the current of the battery, with the pulses in register 4 on and off: register 8 bit 6 = on, bit 7 = begin, register 0x0C = quarters of a second, register 0x0D = the result in steps of 0.803 mA for each quarter, into the battery = positive, interrupt bit 7 = done (0xF01659D0) |
| full | above 4 V, less than 102 mA for 12 s, a tenth of the battery's capacity (0xF016396C) |
| charge again | below 4.05 V (0xF0163828) |

- **The calibration** is item 0 of group 7 in the permanent settings, 4 bytes: offset and factor of the ADC (0xF0165C3C). The factory writes it. nemu
  saves the firmware's own default, `00 00 33 8C`, so nothing else changes. The firmware reads it early in the start, before nemu can write it,
  so **a phone charges from the start after that**. Until then nemu does not tell it about a charger, and tells the user.
- nemu's charger has 5.7 V and 350 mA, 50 mA from 4.1 V on \[chosen\]. With one, a full battery has 4.15 V. It counts as full until the host's battery is below
  95 percent, or the phone would charge again and again.
- With the charger in before the start, the phone starts as usual and then says "Charging". A picture of a phone that is off while it charges does not exist, because nemu starts it with the power key.

**By hand**, for tinkering \[H\]. Set while the phone runs, unless it says otherwise:

| What | What the phone does |
|---|---|
| 3.3 to 3.73 V | 1 red bar, no warning in 15 minutes |
| below 3.3 V | switches itself off within 20 s; does not start, but does with a higher voltage. What is saved stays |
| 5.2 V | 4 bars |
| -40 to 100 degrees | nothing, without a charger; it also starts |
| signal of -110 dBm | 1 bar |
| -113 dBm | no network; it comes back within 20 s after the signal |

**Host:** Android reports level and charging without a permission.

### 3.10 Screenshots

Host only: the frame is already in the app. Save it with `MediaStore`, which needs no permission for own pictures from Android 10 on, nemu's minimum. The phone's own screen reading service (resource 0x0E) needs USB and adds nothing here. A screenshot can show private messages; share only when asked.

### 3.11 Contacts and calendar

| Way | Direction | State |
|---|---|---|
| **"Create backup" to the card** | phone to host | works for contacts and calendar \[H, probe\]. `Backup files/Backup000.NBF` is a ZIP; each contact is a vCard, for example `predefhiddenfolder/backup/WIP/32/contacts/1.vcf`. How entries of the calendar look was not seen |
| **"Restore backup"** | host to phone | the phone accepts its own file and lists its content \[H, probe\]. It refuses an edited one: "File corrupted". After the ZIP come 110 more bytes; the last 16 look like a checksum, but are not the MD5 of any first part of the file |
| A `.vcf` or `.vcs` on the card | host to phone | shown as an unknown file, does not open \[H, probe\] |
| PC Suite protocols | both | need the USB cable |
| Bluetooth object push | both, one card at a time | needs the Bluetooth bridge |
| A message with a card in it | host to phone | needs SMS |

- With "Messages" also marked, the backup did not finish within 10 minutes of phone time; perhaps it waits for the SIM \[I\].
- Whether a restore adds or replaces was not checked. **Treat it as replacing.**
- **Host:** the file picker needs no permission. Reading the host's address book needs `READ_CONTACTS`, and it would copy private data into a phone image that is not encrypted by nemu. Prefer files that the user picks.

### 3.12 Operator name, SMS, calls, MMS

All need the test SIM and the synthetic cell (internet report, steps 1 and 2). The servers for calls (0x01) and SMS (0x02), and the layers CC and MM, run on the ARM, so nemu plays the network and not the phone's part.

| | What it adds to the cell | Host |
|---|---|---|
| **Operator name, bars** | almost nothing: the network sends a name | a text field |
| **SMS** | short messages on the signalling channel; a message centre number, which the built-in SIM may lack \[I\] | a delivery rule: to yourself, to a list in nemu, or to another nemu |
| **Calls** | call control, a speech channel, ringing. Real phones code speech in the DSP \[I\], so nemu can pass plain samples and needs no codec towards the phone | microphone, speaker, a foreground service, and a connection |
| **MMS** | packet data, then a message centre inside nemu that speaks the MMS format over `http`, and an SMS to announce each message | as SMS, with pictures |

**Between whom?** Three answers, cheapest first:

1. **Inside nemu:** a number that echoes, one that reads out the time, messages to yourself. No permission. Shows that it works.
2. **Two nemu instances:** needs `INTERNET` even in the same home network. The devices find each other by address or by a code. No server for a local network; across the internet one is needed to connect them, and somebody has to run it.
3. **A VoIP provider:** needs an account and its password in nemu, and a SIP library, which was not looked into. Calls to real numbers cost money.

djr's DCT3 emulator does calls, SMS and WAP on a synthetic cell. Its licence is GPL-2.0-only: read it for behaviour, do not copy.

**Leave out:** using the host's own SIM for calls and SMS. It needs Android's most sensitive permissions, the Play Store restricts them, and a program on the emulated phone could then cost you money.

### 3.13 Camera

> **It works now**, for photos and silent videos: [rm561-camera.md](2026-12-27-rm561-camera.md). What follows is from before.

- The sensor is an SMIA module: address 0x10 with 16-bit registers. The firmware reads 0x0000 (model), 0x0002 (revision), 0x0003 (maker), 0x1008 and 0x100A (0xF0403474), which are the names in Linux's [smiapp driver](https://github.com/torvalds/linux/blob/v5.4/drivers/media/i2c/smiapp/smiapp-reg-defs.h) \[H, probe\].
- Pictures come through a camera interface at PA 0x20020700, DMA request 8, data at +0x1C (table at 0xF0EC3368) \[M for the table, I for the name\]. No known register map was found.
- **The obstacle:** the firmware then looks for a tuning record for this module, by a name made from those numbers (0xF02E049E, 0xF04031BC), in group 0x163 of its permanent settings \[M\]. nemu's flash has only an empty default. Without a record it stops asking. The record is probably written in the factory \[I\]; none was found in the three flash files.
- So the camera needs a dump of a real phone's settings, a sensor model, an unknown interface, and raw sensor data made from Android's finished pictures. All for 2 megapixels.
- **A cheaper way to pictures:** take one with Android's camera app and put it on the memory card. No camera permission is needed, because the camera app takes the picture.

## 4. Servers that no longer exist

| In the phone | State | Could nemu replace it? |
|---|---|---|
| Ovi Store | [closed in 2015](https://en.wikipedia.org/wiki/Ovi_(Nokia)) | no. Java from the card does the job |
| Ovi Share, "Upload to web" | Ovi Share [ended in 2012](https://techcrunch.com/2012/03/05/nokia-discontinues-ovi-share-service-users-have-until-march-30-to-retrieve-content) | not worth it |
| Ovi Mail, later Nokia Mail | [ended in March 2015](https://en.wikipedia.org/wiki/Ovi_(Nokia)) | no; other providers want modern encryption |
| Ovi contact and calendar sync | gone \[I\] | a sync server would be possible; backup files are simpler |
| Life tools | paid text service for a few countries, gone \[I\] | no; the key stays on the home screen of this variant |
| My Nokia | sends a text to Nokia, gone \[I\] | nemu's network must swallow it |
| Operator pages, WAP, MMS centre | belonged to the operator; 2G networks are closing | yes, inside nemu, for MMS |
| Opera Mini | [reported working](https://antcating.github.io/2026/11/23/getting-old-java-phones-online-again.html) in November 2026 | not needed |

FM radio needs no server, but no Android app can receive it either.

## 5. What depends on what

```mermaid
flowchart TD
  LONG[Long messages from the DSP] --> SND[Sound]
  LONG --> CELL[Synthetic cell]
  PINS[GPIO bank 1: more pins, stored edges] --> CARD[Memory card]
  PINS --> FM[FM radio]
  DMA[DMA for more devices] --> CARD
  DMA --> CAM[Camera]
  SND --> TONES[Ringing tones, alarm note, game sound]
  SND --> MIC[Recorder]
  CARD --> JAVA[Own Java games]
  CARD --> MUSIC[Own music, pictures]
  SND --> MUSIC
  CARD --> EXPORT[Contacts to the host]
  HEAD[Headset bit] --> FM
  CLOCK[Clock follows the host] --> ACLOSED[Alarm while closed]
  TONES --> ACLOSED
  SIM[Test SIM] --> ACLOSED
  SIM --> CELL
  CELL --> NAME[Operator name]
  CELL --> SMS[SMS]
  CELL --> CALL[Calls]
  MIC --> CALL
  CELL --> GPRS[Packet data]
  GPRS --> MMS[MMS]
  SMS --> MMS
  RECORD[Tuning record of a real phone] --> CAM
  SHOT[Screenshots]
  BATT[Battery level]
```

**Shared groundwork, worth doing well once:**

1. Long DSP messages: sound and the cell.
2. GPIO bank 1 beyond the key columns: card, headset, tuner. A pin's interrupt must be stored until the firmware clears it at 0x20031DA0. With plain levels the tuner's interrupt came again and again until the firmware reset \[H, probe\].
3. Host sound in both directions: tunes, tones, recorder, calls.
4. A card image: games, music, pictures, contacts, and later the USB cable's mass storage.

## 6. Recommended path

Each step shows something and can be the last one.

| | Step | Visible result | Core | Android |
|---|---|---|---|---|
| 1 | **Sound** | the start-up tune, ringing tones, key tones, Snake III with sound, "Alarm!" on the screen | long messages; answers of 3.1; position table; samples as an event | output stream, volume, mute switch; pauses with the phone |
| 2 | **Small host things** | right time after a break, screenshot button, battery bars like the host | clock catch-up as an option of the caller; ADC value as input | share and save, battery value, elapsed time |
| 3 | **Memory card** | your own game and MP3 on the phone | MMC controller, card, DMA, pin 0x2E | card image, add and take out files, safe saving |
| 4 | **Headset and recorder** | a voice memo with your voice | status bits; answer 0x37; samples as an input event | headphone detection; **microphone permission** at first use |
| 5 | **Contacts out** | a contact in the host's address book, through a vCard file | none | read the backup from the card image, share the vCards |
| 6 | **Alarm while closed** | nemu wakes and the phone rings | test SIM (internet report, step 1) | **exact alarm and notification permissions**, foreground service |
| 7 | **FM radio** (optional) | the radio plays a file or stream of yours | tuner registers, pin 0x3D | station list; `INTERNET` only for streams |
| 8 | After the cell exists: **operator name, SMS inside nemu, a call to an echo number** | "nemu" on the home screen, a message arrives | network side of SMS and calls | notification for messages |
| 9 | **Two nemu phones** | they call each other | none | **`INTERNET`**; how they find each other needs a decision |

Steps 1 to 5 need nothing from the internet, Bluetooth or USB work. Core stays free of I/O: samples, card image, clock and battery are inputs and outputs of the machine, and recorded input must be part of a replay.

**Checks to keep from the probe:** the start-up tune is 3.99 s long without a jump between samples; a 523 Hz MP3 comes out at 523 Hz; a 440 Hz microphone tone is 440 Hz in the AMR file.

## 7. Ranked list

**Cheap and pleasing**

1. Sound
2. Memory card with own games and music
3. Clock that follows the host
4. Screenshots
5. Battery level
6. Voice recorder

**Shares groundwork, so cheap at the right moment**

7. Headset, with the recorder
8. Contacts as files, after the card
9. Alarm while closed, after sound and the test SIM
10. FM radio, after headset; pleasing only with something to hear
11. Operator name, with the cell
12. SMS inside nemu, then calls, then two phones, after the cell

**Later, or only if you miss it**

13. Charging picture (done)
14. Contacts from the host: easier over USB or Bluetooth, unless the backup's checksum is found
15. MMS: large, and only between nemu phones

**Leave out**

- **Camera**, until a real phone's tuning record is available. The host's camera app plus the card gives pictures today's way.
- Calls and SMS over the host's SIM.
- Ovi Store, Ovi Share, Ovi Mail, Life tools, My Nokia.
- Folders of the host as a live memory card.

## 8. Open questions

| Question | Cheapest probe |
|---|---|
| How is the backup's checksum made? | find the code that writes the 110 bytes; its start contains the text "Nokia 2700 classic" |
| Does a restore replace contacts? | two contacts, restore a file with one, look |
| Do FAT32 and cards over 2 GB work? | another image; CMD8 is already sent |
| Does the radio search end, and how does it store stations? | let the tuner report two frequencies |
| Do calendar reminders use AVILMA register 5? | make one and read the register after saving |
| Does the alarm ring after an unattended start with the test SIM? | that start, with an alarm one minute away |
| What happens if the card is taken out during a write? | change pin 0x2E during a backup |
| Is there a camera tuning record on the user's phone? | only with a dump of its flash or settings; needs his decision, since such a dump also contains identity data |
| Does playback keep up on slower Android devices? | step 1, with the speed ring |

**Decisions for the user**

1. Is the order of section 6 right, with sound first and the memory card second?
2. Should the clock follow the host by default? Proposed: yes in the app, no in the test example.
3. May nemu start the phone by itself for an alarm?
4. FM radio: skip it, or give it your files and streams?

## 9. How the probe was done

- A copy of the crates at `c0d520e` with 577 changed lines, thrown away since. No file of the repository was changed except this report, and no real phone was touched.
- It started from a copy of the saved state with the synthetic DRM key, as every run of nemu today.
- Added: DSP audio answers after Taurus, an OMAP MMC controller with an SD card, tuner registers, a camera that only answers, and switches for status bits, ADC values and pins.
- **Limits:** the devices answer at once or after guessed times. Values that were only accepted are not proven to be those of a real phone. The microphone was a computed tone. Sound was checked in WAV files by its frequency, not by ear.

New addresses for `rm561.kdl`, if the steps are approved:

| Part | Where | Evidence |
|---|---|---|
| MMC controller | PA 0x20032700, line 139, DMA requests 0x0A and 0x0B | \[H, probe\] |
| Card detect | GPIO bank 1, pin 0x2E, high = card | \[H, probe\] |
| FM tuner | I2C 0x22, interrupt pin 0x3D, active low | \[H, probe\] |
| Headset, its button | AVILMA 0x16 bits 7 and 6, interrupts 7 and 6 | bit 7 \[H, probe\], bit 6 \[M\] |
| Charger | AVILMA 0x16 bit 12, interrupt 1, and a calibration, see 3.9 | \[H\] |
| Interrupt clear of GPIO bank 1 | PA 0x20031DA0 | \[H, probe\] |
| Buffers of the DSP | its 1 MB at PA 0x19F00000, which the DSP addresses as 0x09F00000 | \[H, probe\] |
| Camera sensor | I2C 0x10, SMIA, 16-bit registers | \[H, probe\] |
| Camera interface | PA 0x20020700, DMA request 8 | \[I\] |

## 10. References

- nemu: [boot log](../bringup/rm561-boot-log.md), [profile](../../models/rm561.kdl), [internet report](2026-12-27-rm561-internet.md), [Bluetooth report](2026-12-27-rm561-bluetooth.md), [real phone's files](2026-12-27-real-phone-filesystem.md).
- [Taurus](https://github.com/thorstenduval/Taurus) at e5adaa1, GPL-3.0-or-later.
- Android: [foreground service types](https://developer.android.com/develop/background-work/services/fg-service-types), [exact alarms](https://developer.android.com/about/versions/14/changes/schedule-exact-alarms), [full-screen notifications](https://source.android.com/docs/core/permissions/fsi-limits).
- Test content: [j2me-100-games](https://github.com/agneay/j2me-100-games), [2048 for J2ME](https://github.com/jsmucr/2048-for-J2ME).
