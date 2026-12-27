# Reviving the physical phones

nemu doesn't strictly need live hardware (djr/ngfxe proved firmware-first works), but real units give: per-unit EEPROM dumps, vibra/buzzer measurements for haptics fidelity, ADC calibration reference values, and that 3310 nostalgia on the bench.

## Parts and tools

| Item | For |
|---|---|
| BLC-2 battery | 3310 |
| BL-5C battery | 2700 |
| MP1584EN buck module (4.5–28 V in, 0.8–20 V out, 22 × 17 mm) | Powers the 3310 through the adapter |
| P50-J1 pogo pins (nominal 0.68 mm barrel); 4 needed | 3310 service pads, data only |
| A classic ESP32 board with 4 MB flash | 3310 service cable |
| Micro-USB data cable | 2700 |
| 3D printer, for the adapter below | 3310 |
| Nokia charger with 3.5 mm (3310) and 2 mm (2700) plugs | Both |
| 75 kΩ (or 68 kΩ + 5.6 kΩ in series) and 47 kΩ resistors | BSI and BTEMP |
| Thin wire; brass, nickel strip or copper tape | Adapter wiring and battery contacts |
| Multimeter, calipers | Both |

Not needed for now:

- **Charger relay:** it only automates retries. The tool's `--power button` mode works without one.
- **Pogo pin sockets:** wires can be soldered straight to the pin tails.
- **NOR programmer or TSOP48 adapter:** the 2700's flash package is unconfirmed (see the 2700 section).
- **FBUS box (ATF, JAF):** only worth buying if USB recovery of the 2700 fails.

## Nokia 3310 — likely just the battery

