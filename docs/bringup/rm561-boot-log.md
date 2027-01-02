# RM-561 boot log

What the retail v09.98 `mcusw` does in nemu, from observed runs. Newest attempt
first. Evidence tags as in [phones-as-data.md](../phones-as-data.md).

Reproduce with `cargo run --release --example nemu-boot-rm561` (needs your own
`rm561__09.98.mcusw`, with the `.ppm_mh` and `.image_mh_blac` files beside it; pass
the path of the `.mcusw` if it is not in `firmware/`). It goes on from the state that the
last run left in `target/`; the first line it prints says where. Delete that directory for a
first boot, which is what the entries before "settings survive" describe.

## 2027-01-02: the DSP says when it has room

**Result:** the DSP raises line 21 when it has taken back buffers, or when a full ring has room again. The 5300 needs
it; see its [notes](../re/rm146-notes.md). Nothing else changes on the 2700 \[H\].

- **The reference is new:** with a limit of 13000000000, the `java` run ends with state hash d598ea88e9eabddc instead of
  3d9e06148caf979d. All pictures of the run are the same.
- The phone now waits a little longer for the DSP once, and the tool took that for a stall. It now reports one only after
  2 s of the phone's time.

## 2027-01-02: a headset can be pulled out

**Result:** the sign of a headset goes away when it is pulled out, on 7.15, 9.98 and the 5130 \[H\].

- **Cause:** the phone notices that from the switch in the socket, pin 0x2C, and Nemu left that pin low, as if a plug were
  always in. So every start also looked for a headset, which a phone with an empty socket does not do.
- **The reference is new:** the `java` run ends with state hash 4a47c752d16f35bb instead of
  000071060cafb87c.

## 2027-01-02: 7.15 sees a headset

**Result:** 7.15 shows the sign of a headset when one is plugged in, as 7.80 and later did before \[H\].

- **Cause:** at its start the firmware asks the headset socket what is in it, and Nemu did not report that nobody answered.
  7.15 waits for that before it watches the socket; see `accessory.rs`. The report goes through an interrupt that the CPU
  raises for itself, which was missing as well; see `dsp.rs`.
- **The reference is new:** the `java` run ends with state hash 000071060cafb87c instead of
  f70cfda48a00a4b1, because the firmware is done with the socket sooner.

## 2026-12-27 (night): videos

**Result:** the phone records videos and plays them, both without sound \[H\]. Before, "Stop" never ended a recording.

- **Cause:** a video has its speech encoded and decoded by the DSP, resource 0xE8, and that did not answer. Nemu's
  DSP now gives silence. See [rm561-camera.md](../research/2026-12-27-rm561-camera.md).
- The reference run does not change.

## 2026-12-27 (night): the camera takes photos

**Result:** the phone's own camera application shows what the camera of the device sees, and saves photos \[H\]. How:
[rm561-camera.md](../research/2026-12-27-rm561-camera.md). Before, it said "Camera on standby".

- A phone that exists gets the tuning record at its next start, and has its camera from then on.
- **The reference is new:** the `java` run ends with state hash f70cfda48a00a4b1 instead of
  1968f004f05bc71c, because the firmware finds the sensor at its start and the record is in its flash.
- **The reference run** in all entries here is a first boot with a limit of 10700000000: delete
  `target/rm561__09.98-state-synthetic-drm-key-java`, then
  `cargo run --release --example nemu-boot-rm561 -- <mcusw> 10700000000 java`. Another limit or a saved state gives
  another hash; the example now says both behind it.

## 2026-12-27 (night): PC Suite synchronises

**Result:** Nokia PC Suite 7.1.180 on Windows XP stays connected, runs its automatic
synchronisation to the end, and the Nokia Phone Browser shows the phone's folders \[H\]. Before, the
phone reset itself with reason 13 about 30 s after the cable was in.

- **Cause:** PC Suite starts a SyncML session by itself. The firmware then asks its own information
  server for the IMEI and the versions, and asserts if the version of the hardware is missing
  (0xF0845B4E). The factory writes it to settings group 4, item 9.
- **Now** Nemu asks for it at every start and has the firmware save the profile's `hardware-version`
  if there is none. A phone that exists gets it at its next start and loses nothing.
- **The `java` run** ends with state hash 1968f004f05bc71c, because the version is in its flash.

What else the information server (resource 0x1B) can be asked for, by the bit in the question
\[H\]. Nothing in this table stops the phone: the only code found that asserts on an answer of
this server is the one above, and it wants blocks 0x41, 0x48 and 0x49 \[M\].

| Question | Bit | Block | Answer |
|---|---|---|---|
| `07` | 0x1 | 0x48 | version of the program |
| | 0x2 | 0x49 | version of the hardware |
| | 0x4 | 0x4A | empty; written like 0x49, meaning unknown |
| | 0x8, 0x10 | 0x4B, 0x4C | missing |
| | 0x80 | 0x57 | SEIKO, the display |
| | 0x100 | 0x58 | version of the content |
| | 0x20, 0x40, 0x200 | | no answer seen |
| `0B` | 0x1, 0x80 | 0x4D, 0x59 | serial numbers, Nemu's own |
| | 0x2 | 0x4E | empty: product code |
| | 0x4 to 0x20 | 0x50, 0x4F, 0x51, 0x52 | empty: four more production codes |
| | 0x100, 0x800 | 0x5C, 0x53 | empty, meaning unknown |

## 2026-12-27 (night): the interrupt mask counts

**Result:** a phone no longer restarts itself, or stops answering, when an interrupt comes at a bad
moment. Before, every critical section of the firmware that calls another one was open from there on.

- **The register:** +0x88 masks once more, +0x8C once less, +0x90 is the count \[M\], see `intc.rs`. The
  entry of 2026-12-26 below calls it one bit, which is wrong.
- **How it showed:** a file copied over the cable got stuck while the processor speed changed. malloc
  found a free block of size 0 (0xF045209C), and the firmware reset the phone with reason 0x16. Three
  starts that always failed now copy to the end \[H\].
- **The reference is new:** the `java` run ends with state hash daba839c75b81b64 instead of
  688fcfad783b8399, because interrupts come at other moments. Snake III starts as before.

## 2026-12-27 (night): a GSM network

**Result:** the phone registers in a network that lives inside Nemu. The home screen shows its name,
"Nemu" by default, and full signal bars. The network connects to nothing.

> **To know (user):** calls and text messages fail. Emergency calls do too, and the phone does
> not even try to send them. The firmware's text is only "Error in connection", so the app has to
> say that Nemu places no emergency calls.

```sh
cargo run --release --example nemu-boot-rm561 -- <mcusw> 12500000000 network
```

- **A refused call** shows "Check network services". A text message needs a message centre number
  first; with one it stays in the Outbox, marked as failed.
- **Checked** \[H\]: a new and a used phone, 600 s idle without a second registration, flight mode on and
  off, switching off (the phone signs off) and the next start.
- **No cost at idle:** 1.1 million instructions per second, as without a network.
- **The time** comes from the network only if the user switches "Auto-update of time" on.
- Without a network nothing changes: the `java` run has the same state hash as before.

Details: [internet report](../research/2026-12-27-rm561-internet.md), sections 15 and 16.

## 2026-12-27 (night): the USB cable

**Result:** another computer can take the phone over USB/IP or usbredir. The phone asks "Select
USB mode:" as with a real cable, and all it does over USB is its own firmware's work.

> **To know (user):** neither protocol has a password or encryption. Whoever reaches the port can
> use the phone and its files, as with a real cable. The example listens on 127.0.0.1 only.

```sh
cargo run --release --example nemu-boot-rm561 -- <mcusw> 300000000000 usb
```

At the home screen it puts the cable in and prints what to type on the other side. Seen with a
Linux 7.3.9 guest in QEMU \[H\]:

| What | Way | Result |
|---|---|---|
| PC Suite mode: gammu reads the version and the clock, lists the card | usbredir on UHCI; USB/IP | works before the phone's question is answered |
| 200 KB to the card and back | both | identical, 40 KB/s back |
| Data storage: mount the card, copy 200 KB, read it 10 times | usbredir on XHCI | identical, about 1.3 MB/s; `fsck.vfat` finds nothing wrong |
| another USB mode chosen on the phone | usbredir | the guest sees the old device go and the new one come, on the same connection |
| the same | USB/IP | the connection ends, as the protocol has nothing for this; attach again (only tested without the firmware) |
| cable out, and in 4 s later | usbredir | both sides notice |

- **DMA:** the driver sets up 2 bytes more than it sends (0xF01A6082), so the DMA controller must
  never report the end. When it did, now and then a channel was freed twice and a read of the card
  over USB stood still for 30 s.
- **Not tried:** Windows, PC Suite itself, MTP with this version.
- **Without a cable** nothing changes: the `java` run has the same state hash as before.

## 2026-12-27 (evening): the clock after a pause, and the next alarm

**Result:** the host can move the clock of a running phone forward and ask when the next alarm is
due. Both go to the firmware's own time server, resource 0x19. A phone can be saved at any moment
without losing its date. Details and limits are in the
[clock report](../research/2026-12-27-rm561-clock-advance.md).

- **Alarms:** one that the clock passes is skipped and named. A phone that goes on 2 minutes
  before it rings by itself.
- Without a call from the host nothing changes: the `java` run has the same state hash as before.

## 2026-12-27 (evening): a memory card

**Result:** the phone reads and writes a memory card, notices when it goes in or out while it
runs, and formats it. The card is a raw image that the host opens. Nemu makes new ones as empty
FAT32 cards, sparse, so 4 GB take a few KB.

```sh
cargo run --release --example nemu-boot-rm561 -- <mcusw> 8800000000 card
```

`card` makes `target/rm561-card.img` if it is not there and adds a folder "A" to it, through the
Gallery. Any other raw image can take its place. Seen in runs \[H\]:

| What | Result |
|---|---|
| new cards of 64 MB, 2 GB (both by byte address) and 4 GB (by block) | "MEMORY CARD" is the first entry of the Gallery |
| folder made in the Gallery | on the image; `fsck.vfat` finds nothing wrong |
| JPEG put on the image with `mcopy` | thumbnail and picture |
| card out while its picture is open | "Memory card removed", the entry goes away |
| another card in, 0.2 s to 9 s later | the entry comes back, with the other card's files |
| Options > "Format mem. card" | new partition at block 32, FAT32, named "Memory card" |
| read-only card | files are shown; "Rename" and "Format" are grey; a new folder silently does not appear |

- **Written at once:** the phone's blocks go to the image in its order, and nothing is kept
  back. If Nemu is killed in the middle, the card is as after pulling the battery.
- **Hidden folder:** on a card it can write to, the phone makes `nokia_unprocessed_images_`.
- **Erasing:** the firmware writes only to cards that can erase (0xF018510E). It did not erase in
  these runs; its own format writes zeros.
- **Speed:** a transfer takes no realistic time.
- **Without a card** nothing changes: the `java` run has the same state hash as before.

## 2026-12-27 (afternoon): an identity of its own, and a SIM

**Result:** the phone gets its IMEI, Bluetooth address and serial numbers from the host, and can
start with the fake SIM that the firmware contains. How both were found is in the
[internet report](../research/2026-12-27-rm561-internet.md), sections 12 and 13. All runs have the
synthetic DRM key.

> **To know (user), nothing blocks:**
>
> - The first start with the SIM deletes the phone's call log. The machine starts without a SIM
>   unless the host asks for it.
> - "My Nokia" opens by itself at the start with a SIM, until the user dismisses it once.

```sh
cargo run --release --example nemu-boot-rm561 -- <mcusw> 10500000000 sim
```

`sim` has a state directory and frames of its own. The other scripts start without a SIM, as
before, so their keys still fit. The example's identity never changes. Seen with it \[H\]:

| Phone | Start | Home screen | `*#06#` |
|---|---|---|---|
| new | no question about the SIM; date and time, then "My Nokia" | yes | 004400001409174 |
| the same, second start | no question, no "My Nokia" | yes | the same |
| used without a SIM and without an IMEI before this | no question; "My Nokia" once | yes, not restricted | the same |
| that one with another identity | no question | yes | the new IMEI |

- **Bluetooth:** the firmware writes the address to the chip with 0xFC01, instead of
  00:02:5B:00:A5:A5.
- **Serial numbers:** nemu reads them at every start (resource 0x1B) and has the firmware save them
  if they differ. On the second start it found them and wrote nothing.
- **SIM:** the server for cards accepts the 6th try on a used phone, at 284 M, and the 12th on a
  new one, at 427 M.
- **Without an identity** the request for the IMEI fails and the firmware takes its own default.
  A new and a used phone start normally, with and without the SIM; none is restricted.
- **Random numbers:** secure-ROM service 0x0A, asked once at the start for the seed of `rand`, now
  gives numbers from 32 bytes of the host. The example's are fixed.
- **`java`:** the screens are the same as without an identity, byte for byte, except those of
  the running game. There only the food and the plants lie elsewhere. The state hash is new.

## 2026-12-27 (noon): the first Java game runs

**Result: yes, a Java game is reachable.** Snake III, one of the games in the phone's own
content image, starts from Menu > Apps. > Games, shows its splash screen and its menu, and can
be played: the arrow keys turn the snake, and it dies at the wall. No model changed for this.
That was the last unchecked emulator line of M2. As before, all runs have the
synthetic DRM key, and the frames say so.

> **To know (user), nothing blocks:**
>
> - The game is silent. It gave the DSP no order at all, not even for a tone.
> - "nemu fake DRMkey" is needed for the boot, as before. The game asked for no DRM key.

### The way there

```sh
cargo run --release --example nemu-boot-rm561 -- <mcusw> 13000000000 java
```

With `java` the example presses other keys (`JAVA_KEYS`) and keeps its state in a directory of
its own, `target/rm561__09.98-state-synthetic-drm-key-java/`. The run without `java` is as it
was. The frames are `target/rm561-java-<screen>.ppm`:

| Key at | Screen, saved before the key | Key |
|---|---|---|
| 6000 M | `menu`, on Messaging (5) | down |
| 6200 M | `menu-life-tools` (8) | down |
| 6400 M | `menu-apps`, "Apps." (10), in a fourth row | centre |
| 6800 M | `applications`: Games, 589 kB; Collection, 1.4 MB | centre |
| 7300 M | `games`: Nokia.mobi, Rally 3D, Snake III, Sudoku | down |
| 7500 M | `games-rally-3d` | down |
| 7700 M | `games-snake` | centre, "Open" |
| 8300 M | `snake-splash`; before it, "Opening Snake III" with a progress bar | centre |
| 8800 M | `snake-menu`: New game, High scores, Settings, Instructions | centre |
| 9100 M | `snake-new-game`: Classic, Custom, Adventure, Join game | centre |
| 9400 M | `snake-player`: 1 player, 2 players | centre |
| 10300 M | `snake-play`, the snake goes right | up |
| 10600 M | `snake-up`, it goes up | right |
| end | `frame`, the snake has hit the wall | |

The keys before 6000 M are those of the entries below. Without a key the splash screen goes away
by itself. The snake ignores a key during the countdown, and one for the direction it already
has or for the opposite one; the first tries did only that.

The game draws about 19 frames in a second of the phone's time.

### That it is Java

Three things seen in the runs \[M\]:

1. **The bytecode interpreter runs.** Its handlers are at 0xF0DA883C to 0xF0DAE018, and each
   ends with `BXJ`, for example 0xF0DAB510: load a local variable, push it, `bxj r5` to the
   next. They ran at least 212,000 times while the game started, and not once in 200 M
   instructions in the Games list. The VM is not the game's alone: its entry, 0xF0DAB344, also
   runs during the boot and at some keys in the main menu. What for was not read.
2. **The firmware reads the game's JAR**, `snake3d_X1.jar`: all 556 sectors of it, at 0x2718A18
   to 0x275F1B7 in the flash. Its manifest says MIDP-2.0, CLDC-1.1 and names the class
   `GameMIDlet`. The Games list itself reads both JARs in full, too.
3. **The game saves records.** After the first run there are seven new files
   `snake3d_X1_*.rms` beside the JAR, for the settings and high scores, among others.

`BXJ` is a plain `BX` in nemu, as on a CPU without Jazelle. The firmware also sets Jazelle up,
through CP14 (0xF0DAB128, 0xF0DAB134). nemu skips these accesses with a warning, and the
handlers in software do the work.

### No new hardware

| | During the game |
|---|---|
| registers | one more than in the menus: writes to the trace port, 0x20178000, from the Games list on |
| secure ROM | only service 0x12 with PA_CRYPT, for item 0x65, variant 0x25 |
| DSP | an alive poll in longer runs; the last tone is that of the key "Open" |

The PA_CRYPT calls come from 0xF03F29EE and are the ones known from the boot: nemu gives them
nothing, and the caller works with an empty digest. From "Open" on there are 33 in the first run
and 16 in the second. A traced session had 39 from the Games list to the game's menu, all for
this item; none asked for the DRM key, item 0xF. The JAR is not encrypted; it unpacks without
errors.

### The content area

Reading the files back needed the format of the content area. It settles the question in the
[report on firmware formats](../research/2026-12-26-firmware-formats.md), section 6.3: the
area is a sector store \[M, all files read\]. But its blocks are 128 KB, with 252 slots, not
64 KB with 126.

| Folder | Content |
|---|---|
| `/predefjava/predefgames` | `rally3d_X1`, `snake3d_X1` (.jad, .jar), `sudoku.nfl`, a bookmark |
| `/predefjava/predefcollections` | `ovish_MR2`, `wocl_APW`, `search_MR1`, `conv_APW`, `mynokia_MR2`, `ovistore_ovistore15` |

Sudoku is not Java but a Flash Lite file.

### Runs

- A first boot with `java`, and a second run from its state. Both end in the wall, with no fault
  and no reset. A first boot takes about four minutes.
- The run without `java`, before and after this change: a first boot to 11500 M, and one from a
  saved state to 8800 M. All frames, both state files and the whole log are the same, byte for
  byte.
- The reads, the bytecode counts and the PA_CRYPT items come from a throwaway tracer, which is
  not in the repository.

### Open

- Sound in games. Whether Snake III has any, or has it off, was not looked into.
- Rally 3D, Sudoku and the programs in "Collection" were not started.
- Eating, points, Bluetooth games and leaving the game from the menu were not tried.
- The signature in the JAD: the firmware checks it, see
  [the note on signed games](../research/2027-01-01-rm561-signed-games.md).

### Transcript

From the first boot with `java`. Program counters, frame paths, releases and logs are left out.

```text
first boot, no state in: target/rm561__09.98-state-synthetic-drm-key-java
  ...
  icount 6800063878  Key(11) down
  icount 7300063878  Key(16) down
  icount 7500063878  Key(16) down
  icount 7700063878  Key(11) down
  ...
  stop: clean run, icount limit reached
  pc 0xF044B72A (Thumb, Flash), icount 13000062400
  IRQs delivered 2182, INTC pending None, timer-44 load 0x56
  secure-ROM calls (HLE): 394
  I2C transfers: 81
  DSP messages: 72
  tones and vibration: 11
  LCD: 88761600 bytes of pixels
  registers touched: 246
```

## 2026-12-27 (before noon): key tones and vibration are logged

**Result:** every key press in the menus makes the firmware order a tone, and turning up the
ringing volume makes it drive the vibra motor. The example lists both at the end, with level
and duration. nemu makes no sound. Two gaps on the way are closed: a tune no longer crashes
the firmware, and the alarm of the clock chip works. As before, all runs have the synthetic
DRM key.

> **To know (user), nothing blocks:** ringing tones and other tunes are still silent and not in
> the list. They are not orders but samples, and nemu's DSP takes none. The alarm wakes the
> phone and it beeps, but no alarm note appears on the display. See "Open".

### The way to the hardware

Both go over the message link to the DSP, to resource 0xF3 \[M, and seen in runs\]. The
amplifier on the I2C bus has no part in it: nothing is written to it after 600 M. Nor do the
power chips: the writes to BETTY 5 and 9 at each key are the display's light.

| | Tone | Vibra motor |
|---|---|---|
| Built at | 0xF02AFAC8, sent at 0xF02B2800 | 0xF0119E20 |
| Sender object | 0x49, the "ISA AUDIO SERVER" (0xF012AEAC) | 0x35 |
| Message | 0x00 | 0x24, with one block 0x0E |
| Content | flags, level, four frequencies, 8 bytes not read | on, signed level |
| Off | all 0 | level 0 |

- A frequency is in 1/4 Hz: 0xF02AFA94 and 0xF02B28B6 multiply by 4 and stop at 16000 \[M\].
  That the value before is in Hz is \[I\], but 988 and 1397 Hz are the notes B5 and F6.
- The level of a tone is 0x2013 in every run, from a table at 0xF0DF897A. Its unit is unknown.
- The motor's level is 327.67 for each percent (0xF0119E04) \[M\]. One pulse is 100 % for 40 ms to
  start it, 47 % to keep it going, and -100 % for 5 ms to stop it (0xF0119F5C, 0xF0119EB0).
