# Reviving the physical phones

nemu doesn't strictly need live hardware (djr/ngfxe proved firmware-first works), but real units give: per-unit EEPROM dumps, vibra/buzzer measurements for haptics fidelity, ADC calibration reference values, and that 3310 nostalgia on the bench.

## Nokia 3310 — likely just the battery

1. **Battery.** Original packs: BLC-2 (Li-ion) or BMC-3 (NiMH — likely dead beyond revival after 20+ years). Cheapest safe route: bench/bench-lab PSU at **3.7–3.8 V** on VBAT with **~73.7 kΩ on BSI** and **47 kΩ (NTC) on BTEMP** — verified working on a real 3310 without a battery. Or buy a fresh BLC-2 (still manufactured) / a protected 3.7 V cell wired to the contacts.
2. **Charger.** ACP-7/ACP-8/LCH-9 (3.7 V nominal); any 5 V supply through a resistor or a modern replacement charger works with an intact battery.
3. **Check it boots.** Power key must be held ~62 ms for CCONT to latch power-on. If it boots: it registers (SIM) or shows "Insert SIM" — that's success.
4. **If dead**: usual suspects per repair hints v3.0 — flash corruption ("CONTACT SERVICE"), ST flash pre-05/2001 power-off bug, CCONT/COBBA solder. Full self-test tree in the RH PDF (see research report §2.5).
5. **"Acting dead" trap**: with a charger reported, the firmware boots into charging-only state — matters for emulator battery model, matters on the bench when USB-tethered.

## Service cable + dumping (3310)

- Service pads under battery (X201): **1 FBUS_TX, 2 FBUS_RX, 3 GND, 4 MBUS**. Logic ~2.8 V — level-shift from 3.3 V adapters.
- A plain USB-UART (also with Gammu/gnokii) does FBUS service work, but **cannot dump flash**: the boot-ROM loader protocol is clocked synchronous serial (needs a clock line — the old parallel-port flasher's raison d'être).
- **Cleanest path: ESP32 service tool** (djr-747/nokia-dct3-esp32-service-tool, GPL-2, bench-tested on a real 3310): dumps full flash twice with verify, writes, imports FIASCO packages, repairs checksums/FAID. Any cheap ESP32 dev board + dupont wires.
- After flashing/dumping, Gammu over the FBUS PTY (both djr's emulator and the tooling) gives a conformance harness.
- Note: your dump contains your IMEI/personal data — prefer the clean public v5.79 reference image for emulation; keep personal dumps for calibration/battery-model measurements.

## Nokia 2700 classic — "won't turn on"

Most common, in rough order: dead battery, corroded/loose battery contacts, dead charger IC, or genuinely bricked firmware (was common after interrupted flashing). Revival ladder:
1. Fresh battery (**BL-5C**, 1020 mAh per the RM-561 service manual — still everywhere) or bench supply on battery contacts; check for 3.7–4 V on the rail, clean the contacts.
2. If it boots: done — and **dump it while alive** (below).
3. If not: treat as dead-phone flash recovery. **Dead USB flashing is supported for RM-561** (it is not on the BB5 "no dead-mode flash" list; the phone enters flash mode over USB without a working OS). Tools: Phoenix (dead phone USB flashing), JAF, Infinity BEST, ATF over FBUS — all Windows XP/7-era, expect a VM. The ATF FBUS flashing log for RM-561 (linked in research/2026-12-26-2700-classic.md §2.3) doubles as a full protocol trace: boot, ASIC ID, loader upload, per-area erase/write.
4. Last resort: chip-off. RM-561 has **parallel Intel NOR** (0x0089/0x8982, 64 MB) — TL866-class programmer with a TSOP48 adapter handles it (far easier than the OneNAND devices). Needs hot-air desoldering; destructive, do only if the phone is otherwise a lost cause AND a flash dump is needed.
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