1. **Battery.** Original packs: BLC-2 (Li-ion) or BMC-3 (NiMH — likely dead beyond revival after 20+ years). Cheapest safe route: bench/bench-lab PSU at **3.7–3.8 V** on VBAT with **~73.7 kΩ on BSI** and **47 kΩ (NTC) on BTEMP** — verified working on a real 3310 without a battery. Or buy a fresh BLC-2 (still manufactured) / a protected 3.7 V cell wired to the contacts.
   - **An old pack that reads 0 V** may only have tripped its protection circuit, but a Li-ion cell left flat for a long time is unsafe to recharge: [Battery University](https://www.batteryuniversity.com/article/bu-808a-how-to-awaken-a-sleeping-li-ion) says not to boost one that has spent a week or more below 1.5 V. Recycle it and use the new BLC-2 or the powered adapter. Check the label first, because BMC-3 packs are NiMH.
2. **Charger.** ACP-7/ACP-8/LCH-9, with a working battery fitted. Labels give the output under load: [3.7 V / 355 mA for an ACP-7X](https://groups.google.com/g/uk.telecom.mobile/c/zz5ZB55Ge24), 5.7 V / 800 mA for an ACP-12. Unloaded output can be much higher: [8.25 V measured on an AC-3E](http://commonemitter.blogspot.com/2020/03/nokia-ac-3e-charger.html) rated 5 V. The sibling 3390's manual gives the phone's charger input as 8.4 V nominal, 12 V / 850 mA maximum (research/2026-12-26-3310-hardware.md §2.14). Never connect a charger straight to a battery: the phone controls the charging.
3. **Check it boots.** Power key must be held ~62 ms for CCONT to latch power-on. If it boots: it registers (SIM) or shows "Insert SIM" — that's success.
4. **If dead**: usual suspects per repair hints v3.0 — flash corruption ("CONTACT SERVICE"), ST flash pre-05/2001 power-off bug, CCONT/COBBA solder. Full self-test tree in the RH PDF (see research report §2.5).
5. **"Acting dead" trap**: with a charger reported, the firmware boots into charging-only state — matters for emulator battery model, matters on the bench when USB-tethered.

## Service cable + dumping (3310)

- Service pads under battery (X201): **1 FBUS_TX, 2 FBUS_RX, 3 GND, 4 MBUS**. Logic ~2.8 V. Cable connectors use another numbering, so check pad 3 for continuity to battery minus before wiring.
- A plain USB-UART (also with Gammu/gnokii) does FBUS service work, but **cannot dump flash**: the boot-ROM loader protocol is clocked synchronous serial (needs a clock line — the old parallel-port flasher's raison d'être).
- **Cleanest path: [ESP32 service tool](https://github.com/djr-747/nokia-dct3-esp32-service-tool)** (GPL-2, bench-tested on a real 3310): dumps full flash twice with verify, writes, imports FIASCO packages, repairs checksums/FAID.
- After flashing/dumping, Gammu over the FBUS PTY (both djr's emulator and the tooling) gives a conformance harness.
- Note: your dump contains your IMEI/personal data — prefer the clean public v5.79 reference image for emulation; keep personal dumps for calibration/battery-model measurements. Never commit a dump.

### Adapter

The pads sit under the battery, so the adapter has to replace the battery and power the phone. Use the [3D-printed F-Bus adapter](https://hackaday.io/project/183154-nokia-3310-f-bus-adapter) (37.6 × 53 × 7.6 mm). It has four edge slots for the battery contacts and a 2 × 2 group of pogo holes. Its author's photos show a 3310 booting to "Insert SIM card" with it.

1. The holes are meant for 2 mm sockets. Measure the P50 pins, resize the holes in the STL (about 0.8 mm) and print a small test piece first.
2. Glue the pins in and solder wires to the tails. Be quick: heat can ruin the spring.
3. Power the buck from its own 5 V USB supply. **Set it to 3.8 V with a multimeter before it touches the phone.**
4. Fit metal contacts in the slots. Wire the buck to VBATT and GND, 75 kΩ from BSI to GND, and 47 kΩ from BTEMP to GND. Take the contact order from the phone or an old battery.
5. Join the buck, phone and ESP32 grounds.

Without the adapter, thin wires can be soldered to the pads and routed out past a BLC-2, if there is room.

### ESP32 wiring

| ESP32 | 3310 pad |
|---|---|
| GPIO19 | 1, FBUS_TX |
| GPIO18 | 2, FBUS_RX |
| GND | 3, GND |
| GPIO25 + GPIO27, joined | 4, MBUS |

GPIO21 drives the optional charger relay; leave it unconnected.

**Voltage risk:** direct wiring puts up to 3.3 V on the phone's pins. Nokia's published limit for the related 8210 is 2.85 V. The tool's author reports no damage. Flash reads only use a weak pull-up, but FBUS service mode actively drives 3.3 V, so add a level shifter before using it. The author's proposed level-shifter circuit is untested.

### ESP32 firmware

The prebuilt images need a **classic ESP32 with 4 MB flash**. S2, S3 and C3 boards won't run them. The C3 also lacks GPIO25 and GPIO27. We found no RP2040 or RP2350 version. If a port is ever needed, avoid RP2350 chips of stepping A2, because erratum E9 leaks current on GPIO inputs.

Use `family.bin` from v0.2.4, the read-only build: it can't erase or program the phone. Disconnect the phone, then run:

```sh
gh release download v0.2.4 -R djr-747/nokia-dct3-esp32-service-tool \
  -p dct3-esp32.zip -p dct3-flasher-linux-x86_64.tar.gz -p SHA256SUMS
sha256sum -c --ignore-missing SHA256SUMS
unzip dct3-esp32.zip && tar xzf dct3-flasher-linux-x86_64.tar.gz
esptool --chip esp32 --port /dev/ttyUSB0 --baud 115200 write-flash 0x0 family.bin
./dct3 status --port /dev/ttyUSB0   # expect "DCT3 reader (read only)"
```

Check the port first, since other USB serial devices can take `/dev/ttyUSB0`. On an MH-ET LIVE MiniKit esptool sometimes fails with "Failed to start stub flasher" or "No serial data received". The cause is unknown and retrying worked. If phone reads fail, try a direct USB port and another cable first.

### First dump

1. Check that the phone boots on its own.
2. Turn it off. Power the phone before connecting the data lines, so the ESP32 doesn't feed an unpowered phone.
3. Run the backup and press the power key briefly at `ARMED`. At `WAIT`, switch the phone off, or cut the buck's 5 V if it stays on.

```sh
./dct3 backup --model 3310 --port /dev/ttyUSB0 --power button -o 3310-original
./dct3 audit --base 3310-original
```

## Nokia 2700 classic

### Live over USB

The phone boots and answers over USB as of 2026-12-27. Everything here is observed on it \[H\] unless tagged otherwise. Transcripts and descriptors: [research/2026-12-27-live-2700-probe.md](research/2026-12-27-live-2700-probe.md).

**Ports in PC Suite mode**

| Host device | Phone interface | Use |
|---|---|---|
| `/dev/serial/by-id/usb-Nokia_Nokia_2700_classic-if01` | 1 + 2, CDC-ACM | AT commands. The only serial port Linux creates |
| `usbpn0` | 11 + 12, Phonet | Left down and unused. Nokia's own protocol can change the phone's state |
| none | 3 to 8, three OBEX pairs | No driver bound |
| none | 9 + 10, vendor ACM; 13 + 14, vendor | No driver bound |

- **Use the `by-id` path.** `ttyACM` numbers depend on what else is plugged in. With another device on `ttyACM0`, the phone is `ttyACM1`.
- **Keep logs private.** Outside PC Suite mode the phone sends a 15-digit USB serial number, which is probably the IMEI. `dmesg` and `lsusb -v` then show it.

**Charging**

- The phone does **not** charge over USB in any mode \[H, user 2026-12-27\]; only the 2 mm barrel jack charges it. Emulator rule: USB/VBUS must never assert charger presence (AVILMA bit 12) in RM-561.
- `AT+CBC` follow-up: the level rise and state flapping during the probe window came from that 2 mm charger being attached (possibly with brief make/breaks), not from USB. The pack is old and worn; treat its readings as calibration noise.
- For the emulator, USB attach and charger detection should stay separate inputs. Do not set AVILMA status bit 12 (charger present; bit 8 is battery present) only because USB is connected \[I\]. No register was read on the phone.
- To settle it, repeat the `AT+CBC` series with only USB, then with USB and the 2 mm charger, and note what the screen shows.

### If it won't turn on

Most common, in rough order: dead battery, corroded/loose battery contacts, dead charger IC, or genuinely bricked firmware (was common after interrupted flashing). Revival ladder:
1. Fresh battery (**BL-5C**, 1020 mAh per the RM-561 service manual — still everywhere) or bench supply on battery contacts; check for 3.7–4 V on the rail, clean the contacts. The micro-USB port is data-only, so charge through the 2 mm plug.
2. If it boots: done — and **dump it while alive** (below).
3. If not: connect USB, run `dmesg -w` and press power. A USB device appearing is a good sign. Then treat as dead-phone flash recovery. **Phoenix's usual "Refurbish" option wipes user data.** This recovers the phone; it doesn't dump its flash. **Dead USB flashing is supported for RM-561** (it is not on the BB5 "no dead-mode flash" list; the phone enters flash mode over USB without a working OS). Tools: Phoenix (dead phone USB flashing), JAF, Infinity BEST, ATF over FBUS — all Windows XP/7-era, expect a VM. The ATF FBUS flashing log for RM-561 (linked in research/2026-12-26-2700-classic.md §2.3) doubles as a full protocol trace: boot, ASIC ID, loader upload, per-area erase/write.
4. Last resort: chip-off. RM-561 has **parallel Intel NOR** (0x0089/0x8982, 64 MB), but its **package is unconfirmed**. It is probably BGA (inference), which wouldn't fit a TSOP48 adapter. Don't buy a programmer or adapter until the schematic or the board confirms it. Needs hot-air desoldering; destructive, do only if the phone is otherwise a lost cause AND a flash dump is needed.
5. No JTAG route exists for BB5 S40 phones (verified against Medusa JTAG supported-device lists).

If all fails or feels heavy: profile a donor from the archived firmware instead (docs/firmware-sourcing.md), and keep the dead unit for board photos / chip identification / one-shot chip-off as needed (2700 classic hardware specifics: research/2026-12-26-2700-classic.md §2.5).

## What we'd want from the real phones (beyond firmware)

| Measurement | Feeds | Feasible with |
|---|---|---|
| Vibrator drive waveform per mode/freq register value (3310) | Haptics channel-B amplitude mapping, emulation timing | Scope/Logic analyzer on N400 pin 19, or even phone held in hand + slow-mo camera for rough duty cycle |
| Buzzer audio recording | Buzzer emulation speaker model (djr fitted 3 biquads to a recording) | Phone mic + test tones via service menu |
| Battery-ADC values (voltage→register) | Battery model realism | FBUS log or self-test menu, live phone |
| BSI/BTEMP resistor values | Emulator battery model defaults | Multimeter |
| Boot current profile | Power-on realism | USB meter, optional |