- Which chip drives the motor after the DSP is not visible from here. That it is AVILMA, as in
  the service manual, still fits.

### What the user interface reaches

| Action | Order |
|---|---|
| any key in the menus | 900 Hz, 100 ms |
| "Accept" at the SIM question | 900 Hz, then 988 Hz, 100 ms each |
| "Save", or a profile that is activated | 1397 Hz, 250 ms |
| activating the profile "Silent" | no 1397 Hz tone |
| Profiles > General > Personalise > Ringing volume, right key | motor: pulses of 255 ms, three in a row every 500 ms, until the next key |
| there, "Vibrating alert" off and on again | only the key tone |
| there, another "Ringing tone" | only the key tone; the choices after "Nokia tune" are menus |
| Organiser > Alarm clock, when the time comes | 1397 Hz, 250 ms |

Keys pressed on the home screen before about 4590 M (19.5 s) give no tone; then one comes,
once. The greeting of a real phone lasts about as long, so the start-up tune may hold the
audio until then \[I\].

### A tune crashed the firmware

The ringing volume plays a sample of the ringing tone. In the first run that ended in a data
abort at 0xF0454070, FAR 0xFF004000, the end of the IRAM.

This also settles its size. The firmware maps the 16 KB that boot tag 5 gives it, and the DSP's
rings fill the last 2 KB of them. nemu had 1 MB there until 2026-12-27, from the time when the boot
info lay in it. With 16 KB the reference run ends in the same state, 688fcfad783b8399, so nothing
used the rest \[H\].

A tune is samples in memory shared with the DSP. To find the place, 0xF045404A looks for a
number in a table at the start of the IRAM: a version, the number of entries, 8 bytes for each
\[M\]. The DSP has to write it. nemu's did not, so the firmware took old exception vectors for
it, with 0xF018 entries. The DSP now writes an empty table when it starts. "Not found" is an
answer the firmware takes (0xF04540A4) \[M\]; it goes on, and the vibration starts.

### The alarm

The alarm clock writes hours and minutes to register 5 of AVILMA. When the clock gets there,
the chip raises bit 5 of its interrupt status, as in Linux's driver for Retu \[H\]. nemu now
does. In the test, with 12:36 set at 12:35, the firmware acknowledges it, sets the
register back to "none", turns the display on and beeps.

### Runs

`KEYS` in the example has 13 more keys, from 11700 M on. They open Personalise and turn up the
volume, without saving:

```sh
cargo run --release --example nemu-boot-rm561 -- <mcusw> 15000000000
```

No regression: a first boot to 11500 M and a second run to 8800 M give the same frames, byte
for byte, as the commit before. Run 2 goes straight to the home screen, as it should.

### Open

- Tunes. The table's entries, and how the DSP asks for samples, have to be read first.
- No alarm note. Whether it needs the tune to start was not looked into.
- Other alerts (calendar, messages, calls) were not tried.

### Transcript

From the run to 15000 M, on a saved state. Most tones and pulses are left out.

```text
  tones and vibration: 61
    tone: [900.0] Hz, level 0x2013, 100 ms, icount 1509819479
    tone: [988.0] Hz, level 0x2013, 100 ms, icount 1551166904
    tone: [900.0] Hz, level 0x2013, 100 ms, icount 5623962630
    ...
    tone: [1397.0] Hz, level 0x2013, 250 ms, icount 10722883267
    ...
    tone: [900.0] Hz, level 0x2013, 100 ms, icount 13658872527
    vibra: +100 %, 40 ms, icount 14043493463
    vibra: +47 %, 210 ms, icount 14052951479
    vibra: -100 %, 5 ms, icount 14102308891
    vibra: +100 %, 40 ms, icount 14161084465
    ...
```

## 2026-12-27 (later that morning): settings survive from one run to the next

**Result:** the example saves the phone's flash and clock when it ends, and the next run goes
on from them. In the test, run 1 sets the phone to 25-12-2010, 12:34. Run 2 asks for no date
and time, goes straight to the home screen, and shows 12:34, "Sat 25-12-2010". As before,
both run with the synthetic DRM key, and the frames and the directory's name say so.

> **To know (user), nothing blocks:**
>
> - The state is in `target/rm561__09.98-state-synthetic-drm-key/`. `cargo clean` deletes it.
>   Delete it yourself for a first boot; the menu frames of the entry below need one.
> - The phone's clock stands still between runs. Adding the host's time would be more like a
>   phone, but then two runs from one state would differ. This can be changed later.

### Where "Save" writes

There is no other memory for settings: everything goes to the NOR flash, through the commands
nemu already had \[M, observed\]. After the press of "Save" at 4800 M, only block 0x1DE0000
changes, with 77 programs up to 5400 M. It is one of the 29 blocks at 0x1DC0000 to 0x215FFFF
(PMM, the "user area" of the entries below).

A block starts with 12 bytes, `F0 F0 03 00 FF FF FF CC 00 00 00 00` in the one in use. Then
come records, one after the other \[M, from the dumps\]:

| Offset | Size | Meaning |
|---|---|---|
| 0 | 2 | state: 0x30FF = valid, 0x30CC = replaced; 0x30CF also occurs, on old ones \[I\] |
| 2 | 2 | group |
| 4 | 2 | record in the group |
| 6 | 2 | 0xFFFF |
| 8 | 4 | length of the data |
| 12 | 4 | length with this header |
| 16 | | the data, padded to an even length |

There are 480 valid records after the first boot, each number once. A new version is
appended and the old one marked, so there is no second copy and no checksum in the header.
nemu needs none of this. It only keeps the chip, and the firmware reads its own format.

"Date and time settings" writes group 8:

| Record | Data | Before | After "Save", 01-10-2010 09:00 | After 25-12-2010 12:34 |
|---|---|---|---|---|
| 8.1, 8.2 | time in seconds | 0 | 0x7E90 | 0xB0B8 |
| | date in seconds since 1980 | 0 | 0x39D67E80 | 0x3A468E00 |
| | state at +12: 2 = not set (0xF016E59A) | 2 | 4 | 4 |
| 8.8 | alarm, 0x1A5E0 = none | | 0x1A5E0 | 0x1A5E0 |

### The clock has to survive too

With the flash alone, run 2 still asked for the date and time. That is what a phone does after
its battery was out \[I\]. At the start (0xF016CE36) the firmware compares two things in AVILMA
with record 8.8: the alarm in register 5, and register 6, the clock's calibration. If one
differs, it takes the clock as lost and clears the date (0xF016E548) \[M\]. nemu's registers
started at 0, and "no alarm" is minute 61.

So the state has two files:

| File | Content |
|---|---|
| `nor.bin` | the whole chip, 64 MB, the byte at flash offset n at file offset n: the same as a dump of a real one |
| `rtc.bin` | AVILMA's registers 3 to 6, 16 bits each, little endian; nemu's own format \[I\] |

One fault in the clock's model would have shown with this. At each start and at midnight the
firmware adds the days in register 3 to the date in flash, then writes 0 to them
(0xF016EA9C) \[M\]. nemu ignored that write, so past midnight the date would have moved with
every start. The write now works. A unit test covers it; no run has crossed midnight.

### The two runs

```sh
rm -rf target/rm561__09.98-state-synthetic-drm-key
cargo run --release --example nemu-boot-rm561 -- <mcusw> 11500000000  # run 1
cargo run --release --example nemu-boot-rm561                         # run 2
```

Up to 8800 M run 1 is the default run, and all 17 of its frames are the same, byte for byte,
as in the entry below. After that new keys open "Date & time settings", type the date and the
time, and save. If run 1 has the default limit too, run 2 also goes straight home, but shows
the default date, and 09:00.

| Frame | Run 1 | Run 2 |
|---|---|---|
| `no-sim` | the SIM question | the same; there is still no card |
| `first-date-time` | the form, 01-10-2010, 09:00 | not written: the form does not come |
| `home` | 09:00, Fri 01-10-2010 | **12:34, Sat 25-12-2010** |
| `date-time-form`, `-date`, `-time` | before, after the date, after the time | not reached |
| `frame` | Date and time: 25-12-2010, 12:34 | the same |

Run 2 does not delete the frames of run 1, so an old `first-date-time` may still be there.

The flash, in blocks of 0x20000:

| Between | Blocks changed | Where |
|---|---|---|
| firmware files and the end of run 1 | 216 | settings 0x1DC0000 to 0x215FFFF; content 0x2160000 to 0x21BFFFF, 0x27A0000, 0x2920000 and up; 0x3FC0000 and 0x3FE0000 |
| end of run 1 and end of run 2 | 22 | settings 0x1DE0000; 20 of the content; 0x3FE0000 |

Nothing below 0x1DC0000 changes, so the boot loader, the MCUSW and the PPM stay as they were.
Most of the 216 are the first boot's own work: it formats the settings and the content area.

### Also tried

- Six more boots in a row from the same state. Each reached the home screen with the right
  date. In them the settings block filled up, and the firmware went on in 0x1E00000.
- A run that ends too soon after "Save" (300 M and 400 M; the last write comes after 536 M, 2.3 s). The alarm is
  not written back yet, and the next run asks again. The firmware needs that time; a phone
  that loses power then should do the same \[I\].
- A first boot cut off at 1450 M. The next run shows the form, as it should. The example
  presses "Save" there only if the firmware's clock is in state 2, so its keys fit both cases.

### Open

- The state is written at the end of a run only. A run that is killed saves nothing.
- Other settings (profiles, themes) were not tried. They are in the same flash.
- Run 2 writes about 0.7 MB to the content area again. Why was not read.

### Transcript

```text
going on from: target/rm561__09.98-state-synthetic-drm-key
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount 1500063652  Key(11) down
  icount 5600035107  Key(11) down
  ...
  icount 8500065580  Key(11) down
  stop: clean run, icount limit reached
  pc 0xF044BEAC (Thumb, Flash), icount 8800065580
  IRQs delivered 917, INTC pending None, timer-44 load 0xDF7
  secure-ROM calls (HLE): 46
  I2C transfers: 65
  DSP messages: 82
  LCD: 15382080 bytes of pixels
```

## 2026-12-27 (morning): main menu and settings navigated with the arrow keys

**Result:** from the home screen the example opens the main menu, moves through the grid with
all four arrow keys, opens "Settings", goes down to "Date and time" and opens that. Each step
changes the display as it should. The run ends idle at its new limit of 8800 M, after about
165 s, with no fault and no reset. No model changed; the keys only got names. As before, it
runs with the synthetic DRM key, and the frames say so.

### Which key is which

The matrix was known, the meaning of six keys was not. The firmware has it in two tables:

1. 0xF0177C40 turns a key's index into a code: the first halfword of entry `index` in the
   table at 0xF0E17F96, 20 bytes each \[M\].
2. The handler of AT+CKPD turns a character into the same kind of code (0xF0548170). Its table
   at 0xF0EE0562 has 26 pairs of character and code \[M\]. 3GPP TS 27.007 says which key each
   character stands for \[H\].

| Key | Code | CKPD | Meaning | Seen in a run |
|---|---|---|---|---|
| 0 | 0xE003 | `[` | left selection key | opens "Options" in the menu |
| 1 | 0xE005 | `S` | call key | "No numbers" on the home screen |
| 5 | 0xE00D | `<` | left | menu 9 to 8, 5 to 4 |
| 6 | 0xE007 | `^` | up | menu 8 to 5 |
| 10 | 0xE004 | `]` | right selection key | "Back" and "Exit" |
| 11 | 0xE00C | `M` | middle selection key | "Select", "Menu", "Save" |
| 15 | 0xE00E | `>` | right | menu 5 to 6 |
| 16 | 0xE008 | `V` | down | menu 6 to 9, 4 to 7; lists |

With the twelve digits that is all 20. The end key is not in the matrix; no key has its code,
0xE006.

### The example lost a key

In the first run one "down" had no effect. The fault was in the example, not in the keypad
model: its stall check ran on to the next timer, past the times of both the press and the
release, and then did the two at once at 7259.8 M. The firmware never saw the key. The check
now stops short of the next key. This also explains the press at 4000 M in the entry below:
with the fix, "Save" works there too.

### Frames

The example saves the display before each key as `target/rm561-<screen>.ppm`, and at the end as
`target/rm561-frame.ppm`. All 17 differ.

| Key at | Screen, saved before the key | Key |
|---|---|---|
| 1500 M | `no-sim` | centre |
| 4800 M | `first-date-time` | centre |
| 5600 M | `home` | centre |
| 6000 M | `menu`, on Messaging | right |
| 6200 M | `menu-gallery` | down |
| 6400 M | `menu-media` | left |
| 6600 M | `menu-life-tools` | up |
| 6800 M | `menu-messaging` | left |
| 7000 M | `menu-web` | down |
| 7200 M | `menu-settings` | centre |
| 7500 M | `submenu`, Settings on Profiles | down |
| 7700 M to 8300 M | `submenu-themes`, `-tones`, `-lights`, `-display` | down |
| 8500 M | `submenu-date-time` | centre |
| end | `frame`, Settings > Date and time | |

For the home screen alone, give 5500000000 as the limit. In other runs, from the same state,
these worked too: Settings > Profiles > Silent, the form "Date and time settings", and "Back"
from there to the main menu.

### Open

- The position in the menu's title reads "..." in the first frame and is a number after the
  first arrow key. Without one it was not followed further.
- Long presses and key repeat are not tried.

### Transcript

From the default run, 8800 M instructions. Program counters, frame paths, the keys between and
the logs of calls and packets are left out.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount 5600032700  Key(11) down
  icount 5623532700  Key(11) up
  icount 6000059186  Key(15) down
  icount 6023519146  Key(15) up
  ...
  icount 8500077307  Key(11) down
  icount 8523577307  Key(11) up
  stop: clean run, icount limit reached
  pc 0xF044BEAA (Thumb, Flash), icount 8800047162
  r0-r12: 1 D80AABA8 D800D108 D8D19A00 1D F0EE4D0E F0EE4D2B 0 0 0 0 0 D80AD29C
  sp D8D19A30 lr F044B7B7 cpsr 2000013F sctlr 0009317F
  IRQs delivered 946, INTC pending None, timer-44 load 0x1DF0
  secure-ROM calls (HLE): 351
  I2C transfers: 81
  DSP messages: 84
  LCD: 20220480 bytes of pixels
  registers touched: 245
```

## 2026-12-27 (third night): all 24 service groups done, date and time screen, home screen

> **To confirm or revert (user):** this boot runs with a **synthetic DRM key** that nemu made
> up. The phone's own key is in no firmware file, and without one the firmware resets in
> group 24. The setting is `synthetic-drm-key` in the profile. It is off by default; only the
> boot example turns it on. Content that a real phone encrypted stays unreadable, and what
> the firmware stores under this key is lost if the key changes. Taking it out again: remove
> the opt-in from the example, and the boot stops where the entry below stops.

**Result:** groups 24, NORMAL_UI, and 25, MTC_DEFAULT, complete at 3245.7 M instructions.
The phone shows "Date and time settings". The example presses "Save", and the home screen
follows: "No SIM card", 09:00, Fri 01-10-2010, and the keys "Go to", "Menu" and "Life
tools". This is milestone M1, and past the furthest public result for this phone, lori47's
date and time screen. The run ends idle at its new limit of 5500 M.

### Iterations

| Item | 1 | 2 | 3 | 4 |
|---|---|---|---|---|
| Change | synthetic DRM key | the panel has an ID | key "Save" at 4800 M | AVILMA's clock runs and can be set |
| End | idle, date and time screen | the same | idle, home screen | the same |
| Self-test of the display | fails | passes | passes | passes |
| Clock on the home screen | | | stays at 09:00 | moves |
| Groups done | all 24 | all 24 | all 24 | all 24 |

### The DRM key

The caller has no way to go on without a key \[M\]:

1. 0xF03F2986 returns length 0 if PA_CRYPT is missing, if the call fails, if the status is
   not 1, and if the answer is empty.
2. 0xF0750830 takes 16 bytes or more. For anything less it calls the assert (0xF04CEF3E,
   reset reason 13).
3. Nothing turns this off. The start of service 0xAF calls 0xF07507FC without a condition
   (0xF07565B8).
4. The step after it does tolerate errors: if the database cannot be opened (0xF088E378),
   the firmware sets a flag and goes on.

So an honest failure is not possible here, and the key it is. nemu answers with the 16 ASCII
bytes "nemu fake DRMkey" \[I\]. It answers this one request only: PA_CRYPT, operation 12,
item 0xF, variant 1, 16 bytes. The firmware asks once in each boot.

- The frame that the example writes carries the comment "synthetic DRM key".
- 322 more calls up to 4600 M ask for item 0x65, variant 0x25, and still get nothing. The
  caller (0xF0BA537E) mixes the answer into a digest and works with an empty one \[M\]. Those
  digests are then not bound to the phone.

### The display's self-test

The test (0xF04794A8) passes if the driver has seen a panel. The driver decides that at 38.9 M
(0xF022264C): it sends the commands 0xDA, 0xDB and 0xDC and reads a dummy and one byte for
each. None of the three may be 0, 0xFF or the command itself \[M\]. nemu returned 0.

The real panel of the 2700 is unknown. The driver has a table of 98 at 0xF0E2A160, with
wildcards, and each entry names a start sequence. nemu now returns 0x01, 0x80, 0x52 \[I\]: this
entry has the sequence that an unknown panel gets too, so only the test changes. 0x83 as
the first byte would make the driver poll a status that nemu does not model.

### The clock

The time in the power chip AVILMA always read as 0, so the clock stood still. Three things
were missing:

1. The time. Register 3 holds the day and the second, register 4 the hour and the minute
   (0xF016E950) \[M\], as in Linux's driver for Retu \[H\].
2. An interrupt for each new minute. The clock on the display moves only with it. It is
   status bit 3 of AVILMA, whose interrupt comes in at line 216 (0xF02A7AE6) \[M\].
3. Setting it. "Save" writes hours and minutes to register 5 with bit 15 set (0xF016E9C6)
   \[M\]. Without that the home screen went from 09:00 to 00:01 at the next minute. That
   the chip starts the minute anew at that moment is \[I\].

Without bit 15 register 5 is the alarm. It is not modelled.

### Keys

- "Date and time settings" is up before 3300 M, first in a plain theme; the final theme
  follows between 3900 M and 4400 M. A press at 4000 M had no effect, one at 4800 M works.
  (Corrected in the entry above: the example had lost the press at 4000 M.)
- In a run with a third press, at 5600 M, the main menu opened, with all its icons.
- About 20 s after the last key the firmware saves power: it sends a white frame and turns
  the display off (0x28 and 0x10, at 9514 M). nemu goes on showing that white frame.
- A run to 19400 M with a key at 18950 M: the display comes back and shows 09:01. The DSP's
  alive polls every 32 s are answered, and there is no reset.

### Open

- nemu keeps no time while it is off. The default, 1 October 2010, 09:00, is the firmware's.
- The flash is not saved, so every boot is a first boot.
- No golden frames of a real phone yet to compare with.

No blocker is known. Next is M2.

### Transcript

From the default run, 5500 M instructions. The camera's lines, the Bluetooth patch and most
calls are left out.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  ...
  icount 1500080578  Key(11) down
  icount 1530691394  Key(11) up
  icount 4800052367  Key(11) down
  icount 4830667462  Key(11) up
  stop: clean run, icount limit reached
  pc 0xF044BEAE (Thumb, Flash), icount 5500067462
  r0-r12: 1 D80AABA4 D800D108 D8D19A00 1D F0EE4D0E F0EE4D2B 0 0 0 0 0 D80AD29C
  sp D8D19A30 lr F044B7B7 cpsr A000013F sctlr 0009317F
  IRQs delivered 656, INTC pending None, timer-44 load 0x1B15
  secure-ROM calls (HLE): 351
    service 0x12 r0=30ECDF0C r1=1F r2=000501D0 r3=0 [r2]=83B2662F -> 1 to F0401C43, icount 3003689967
    service 0x12 r0=30ECDF0C r1=1F r2=000501D0 r3=0 [r2]=83B2662F -> 1 to F0401C43, icount 3369060148
    ...
    service 0x12 r0=30ECDF0C r1=1F r2=000501D0 r3=0 [r2]=83B2662F -> 1 to F0401C43, icount 4444006689
  I2C transfers: 81
  Bluetooth packets: 106
  DSP messages: 54
    to DSP  : resource 0x15: 12 FF 00 15 00 06 00 3A 00 C0 01 04, no answer, icount 3245809443
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 00 39 40 02 00 01, no answer, icount 3247753890
    to DSP  : resource 0xF3: 12 7C 00 F3 00 18 06 49 01 00 00 E1 20 13 15 D4 00 00 00 00 00 00 00 00 ... 30 bytes, no answer, icount 4824058616
    to DSP  : resource 0xF3: 12 7C 00 F3 00 18 06 49 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 ... 30 bytes, no answer, icount 4882945402
  CBUS registers used: 52
  LCD: 10368000 bytes of pixels
  recent blocks: F044B732 F044B7B6 F044B728 F044B7BA F044B7B2 F044BEA6
  Flash 0xF0100000+0x1152000: 7712 loads, 0 stores
  Flash 0x00000000+0x4000000: 11279576 loads, 1850541 stores
  Flash 0x30100000+0x1152000: 397029698 loads, 0 stores
  Flash 0x314E0000+0x8A0000: 3217576 loads, 0 stores
  Ram 0x08000000+0x100000: 32576 loads, 11391 stores
  Ram 0x18000000+0x2000000: 3098932898 loads, 749123350 stores
  registers touched: 244
  last frame: target/rm561-frame.ppm
```

## 2026-12-27 (second night): first dialog; 22 of 24 service groups done

**Result:** the phone shows its first dialog, "Start up phone without SIM card?". The
example presses "Accept", and the firmware goes on through groups 19 to 23: NORMAL_ENTRY,
FLIGHT_CHECK, SECURITY, MINIMAL_UI and NORMAL_SERV. While it creates group 24, NORMAL_UI,
the DRM code asserts: it asks the secure ROM for a key that nemu does not have. The run
ends by itself at 3004 M instructions, after 57 s, so the default limit is now 4000 M.

### Iterations

| Item | 1 | 2 | 3 | 4 |
|---|---|---|---|---|
| Change | SIM detect bit, display with DMA, key matrix | key "Accept" at 1500 M | the DSP answers the mode request | small images read in place from NOR |
| End | idle, dialog on the display | idle | reset with reason 3 at 2003.9 M, "Contact service" | assert, reset with reason 13, icount 3003906251 |
| Cause | nobody presses a key | group 20 waits 10 s for the DSP | security self-test: PA_ESN not found | no DRM key |
| Groups done | 0 to 15, 17 | and 19 | and 20 | and 21, 22, 23 |

### Corrections to the entry below

- Service 0x54 was not the one that hung. In the group object, state 5 means "asked" and 2
  means "answered" (0xF0463368, 0xF04639C2) \[M\]; the entry had them the wrong way round.
  Service 0x54 answered at 572 M. The other one, 0xF0, did not.
- Resource 0x08 there is a component manager, CM_CORE_LO (0xF0ED4D08), and 0x16 is CM_UI
  (0xF0ED5650) \[M\]. The security server has nothing to do with it.
- Service 0xF0 is `demo_mode_appl` (0xF10301D0). It reads the state of the SIM (0xF0422110)
  every 100 ms and goes on once that is known \[M\].

### The SIM card

nemu has no SIM card and still has none. What was missing is the way to find that out.

1. The reader is driven by the CPU, not by the DSP: driver 0xF0420394 to 0xF04217B4,
   registers at 0x20036000, lines 0x8F to 0x93 \[M\]. lori47 took its messages for DSP
   messages. The blocks at 0x20030400 to 0x20030600 are UARTs.
2. Bit 13 of AVILMA's status register is the card's switch (0xF0421100) \[M\]. nemu had it
   clear. The driver then goes to sleep and tells nobody, so the state stays "unknown".
3. With the bit set the driver powers the card up at 425 M and at 899 M, waits 2 s for an
   answer each time, and reports "no SIM" at 1370 M. The dialog follows at 1373 M.

That a phone without a card has this bit set is \[I\]. Real ones start without a card, and
in this firmware they could not with the bit clear.

### Display and keys

- The display controller and its DMA channel are modelled, see `lcd.rs`. A frame is 57600
  words, 3 bytes for each pixel, red first. 100 ns for a byte is a guess \[I\].
- The example writes the last frame to `target/rm561-frame.ppm`. To see the dialog, stop the
  run before the key: `... --example nemu-boot-rm561 -- <mcusw> 1450000000`.
- The keys are a 5x4 matrix on GPIO bank 1, see `keypad.rs`. The columns used to read low,
  so all 20 keys looked pressed. Key 11 is the centre key ("Accept"). Key 10 is the right
  selection key ("Reject"), which switches the phone off.
- There is no input from the user. The example has a list of keys and times (`KEYS`).

### Flight mode

Without a SIM card the phone starts in flight mode. The mode server (MTC) asks resource 0xE6
of the DSP to switch the transmitter off: common message 0x15 (0xF044A9B0). It wants 0x16
back, with the same number and 0 = done (0xF044B56A) \[M\]. Without an answer it goes on after
10 s. nemu now answers.

### The table of protected applications was overwritten

Group 21 runs the self-tests again. The security test looked for "PA_ESN" in PASUBTOC and did
not find it, so the phone went to mode 8 and showed "Contact service". The name is in the
flash, at 0x492D4. nemu's copy in SDRAM was full of page table entries.

nemu had copied the small images to 0x18001000, as lori47 does. The firmware puts its own
page tables at 0x18000000 and up, and keeps only the page of the image table out of its
allocator \[M, 0xF010339C and runs with other addresses\]. So the copies could not last.
lori47's "PA_CRYPT not found" in group 24 is most likely the same fault \[I\].

The table now points into the flash (VA 0xC00492C0 and so on), as it already did for DSP0. A
fourth boot tag 8 maps 0x40000 to 0x13FFFF there; that tag is constructed \[I\].

- The security test passes now, and not because of an invented answer: the flash has no NPC
  certificate, and the firmware takes that (-3 from 0xF0401D5E) as nothing to check \[M\].
- Secure-ROM service 0x12 is new, with 10 calls. It runs an application from PASUBTOC; r2 is
  its address in the flash \[M\]. nemu returns 1 and fills nothing.
- The self-test of the display fails (0xF04794A8), probably since the panel gives no ID
  \[I\]. It has no visible effect.
- Group 21 needs 6 s, from 1545 M to 2958 M. What it waits for has not been read.

### Why it stops

1. Service 0xAF of group 24 sets up the DRM database (0xF07507F0) and asks for 16 bytes with
   0xF03F2986, item 0xF \[M\].
2. That calls secure-ROM service 0x12 with PA_CRYPT (flash 0x501D0) at 3003.70 M. The
   application should write a status, an address and a length. nemu fills nothing.
3. The status is 0, so the result has length 0, and 0xF0750834 asserts \[M\].

The 16 bytes are most likely a key made from this phone's own secret \[I\]. nemu does not
invent keys, so this needs a decision and its own slice.

### Next fix

Decide what PA_CRYPT returns. The input is known (a constant at 0xD8012F98, 16 bytes, item
0xF, variant 1), the secret is not. A fixed key that is clearly nemu's own would let the boot
go on, but files encrypted by a real phone could not be read with it. Group 25, MTC_DEFAULT,
is the only one behind this group.

### Transcript

From the default run. The camera's lines, the Bluetooth patch and most calls are left out.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount 1500081604  Key(11) down
  icount 1530691296  Key(11) up
  stop: stall: a full chunk in a tight loop
  pc 0xF029A26A (Thumb, Flash), icount 3003906251
  r0-r12: FFD32D00 2 FFD50000 F029A22B D F0ED5650 D80DA23C 0 0 0 0 0 0
  sp D8CED228 lr F029A23D cpsr 200001FF sctlr 0009317F
  IRQs delivered 542, INTC pending None, timer-44 load 0xF73
  secure-ROM calls (HLE): 23
    service 0x12 r0=30ECDF0C r1=1F r2=0004A040 r3=0 [r2]=83B2662F -> 1 to F040170B, icount 371365045
    service 0x12 r0=30ECDF0C r1=1F r2=0004BEF0 r3=0 [r2]=83B2662F -> 1 to F0401F11, icount 371367942
    service 0x12 r0=30ECDF0C r1=1F r2=0004BEF0 r3=0 [r2]=83B2662F -> 1 to F040204F, icount 371369297
    service 0x12 r0=30ECDF0C r1=1F r2=0004BEF0 r3=0 [r2]=83B2662F -> 1 to F040204F, icount 371370907
    service 0x12 r0=30ECDF0C r1=1F r2=0004F320 r3=0 [r2]=83B2662F -> 1 to F0401775, icount 374663930
    service 0x12 r0=30ECDF0C r1=1F r2=0004F320 r3=0 [r2]=83B2662F -> 1 to F0401775, icount 527926181
    service 0x12 r0=30ECDF0C r1=1F r2=00049460 r3=0 [r2]=83B2662F -> 1 to F04017D9, icount 645516837
    service 0x1B r0=30ECDF8C r1=0 r2=00000001 r3=18E053EC -> 1 to F0401E5B, icount 1545006184
    service 0x12 r0=30ECDF0C r1=1F r2=0004A040 r3=0 [r2]=83B2662F -> 1 to F040170B, icount 1545016651
    service 0x12 r0=30ECDF0C r1=1F r2=000501D0 r3=0 [r2]=83B2662F -> 1 to F0401C43, icount 3003703874
  I2C transfers: 81
  Bluetooth packets: 106
  DSP messages: 50
    to DSP  : resource 0xE6: 12 7C 00 E6 00 3E 06 30 00 1B 00 07 20 08 00 01 00 00 00 00 20 08 01 01 ... 68 bytes, no answer, icount 371537210
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 00 33 01 0D 00 00, no answer, icount 373826195
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 00 3A 00 48 00 18, no answer, icount 374658411
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 06 3A 00 F0 15 01, icount 374687111
    from DSP: resource 0xE6: 12 00 7C E6 00 06 3A 06 00 F0 16 00, icount 374923956
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 06 86 1E 10 00 02, no answer, icount 527956828
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 06 3A 01 F0 15 00, icount 1508926017
    from DSP: resource 0xE6: 12 00 7C E6 00 06 3A 06 01 F0 16 00, icount 1509162855
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 06 37 00 03 00 01, no answer, icount 1511562918
  CBUS registers used: 52
  LCD: 4377600 bytes of pixels
  recent blocks: F029A26A
  Flash 0xF0100000+0x1152000: 7551 loads, 0 stores
  Flash 0x00000000+0x4000000: 8063345 loads, 559874 stores
  Flash 0x30100000+0x1152000: 258353159 loads, 0 stores
  Flash 0x314E0000+0x8A0000: 600933 loads, 0 stores
  Ram 0x08000000+0x100000: 32652 loads, 11331 stores
  Ram 0x18000000+0x2000000: 1635719379 loads, 421601294 stores
  registers touched: 245
```

## 2026-12-27 (evening): PPM and content loaded; 17 of 24 service groups done

**Result:** the data abort is gone. With all three flash files loaded and the PPM
mapped, the firmware starts service groups 0 to 15 and 17, tries the camera, loads the
Bluetooth patch and then sits in its idle loop. It waits for one service of group 19,
NORMAL_ENTRY, which never reports "started". There is no fault and no reset up to
6000 M instructions (25 s). The default run ends at its limit of 2000 M, after 40 s.

### Iterations

| Item | 1 | 2 |
|---|---|---|
| Change | PPM and content image in flash, boot tag 8 for the PPM | a missing I2C acknowledge takes 90 us |
| End | reset with reason 13, pc 0xF029A26A (Thumb), icount 980475386 | idle, pc 0xF044B72A (Thumb), limit 2000 M |
| Cause | the I2C bus stays busy after the camera's missing acknowledge | service 0x54 of resource 0x08 does not start |
| IRQs delivered | 304 | 506 |
| Service groups done | | 0 to 15, 17 |

### What is in the flash

Every record in the three files carries its own flash address \[H\], so the loader just
puts them there. No address had to be chosen.

| File | Records | Flash |
|---|---|---|
| `rm561__09.98.mcusw` | 1232 | boot loader, certificates, MCUSW at 0x140000, DSP0 at 0x1380000 |
| `rm561__09.98.ppm_mh` | 399 | 0x1520000 to 0x1B592C0 |
| `rm561__09.98.image_mh_blac` | 504 | 0x2160000 to 0x2940000 |

- The table of contents at flash 0x40000 agrees \[H\]. Its last entry is "PPM", offset
  0x14E0000 from the table and size 0x8A0000: 0x1520000 to 0x1DC0000. The erase range in
  the PPM file is the same. The content image has no entry.
- The package has three content images. This one goes with product code 0579811 \[H, its
  .vpl\].
- Not in any file, so erased in nemu: the per-phone data at 0x20000 to 0x3FFFF (NPC, HWC,
  R&D, CCC), SUSD at 0xBF000, the user area at 0x1DC0000 to 0x215FFFF, and the chip from
  0x3FC0000.

### How the firmware finds the PPM

It doesn't look. 0xF061FD80 loads the constant 0xF14E0000 \[M\], which is the PPM's place
behind the MCUSW: 0xF0100000 + (0x1520000 - 0x140000). No image-table entry is read for
it, so nemu adds none. The boot loader only has to have the range mapped.

nemu adds a boot tag 8 with size 0x8A0000 and base 0x314E0000. By the firmware's formula
(0xF0103B6A) that is VA 0xF14E0000. The base is constructed, like the MCUSW's 0x30100000,
and whether the real loader uses one tag or two is unknown \[I\]. The tag covers just the
partition, so a read of the gap behind the MCUSW still faults.

**Correction to the entry below:** nothing shows that the content image is wanted at
0xF2120000. That was the PPM's rule carried on; the MCUSW does not hold the address as an
aligned constant. The window at 0xC1000000 already covers the content.

### The camera and the I2C bus

Group 5 (SIM) also starts the camera, which is at I2C address 0x10 and not modelled. The
driver's routine for a missing acknowledge (0xF0481762) sends stop, clears the status bit
and starts the retry. After it returns, the interrupt handler clears the same bit again
(0xF0481840). nemu raised the second one at once, inside the routine, so that clear
removed it. The driver waited forever and the bus stayed busy. At 980 M the headphone
amplifier's driver had tried 30 times (0xF011CB56) and asserted.

On a real bus the address takes 9 clocks. nemu now waits 90 us, for 100 kHz \[I\].
The firmware then tries the camera 26 times between 470.8 M and 526.7 M and goes on
without it.

**Correction:** the entry on the I2C controller says that the firmware gives up after one
retry when the LED driver does not answer, and boots on. It did boot on, but with the bus
blocked.

### Why it stops

1. Task 52 sends "start" (0x82) to group 19 at 572.0 M and waits for the answers (0x83).
2. Its group object at 0xD8AC2684 shows two owners. Resource 0x16 has answered for service
   0xF0 (state 5). Resource 0x08 has not for service 0x54 (state 2) \[M\].
3. Resource 0x08 is the security server: PN_SECURITY in oFono, "SIM Authentication" in
   Wireshark \[H\]. It starts without trouble in group 5.
4. So groups 20 to 25 (FLIGHT_CHECK, SECURITY, MINIMAL_UI, NORMAL_SERV, NORMAL_UI,
   MTC_DEFAULT) never start. The names are in the table at 0xF0ED41D0 \[M\].

What the server waits for is open. Two candidates \[I\]:

- An answer from the SIM. nemu has no SIM card and no model of the reader.
- A dialog on the display, such as "Insert SIM card" or the security code. Nobody could see or
  answer it: the display DMA is not modelled and there is no keypad.

### Next fix

Read the handler of service 0x54 in resource 0x08 to see which of the two it is. The
display DMA is worth having either way, since it would show a dialog.

No decision by the user is needed.

### Transcript

From the default run. The camera's lines, the Bluetooth patch and the registers are left out.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  ...
  icount 1999933873  pc 0xF044B7B2
  icount 2000033873  pc 0xF044B72A
  stop: clean run, icount limit reached
  pc 0xF044B72A (Thumb, Flash), icount 2000033873
  r0-r12: 1 D80AABA4 D800D108 D8D19A00 1D F0EE4D0E F0EE4D2B 0 0 0 0 0 D80AD29C
  sp D8D19A28 lr F044B7BB cpsr A000013F sctlr 0009317F
  IRQs delivered 506, INTC pending None, timer-44 load 0x2CB
  secure-ROM calls (HLE): 13
  I2C transfers: 81
  Bluetooth packets: 106
  DSP messages: 40
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 06 86 1E 10 00 02, no answer, icount 528071047
    to DSP  : resource 0xF0: 12 7C 00 F0 00 06 01 03 00 0E 00 00, no answer, icount 528279181
    to DSP  : resource 0xF0: 12 7C 00 F0 00 06 01 03 00 13 C0 01, no answer, icount 528286353
    to DSP  : resource 0xFD: 12 7C 00 FD 00 04 0A 26 00 06, no answer, icount 528322228
    to DSP  : resource 0xFD: 12 7C 00 FD 00 04 0A 25 00 05, no answer, icount 528329402
  CBUS registers used: 52
  recent blocks: F044B7BA F044B7B2 F044BEA6 F044B7B6 F044B728
  Flash 0xF0100000+0x1152000: 7228 loads, 0 stores
  Flash 0x00000000+0x4000000: 7985274 loads, 469786 stores
  Flash 0x30100000+0x1152000: 161277098 loads, 0 stores
  Flash 0x314E0000+0x8A0000: 357687 loads, 0 stores
  Ram 0x08000000+0x100000: 30885 loads, 10905 stores
  Ram 0x18000000+0x2000000: 1055828643 loads, 265593751 stores
  registers touched: 255
```

## 2026-12-27 (afternoon): self-tests pass, normal mode; stops at the missing PPM image

**Result:** the four pin-loop self-tests pass and the start mode is 1, normal. The
firmware starts its services group by group. Groups 0 and 1 complete; while it creates
group 2 it reads the PPM image (texts and fonts) at VA 0xF14E0000, which is not mapped,
and takes a data abort at icount 224.4 M. This is a new stop, earlier in time than the
idle below but further into the boot.

### Iterations

| Item | 1 | 2 | 3 |
|---|---|---|---|
| Change | pin loops | stall detector waits for the next timer | headphone amplifier at I2C address 0x60 |
| Start mode | 1 | 1 | 1 |
| End | reported as a stall at 122.0 M | idle, limit 4000 M | data abort, pc 0xF061FD84 (Thumb), icount 224417271 |
| Cause | false alarm: 0xF01777A4 waits 500 ms for a keypad scan by timer 36 | the audio task waits forever for the amplifier | PPM not mapped |
| IRQs delivered | 0 | 140 | 29 |
| Service groups done | | 0 | 0, 1 |

### The self-tests

All four use one routine, 0xF04796F2: set an output, wait 50 us, the input must be
high; clear the output, wait 50 us, the input must be low. The return value is 1 if both
hold. The tests differ in how they connect the two \[M\]:

| Test | Output | Input bit | Connection | Counter-check |
|---|---|---|---|---|
| EAR_DATA, 1st half (0xF04797A0) | 0x50 | 16 | AVILMA 0x19 bit 13, with 0x18 bits 5 to 7 = 0 | bit 13 = 0 |
| EAR_DATA, 2nd half (0xF0479862) | 0x4F | 16 | the same bit, with 0x18 bits 5 to 7 = 4 | bit 13 = 0 |
| SIM_CLK (0xF047990C) | 0x51 | 17 | AVILMA 0x0E bit 13, output 0x52 high | bit 13 = 0 |
| SIM_IO_CTRL (0xF04799B0) | 0x51 | 17 | the same | output 0x52 low |
| SLEEP_X (0xF0479A46) | 0x54 | 18 | AVILMA 0x0E bit 13 and BETTY 7 bit 4 | none |

- In a counter-check the input must **not** follow. So a constant pass, or an input that
  reads back the output with the same number, fails the tests. An open input reads low
  \[I\].
- Results: 0 = passed, 6 = the loop is dead, 5 = it follows although it is open.
  SIM_IO_CTRL reports both failures as 6, SLEEP_X as 1. SLEEP_X
  also wants BETTY register 2 bit 7 clear.
- 0x20031CA0 bit n is set before pin 0x4F + n is driven and restored after it. nemu
  drives these pins only while the bit is set \[I\].
- **SLEEP_X depends on the power chips.** With an AVILMA (ID 0x2xx, bit 7 set), or with
  the ID 0x35x in the second chip, the firmware uses BETTY 7 bit 4, otherwise bit 2
  (0xF0479A7A). Our IDs select bit 4. The test is skipped as "4" for two values
  of the ASIC ID.
- The tests also set AVILMA 0x18 bit 4 and 0x1A bits 12 and 13 and clear 0x1C bit 3.
  No check depends on them, so the model ignores them.

All four now return 0. ST_UEM_CBUS_IF and ST_BACKLIGHT still pass and ST_TAHVOINT still
fails, which gives the combined verdict 0xA. 0xF044BA46 leaves the mode alone for 0,
0xA and 0xB. **lori47's switches (AVILMA 0x0E and 0x19, bit 13) are right** but not
complete: the route in 0x18, output 0x52 and BETTY 7 are needed as well.

### How the services start

Task 52 (entry 0xF0B7C320, state at 0xD80AAB10) goes through a list of groups for the
mode, for normal mode at 0xF0ED42A0: 0 to 15, 17 and 19 to 25. Mode 8 has only 0, 1
and 2 \[M, lori47\]. For each group it asks the owners to create their services
(command 0x80), waits for all answers (0x81), starts them (0x82, answer 0x83) and goes
on (0x84). One service that does not answer stops everything after it. The sender is
0xF0463368.

### The amplifier

In iteration 2 the first owner in group 1, CM_AUDIO, never answered. Its init
(0xF011CD6C) reads I2C address 0x60 and then waits for a semaphore (0x47) for good. This
corrects the entry below: the client at 0x60 did not "give up". It hung in mode 8 too,
only nothing showed it.

The chip is a **TPA6130A2 headphone amplifier** \[H\]: the address and the init values
fit the registers in Linux's `tpa6130a2.h` (0xC0 to control, 0xC0 to volume and mute, 3
to output impedance, then 1 = shutdown). The firmware reads register 4, the version, and
wants bits 4 to 7 clear. nemu answers with 2 \[I\]. lori47 took this client for the
keypad light.

I2C targets are now byte registers behind a pointer, for the LED driver as well.

### New DSP messages

Three to resource 0xF3 from the audio service (0x64, 0x1B, 0x30) got no answer, and the
start of group 1 completed without one.

### Why it stops

1. 0xF061FD7C loads the word at 0xF14E0000 and compares it with 0x50504D00 (the bytes
   00 "MPP") or 0x50504D56. The address is a constant in the code (0xF061FEB8).
2. 0xF14E0000 is flash offset 0x1520000 seen through the window of the MCUSW. The boot
   info gives that window the size of the MCUSW, so it ends at 0xF1252000. Above it
   the firmware's page table has only the filler 0x00000072: domain 3, to which the
   domain register (0x14) gives no access. Hence DFSR 0x39, a domain fault. The
   linear window at 0xC1520000 is mapped.
3. The flash is empty there too. The PPM is a file of its own,
   `rm561__09.98.ppm_mh`, and the boot example loads only the `.mcusw`.

### Next fix

Load the PPM file into the flash: 399 records from 0x1520000 to 0x1B592C0. The first
bytes are 00 "MPPV 09.98", as the check wants. Then map it at 0xF14E0000. The
probable way is a type-8 boot tag that reaches beyond the MCUSW; how the real boot
loader lists it is unknown. The content image (0x2160000, at 0xF2120000 by the same
rule) will be next in line.

No decision by the user is needed.

### Stall detector

The boot example takes a tight loop for a stall. With IRQs on it now runs to the expiry
of the next timer before it decides.

### How this maps onto the proposed bus schema

The loops connect a pin of one component to a pin of the same one, under the control of
registers of two others. An `irq`-like single reference cannot say that, so the profile
lists them as text and the wiring stays in Rust.

### Transcript

Parts that match the entry below left out.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  ...
  stop: fault EXCEPTION
  pc 0xF061FD84 (Thumb, Flash), icount 224417271
  exception: DFSR 0x39 IFSR 0x0 FAR 0xF14E0000
  r0-r12: F14E0000 0 50504D00 0 D8D170D8 53494E44 4E455854 D8D170D8 0 0 0 0 53494E44
  sp D8D17094 lr F061FDBB cpsr 6000013F sctlr 0009317F
  IRQs delivered 29, INTC pending None, timer-44 load 0x1EC6
  secure-ROM calls (HLE): 11
  I2C transfers: 21
    0x60 read 00 00 00 00 02 (TPA6130A2), icount 223244869
    0x60 write 04 (TPA6130A2), icount 223274374
    0x60 read 02 (TPA6130A2), icount 223287231
    0x60 write 01 C0 (TPA6130A2), icount 223288864
    0x60 write 02 C0 (TPA6130A2), icount 223295562
    0x60 write 03 03 (TPA6130A2), icount 223317082
    0x60 write 01 01 (TPA6130A2), icount 223324258
    0x60 write 02 00 (TPA6130A2), icount 223331508
    0x60 write 02 (TPA6130A2), icount 223374496
    0x60 read 00 (TPA6130A2), icount 223380485
    0x60 write 02 C0 (TPA6130A2), icount 223382100
    0x60 write 01 00 (TPA6130A2), icount 223426413
  Bluetooth packets: 0
  DSP messages: 11
    to DSP  : resource 0xF3: 12 7C 00 F3 00 08 06 49 00 64 05 06 04 18, no answer, icount 223444630
    to DSP  : resource 0xF3: 12 7C 00 F3 00 9E 06 49 00 1B 00 0D 00 00 00 0C 00 01 00 00 00 00 00 00 ... 164 bytes, no answer, icount 223451811
    to DSP  : resource 0xF3: 12 7C 00 F3 00 06 06 49 00 30 00 00, no answer, icount 223466166
  CBUS registers used: 48
  recent blocks: F061FD84
  Flash 0xF0100000+0x1152000: 6718 loads, 0 stores
  Flash 0x00000000+0x4000000: 1026165 loads, 10141 stores
  Flash 0x30100000+0x1152000: 1226711 loads, 0 stores
  Ram 0x08000000+0x100000: 28047 loads, 9752 stores
  Ram 0x18000000+0x2000000: 40246420 loads, 5796739 stores
  registers touched: 191
```

## 2026-12-27 (noon): the DSP registers; boots to a stable idle in self-test-fail mode

**Result:** device 0x7C registers at icount 123.79 M and the reset at 1353.9 M is
gone. The firmware reaches its idle loop (0xF044B728 to 0xF044BEAE) and stays there
for as long as I ran it, 12000 M instructions or 51 s. It goes no further because it
starts in mode 8, which its own hardware self-test chose.

### Is 0x7C the DSP?

Yes; lori47 is right about that. The code says so without its report \[M\]:

- 0xF04535B8 sends an alive poll to device 0x7C on medium 0x12, and waits for the
  answer on the same medium.
- Medium 0x12 is the link that strings in the firmware call MDI ("MCU MDI ERROR!").
- The setup of that link looks up the image DSP0, has the secure ROM check it, copies
  its first code and starts a processor (0xF0453C30).

A device counts as registered once **any** message with its number as the sender has
come in (0xF04568FA, called for each received message). There is no registration
request. 0xF0456CBC, which the mode server (MTC) asks, reads the table that this fills.

### Iterations

| Item | 1 | 2 | 3 |
|---|---|---|---|
| Change | DSP link: start bit, doorbell, two rings, alive message | none, limit 12000 M | experiment, not kept: finish the LCD DMA |
| End | icount limit 2000 M, idle | icount limit, idle | icount limit 3500 M, idle |
| 0x7C registers at | 123.79 M | same | same |
| IRQs delivered | 238 | 833 | 329 |
| DSP messages | 8 | 10, with one alive poll | not recorded |

### Which registers?

With the DSP model in place, I compared the register counts at 404 M, just after the
Bluetooth init, with those at 2000 M. Only known blocks change: LCD, pins, semaphores, timers 44 and 36, LCD DMA,
trace port, interrupt controller and 0x20036914 (NOR driver). **The DSP is not touched
in that window.** Its setup is at 123.1 M, before Bluetooth, and with a silent DSP
the firmware just waits for line 23.

### The link

All of it is \[M\], from the driver at 0xF0453A02 to 0xF04546D8.

| PA | Meaning |
|---|---|
| 0x20032D18 | write 1: start the DSP |
| 0x20040284 | doorbell to the DSP: 0x01 message sent, 0x04 message taken, 0x10 link line seen |
| 0x20040288 | clear a line: 0x02 = 19, 0x08 = 21, 0x20 = 23 |
| 0x08003800, 0x08003C00 | ring to the DSP, ring from the DSP: a header word and 16 cells of 16 bytes |
| 0x20040304 | written 1 during the setup; meaning unknown |

The low half of a header counts the cells written to that ring, the high half the
cells its owner has read from the other one. Both run from 0 to 31.

1. Secure-ROM service 0x14 checks DSP0. Any result but 1 is a reset, also with
   reason 0x18 (0xF0453D00).
2. The firmware copies 256 bytes from DSP0 + 0x400 to 0x08003F00, halfwords swapped,
   and starts the DSP. The rest of DSP0 is not copied: the DSP must load it itself.
3. Line 23, first time: the firmware rings 0x10.
4. Line 23, second time: it clears the rings and sends the size and the address of the
   shared memory (cell kind 1, 0x18).
5. From then on both sides send ISI messages. Up to 14 bytes fit in a cell. For a
   longer one the cell holds its address, 0x10000000 below the CPU's, and the
   receiver gives the buffer back with a cell of kind 2, 0x19.

nemu runs no DSP code. It plays the DSP's part of these steps, reads both kinds of
message and returns the buffers.

### What the DSP says

| Message | Basis |
|---|---|
| first, without a request: 12 00 7C DA 00 04 00 00 00 00 | that it must speak first \[M\]; the content \[I\] |
| the same, as the answer to an alive poll | medium and resource checked at 0xF04536AE \[M\], objects swapped \[I\] |

- **The DSP must speak first.** The MTC allows 5 s from 177.6 M. The firmware's first
  poll comes at 7703 M, 33 s after the start, and messages to a device that has not
  registered are refused (0xF0456A14). What a real DSP says first is unknown. The
  alive message is the only one whose meaning the code gives.
- Without an answer to the poll the firmware resets with reason 9 (0xF04537E4). The
  poll at 7703 M was answered and nothing followed.
- The delay for each step is 1 ms \[I\].
- Seven other messages get no answer and are marked in the log: resource 0xF2 (0C), 0xE6
  (1B, 0D, 48, F0/15) and 0x15 (7C, 7A). No timeout, error or reset follows in the 51 s.

Early registration also changes the I2C log: at 178.0 M a new client reads address 0x60
twice and gets no acknowledge. It gives up and the boot goes on.

### Corrections to lori47's report

- **0x20036600 is not the DSP mailbox but the USB device controller.** Its registers
  are those of TI's OMAP UDC (Linux's `omap_udc.h`), offset by offset. The interrupt
  handler at 0xF01A7966 confirms the bits: for "setup" (0x04) it selects endpoint 0x40
  and reads 8 bytes, the size of a USB setup packet. Lines 153 and 154 are its
  interrupts. So the ready bit at 0x20036704, added two entries below as "DSP
  mailbox", belongs to USB as well. This also answers the open question about the USB
  controller in the [live probe](../research/2026-12-27-live-2700-probe.md).
- **The ring header need not be 0x55555555.** The loop at 0xF04545BC reads it until two
  reads agree; the constant is only the start value of the comparison.
- Long messages to the DSP are not missing from the ring. They are the cells of
  kind 0, 0x06.

### Why it stops here

1. At 48.1 M the firmware runs its self-tests (table at 0xF0ED6594, loop at
   0xF047675E). The combined verdict at 121.79 M is 0xC, and 0xF044BA6C then sets
   the start mode to 8 \[M\]. lori47 knows this value as "self-test failed" from oFono's
   `mtc.h`.
2. The MTC starts with mode 0 and target 8 (0xD80AAAC3 and next). With that target it
   does not start the normal services \[M, lori47\].
3. After 404 M only periodic work is left: the watchdog kick every 4 s, the DSP poll
   and one white frame for the LCD.

| Self-test | Result | Weight |
|---|---|---|
| ST_EAR_DATA_LOOP, ST_SIM_CLK_LOOP, ST_SIM_IO_CTRL_LOOP | 6 = failed | 0xC, each is enough for mode 8 |
| ST_SLEEP_X_LOOP | 1 = failed | 0xC |
| ST_UEM_CBUS_IF | passed, thanks to the chip IDs of AVILMA and BETTY | 0xC |
| ST_BACKLIGHT | passed | 0xA |
| ST_TAHVOINT | 1 = failed, after waiting 73 M instructions | 0xA, harmless |

**The display DMA is not the blocker.** As before, the frame of 1124.21 M runs into the
driver's 80 ms timeout ("QVGA LCD DMA TIMEOUT!!!"). In iteration 3 I let the transfer
finish. The firmware then sent a second frame 6 s later, both starting with the same white
pixels, and nothing else changed. Without it the first frame is the last one, so the display will need the DMA
once there is something to draw.

### Next fix

The four loopback tests. They set a pin of GPIO bank 2 at 0x20031CD4 and expect another
one at 0x20031DC8 to follow, as long as AVILMA connects the two (0xF04796F2, table at
0xF0ED6770):

| Table entry | Register | Mask |
|---|---|---|
| 0, 3, 7 | input 0x20031DC8 | 0x10000, 0x20000, 0x40000 |
| 1, 2, 4, 5, 6, 8 | output 0x20031CD4 | 0x8000, 0x10000, 0x20000, 0x40000, 0x80000, 0x100000 |

lori47 gives AVILMA registers 0x0E and 0x19, bit 13, as the switches; check that in the
code first. Then the LCD DMA.

No decision by the user is needed. Two things stay open: what a real DSP says first, and
what it answers to the seven messages above.

### How this maps onto the proposed bus schema

`component "dsp"` is a normal component with a base address, plus three lines and two RAM
addresses. The schema has one `irq` per component, so the lines are named parameters
here. The start bit lies in another component's block (the reset and clock registers),
as the pins of the Bluetooth chip do in the GPIO bank.

### Transcript

Bluetooth packets, CBUS and register lists shortened, identical parts left out.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount     100000  pc 0xF01034C0
  ...
  icount 1999972064  pc 0xF044BEA6
  icount 2000072064  pc 0xF044B72E
  stop: clean run, icount limit reached
  pc 0xF044B72E (Thumb, Flash), icount 2000072064
  r0-r12: 1 D80AABA4 D800D108 D8D19A00 D80AABA0 F0EE4D0E F0EE4D2B 0 0 0 0 0 D80ADCBC
  sp D8D19A28 lr F044B7BB cpsr A000013F sctlr 0009317F
  IRQs delivered 238, INTC pending None, timer-44 load 0x266
  secure-ROM calls (HLE): 11
    ... as in the entry below
  I2C transfers: 11
    ... the 9 writes to 0x32
    0x60 read not acknowledged, icount 177988696
    0x60 read not acknowledged, icount 177989939
  Bluetooth packets: 106
  DSP messages: 8
    from DSP: resource 0xDA: 12 00 7C DA 00 04 00 00 00 00, icount 123772389
    to DSP  : resource 0xF2: 12 7C 00 F2 00 06 01 30 01 0C 00 00, no answer, icount 129748787
    to DSP  : resource 0xE6: 12 7C 00 E6 00 3E 06 30 00 1B 00 07 20 08 00 01 00 00 00 00 20 08 01 01 ... 68 bytes, no answer, icount 129755959
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 00 33 01 0D 00 00, no answer, icount 176755596
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 00 3A 00 48 00 18, no answer, icount 177587854
    to DSP  : resource 0x15: 12 7C 00 15 00 0A 06 3A 01 7C 10 00 00 00 00 00, no answer, icount 177595051
    to DSP  : resource 0x15: 12 7C 00 15 00 8E 06 3A 01 7A 55 01 F0 00 88 55 00 00 00 01 00 00 00 0F ... 148 bytes, no answer, icount 177630927
    to DSP  : resource 0xE6: 12 7C 00 E6 00 06 06 3A 00 F0 15 01, no answer, icount 177638100
  CBUS registers used: 48
  recent blocks: F044B7BA F044B7B2 F044BEA6 F044B7B6 F044B728
  Flash 0xF0100000+0x1152000: 6718 loads, 0 stores
  Flash 0x00000000+0x4000000: 1027206 loads, 12510 stores
  Flash 0x30100000+0x1152000: 202456248 loads, 0 stores
  Ram 0x08000000+0x100000: 27992 loads, 9716 stores
  Ram 0x18000000+0x2000000: 1125820152 loads, 307889302 stores
  registers touched: 232
    0x20032D18 write x1, last 0x1
    0x20036620 read  x1, last 0x0
    0x20036628 write x2, last 0x8
    0x20036630 read  x2, last 0x0
    0x20036630 write x1, last 0x0
    0x20036704 read  x1, last 0x4
    0x20036704 write x2, last 0x3E000
    0x20036708 write x1, last 0x40000000
    0x2003670C read  x1, last 0x0
    0x2003670C write x1, last 0x0
    0x20040284 write x13, last 0x4
    0x20040288 write x12, last 0x2
    0x20040304 write x1, last 0x1
    0x20040C20 write x1, last 0x20022210
```

## 2026-12-27 (morning): Bluetooth chip answers; stops when the DSP stays silent

**Result:** the Bluetooth init completes at icount 403.8 M, 0.19 s after it started.
The firmware then idles, starts to draw a frame and resets itself at 1353.9 M,
5 s after it began to wait for device 0x7C, the DSP. The reset reason is 0x18.

### Was the Bluetooth timeout fatal?

Yes. The code has no way around it \[M\]:

1. The timeout reports error 0xE0 to the Bluetooth server, which shuts down and
   unregisters itself from the shutdown list.
2. 0xF0449EC2 looks the entry up, finds none, and calls the assert at 0xF04CEF3E.
3. 0xF029A214 writes 2 to the reset register (0x20032D14) and spins at 0xF029A26A.

There is no retry and no longer timeout. An answer is the only way on.

### Iterations

| Item | 1 | 2 | 3 | 4 | 5 |
|---|---|---|---|---|---|
| Change | reset pin, CTS, DMA, answers to negotiation, alive and vendor commands | CTS goes away and returns after the negotiation | sending takes time | answers to the two standard commands | none: ran to the next stop |
| Stop | waits for CTS | no more packets after "launch RAM"; idle at 1100 M | assert at 948.7 M | Bluetooth done at 403.8 M | reset, pc 0xF029A26A (Thumb), icount 1353.9 M |
| Cause | the driver waits for the chip to change speed | the end of a transmission came before the driver waited for it | 0x0C43 not answered | | no DSP |

**Iteration 2 is a race worth remembering.** 0xF01BF720 starts the transmission and
only then marks itself as waiting (0xF01BF73E). The callback at 0xF01BF6C2 ignores
an end that comes before the mark, so a transfer that completes at once hangs the
Bluetooth task for good. nemu charges 10 bits at 921600 baud per byte.

### UART

Driver: 0xF01C083E to 0xF01C0E9E. All of it is \[M\], from the driver's code.

| PA | Meaning |
|---|---|
| 0x20020004, 0x20020104 | receive and transmit enable; 0 during setup |
| 0x20020008, 0x2002000C, 0x20020060 | receive baud divider and its fraction |
| 0x20020108, 0x2002010C, 0x20020138 | the same for transmit |
| 0x20020014 to 0x1C, 0x20020110 to 0x118 | frame format; the values are 7, 0, 0 |
| 0x20020030 | receive data (DMA table at 0xF0EC3258) |
| 0x20020038 | receiver setup: 0x0A, then 0x3D; meaning unknown |
| 0x20020124 | transmit data (DMA table, and 0xF01C0D72) |
| 0x20020134 | low byte nonzero = clear to send, with hardware flow control (0xF01C0C7A); not read in this boot |
| 0x20020044, 0x20020130, 0x20020208, 0x20020308 | written 0; meaning unknown |

The three lines are not receive, transmit and modem status of one UART:

| Line | Role | In this boot |
|---|---|---|
| 88 | transmit FIFO wants data; the handler 0xF01C0918 writes up to 31 bytes | never enabled |
| 207 | GPIO pin 0x45, the CTS signal (0xF01C08F8) | twice: after the reset and after the change of speed |
| 215 | GPIO bank 2, here pin 0x43, with which the chip holds the host awake (0xF01C0980) | enabled, never raised |

**Data moves by DMA**, in both directions. A one-shot channel (lines 0 to 5) sends
one packet per transfer. A ring channel (line 6) receives into 1 KB and raises its
line when enough bytes are there: first 4, then the rest of the packet. The
register map is in `dma.rs`.

The dividers come out as 0, because the clock registers at 0x20032D20 are not
modelled and the driver computes a UART clock of 0 Hz (0xF01C07FE). The speeds it
asks for are 120000 baud at the start, 921600 after the negotiation and 4000000
after the download.

### Packets

The protocol is Nokia's H4+, known from Linux's `hci_nokia.c`: H4 plus the types 6
(negotiation) and 7 (alive), padded to an even length \[H\].

| Packets to the chip | Answer |
|---|---|
| negotiation: 921600 baud, protocol 0x4C, clock 38400 kHz | accepted (0x20), same values, manufacturer 0x04, version 0x12 \[I\] |
| alive 0x55, before and after the download | 0xCC |
| 40 times 0xFC4C, write RAM: 9705 bytes to 0x085970 and up | Command Complete, status 0 |
| 0xFC4E, launch RAM | same |
| 0x0C43 and 0x0C47, inquiry and page scan type, both 0 (standard) | same |
| 0xFC1C and 0xFC1E, PCM settings, all 0 | same |
| 0xFC22, 0xFC61, 0xFC0B, purpose unknown | same |
| 0xFC18, 4000000 baud | same |
| 0xFC01, BD_ADDR 00:02:5B:00:A5:A5 | same |

- **The chip is a BCM2048A1** \[H\]: the patch in the second write names it.
- **The firmware picks the Broadcom path from the answer.** A manufacturer below 0x10
  selects it (0xF01C0162), and Linux knows the BCM2048 as 0x04. Versions 0x12 and
  0x0B set a chip variant (0xF01C0196). Which one the RM-561 has is unknown.
- It checks only that a Command Complete event arrives, not opcode or status
  (0xF01C1C26). nemu fills in both, as the HCI specification asks.
- **The address is the firmware's own default**, not made up by nemu. 0xF03F47AA
  asks the secure ROM for the phone's address and uses the bytes at 0xF0ECBE28
  when it gets none.
- Synthetic values \[I\]: the version, 10 ms from reset to CTS, 1 ms from a packet to
  its answer, 921600 baud for the sending time.
- No other HCI packet is sent. An unknown one would show as "NOT ANSWERED" in the
  log.

### Why it stops

1. At icount 177.59 M the mode server (MTC) finds that device 0x7C has not
   registered. That is the only entry in its list at 0xF0ED236A. It starts a timer
   of 1000 OS units, 5 s (0xF044A2BC).
2. Bluetooth starts and completes. The CPU idles at 0xF044B72A most of the time.
3. At 1124.21 M the display driver starts a DMA of 57600 words, a full frame, to the
   LCD data register. nemu does not run it. The driver's own timeout of 80 ms
   (0xF0222110) handles that; it is not the cause of the reset.
4. At 1353.93 M the MTC timer expires (0xF044B6A4). The device is still missing, so
   the firmware calls the reset with reason 0x18 (0xF0D882F8). This is deliberate,
   like the assert before it, and the end of the run.

That 0x7C is the DSP comes from lori47's report, which finds it as the receiver of
the messages in the DSP ring \[M\]. lori47 sees the same reset 0x18 when it skips
the Bluetooth assert.

### Next fix

The DSP mailbox. lori47's report describes the handshake on line 23, the two rings
in IRAM and the doorbell at 0x20040280. The model must get far enough for device
0x7C to register. After that, the LCD DMA (request 0x12, channel start at
0x20040C08) is worth completing: `dma.rs` has the channels, but no LCD behind them.

### How this maps onto the proposed bus schema

The chip is `component "bcm2048" bus="uart-bt"`, a child of the UART as the LED driver
is a child of the I2C controller. Two things go beyond that sketch. The chip also
needs pins, so it refers to the GPIO bank for reset, wake and CTS, and the bank must
offer inputs that a component drives and outputs it can watch. And the UART needs a
DMA request number, which ties it to the DMA controller the way `irq` ties it to the
interrupt controller. The answers stay in Rust: they are behaviour, not wiring.

### Transcript

Packets of the download, CBUS and register lists shortened.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount     100000  pc 0xF01034C0
  ...
  icount 1354056720  pc 0xF029A26A
  icount 1354156720  pc 0xF029A26A
  stop: stall: a full chunk in a tight loop
  pc 0xF029A26A (Thumb, Flash), icount 1354172065
  r0-r12: FFD32D00 2 FFD50000 F029A22B 18 D80AAAC0 F0ED236A 1 0 0 0 0 0
  sp D8D048C8 lr F029A23D cpsr 200001FF sctlr 0009317F
  IRQs delivered 195, INTC pending None, timer-44 load 0x173
  secure-ROM calls (HLE): 11
    service 0x18 r0=30ECDF5C r1=1F r2=18013F2C r3=FFFF0809 [r2]=F01E8A8B -> 1 to F04015F3, icount 38936414
    service 0x18 r0=30ECDF5C r1=1F r2=18013EFC r3=FFFF0809 [r2]=00000006 -> 1 to F04015F3, icount 38940341
    service 0x0A r0=30ECDF2C r1=1F r2=18E199F8 r3=4 [r2]=00000003 -> 1 to F0401A8F, icount 121793885
    service 0x1D r0=30ECDF6C r1=1F r2=18E199A4 r3=FFFF0809 [r2]=00000001 -> 1 to F0401625, icount 121824251
    service 0x1D r0=30ECDF6C r1=1F r2=18E1990C r3=FFFF0809 [r2]=00000000 -> 1 to F0401625, icount 121932690
    service 0x14 r0=30ECDF7C r1=1F r2=01380000 r3=0 [r2]=809795A3 -> 1 to F04015A5, icount 123049345
    service 0x18 r0=30ECDF5C r1=1F r2=18E0923C r3=FFFF0809 [r2]=00000014 -> 1 to F04015F3, icount 123049912
    service 0x13 r0=30ECDF1C r1=1F r2=F03EE1E3 r3=19E66D40 -> 1 to F0401565, icount 129325076
    service 0x1A r0=30ECDFCC r1=1F r2=1800FB00 r3=FFFF0809 [r2]=50415055 -> 1 to F0401517, icount 129325642
    service 0x17 r0=30ECDFBC r1=1F r2=18C1E288 r3=FFFF0809 [r2]=55555555 -> 1 to F0401653, icount 129326009
    service 0x1D r0=30ECDF6C r1=1F r2=18E047CC r3=FFFF0809 [r2]=00000000 -> 1 to F0401625, icount 129328195
  I2C transfers: 9
    0x32 write 00 00 00 00 00 00 AF AF AF 00 00 00 00 (LP5521 from register 0x00, enable), icount 123708124
    0x32 write 0D 00 00 (LP5521 from register 0x0D, reset), icount 123765708
    0x32 write 00 80 (LP5521 from register 0x00, enable), icount 123837460
    0x32 write 05 FA (LP5521 from register 0x05, LED current), icount 123902011
    0x32 write 06 4B (LP5521 from register 0x06, LED current), icount 123966572
    0x32 write 07 5A (LP5521 from register 0x07, LED current), icount 124031136
    0x32 write 08 38 (LP5521 from register 0x08, config), icount 124095705
    0x32 write 00 C0 (LP5521 from register 0x00, enable), icount 124160262
    0x32 write 01 3F (LP5521 from register 0x01, operation mode), icount 124419051
  Bluetooth packets: 106
    to chip  : negotiation: 06 0A 00 A1 01 00 00 4C 00 96 00 00, icount 362128294
    from chip: negotiation: 06 0C 20 A1 01 00 00 4C 00 96 00 00 04 12, icount 362400867
    to chip  : alive: 07 02 55 00, icount 364760785
    from chip: alive: 07 02 CC 00, icount 365011841
    to chip  : command 0xFC4C (write RAM): 01 4C FC 8B 70 59 08 00 ... 144 bytes, icount 365019019
    from chip: command complete 0xFC4C (write RAM): 04 0E 04 01 4C FC 00 00, icount 365621551
    to chip  : command 0xFC4C (write RAM): 01 4C FC FF F7 59 08 00 ... 260 bytes, icount 365635898
    from chip: command complete 0xFC4C (write RAM): 04 0E 04 01 4C FC 00 00, icount 366539696
    ... 37 more writes and their answers
    to chip  : command 0xFC4C (write RAM): 01 4C FC 24 39 7F 08 00 ... 40 bytes, icount 400525505
    from chip: command complete 0xFC4C (write RAM): 04 0E 04 01 4C FC 00 00, icount 400862636
    to chip  : command 0xFC4E (launch RAM): 01 4E FC 04 FF FF FF FF, icount 400869811
    from chip: command complete 0xFC4E (launch RAM): 04 0E 04 01 4E FC 00 00, icount 401128040
    to chip  : command 0x0C43 (write inquiry scan type): 01 43 0C 01 00 00, icount 401135212
    from chip: command complete 0x0C43 (write inquiry scan type): 04 0E 04 01 43 0C 00 00, icount 401386268
    to chip  : command 0x0C47 (write page scan type): 01 47 0C 01 00 00, icount 401393440
    from chip: command complete 0x0C47 (write page scan type): 04 0E 04 01 47 0C 00 00, icount 401644499
    to chip  : command 0xFC1C (write SCO/PCM interface): 01 1C FC 05 00 00 00 00 00 00, icount 401651671
    from chip: command complete 0xFC1C (write SCO/PCM interface): 04 0E 04 01 1C FC 00 00, icount 401917073
    to chip  : command 0xFC1E (write PCM data format): 01 1E FC 05 00 00 00 00 00 00, icount 401924247
    from chip: command complete 0xFC1E (write PCM data format): 04 0E 04 01 1E FC 00 00, icount 402189653
    to chip  : command 0xFC22 (unknown): 01 22 FC 01 00 00, icount 402196826
    from chip: command complete 0xFC22 (unknown): 04 0E 04 01 22 FC 00 00, icount 402447880
    to chip  : command 0xFC61 (unknown): 01 61 FC 05 01 19 1C 19 19 00, icount 402455052
    from chip: command complete 0xFC61 (unknown): 04 0E 04 01 61 FC 00 00, icount 402720457
    to chip  : command 0xFC0B (unknown): 01 0B FC 08 BF EE 0F CE 98 39 00 00, icount 402727631
    from chip: command complete 0xFC0B (unknown): 04 0E 04 01 0B FC 00 00, icount 403000210
    to chip  : command 0xFC18 (set baud rate): 01 18 FC 06 00 00 00 09 3D 00, icount 403007385
    from chip: command complete 0xFC18 (set baud rate): 04 0E 04 01 18 FC 00 00, icount 403272786
    to chip  : command 0xFC01 (write BD_ADDR): 01 01 FC 06 A5 A5 00 5B 02 00, icount 403301501
    from chip: command complete 0xFC01 (write BD_ADDR): 04 0E 04 01 01 FC 00 00, icount 403566903
    to chip  : alive: 07 02 55 00, icount 403581252
    from chip: alive: 07 02 CC 00, icount 403832307
  CBUS registers used: 48
    device 1 register 0x00 read  x2, last 0x280
    device 1 register 0x16 read  x6, last 0x100
    device 2 register 0x00 read  x2, last 0xB00
  recent blocks: F029A26A
  Flash 0xF0100000+0x1152000: 6718 loads, 0 stores
  Flash 0x00000000+0x4000000: 1027206 loads, 12510 stores
  Flash 0x30100000+0x1152000: 130818109 loads, 0 stores
  Ram 0x08000000+0x100000: 26494 loads, 9084 stores
  Ram 0x18000000+0x2000000: 731705047 loads, 200451553 stores
  registers touched: 233
    0x20020004 write x8, last 0x1
    0x20020008 write x3, last 0x0
    0x2002000C write x3, last 0x0
    0x20020014 write x2, last 0x7
    0x20020018 write x2, last 0x0
    0x2002001C write x2, last 0x0
    0x20020038 write x4, last 0x3D
    0x20020044 write x2, last 0x0
    0x20020060 write x3, last 0x0
    0x20020104 write x58, last 0x0
    0x20020108 write x3, last 0x0
    0x2002010C write x3, last 0x0
    0x20020110 write x2, last 0x7
    0x20020114 write x2, last 0x0
    0x20020118 write x2, last 0x0
    0x20020130 write x2, last 0x0
    0x20020138 write x3, last 0x0
    0x20020208 write x2, last 0x0
    0x20020308 write x2, last 0x0
    0x20022204 write x38435, last 0x55783FF
    0x20022208 read  x38450, last 0x8
    0x20022208 write x38476, last 0x9
    0x2002220C write x19201, last 0x67
    0x20022210 read  x6, last 0x0
    0x20022210 write x57631, last 0x2C
    0x20022214 write x96000, last 0x398A4188
    0x20031DC4 write x4, last 0x1
    0x20031DCC write x1, last 0x0
    0x20031DE0 write x11, last 0x8
    0x20031DE8 write x4, last 0x8
    0x20031DEC write x2, last 0x400
    0x20036704 read  x1, last 0x4
    0x20036704 write x2, last 0x3E000
    0x20040780 write x1, last 0x100
    0x20040784 write x54, last 0x200
    0x20040804 write x1, last 0x0
    0x20040808 write x54, last 0x9
    0x20040820 write x2, last 0x0
    0x20040C20 write x1, last 0x20022210
    0x20042404 write x1, last 0x1
    0x20042408 write x1, last 0xFFFFFFFF
    0x2004240C write x1, last 0x1
    0x20042418 read  x162, last 0x0
    0x20042418 write x162, last 0x4
    0x2004241C write x162, last 0x19E6E1A5
    0x20042420 write x162, last 0x1
    0x20042428 write x1, last 0x0
```

## 2026-12-27 (late night): I2C, power chips and timer 36; first interrupts; stops when Bluetooth stays silent

**Result:** the boot passes the I2C init and the battery check, delivers its first
interrupts, writes to the LCD (96000 data words) and resets itself at icount 947.4 M. The
Bluetooth chip did not answer within 2.5 s. This is a deliberate reset (reason 13,
an assert), not the power-off loop.

**The power chips are on CBUS, not on I2C.** The battery check that parked the
boot reads AVILMA over CBUS: the battery is sampled before the I2C init and judged
right after it (0xF015F7C4). The only I2C client in this boot is the LED driver.

### Iterations

| Item | 1 | 2 | 3 |
|---|---|---|---|
| Change | I2C controller | battery values and chip IDs on CBUS | DSP mailbox ready bit, timer 36, LP5521 acknowledges |
| Stop | power-off loop, pc 0xF029A288 (Thumb), entered at icount 48059959 | stall, pc 0xF01A7C9E (Thumb), icount 123222306 | stall, pc 0xF029A26A (Thumb), icount 947580529 |
| Loop | `cmp r4, #1; bne` with r4 = 0 | poll of 0x20036704 bit 2, r1 = 0xFFD36700 | `b .` after the reset request |
| Cause | AVILMA status 0: no battery | mailbox not modelled | no answer from the Bluetooth chip |
| Timer 44 load | not recorded | 0x74BD | 0x173 |
| IRQs delivered | 0 | 0 | 62 |
| I2C transfers | 0 | 0 | 9 |
| Next fix | battery values | answer the poll | Bluetooth UART |

### I2C controller

Driver: init 0xF0480EEE, transfers 0xF0481084 to 0xF04812FE, interrupt handler
0xF0481814 with a table of routines at 0xF0ED812C. The layout is that of TI's
OMAP I2C block (Linux `i2c-omap.c`), and every use below is in the driver \[M\].

| Offset | Meaning |
|---|---|
| 0x00 | revision; the low byte must be 0x21, 0x22, 0x31, 0x32, 0x36 or 0x38. nemu returns 0x32 \[I\] |
| 0x04 | interrupt enable, 0x3F |
| 0x08 | status, write 1 to clear |
| 0x10 | bit 0: reset done |
| 0x18 | byte count |
| 0x1C | data, two bytes per access, first byte low |
| 0x20 | 2 = reset |
| 0x24 | control: 0x01 start, 0x02 stop, 0x200 transmit, 0x400 master, 0x8000 enable |
| 0x28, 0x2C | own address, target address |
| 0x30, 0x34, 0x38 | clock divider and SCL times; no effect in nemu |

| Status bit | Routine | Meaning |
|---|---|---|
| 0x01 | 0xF04817F0 | arbitration lost \[I\]; never raised |
| 0x02 | 0xF0481762 | no acknowledge: stop, retry once, then error 5 |
| 0x04 | 0xF0481680 | done: stop or repeated start, then the callback |
| 0x08 | 0xF0481594 | receive data waits; with 0x8000 it is a single byte |
| 0x10 | 0xF048151E | transmit data wanted |
| 0x1000 | none | busy: a new transfer is refused (mask 0x103F) |

- **The poll at 0xF0480F42 waits for the end of the reset.** The init writes 2 to
  +0x20, enables the block and polls. nemu reports "done" while the block is
  enabled \[I\].
- **Transfers complete by interrupt** (line 123), not by polling. The handler
  clears a status bit only after its routine ran, so nemu raises the next event
  on that write. Raising it on the data access would lose it.
- Start and stop clear themselves. The driver spins on the stop bit.
- Not used by the driver: 0x0C, 0x14 and 0x3C.

**Client: LED driver LP5521 at address 0x32** \[M\]. The first write puts 0xAF in
registers 5 to 7, the reset value of its current registers in Linux's
`leds-lp5521.c`. The rest is reset, enable, currents, config and mode. nemu
acknowledges the address and drops the data. Without the acknowledge, the
firmware gives up after one retry and boots on. The camera (0x10) and the client
at 0x60 in lori47's report are not contacted in this boot.

### Power chips on CBUS

Device 1 is AVILMA, device 2 is BETTY. Their registers match Linux's Retu/Vilma
driver (`retu-mfd.c`) \[M\].

| Register | Value in nemu | Evidence |
|---|---|---|
| AVILMA 0, chip ID | 0x0280 | 0xF0479B56 accepts 0x2xx with bit 7 set together with BETTY's 0xBxx; bit 7 is Linux's "Vilma" bit |
| BETTY 0, chip ID | 0x0B00 | same check |
| AVILMA 0x16, status | 0x0100 | bit 8 clear means no battery (0xF01655B6), bit 12 is the charger (0xF016552A) |
| AVILMA 8, ADC | see below | channel in bits 10 to 13, result in bits 0 to 9 (0xF03D2118) |

- The revision bits of the IDs are unknown and read 0 \[I\].
- **lori47 calls status bit 8 "charger present".** The code says battery present.
- lori47 patches the ADC routine and the ID getter. nemu answers the bus, so the
  firmware's own conversion runs.

| ADC channel | Raw | Meaning, by the default calibration at 0xF0E17084 |
|---|---|---|
| 8 | 506 | 3901 mV. The boot needs 3300 mV, or 3400 mV with a charger (0xF015F7C4) |
| 1 | 786 | 85 kOhm type resistor, which 0xF0167FD0 turns into 1020 mAh: the BL-5C. 1413 and up means no battery |
| 2 | 327 | 25 degrees C. The check at 0xF015F850 compares with 333 K |
| others | 0 | \[I\] |

All other registers store what is written, without a function \[I\].

### Timer 36

It counts down like timer 44, with two differences from the driver
(0xF03D1CBA to 0xF03D1EE0) \[M\]:

- The count runs on below 0. The driver reads it as signed and subtracts the delay.
- +0x48 *adds* signed ticks to the count. The handler adds the next timeout to
  the expired one, and a shorter timeout goes first by adding a negative number.

**The rate stays 9.6 MHz \[I\]**, with more support. The driver loads 9.6 ticks per
unit \[M\]. The LED client waits 1000 units after the enable write and 500 after the
mode write, and the chip needs 488 us and 153 us (`leds-lp5521.c`), so a unit of
1 us fits. With it, the first load (0x493E00 at icount 40.25 M) expires at
157.76 M, after 0.5 s.

Line 36 belongs to this timer (registered at 0xF03D1D82), not to CBUS as lori47 has
it.

### Interrupts

The CPU took 62 interrupts and the handlers ran 86 times, because the dispatcher
serves every pending line before it returns: 51 times timer 44, 25 times I2C and
10 times timer 36.

The first one is I2C at icount 123715037, for the first LED write. Entry, handler
and return need no change since the interrupt probe two entries below.

### Why it stops

1. At icount 358.35 M the Bluetooth server sets up its UART and sends the first
   packets.
2. It starts a timeout of 500 OS units (0xF01BF7C0), 2.5 s. Nothing answers.
3. At 947.40 M the timeout reports error 0xE0 (0xF01BFB9E). The error path
   unregisters the server (0x46, 0x80) from the shutdown list. It was never
   registered, so 0xF0449EFC asserts and the firmware resets with reason 13.

lori47's harness stops at the same assert and passes it when the timeout reports
no error.

### Next fix

The Bluetooth UART. The driver's literals point to PA 0x20020000 and 0x20020100
(pool at 0xF01C0A58). Its lines are 88 (0xF01C0918), 207 (0xF01C08F8) and 215. The
model must answer the HCI and vendor packets of 0xF01C0AB4. Two smaller gaps:

- The DSP mailbox only reports "ready" (0x20036704 reads 4, as in lori47's model).
  No DSP answers behind it, and the boot has not waited for one yet.
- Eleven secure-ROM calls now, with the new services 0x0A, 0x13, 0x14, 0x17, 0x1A
  and 0x1D. All return 1 and fill no buffer.

### How this maps onto the proposed bus schema

The I2C model fits the sketch in [phones-as-data.md](../phones-as-data.md). The
controller is `component "i2c" id="i2c0"` with its base address and line. The LED
driver is a child reference, `component "lp5521" bus="i2c0" addr=0x32`, and a loader
would pass the addresses of all such children to the controller, which today gets
the list from `RapMachine::new`. A chip with registers that can be read needs one
more step: the controller has to hand each byte to the component, not only log it.
Two points of the sketch need a change. AVILMA and BETTY belong on `bus="cbus"`,
with a device number instead of an I2C address. The battery is neither chip: its
values reach the firmware through AVILMA's ADC, so AVILMA needs a reference to it.
The profile already uses these names, but nothing reads them yet.

### Transcript

CBUS and register lists shortened to the entries that matter here.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount     100000  pc 0xF01034C0
  ...
  icount  947465184  pc 0xF029A26A
  icount  947565184  pc 0xF029A26A
  stop: stall: a full chunk in a tight loop
  pc 0xF029A26A (Thumb, Flash), icount 947580529
  r0-r12: FFD32D00 2 FFD50000 F029A22B D 140000 0 3 0 0 0 0 0
  sp D8D00AE8 lr F029A23D cpsr 200001FF sctlr 0009317F
  IRQs delivered 62, INTC pending None, timer-44 load 0x173
  secure-ROM calls (HLE): 11
    service 0x18 r0=30ECDF5C r1=1F r2=18013F2C r3=FFFF0809 [r2]=F01E8A8B -> 1 to F04015F3, icount 38936414
    service 0x18 r0=30ECDF5C r1=1F r2=18013EFC r3=FFFF0809 [r2]=00000006 -> 1 to F04015F3, icount 38940341
    service 0x0A r0=30ECDF2C r1=1F r2=18E199F8 r3=4 [r2]=00000003 -> 1 to F0401A8F, icount 121793885
    service 0x1D r0=30ECDF6C r1=1F r2=18E199A4 r3=FFFF0809 [r2]=00000001 -> 1 to F0401625, icount 121824251
    service 0x1D r0=30ECDF6C r1=1F r2=18E1990C r3=FFFF0809 [r2]=00000000 -> 1 to F0401625, icount 121932690
    service 0x14 r0=30ECDF7C r1=1F r2=01380000 r3=0 [r2]=809795A3 -> 1 to F04015A5, icount 123049345
    service 0x18 r0=30ECDF5C r1=1F r2=18E0923C r3=FFFF0809 [r2]=00000014 -> 1 to F04015F3, icount 123049912
    service 0x13 r0=30ECDF1C r1=1F r2=F03EE1E3 r3=19E66D40 -> 1 to F0401565, icount 129325076
    service 0x1A r0=30ECDFCC r1=1F r2=1800FB00 r3=FFFF0809 [r2]=50415055 -> 1 to F0401517, icount 129325642
    service 0x17 r0=30ECDFBC r1=1F r2=18C1E288 r3=FFFF0809 [r2]=55555555 -> 1 to F0401653, icount 129326009
    service 0x1D r0=30ECDF6C r1=1F r2=18E047CC r3=FFFF0809 [r2]=00000000 -> 1 to F0401625, icount 129328195
  I2C transfers: 9
    0x32 write 00 00 00 00 00 00 AF AF AF 00 00 00 00 (LP5521 from register 0x00, enable), icount 123708124
    0x32 write 0D 00 00 (LP5521 from register 0x0D, reset), icount 123765708
    0x32 write 00 80 (LP5521 from register 0x00, enable), icount 123837460
    0x32 write 05 FA (LP5521 from register 0x05, LED current), icount 123902011
    0x32 write 06 4B (LP5521 from register 0x06, LED current), icount 123966572
    0x32 write 07 5A (LP5521 from register 0x07, LED current), icount 124031136
    0x32 write 08 38 (LP5521 from register 0x08, config), icount 124095705
    0x32 write 00 C0 (LP5521 from register 0x00, enable), icount 124160262
    0x32 write 01 3F (LP5521 from register 0x01, operation mode), icount 124419051
  CBUS registers used: 48
    device 1 register 0x00 read  x2, last 0x280
    device 1 register 0x08 read  x1545, last 0xC00
    device 1 register 0x08 write x1030, last 0x2000
    device 1 register 0x16 read  x6, last 0x100
    device 1 register 0x17 read  x1, last 0x0
    device 1 register 0x17 write x1, last 0x20
    device 2 register 0x00 read  x2, last 0xB00
  recent blocks: F029A26A
  Flash 0xF0100000+0x1152000: 6718 loads, 0 stores
  Flash 0x00000000+0x4000000: 1027206 loads, 12510 stores
  Flash 0x30100000+0x1152000: 86018100 loads, 0 stores
  Ram 0x08000000+0x100000: 26494 loads, 9084 stores
  Ram 0x18000000+0x2000000: 485026167 loads, 133244568 stores
  registers touched: 220
    0x20020004 write x5, last 0x0
    0x20020008 write x1, last 0x0
    0x2002000C write x1, last 0x0
    0x20020014 write x1, last 0x7
    0x20020018 write x1, last 0x0
    0x2002001C write x1, last 0x0
    0x20020038 write x2, last 0x3D
    0x20020044 write x1, last 0x0
    0x20020060 write x1, last 0x0
    0x20020104 write x5, last 0x0
    0x20020108 write x1, last 0x0
    0x2002010C write x1, last 0x0
    0x20020110 write x1, last 0x7
    0x20020114 write x1, last 0x0
    0x20020118 write x1, last 0x0
    0x20020130 write x1, last 0x0
    0x20020138 write x1, last 0x0
    0x20020208 write x1, last 0x0
    0x20020308 write x1, last 0x0
    0x20022204 write x38419, last 0x5500000
    0x20022208 read  x38428, last 0x8
    0x20022208 write x38439, last 0x9
    0x2002220C write x19200, last 0x67
    0x20022210 read  x6, last 0x0
    0x20022210 write x57616, last 0x29
    0x20022214 write x96000, last 0x398A4188
    0x20036704 read  x1, last 0x4
    0x20036704 write x2, last 0x3E000
    0x20036708 write x1, last 0x40000000
    0x2003670C read  x1, last 0x0
    0x2003670C write x1, last 0x0
    0x20036914 write x1220, last 0x1
    0x40000008 read  x750, last 0xFFFFFFFF
```

## 2026-12-27 (night): secure ROM answered, NOR commands work; stops at the 0x20032210 poll

**Result:** the boot passes the secure-ROM gateway, formats a flash area and
stalls at 0xF0480F42, waiting for bit 0 of 0x20032210. The loop starts at icount
48.04 M.

**The boot info now reports the real flash chip.** The NOR bank tag carried
lori47's Samsung IDs (0xEC/0x220C). It now has the Intel IDs from the flashing
log (0x0089/0x8982), which the profile already listed. The firmware then picks
another driver, so NOR commands differ from lori47's harness from here on.

### Iterations

| Item | 1 | 2 | 3 |
|---|---|---|---|
| Change | gateway returns 1 | Intel flash IDs in the boot info | Intel command set |
| Stop | store fault, pc 0xFE0014A8 (Thumb), icount 40288596 | store fault, pc 0xFE0013A6 (Thumb), icount 40286465 | stall, pc 0xF0480F42 (Thumb), icount 48178866 |
| Access | 0xF0 to flash 0x3FE0000 | 0xFF to flash 0x3FC0000 | reads of 0x20032210 return 0 |
| Cause | Samsung driver resets the chip | Intel driver selects read-array mode | block not modelled |
| Timer 44 load, IRQs | 0x8000, none | 0x8000, none | 0x7EF3, none |
| Next fix | report the real chip | model the commands | answer the poll |

### Secure-ROM calling convention

From all 45 call sites in MCUSW (0xF0401514 to 0xF04028BE) \[M\]:

| Register | Meaning |
|---|---|
| r0 | **physical** address of a 16-byte descriptor: UUID `ab0fbd96 af2ac271 d26264af`, a zero halfword, the service number |
| r1 | 0x1F at 44 sites, 0 for service 0x1B |
| r2, r3, stack | service arguments; pointers are physical |
| r0 on return | 1 = success |

- **r1 is not the service number.** The previous entry's "service 0x1F" was wrong.
  The service of both calls in this boot is 0x18.
- Services with call sites: 0x07, 0x0A, 0x0F to 0x15, 0x17, 0x18, 0x1A, 0x1B and
  0x1D. 0x12 has 32 of the 45 sites and takes a further command number in a
  structure on the stack.
- Taurus describes the same descriptor on the X3-00. It returns 0 for 0x18, but
  the callers here compare the result with 1 (0xF040181E, 0xF03F253C).
- The firmware maps RAM over the first 1 KB of the 0xFFFF0000 page only, so the
  gateway stays visible after the vectors are installed.

**Gap: services that fill a buffer.** 0x18 and 0x1D return a word at r2. The HLE
does not write it, because its meaning is unknown.

- Both calls come from 0xF03F3078, which tests bit 4 of that word: 8 if set, 9 if
  clear.
- The word is leftover stack: 0xF01E8A8B, then 6. Bit 4 is clear both times, so
  both calls give 9. That is luck, not a model.
- 0xF040182A also refuses 0x18 when the word is 0. The boot has not reached it.

### NOR commands

The table is in `nor.rs`. In this boot the driver unlocks, programs and locks 31
blocks: 0x1DC0000 to 0x215FFFF, 0x3FC0000 and 0x3FE0000 (31 buffered and 33
single-halfword programs). It never erases: the area is already 0xFF.

| Status bit | Use in the driver | nemu |
|---|---|---|
| 7 | ready | 0 for one read after an erase starts, else 1 |
| 1, 3, 4, 5 | errors (mask 0x3A) | 0 |
| 6 | erase suspended | 0 |

- **"Always ready" would hang an erase.** The loop at 0xFE00142E ends only after
  it has seen the chip busy.
- **Real times were tried on 2026-12-27 and dropped.** The typical values of the
  Numonyx P33-65nm datasheet (0.8 s to erase a block, 150 µs for a halfword, 396 µs
  for the 256 halfwords that the driver sends at once, 20 µs to suspend an erase)
  with suspend and resume; the datasheet of this chip, "NU48F512", was not found
  \[I\]. The firmware worked with them. But the first start of a new phone took
  166 s instead of 15.6 s, because the firmware erases 180 blocks that are empty
  already. Every other start took 13.5 s instead of 10.9 s with 50 % more
  instructions, and copying 1 MB to the phone 5.1 s instead of 2.7 s, the first
  time 28 s. They were meant to cure the crash with the content "ctv IN v4", and
  only moved it from 24 s to 60 s.
- Block locks are accepted and not enforced.
- Programming or erasing drops the decoded code of the changed range at all four
  addresses of the chip, not just at the address of the store.
- Status mode covers one erase block. Real chips switch a partition; its size is
  unknown \[I\].

### Timer 36

Loaded with 0x493E00 at icount 40.25 M. At 9.6 MHz \[I\] that is 0.5 s, or icount
158 M, so the boot stalls long before it matters. The rate has more support now:
the driver refuses arguments above 1000000, which fits microseconds and a limit of
1 s. Not modelled yet.

### Next fix

0x20032200 is an I2C controller according to lori47. The init code at 0xF0480EEE
writes 0x8000 to +0x24 and polls +0x10 bit 0. It then accepts 0x21, 0x22, 0x31,
0x32, 0x36 or 0x38 in the low byte of +0x00.

In an uncommitted build that answered 1 and 0x32, the boot went on for a short
while and parked in the power-off loop at 0xF029A288. lori47 reached the same loop
and traced it to CBUS reads of 0, which the firmware takes for an empty battery.
**So the CBUS registers and battery values are needed right after this block.**

### Transcript

Register list shortened to the entries that no earlier transcript shows.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount     100000  pc 0xF01034C0
  ...
  icount   48063520  pc 0xF0480F44
  icount   48163520  pc 0xF0480F46
  stop: stall: a full chunk in a tight loop
  pc 0xF0480F42 (Thumb, Flash), icount 48178866
  r0-r12: FFD32200 0 74 0 1 D80BB538 8000 0 0 0 0 0 F03D27F1
  sp D8D199F8 lr F0480F37 cpsr 4000013F sctlr 0009317F
  IRQs delivered 0, INTC pending None, timer-44 load 0x7EF3
  secure-ROM calls (HLE): 2
    service 0x18 r0=30ECDF5C r1=1F r2=18013F2C r3=FFFF0809 [r2]=F01E8A8B -> 1 to F04015F3, icount 38936414
    service 0x18 r0=30ECDF5C r1=1F r2=18013EFC r3=FFFF0809 [r2]=00000006 -> 1 to F04015F3, icount 38940341
  recent blocks: F0480F46 F0480F42
  Flash 0xF0100000+0x1152000: 6706 loads, 0 stores
  Flash 0x00000000+0x4000000: 1016975 loads, 1016 stores
  Flash 0x30100000+0x1152000: 207907 loads, 0 stores
  Ram 0x08000000+0x100000: 26333 loads, 8571 stores
  Ram 0x18000000+0x2000000: 7746363 loads, 3895362 stores
  registers touched: 105
    0x20030718 write x109, last 0xA8
    0x20030720 read  x109, last 0x0
    0x20032210 read  x47523, last 0x0
    0x20032220 write x1, last 0x2
    0x20032224 write x1, last 0x8000
    0x20032C10 read  x2, last 0x0
    0x20032CD4 write x1, last 0x40
    0x20036914 write x190, last 0x1
    0x20040168 read  x5, last 0x0
    0x200401A8 write x1, last 0x493E00
    0x20040208 read  x25, last 0x1
    0x2004020C read  x1, last 0x1
    0x20040508 write x1, last 0x50000
    0x20100800 write x1, last 0x16
    0x40000008 read  x64, last 0xFFFFFFFF
    0x4000000C write x6, last 0x2C
    0x40000020 write x4, last 0x24
    0x40000024 write x4, last 0x2
    0x40000090 write x29, last 0x0
    0x4000009C write x1, last 0x0
```

## 2026-12-27: calibration passes; interrupt path fixed; stops at the secure ROM gateway 0xFFFF0808

**Result:** the delay calibration completes, the boot drives the LCD controller
and stops at icount 38936414 with a call to the secure ROM at 0xFFFF0808, which
is not emulated.

**No interrupt has been delivered in this boot.** The firmware calls the gateway
before it arms timer 44. The interrupt path was tested with the real firmware in
a modified, uncommitted build (see "Interrupt probe").

### Iterations

| Item | 1 | 2 | 3 |
|---|---|---|---|
| Change | counter 0x20040490 follows the instruction count; interrupt controller rewritten | counter rate set to 32768 Hz; stall detector compares registers | LCD status 0x20022208 reads bit 3 (ready) |
| Stop | reported at icount 3700000, pc 0xF0D9FEC0 (ARM) | stall, pc 0xF021FAA2 (Thumb), entered at 38836682, reported at 38945003 | fetch fault, pc 0xFFFF0808 (Thumb), icount 38936414 |
| Loop | `subs r0, #1; bcs` with r0 = 0x2F94B | `ldr r2, [r1, #8]; lsls r2, #28; bpl` with r1 = 0xFFD22200 | none |
| Cause | not a stall: a 10 ms delay | LCD status always reads 0 | the firmware calls the secure ROM |
| Timer 44 load, IRQs | 0, none | 0, none | 0, none |
| Next fix | tell a delay loop from a poll | LCD ready bit (M, lori47 and the loop itself) | emulate the gateway |

The stall detector now also needs pc and all registers to come back to an
earlier state across more than two counter ticks. The `.bss` clear still passes.

### Counter and calibration

The function at 0xF03D2572 measures how many delay loops fit in a counter tick
and stores the factor at 0xD8000FBC. The delay at 0xF0D9FEA8 then runs
`us * factor / 32` loops of two instructions.

- **The counter runs at 32768 Hz** \[M\]. The OS clock at 0xF0482BA8 computes
  milliseconds as `(ticks * 1000000 >> 15) / 1000`. The variant at 0xF0482BF2
  divides by 5 once more, for the OS's 5 ms unit. The calibration agrees: it
  takes a tick as 30 us.
- **lori47 uses 131072 Hz, four times too fast.** Its argument only fixes the
  ratio between the counter and timer 44 (163.84 and 40.96 ticks per OS unit),
  which is 4. With the counter at 32768 Hz, timer 44 runs at 8192 Hz, not 32768.
- **nemu's rate:** 7172 instructions per counter tick, from 235 MHz at one
  instruction per clock \[I\].
- **Result:** the factor is 3743, or 234 instructions per microsecond. That
  matches the assumed clock. With lori47's rate, delays came out four times short.
- **Latch (+0x14):** written before nearly every read, with different values. It
  has no effect in nemu.

### Interrupt controller

Offsets from 0x40000000, from the firmware's code \[M\]:

| Offset | Meaning |
|---|---|
| 0x0C, 0x10 | enable / disable the line whose number is written; 0xFFFFFFFF to 0x10 disables all |
| 0x20, 0x24 | select a line, set its type (2 = IRQ, 6 = FIQ) |
| 0x40.. | the same bank for FIQs |
| 0x88, 0x8C, 0x90 | global IRQ mask: mask, unmask, state |
| 0x94, 0x98, 0x9C | the same three for FIQs |

- **0x40000094 is the global FIQ mask strobe** (0xF03D353A). 0x98 unmasks.
- **0x20101000 and 0x20100800 are not acknowledge registers** \[I\]. They are
  channel 1 of the trace port. The FIQ dispatcher (0xF03D34F0) writes the same
  kind of data to channel 0xED and also acknowledges nothing. The old model
  stored these writes but nothing used them, so it is gone.
- **What drops the line:** the timer releases it when it is reloaded, and the
  handler disables line 44 when no timeout is left.

### Bugs in the interrupt entry

| | Before | After |
|---|---|---|
| LR_irq | next instruction | next instruction + 4, for ARM and Thumb. The firmware returns with `subs pc, lr, #4`, so the old value resumed 4 bytes too early |
| IRQ vector | ROM stand-in, branch to 0xF0100C58 | none needed: the firmware maps RAM at VA 0xFFFF0000 and writes its own table (0xF01009C8) |
| Handler | 0xF0100C58, taken from lori47's report | 0xF0DA01A0, installed at 0xF0482986. 0xF0100C58 is the undefined-instruction handler |
| Delivery | checked once per `run` call | checked once per counter tick, and when the CPU unmasks IRQs |
| Timer 44 | periodic, counted up | one-shot, counts down; a read returns the ticks left |

### Interrupt probe

To reach the interrupt code, a temporary build returned 1 from the gateway,
ignored stores to NOR and ran timer 44 far too fast. None of this is committed.

- The firmware enables line 44 and loads 0x8000 (4 s) at icount 40255496.
- The first interrupt went vector, 0xF0DA01A0, dispatcher 0xF02A9584 (reads 44),
  handler 0xF04829C2. The handler found no timeout and disabled the line. The
  scheduler loaded 0x8000 again, and the interrupted Thumb code resumed.
- 799 interrupts were delivered over 9 M instructions, with no repeat before a
  reload.
- That run ended in the firmware's reset routine (0xF029A26A). The ignored NOR
  stores are the likely cause \[I\].

### What blocks the first real interrupt

1. **Gateway 0xFFFF0808.** Called from 0xF04015F0 with r1 = 0x1F and
   r2 = 0x18013F2C, twice. lori47 returns 1, which the caller treats as success.
2. **NOR commands.** With the gateway answered, the next stop is at icount
   40288588: a halfword store of 0xF0 (reset to read mode) to flash 0x3FE0000.
3. **Time.** The first load of 4 s is 940 M instructions, above the example's
   limit of 100 M. Timer 36 (0x200401A8, loaded with 0x493E00, 0.5 s if its rate
   is 9.6 MHz \[I\]) should fire before it and is not modelled.

**Next fix:** the gateway, then the NOR command set, then timer 36.

### Transcript

Register list shortened to the entries that are new since the last stop.

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount   100000  pc 0xF01034C0
  ...
  icount 38818544  pc 0xF0D9FEC4
  icount 38933888  pc 0xF0220992
  stop: fault FETCH_UNMAPPED
  pc 0xFFFF0808 (Thumb, Rom), icount 38936414
  r0-r12: 30ECDF5C 1F 18013F2C FFFF0809 E0007F28 D80AA098 18013F2C FFFFFFFE 0 0 F1218D78 0 0
  sp E0007F18 lr F04015F3 cpsr 000001FF sctlr 0009317F
  IRQs delivered 0, INTC pending None, timer-44 load 0x0
  recent blocks: F01049C4 F0101C0E F0101C1A F0104BC8 F0104BCC F0101C1E F0101C46 F0101C5E F01049C8 F01049CC F01049D0 F0101C64 F0102370 F0102386 F01023AA F04015EA
  Flash 0xF0100000+0x1152000: 6706 loads, 0 stores
  Flash 0x00000000+0x4000000: 8 loads, 0 stores
  Flash 0x30100000+0x1152000: 94798 loads, 0 stores
  Ram 0x08000000+0x100000: 26333 loads, 8571 stores
  Ram 0x18000000+0x2000000: 4488929 loads, 3072973 stores
  registers touched: 85
    0x20022204 write x6, last 0xBB40000
    0x20022208 read  x9, last 0x8
    0x20022208 write x9, last 0x9
    0x20022210 read  x6, last 0x0
    0x20022210 write x3, last 0xDC
    0x20031C24 write x2, last 0x0
    0x20031C28 write x2, last 0xFFFF
    0x20031CC4 write x2, last 0x800000
    0x20031CC8 write x3, last 0x800000
    0x20031CE8 write x9, last 0x800000
    0x20031CF8 write x2, last 0x800000
    0x20031D08 write x1, last 0x10
    0x20031D14 write x10, last 0x800000
    0x20031D44 write x1, last 0x1
    0x20031D48 read  x2, last 0x0
    0x20031D4C write x1, last 0x0
    0x20031D84 write x1, last 0x1
    0x20031D8C write x1, last 0x0
    0x20031DC4 write x1, last 0x1
    0x20031DCC write x1, last 0x0
    0x2004012C write x1, last 0x0
    0x201EC000 write x11, last 0x0
    0x40000098 write x1, last 0x1
```

## 2026-12-26 (late night): semaphores modelled; stops in the timer calibration at 0xF03D259A

**Result:** the CBUS routine takes semaphore 0, does its transfer and releases
the semaphore. The boot clears `.bss`, starts the interrupt controller, timers
and clocks, and stalls at 0xF03D2598..0xF03D259E, waiting for the calibration
timer counter 0x20040490 to change.

### Semaphore semantics

From the firmware's code \[M\]; semaphore `n` is the word at 0x20040204 + 4*n:

| Operation | Code | Access |
|---|---|---|
| Init | 0xF03D2C18 | writes 1 to semaphores 0 to 5 |
| Take | 0xF03D35BC | reads until the value is at least 1 (signed); writes nothing |
| Release | 0xF03D35D4 | writes 0xFFFFFFFF |

- A take writes nothing, so if the hardware excludes other masters, the read
  itself must take the lock \[I\].
- The register cannot be plain storage. It would hold -1 after the first release,
  and the next take would never end.
- MCUSW has seven direct calls to take. Each one is followed by a release of the
  same semaphore. The block address appears in one literal pool only, the one
  these three routines share.
- lori47 does not emulate a semaphore: its harness writes 1 to the register
  before every read in 0x20040200..0x2004021F.

nemu returns a constant 1 for the six words. With the ARM as the only bus master
and every take released, a real semaphore would also read as free each time.

**Evidence gap:** nothing here shows what a busy semaphore reads as, or who else
takes them. When a DSP model shares these registers, they need real
take-on-read behavior. 0x20040200 and 0x2004021C stay unmodelled; lori47 returns
1 there too, but the firmware has not touched them.

### Iterations

| Item | 1 | 2 |
|---|---|---|
| Change | semaphores read 1 | stall detector ignores loops that store to memory |
| Stop | reported at icount 1500000, pc 0xF0105804 (ARM) | stall, pc 0xF03D259A (Thumb), loop entered at icount 3424308, reported at 3600000 |
| Loop | `subs r2, #16; stmhs r1!, {r3-r6}; bhi` | `str r0, [r3, #0x14]; ldr r1, [r3, #0x10]; cmp r1, r2; beq` with r3 = 0xFFD40480 |
| Cause | not a stall: clears 0xA614B8 bytes from VA 0xD803801C, icount 1371230 to 3412035 | counter 0x20040490 always reads 0xFFFFFFFF |
| Next fix | make the detector tell a clear from a poll | make the counter advance |

**Why it stalls now:** our stub of the calibration timer returns a constant. The
function at 0xF03D2572 writes 0 to the latch (+0x14), reads the counter (+0x10)
and repeats until the value changes. It then counts delay loops until the
counter has moved by more than 0x20. "Always expired" was the wrong model.

**Next fix:** derive the counter at 0x20040490 from the instruction count.
lori47 adds 0x100 per read by default. Its `FREECNT` option uses a rate instead,
and its notes give 131.072 kHz, four times the timer-44 tick. A per-read step
gets past the loop, but the result is stored as the delay calibration
(0xD8000FBC), so a rate is the better model.

### CBUS

One transfer has run, a write from 0xF03D2B72: device 1, register 0x10, value
0x2000, length field 0xF. The registers are still unmodelled:

| Register | Access |
|---|---|
| 0x20030704 | write 1 before the transfer, 0 after it; read by the wait routine 0xF03D2B48 |
| 0x2003072C | write 0xF |
| 0x20030720 | write 0x2000 (data) |
| 0x2003071C | write 0x50 (device << 6 \| register) |

**Divergence from lori47:** the wait routine returns at once if 0x20030704 reads
0. Ours does. lori47 backs the registers with RAM, so it reads back the 1, and
the firmware goes on to poll 0x20030708 until it is 0. Both paths report success,
but nemu skips the busy poll. A CBUS model must read 0x20030704 back.

Apart from that, the order in which registers are first accessed is the same as
on lori47's harness up to the stall.

### Interrupts

None delivered, so vector entry and handler return are still untested. The
timer-44 compare is 0 (disarmed).

**The global mask model in `intc.rs` is wrong.** It treats 0x40000088, 0x8C and
0x90 as enable bits for lines 0 to 95. The firmware writes 1 to 0x88 on entry to
a critical section (0xF02A95CA) and 1 to 0x8C on exit (0xF02A95C2) \[M,
code\]. They are strobes for one global mask bit: 0x88 masks, 0x8C
unmasks. lori47 found the same and adds that 0x90 reads the state and unmasks
when 0 is written \[M, lori47\]. The per-line state is set through 0x40000020
(line number) and 0x40000024 (2 = IRQ) \[M, lori47\]. With the current model
timer 44 can never be delivered: 0x8C = 1 enables line 32 only. This run does
not reach that problem. It must be fixed before the first interrupt.

### Transcript

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount  1300000  pc 0xF0101C24
  icount  1400000  pc 0xF010580C
  ...
  icount  3400000  pc 0xF0105808
  icount  3500000  pc 0xF03D259A
  icount  3600000  pc 0xF03D259A
  stop: stall: a full chunk in a tight loop
  pc 0xF03D259A (Thumb, Flash), icount 3600000
  r0-r12: 0 FFFFFFFF FFFFFFFF FFD40480 0 0 0 0 0 0 F1218D78 0 F0101F7B
  sp E0007F50 lr F03D258F cpsr 600001FF sctlr 0009317F
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  recent blocks: F03D259A F03D2598
  Flash 0xF0100000+0x1152000: 6706 loads, 0 stores
  Flash 0x00000000+0x4000000: 8 loads, 0 stores
  Flash 0x30100000+0x1152000: 68684 loads, 0 stores
  Ram 0x08000000+0x100000: 26333 loads, 8571 stores
  Ram 0x18000000+0x2000000: 4227594 loads, 3014528 stores
  registers touched: 62
    0x20030704 read  x2, last 0x0
    0x20030704 write x2, last 0x0
    0x2003071C write x1, last 0x50
    0x20030720 write x1, last 0x2000
    0x2003072C write x1, last 0xF
    0x20031C10 write x1, last 0xAAAA80F0
    0x20031C20 write x1, last 0x52825555
    0x20031C30 write x1, last 0x0
    0x20031C40 write x1, last 0x1400C00
    0x20031C50 write x1, last 0x1520
    0x20031C60 write x1, last 0x100
    0x20031C70 write x1, last 0x155555
    0x20031C90 write x1, last 0xF4C0
    0x20031CB0 write x1, last 0x0
    0x20031CC0 write x1, last 0x800000
    0x20031CD0 write x1, last 0x1
    0x20031CD4 write x1, last 0x6
    0x20031CE0 write x1, last 0x2000000
    0x20031CF0 write x1, last 0x20005780
    0x20031D00 write x1, last 0x8
    0x20031D10 write x1, last 0xFD00BBFF
    0x20031D20 write x1, last 0xE7DFB87F
    0x20031D30 write x1, last 0x397
    0x20032C10 write x1, last 0xACC2
    0x20032C18 read  x2, last 0x0
    0x20032C34 write x1, last 0x0
    0x20032C84 write x2, last 0x8000
    0x20032C88 write x3, last 0x8000
    0x20032CA8 write x2, last 0x3000
    0x20032CB0 write x1, last 0x3AC
    0x20032CB8 write x3, last 0x4
    0x20032CD8 write x2, last 0x3EF
    0x20032D80 read  x1, last 0x1
    0x20032D80 write x1, last 0x2F50
    0x20040104 write x1, last 0x1
    0x20040108 write x1, last 0x3
    0x20040120 write x1, last 0x0
    0x20040124 write x1, last 0x0
    0x20040130 write x1, last 0x0
    0x20040184 write x1, last 0x1
    0x20040188 write x1, last 0x3
    0x20040204 read  x1, last 0x1
    0x20040204 write x2, last 0xFFFFFFFF
    0x20040208 write x1, last 0x1
    0x2004020C write x1, last 0x1
    0x20040210 write x1, last 0x1
    0x20040214 write x1, last 0x1
    0x20040218 write x1, last 0x1
    0x20040308 write x1, last 0x600000
    0x20040388 write x1, last 0x1FE
    0x20040400 read  x4, last 0x0
    0x20040400 write x1, last 0x0
    0x20040484 write x1, last 0x1
    0x201EF000 write x34, last 0xC0000000
    0x201FD800 write x2, last 0xEF
    0x40000004 write x1, last 0x1
    0x40000010 write x1, last 0xFFFFFFFF
    0x4000001C write x1, last 0x0
    0x40000084 write x1, last 0x5
    0x40000088 write x4, last 0x1
    0x4000008C write x3, last 0x1
    0x40000094 write x1, last 0x1
```

## 2026-12-26 (night): boot info in SDRAM; past the mapper assert, stops at the 0x20040204 poll

**Result:** with the image table in SDRAM the mapper no longer asserts. All 53
mapping calls match lori47's harness (same PA, size, VA, attributes and order).
The MMU is on, BSE hands over to the main firmware, and the boot stalls
at 0xF03D35C4..0xF03D35D0, waiting for register 0x20040204 to read at least 1.

### Root cause of the assert

The mapper chooses its path at 0xF0103AEC \[M, its code\]:

- `tag4.base < image table < tag4.base + tag4.size`: the image table is in
  SDRAM. The NOR gap walk is skipped (branch at 0xF0103DE4) and the image span
  is identity-mapped (from 0xF0103FEE).
- Otherwise the table is taken to be in NOR. The mapper then identity-maps each
  part of the type-0 bank that no type-8 subregion covers. The first gap is
  `[0, 0x1000000)`, which hits the static section at VA 0 and asserts at
  0xF010368C.

So only the address of the image table (tag 0x0A) decides this. IRAM was never a
valid place for it. Confirmed on lori47's harness: its own layout passes, and
the same harness with our old IRAM addresses asserts at 0xF010368C and parks at
0xF010331A, as nemu did.

### What changed

`rm561_boot_info` in `crates/nemu-family-rap/src/bootinfo.rs` now builds
lori47's `default_cfg` layout. The tag payloads are the same as before.

| Block | Address | Size | Source |
|---|---|---|---|
| PASUBTOC | 0x18001000 | 0xEA40 | flash 0x492C0 |
| PAPUBKEYS | 0x1800FB00 | 0x600 | flash 0x582C0 |
| NOR_DATA_CF | 0x18010100 | 0x4C0 | flash 0x592C0 |
| Image table | 0x18010800 | 6 entries of 0x20 | MCUSW, the three copies, DSP0 (0xC1380000, 0x18B480), terminator |
| Tag list (`r2`) | 0x18020000 | 0xC4 | order: 0x0D, 0x0A, 5, 4, 7, 0x10, 0, 8, 8, 2 |

The boot example starts with IRAM and SDRAM mapped, because the boot info must
be in SDRAM before the first instruction. It is now one run, not a loop
that adds RAM windows. Its instruction limit went from 1 M to 100 M.

### Reference mapping sequence (lori47 harness, retail 09.98)

Calls to the mapper at 0xF01037A2: r0 = PA, r1 = size, r2 = VA, r3 = pointer to
the attribute word. The harness has the `MAP` print, but its code hook does not
cover that address by default; add 0xF01037A2 to the `UC_HOOK_CODE` address
list. lori47's instruction count is an estimate (block bytes / 2), so only the
order and arguments are comparable, not the counts.

| # | lori47 count | nemu icount | PA | Size | VA | Attributes |
|---|---|---|---|---|---|---|
| 1 | 32842 | 32808 | 0x00000000 | 0x100000 | 0x00000000 | 0xC4 |
| 2 | 33023 | 32985 | 0x20100000 | 0x100000 | 0xFFB00000 | 0x185 |
| 3 | 33204 | 33162 | 0x40000000 | 0x1000 | 0xFFC00000 | 0x405 |
| 4 | 36088 | 36042 | 0x20010000 | 0x1000 | 0xFFD10000 | 0x5 |
| 5 | 38975 | 38925 | 0x20020000 | 0x3000 | 0xFFD20000 | 0x405 |
| 6 | 39347 | 39293 | 0x20030000 | 0x7000 | 0xFFD30000 | 0x405 |
| 7 | 39947 | 39889 | 0x20040000 | 0x4000 | 0xFFD40000 | 0x405 |
| 8 | 40376 | 40314 | 0x20050000 | 0x3000 | 0xFFD50000 | 0x405 |
| 9 | 40748 | 40682 | 0x14000000 | 0x1000 | 0xFFE00000 | 0x405 |
| 10 | 43632 | 43562 | 0xFFFF0400 | 0xFC00 | 0xFFFF0400 | 0x244 |
| 11 | 56892 | 56818 | 0x00000000 | 0x100000 | 0xFF100000 | 0x40D |
| 12 | 57073 | 56995 | 0x04000000 | 0x100000 | 0xFF200000 | 0x40D |
| 13 | 57254 | 57172 | 0x00000001 | 0x100000 | 0xE0004000 | 0x105 |
| 14 | 60734 | 60648 | 0x08000000 | 0x4000 | 0xFF000000 | 0x605 |
| 15 | 73149 | 73059 | 0x19F00000 | 0x100000 | 0xE0800000 | 0x405 |
| 16 | 73795 | 73701 | 0x30100000 | 0x1152000 | 0xF0100000 | 0x44 |
| 17 | 83156 | 83014 | 0x00000000 | 0xB000 | 0xC0000000 | 0x4 |
| 18 | 86646 | 86500 | 0x01000000 | 0x3000000 | 0xC1000000 | 0x44 |
| 19 | 92235 | 91991 | 0x00000000 | 0xB000 | 0xC0000000 | 0x4 |
| 20 | 94517 | 94269 | 0x18001000 | 0x10000 | 0x18001000 | 0x544 |
| 21 | 98354 | 98102 | 0x18100000 | 0x1D6B000 | 0xD8000000 | 0x5C5 |
| 22 | 173276 | 172950 | 0x1800A000 | 0x6000 | 0xE1002000 | 0x1C4 |
| 23 | 176411 | 176081 | 0x18011000 | 0xEF000 | 0xE1101000 | 0x1C4 |
| 24 | 191494 | 191132 | 0x19E6B000 | 0x95000 | 0xE1203000 | 0x1C4 |
| 25 | 202017 | 201633 | 0x18000000 | 0x4000 | 0xD0000000 | 0x101 |

Calls 26 to 53 each map one 4 KB page with attributes 0x101, at PA 0x1800N000
and VA 0xD000N000 (lori47 count 208513 to 286615, nemu icount 208125 to
286119). N, in order: `8 8 9 8 6 9 9 9 8 7 4 4 4 5 8 8 9 8 6 9 9 9 8 7 4 4 4 5`.

Call 20 is the image-span identity map that replaces the failing
`{0, 0x1000000, VA 0}` call.

### Iteration

| Item | Value |
|---|---|
| Stop | stall, pc 0xF03D35CA (Thumb), loop entered at icount 1307460, reported at 1500000 |
| Loop | `ldr r0, [r1, #4]; cmp r0, #1; blt` with r1 = 0xFFD40200 (PA 0x20040200) |
| Caller | 0xF03D2B9A in 0xF03D2B72, which then writes 0xFFD30704 and 0xFFD3072C (PA 0x20030704, the CBUS block) |
| Before it | the firmware wrote 1 to 0x20040204..0x20040218 (six words) |
| Interrupts | none delivered; the global mask registers 0x40000088/8C are now in use |

**Why it stalls:** the register is unmodelled and reads 0.

**Hypothesis \[I\]:** 0x20040204..0x20040218 are hardware semaphores. A read of
1 means the lock was free and is now taken; the release routine at 0xF03D35D4
writes 0xFFFFFFFF. The CBUS driver takes number 0 before each transfer. lori47
answers 1 to every read in 0x20040200..0x2004021F and gets past this point
\[M, lori47\].

**Next fix:** model the six semaphores (or return 1, as lori47 does), then
expect the CBUS registers at 0x20030700 to be the next missing block.

### Evidence updates

- "BSE identity-maps the image span" when the table is in SDRAM: proven, call 20.
- SDRAM at PA 0x18000000 stays \[I\]. The firmware accepts it, but it reads the
  address from our own tag, so this is no proof of the real one.
- The `0x20050014` and `0x20032D14` accesses of the previous entry belong to
  `hw_reset_generate`; this run does not touch them.
- The IRAM-layout note that lori47's image table has no terminator was wrong. It
  has one (name byte 0xFF), and ours has one again.

### Transcript

```text
reset, entry 0xF01003D0, tags at 0x18020000, image table at 0x18010800
  icount   100000  pc 0xF01034C0
  icount   200000  pc 0xF01036DA
  icount   300000  pc 0xF01044FE
  icount   400000  pc 0xF0101C02
  icount   500000  pc 0xF0104BC8
  icount   600000  pc 0xF01049C8
  icount   700000  pc 0xF01023AC
  icount   800000  pc 0xF0102852
  icount   900000  pc 0xF0101BEA
  icount  1000000  pc 0xF0101C04
  icount  1100000  pc 0xF0104BCC
  icount  1200000  pc 0xF01049CC
  icount  1300000  pc 0xF0101C24
  icount  1400000  pc 0xF03D35C4
  icount  1500000  pc 0xF03D35CA
  stop: stall: a full chunk in a tight loop
  pc 0xF03D35CA (Thumb, Flash), icount 1500000
  r0-r12: 4 FFD40200 F 2000 40 1 10 F 0 0 0 0 55555555
  sp E0007F30 lr F03D2B9F cpsr 800001FF sctlr 0009317F
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  recent blocks: F03D35C4 F03D35C6
  Flash 0xF0100000+0x1152000: 6706 loads, 0 stores
  Flash 0x00000000+0x4000000: 8 loads, 0 stores
  Flash 0x30100000+0x1152000: 7740 loads, 0 stores
  Ram 0x08000000+0x100000: 26333 loads, 8571 stores
  Ram 0x18000000+0x2000000: 1165622 loads, 232417 stores
  registers touched: 33
    0x20031C10 write x1, last 0xAAAA80F0
    0x20031C20 write x1, last 0x52825555
    0x20031C30 write x1, last 0x0
    0x20031C40 write x1, last 0x1400C00
    0x20031C50 write x1, last 0x1520
    0x20031C60 write x1, last 0x100
    0x20031C70 write x1, last 0x155555
    0x20031C90 write x1, last 0xF4C0
    0x20031CB0 write x1, last 0x0
    0x20031CC0 write x1, last 0x800000
    0x20031CD0 write x1, last 0x1
    0x20031CD4 write x1, last 0x6
    0x20031CE0 write x1, last 0x2000000
    0x20031CF0 write x1, last 0x20005780
    0x20031D00 write x1, last 0x8
    0x20031D10 write x1, last 0xFD00BBFF
    0x20031D20 write x1, last 0xE7DFB87F
    0x20031D30 write x1, last 0x397
    0x20032CB0 write x1, last 0x3AC
    0x20032CB8 write x1, last 0x8
    0x20032CD8 write x1, last 0x1ED
    0x20040204 read  x6877, last 0x0
    0x20040204 write x1, last 0x1
    0x20040208 write x1, last 0x1
    0x2004020C write x1, last 0x1
    0x20040210 write x1, last 0x1
    0x20040214 write x1, last 0x1
    0x20040218 write x1, last 0x1
    0x20040400 read  x2, last 0x0
    0x201EF000 write x34, last 0xC0000000
    0x201FD800 write x2, last 0xEF
    0x40000088 write x3, last 0x1
    0x4000008C write x1, last 0x1
```

## 2026-12-26 (evening): interrupt controller + timer modeled; the 0xF01031E0 "stall" came from reading the wrong bytes

**Result:** boot now runs through the whole boot-info consumer, allocates and
zeroes the L1 page table in SDRAM, builds every MMU window (static table,
IRAM, reserved SDRAM, the MCUSW XIP window at VA 0xF0100000 and the NOR window
at VA 0xC1000000) and then parks in the firmware's reset driver after a failed
assertion in the mapper. IRQs are wired end-to-end (INTC, timer 44, vector
fetch) but not exercised yet: the firmware has not reached interrupt setup.

### Correction to the previous iteration

The 2026-12-26 morning entry claims the loop at 0xF01031E0 polls RAM at
0x080030F8 via `ldr r0, [sp, #0x1d8]`. That listing was made from the
raw FPSX bytes instead of the built NOR image, so every instruction after the
wrong first word was garbage. With the correct flash mapping
(`VA 0xF0100000 = flash 0x140000`, verified against the entry word
`0xE24F4008` at 0xF01003D0), 0xF01031CC is an **image-table name search**:
0x20-byte entries, name at `+0x14`, terminator = name byte 0xFF, `strcmp`
against the entry name, and `find_image` returns `table + entry->offset`.
r0 pinned at 0x4E was `strcmp("NOR_DATA_CF", "")` against zero-filled RAM
past our table. There was never a mailbox at 0x080030F8.

### What was fixed (boot-info payloads against the firmware walkers and the
working lori47 `default_cfg`, research/rm561-2700/boot.py [M])

- Image-table entries: name at `+0x14` (the old table put it at `+0x10`),
  all-0xFF terminator, entry `offset` is **relative to the table** (lori47's
  DSP0 target 0xC1380000 = table + offset), so the table must live in RAM;
  ours sits in IRAM at 0x08014000 with RAM copies of PASUBTOC/PAPUBKEYS/
  NOR_DATA_CF below it (negative offsets, like lori47's SDRAM layout).
- Tag 0x00 payload is seven words `[size, base, manid, devid, 0, 0, 0]`
  (shorter and NOR init reads the ids from the next tag [M, lori47]);
  the map walker reads it as a region `{size, base}` like every other tag.
- Tag 0x08 payload is six words `[size, base, 0, 0, 0, 0]`.
- Tag 0x07 `{0x100000, 0x19E00000}` is required (absent: alloc assert
  lr 0xF01C2DFD [M, lori47]).
- NOR chip answers at **PA 0** (flash offset = physical address) and MCUSW
  also at **PA 0x30100000** (the constructed type-8 base of the VA formula);
  the MMU-on maps translate VA 0xCxxxxxxx to those PAs [M, lori47 physical map].
- `0x20050014` bit 1 and `0x20032D80` bit 0 answer "ready" (bounded polls
  followed by a deliberate `b .` park; the second is lori47's clock-ready
  bit [M]).

### Interrupt plumbing (delivered, not yet exercised by boot)

- `RapIntc` at PA 0x40000000: pending IRQ number at `+0x08` (0xFFFFFFFF =
  none), global masks `+0x88/+0x8C/+0x90` (bit set = enabled, reset 0),
  ack pair 0x20101000 (word, latches in-service) / 0x20100800 (byte 3).
  Evidence: the firmware's dispatcher at 0xF02A9584: it reads
  pending, writes the number to the ack, byte 3 to the byte-ack, calls the
  handler table at 0xD80A8EE4, re-reads pending. Unit tests cover pending
  read, mask gating, ack semantics, lowest-line-wins.
- Timer 44 at PA 0x20040128 (compare [M, lori47]): icount-driven counter,
  periodic, line held until reprogrammed; `RapMachine::run` ticks it per chunk
  and mirrors pending into `interrupt_assert`.
- IRQ delivery: the c3emu-derived core only *stops the run* on an asserted
  line (no exception entry), so `RapMachine` performs the architectural entry
  (SPSR_irq/LR_irq/mode switch, pc = vector). The vector page is a 4 KB
  read-only stand-in at 0xFFFF0000: IRQ vector branches to the observed
  handler 0xF0100C58 [M, lori47], other slots self-loop [I]. **Wrong handler, see the
  2026-12-27 entry.**

### Path

| Step | Where | What happened |
|---|---|---|
| 1 | 0xF01003D0 | Entry, magic 0x067308CA stored at 0x08002800 |
| 2 | 0xF0102A56 | Tag scan passes with the corrected tag list |
| 3 | 0xF0102B08 | Image-table consumer finds NOR_DATA_CF (entry lookup now works) |
| 4 | 0xF0104432 | First SDRAM touch: L1 table region, needs SDRAM window |
| 5 | 0xF0103474 | Mapper builds all static + tag windows, incl. VA 0xF0100000 |
| 6 | 0xF010368C | **Assert**: mapper's coarse-table check, then hw_reset_generate(13) parks |

### Why it stops

The mapper's bank-gap map: with the type-0 bank {0x40000000, 0} and type-8
subregions MCUSW {0x1152000, 0x30100000} + NOR {0x3000000, 0x1000000}, the
walker maps the uncovered bank prefix `[0, 0x1000000)` **identity at VA 0**
(observed split-map call `{base 0, size 0x1000000, va 0}` from 0xF0103E6E).
The static MMU table already mapped VA section 0 (`0x00000000/1M -> 0x00000000`,
a section), and the gap map's adjust path expects a coarse page table and
asserts (site 2 = the L1 type bits, lr 0xF0103691). The fatal-assert helper
(0xF010281C, "Failed assertion @ 0x%08X") calls `hw_reset_generate(13)`
(0xF01032CC, prints "hw_reset_generate(%d)"), which parks in `b .` at
0xF010331A — the observed stop.

**Resolved in the night entry above:** the gap walk runs only when the image
table is outside the tag-4 SDRAM. Moving the boot info to SDRAM avoids it.

### Transcript

```text
boot info: 232 bytes of tags + 192 bytes of image table + 3 RAM image copies
iteration 1: reset, entry 0xF01003D0, 0 RAM window(s)
  stop: fault WRITE_UNMAPPED
  pc 0xF010041A (Thumb, Flash), icount 22
  access: 4-byte store of 0x67308CA at 0x08002800 (Unmapped)
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  fix: map RAM 0x08000000+0x100000 ([M] IRAM, porting inventory 2.2 boot tag 5 (1MB max)

iteration 2: reset, entry 0xF01003D0, 1 RAM window(s)
  boot info written to IRAM: tags at 0x08023800, image table at 0x08014000
  stop: fault WRITE_UNMAPPED
  pc 0xF0104432 (Thumb, Flash), icount 3943
  access: 4-byte store of 0x0 at 0x18000000 (Unmapped)
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  recent blocks: F0102A56 F0102A64 F0102A76 F0104386 F010439A F01043D2 F0104410 F010339C F0103434 F01033A6 F01033BC F0104514 F0104522 F01033C8 F0103424 F010441E
  fix: map RAM 0x18000000+0x2000000 ([I] SDRAM, porting inventory 2.2 boot tag 4)

iteration 3: reset, entry 0xF01003D0, 2 RAM window(s)
  boot info written to IRAM: tags at 0x08023800, image table at 0x08014000
  icount   100000  pc 0xF010331A
  icount   200000  pc 0xF010331A
  stop: stall: a full chunk in a tight loop
  pc 0xF010331A (Thumb, Flash), icount 200000
  r0-r12: 20032D00 2 20050000 F01032E1 27FF 0 0 F01054E8 0 0 0 0 0
  sp 08002E28 lr F01032EF cpsr 000001FF sctlr 0009117C
  IRQs delivered 0, INTC pending None, timer-44 compare 0x0 flag false
  recent blocks: F010331A
  Flash 0xF0100000+0x1152000: 5282 loads, 0 stores
  Ram 0x08000000+0x100000: 10828 loads, 65583 stores
  Ram 0x18000000+0x2000000: 99 loads, 7976 stores
  registers touched: 4
    0x20032D14 write x1, last 0x2
    0x20050014 read  x1, last 0x2
    0x201EF000 write x58, last 0x0
    0x201FD800 write x4, last 0xEF
  no documented fix, stopping here
```

The park at 0xF010331A is `hw_reset_generate`'s deliberate `b .`; the reset
reason was 13 (failed assertion) — under tracing the assert fires at the
mapper's 0xF010368C with the `{base 0, size 0x1000000, va 0}` split-map call
right before it.

## Boot-info tag list format

The firmware expects a tag list in RAM, pointed to by `r2` at entry. Each tag
has the format:

```
+0: type (u32 little-endian)
+4: size (u32, includes header)
+8: payload (size - 8 bytes)
```

Known tag types from the porting inventory and code analysis:

| Type | Name | Payload | Evidence |
|---|---|---|---|
| 0x00 | NOR bank | size, base, manid, devid, 0, 0, 0 (seven words; read as a region `{size, base}` by the map walker) | [M] |
| 0x02 | End of list | (none) | [I] |
| 0x03 | Link to next list | next_ptr (u32) | [I] |
| 0x04 | SDRAM region | size (u32), base (u32) | [I] |
| 0x05 | IRAM region | size (u32), base (u32) | [I] |
| 0x08 | NOR subregion | size (u32), base (u32) | [I] |
| 0x0A | Image table pointer | ptr (u32) | [I] |
| 0x0D | Power-on reason | reason (u32) | [I] |
| 0x10 | Reserved region | size (u32), base (u32) | [I] |

The VA formula for NOR regions: `VA = 0xC0000000 + (type8_base - type0_base)`.

### Image table format

The image table (pointed to by tag 0x0A) has 0x20-byte entries:

```
+0x00: offset (i32, relative to the table base; the lookup returns table + offset)
+0x04: size (u32)
+0x08: (u32)
+0x0C: (u32)
+0x10: (u32)
+0x14: name (12 bytes, null-padded)
```

The name search (0xF01031CC) ends when an entry's name byte 0 is 0xFF; the
offset field is relative to the table base (tag 0x0A payload). The table must
lie inside the tag-4 SDRAM region (check at 0xF0103AEC) [M]; small images sit
next to it as RAM copies [M, lori47 default_cfg].

Required images: MCUSW, PASUBTOC, PAPUBKEYS, DSP0, NOR_DATA_CF.

## 2026-12-26: boot with synthetic tag list

**Result:** the firmware now passes the tag-list scan and runs for ~200,000
instructions before entering a polling loop. The MMU is still off. No LCD,
interrupt controller, timer, DSP mailbox or secure-ROM access happened.

### Setup

- NOR contents built from the FPSX data records and certificates.
- NOR visible at `0xC0000000 + flash offset`, and MCUSW (flash `0x140000`) at
  `0xF0100000` [M].
- IRAM: 1 MB at `0x08000000` [I] (increased from 16 KB after observing stack
  accesses beyond the initial window).
- Boot-info tag list and image table written to IRAM, `r2` set to tag list.
- Known peripheral blocks log accesses and read as 0.

### Path

| Step | Where | What happened |
|---|---|---|
| 1 | `0xF01003D0` | Entry code compares its address with its link address and passes |
| 2 | `0xF010041A` | Sets `sp = 0x08004000`, stores to `0x08002800` |
| 3 | `0xF0104AEC` | Cache clean loop finishes |
| 4 | `0xF01045EC` | `bse_pre_init` starts. Writes to `0x201EF000` and `0x201FD800` |
| 5 | `0xF0102A46` | Tag list scan begins (r2 now points to our synthetic list) |
| 6 | `0xF0102A56` | **Passes** - tag 0x0A found, image table pointer valid |
| 7 | `0xF0102B08` | Image table consumer runs |
| 8 | `0xF01031E0` | Enters polling loop (stall) |

### What this shows

- The synthetic tag list is correctly formatted and the firmware accepts it.
- The image table with MCUSW, PASUBTOC, PAPUBKEYS, DSP0, and NOR_DATA_CF is
  found.
- The firmware progresses to `0xF01031E0` and enters a tight loop, likely
  polling for hardware status (LCD, DSP mailbox, or timer).
- The unmodelled register writes to `0x201EF000` and `0x201FD800` continue
  (debug trace port).

### Why it stalls

**Evidence from tracing:** The loop at `0xF01031E0` does **not** poll any peripheral
registers directly. The "registers touched" output shows only the debug trace port
writes at `0x201EF000` and `0x201FD800` (from `bse_pre_init`, unrelated to the loop).

The loop's code reads from **RAM at `0x080030F8`** (via
`ldr r0, [sp, #0x1d8]` with sp=0x08002F20). The value at this location never
changes, causing the infinite loop.

This RAM location is likely a **mailbox or completion flag** that would be written
by:
- A DMA transfer completion (DMA controller not modeled)
- An interrupt handler (interrupt controller not modeled)
- A timer callback (timer device not modeled)

The lori47 porting inventory notes that IRQ 44 (timer at PA `0x20040128`) and
the DSP mailbox (PA `0x20036704` bit 2) are polled later in boot, but those
accesses would happen through the interrupt controller or direct peripheral
reads, which we don't see here.

**Root cause:** The loop at `0xF01031E0` reads from **RAM at `0x080030F8`** (via
`ldr r0, [sp, #0x1d8]` with sp=0x08002F20). This location is a **mailbox or
completion flag** that should be written by hardware (DMA, interrupt controller,
or timer callback) that is not modeled.

The loop does **not** poll any peripheral directly - all memory accesses are to
RAM or flash. The "registers touched" output confirms no MMIO accesses from the
loop itself.

**Evidence:**
- The code has `ldr r0, [sp, #0x1d8]` at 0xF01031DE, reading from 0x080030F8
- Register state at stall: r0=0x4E (value never changes)
- No peripheral reads in the 0x200xxxxx range during the stall window
- Calibration timer model at PA 0x20040480 did not affect the loop (confirmed:
  loop doesn't access this peripheral)

**What would unblock this:**
1. Model the interrupt controller at PA 0x40000000 and timer IRQ 44 at PA 0x20040128,
   allowing timer callbacks to update RAM mailboxes
2. Model the DMA controller (if present) that writes completion status to RAM
3. Identify the specific firmware function that should initialize 0x080030F8 and
   HLE its expected behavior

**Iteration summary:**
- Iteration 1: Mapped 1MB IRAM at 0x08000000 (per boot tag 5 evidence)
- Iteration 2: Stall at 0xF01031E0, icount=200,000, polling RAM mailbox 0x080030F8
- Added calibration timer model at PA 0x20040480 (did not affect this stall)

**Next iteration hypothesis:** The mailbox at 0x080030F8 is written by an interrupt
handler or DMA completion. Model the INTC at PA 0x40000000 and timer at PA 0x20040128
to generate the expected interrupt, or HLE the initialization of this mailbox.

### Transcript

```text
boot info: 128 bytes of tags + 192 bytes of image table
iteration 1: reset, entry 0xF01003D0, 0 RAM window(s)
  stop: fault WRITE_UNMAPPED
  pc 0xF010041A (Thumb, Flash), icount 22
  access: 4-byte store of 0x67308CA at 0x08002800 (Unmapped)
  r0-r12: 0 0 0 0 67308CA 8002800 0 0 0 0 0 0 0
  sp 08004000 lr 00000000 cpsr 200001FF sctlr 00090078
  recent blocks: F01003D0 F0100410
  Flash 0xF0100000+0x1152000: 46 loads, 0 stores
  registers touched: 0
  fix: map RAM 0x08000000+0x100000 ([M] IRAM, porting inventory 2.2 boot tag 5 (1MB max)

iteration 2: reset, entry 0xF01003D0, 1 RAM window(s)
  boot info written to IRAM: tags at 0x080000C0
warning: unmodelled register 0x201EF000 [irq-ack]: write 0xC7
warning: unmodelled register 0x201FD800 [irq-ack]: write 0xEF
  icount   100000  pc 0xF0102A10
  icount   200000  pc 0xF01031E0
  stop: stall: a full chunk in a tight loop
  pc 0xF01031E0 (Thumb, Flash), icount 200000
  r0-r12: 4E 0 4E 0 80468A0 F0102E84 0 0 0 0 0 0 0
  sp 08002F20 lr F01031DF cpsr 200001FF sctlr 0009117C
  recent blocks: F0102A10 F01031E6 F01031D4 F0102A08 F0102A0E F01031DE
  Flash 0xF0100000+0x1152000: 18859 loads, 0 stores
  Ram 0x08000000+0x100000: 27154 loads, 476 stores
  registers touched: 2
    0x201EF000 write x19, last 0x0
    0x201FD800 write x1, last 0xEF
  no documented fix, stopping here
```

## 2026-12-26: first boot, stops at the missing boot-info tag list

**Result:** the firmware runs 1,122 instructions from `0xF01003D0` and then
needs data that the boot loader normally hands over. The MMU is still off. No
LCD, interrupt controller, timer, DSP mailbox or secure-ROM access happened.

### Setup

- NOR contents built from the FPSX data records and certificates.
- NOR visible at `0xC0000000 + flash offset`, and MCUSW (flash `0x140000`) at
  `0xF0100000` [M].
- All registers 0 at entry. No RAM mapped at first.
- Known peripheral blocks log accesses and read as 0.

### Path

| Step | Where | What happened |
|---|---|---|
| 1 | `0xF01003D0` | Entry code compares its address with its link address and passes |
| 2 | `0xF010041A` | Sets `sp = 0x08004000`, stores `0x067308CA` to `0x08002800`: unmapped |
| fix | | Mapped 16 KB RAM at `0x08000000` ([M], boot tag 5 in the [porting inventory](../research/2026-12-26-c3emu-core-porting-inventory.md)) and restarted |
| 3 | `0xF0104AEC` | Cache clean loop finishes |
| 4 | `0xF01045EC` | `bse_pre_init` starts. It writes bytes to `0x201EF000` (19 times) and `0x201FD800` (once) |
| 5 | `0xF0102A56` | Tag search for type `0x0A` loads from address 0: unmapped. **Stop** |

### What this shows

- The tag list pointer is the **third entry argument, `r2`** [I]. The value
  the search receives is loaded from the stack slot where `bse_pre_init` pushed
  `r2`, and we enter with `r2 = 0`.
- A tag starts with a type word and a size word. Type 2 ends the list; type 3
  continues at the pointer in its third word [I, code at `0xF0102A46`]. This
  agrees with the porting inventory.
- `0x201EF000` and `0x201FD800` look like a debug trace port [I]. The writes
  happen inside the call that formats
  `BSE: bse_pre_init(0x%08X, 0x%08X, 0x%08X, 0x%08X)`, and `0xEF` is that call's
  first argument.
- The entry code lies in the MCUSW *certificate*, not in a data record. The FPSX
  loader used to start certificate data one byte early, which corrupted it. This
  run needed that fix.

### Why it stops here

Mapping RAM at address 0 would only turn the fault into a search through zeros.
The firmware needs a real tag list, and the notes do not fully define one:

- Tag `0x0A` must point to an image table. The inventory gives its entry size
  and some fields, not all of them.
- The physical bases in tags 0 and 8 are described there as constructed to fit a
  formula, not as known hardware addresses. The SDRAM base in tag 4 is inferred.

**Next step:** read the image-table consumer (`0xF0102B08` onwards) to get the
full entry layout, build the tag list as a boot-loader stand-in, and pass it in
`r2`.

### Transcript

```text
iteration 1: reset, entry 0xF01003D0, 0 RAM window(s)
  stop: fault WRITE_UNMAPPED
  pc 0xF010041A (Thumb, Flash), icount 22
  access: 4-byte store of 0x67308CA at 0x08002800 (Unmapped)
  r0-r12: 0 0 0 0 67308CA 8002800 0 0 0 0 0 0 0
  sp 08004000 lr 00000000 cpsr 200001FF sctlr 00090078
  recent blocks: F01003D0 F0100410
  Flash 0xF0100000+0x1152000: 46 loads, 0 stores
  registers touched: 0
  fix: map RAM 0x08000000+0x4000 ([M] IRAM, porting inventory 2.2 boot tag 5)

iteration 2: reset, entry 0xF01003D0, 1 RAM window(s)
warning: unmodelled register 0x201EF000 [irq-ack]: write 0xC7
warning: unmodelled register 0x201FD800 [irq-ack]: write 0xEF
  stop: fault READ_UNMAPPED
  pc 0xF0102A56 (Thumb, Flash), icount 1122
  access: 4-byte load at 0x00000000 (Unmapped)
  r0-r12: 0 A 0 8003FE0 0 0 A 0 0 0 0 0 0
  sp 08002F50 lr F0104643 cpsr 400001FF sctlr 0009117C
  recent blocks: F010460E F010498C F0104990 F0104994 F0104612 F0104998 F010499C F01049A0 F0104622 F010462C F0102A22 F0102A2C F0102A28 F0104634 F0102A46 F0102A56
  Flash 0xF0100000+0x1152000: 621 loads, 0 stores
  Ram 0x08000000+0x4000: 23 loads, 138 stores
  registers touched: 2
    0x201EF000 write x19, last 0x0
    0x201FD800 write x1, last 0xEF
  no documented fix, stopping here
```
