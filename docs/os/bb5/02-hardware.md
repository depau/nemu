# Hardware

After this chapter you know which chips and memories a BB5 RAP phone contains, how fast each clock runs, and which bus reaches which device. The chapter covers the two reference phones: the 2700 classic (RM-561) and the 5300 (RM-146).

## The board in one picture

Two words first. **PA** before a number means physical address: what the chip itself puts on its bus. The program mostly works with virtual addresses, VA, which the processor's memory unit translates, and [chapter 03](03-start.md#three-kinds-of-address) has an example. In names that begin with `PA_`, PA has another meaning: protected application. **MCUSW** is Nokia's name for the phone's main program in the flash, the part that has the kernel and all the applications.

![What hangs on which part of the RAP chip. Flash interface at PA 0x00000000: NOR flash. SDRAM controller at 0x18000000: SDRAM. CBUS at 0x20030700: AVILMA and BETTY. I²C at 0x20032200: lights, sound amplifier and camera. LCD interface at 0x20022200: display. Two GPIO banks at 0x20031CC4 and 0x20031D80: keypad, card switch, radio and tearing signal. Card controller at 0x20032700: memory card. USB controller at 0x20036600: USB socket. SIM reader at 0x20036000: SIM card. Serial port at 0x20020000: Bluetooth chip. Link at 0x20040280: the DSP in the same chip.](img/board.svg)

Also in the chip, without anything outside:

| Part | PA | What it is for |
|---|---|---|
| IRAM, 16 KB | 0x08000000 | code that must run early, and the DSP's rings in the last 2 KB |
| Interrupt controller | 0x40000000 | tells the CPU which part wants something |
| Timers | 0x20040000, 0x20042800 | the clocks of the kernel, see below |
| Start of the DSP | 0x20032D18 | one register |

The two companion chips are separate. The DSP is inside the RAP chip and has its program in a part of the flash of its own, `DSP0` [H: `docs/research/2026-12-26-tech-building-blocks.md`, "Other processors and companion chips"]. The addresses are those of `crates/nemu-family-rap/src/` [M].

## The processor and its clocks

The CPU is an ARM926EJ-S [H: the "ARM9 @ 235 MHz, RAPGSM class" claim of LPCwiki, https://lpcwiki.miraheze.org/wiki/BB5_platform, visited 2027-01-01, and Wikipedia's "ARM926EJ-S at about 203 MHz" claim for the 2700 classic, https://en.wikipedia.org/wiki/Nokia_2700_classic, visited 2027-01-01, both recorded in `docs/research/2026-12-26-2700-classic.md` section 2.2; the core model in the class claim and the core revision itself are not confirmed by first-party sources]. It runs at 235 MHz [M: the firmware programs the CPU clock to that rate; the rate matters below for the boot timeline]. Two secondary rates are fixed by hardware: the 32768 Hz sleep counter at PA 0x20040490 [M: timer calibration entry in the boot log, `docs/bringup/rm561-boot-log.md`] and timer 44, which ticks at 8192 Hz [M: boot log, "The counter runs at 32768 Hz"]. The kernel measures the ratio of the fast clock to the 32768 Hz counter once at start and stores the factor at 0xD8000FBC [M: boot log, timer calibration]. The kernel's own time unit is 5 ms [M: `crates/nemu-family-rap/src/board.rs`, timer 44].

An earlier note put the counter at 131072 Hz, four times too fast [M: superseded, `docs/research/2026-12-26-c3emu-core-porting-inventory.md`]. The measurement at PA 0x20040490 wins [M: boot log].

## Memory

| Memory | Size | Physical base | What lives there |
|---|---|---|---|
| NOR flash | 64 MB (RM-561), 32 MB (RM-146) | 0x00000000 | the whole firmware: boot loaders, kernel, applications, the language pack (PPM) and the ready-made user files (content) |
| IRAM | 16 KB | 0x08000000 | early code, then the two DSP rings at 0x08003800 and 0x08003C00 |
| SDRAM | 32 MB (RM-561), 16 MB in the drawing of the RM-146 | 0x18000000 | heap, stacks, buffers, the DSP's sample buffers |

The NOR sizes come from the flash device IDs the boot ROM reads: Intel 0x0089/0x8982 for the RM-561 [H: the ATF flashing log quoted in `docs/research/2026-12-26-2700-classic.md` section 2.3], Samsung muxed 0x00EC/0x2204 for the RM-146 [I: `models/rm146.kdl`. The firmware's table accepts four Samsung codes, 0x2204, 0x2208, 0x22FE and 0x2600, and no reading of a real chip says which one it has]. The 64 MB NOR of the RM-561 sits on a 16-bit bus [H: ATF flashing log, quoted in `docs/research/2026-12-26-2700-classic.md` section 2.3].

The IRAM size deserves care. One early porting note allowed up to 1 MB of IRAM mapped at virtual address 0xFF000000 [M: `docs/research/2026-12-26-c3emu-core-porting-inventory.md`]. But the boot-info tag list of the RM-561 reports tag 5, internal RAM, as 16 KB [M: boot log], and the firmware places the DSP rings in the last 2 KB of that 16 KB, at 0x08003800 and 0x08003C00 [M: `crates/nemu-family-rap/src/dsp.rs`]. Both may be true: the early loader may see a larger mapping that later shrinks, or the note may describe another RAP variant. An emulator only needs the 16 KB [I].

The SDRAM size of the RM-561 is [I]: no first-party source states it, but 32 MB is the LPCwiki figure for the class [M: LPCwiki, https://lpcwiki.miraheze.org/wiki/Nokia_2700_classic, visited 2027-01-01] and the firmware's mapper accepts the whole range [M: boot log, mapping sequence]. For the RM-146 Nokia's drawing says 128 Mbit, which is 16 MB [M: service schematics RM-146, version 1.0, 2006-08-14, page 5], while it starts in Nemu only with 32 MB so far. That is [an open question](11-open-questions.md#sdram-size).

## The buses and their devices

### CBUS: the power chips

CBUS is a two-wire serial bus mastered by the RAP chip, with registers at PA 0x20030700 [M: `crates/nemu-family-rap/src/cbus.rs`]. Two chips answer:

| Chip | CBUS device | Role |
|---|---|---|
| AVILMA | 1 | power key, real-time clock, alarm, ADC (battery), watchdog, SIM switch, headset detect |
| BETTY | 2 | USB cable detect, display light PWM, keypad light enable |

Their registers match Linux's drivers for the older Retu and Tahvo chips where the boot uses them [H: Linux's Retu/Tahvo drivers, original `drivers/cbus` code by Juha Yrjölä, David Weinehall, Mikko Ylinen and others, copyright Nokia Corporation, rewritten by Aaro Koskinen, now at the `drivers/mfd/retu-mfd.c` and `drivers/input/misc/retu-pwrbutton.c` paths in the mainline tree, GPL-2.0, visited 2027-01-01; the match was established in Nemu's bring-up]. Chapter 04 covers the watchdog and chapter 07 the power key.

The chip IDs are how the firmware tells them apart: bits 8 to 12 of register 0 pick the type [M: `crates/nemu-family-rap/src/cbus.rs`, table at 0xF0EC2A54]. AVILMA answers in the 0x2xx range and BETTY in the 0xBxx range [M: boot log].

### I2C: the small devices

The I2C controller of the RAP chip is an OMAP-style block [M: boot log, I2C OMAP controller entry]. The devices found on the bus:

| Address | Device | Seen |
|---|---|---|
| 0x32 | LED controller, an LP5521 [H: Texas Instruments LP5521 datasheet and the boot log's identification, both recorded in `docs/research/2026-12-26-2700-classic.md` section 2.4] | at start, and at each key press |
| 0x60 | TPA6130A2 headphone amplifier [H: Texas Instruments datasheet and the boot log] | when sound first plays |
| 0x10 | camera sensor interface, SMIA registers [M: `docs/research/2026-12-27-rm561-camera.md`] | when the camera application opens |
| 0x22 | the FM radio, in the Bluetooth chip. Register 0x29 reads its own address, 0x22, and 07.15 and 07.80 switch the radio off if it does not [M: mcusw 07.80, 0xF0140A8C] | when the radio opens |

The RM-146 has a helper chip for the camera on this bus, and its FM radio is on the CBUS instead [M: service schematics RM-146, version 1.0, 2006-08-14, pages 6 and 9]. All differences are on [the page that compares both phones](02b-2700-and-5300.md).

### The bus in the headset socket

An accessory in the headset socket can say what it is, over a block at PA 0x20032000 with line 110 [M: `crates/nemu-family-rap/src/accessory.rs`]. The phone asks after a plug goes in. Without an answer, the block has to report that nobody is there. 07.15 goes on only after that report; 07.80 and later also go on after 200 ms [M: mcusw 07.15, 0xF011C33E; mcusw 07.80, 0xF011C476]. 07.20 of the 5300 has the same driver and takes the same report [M: 0xFE0011A8]: after it, the phone asks again later, and without it, it asked only once in the first 1000 M instructions [H: runs].

The socket has a switch on pin 0x2C of the 2700c and the 5130, which is low while a plug is in [I: what the pin is; M: its handler, mcusw 09.98, 0xF011C732]. The phone looks for a headset 30 ms after the pin goes low, and forgets the headset as soon as it goes high. It does not ask AVILMA for that: bit 7 of its status tells that a headset is in, but the phone switches that interrupt off while it knows of one [H: runs of 07.15, 09.98 and the 5130's 07.97].

The key on the headset's cable connects the microphone to ground. AVILMA reports that with bit 6 of its status and an interrupt; then the phone measures the microphone on ADC channel 5 until it is above 250 mV again [M: mcusw 09.98, 0xF01182BC and 0xF0118B7C]. A short press answers a call and ends it, and a long one starts the voice commands [H: runs of 07.15, 09.98 and the 5130's 07.97].

### GPIO

Two GPIO banks, each 32 pins, registers at PA 0x20031CC4 and PA 0x20031D80 [M: `crates/nemu-family-rap/src/keypad.rs`]. Bank 1 carries the keypad matrix (chapter 07), the memory-card switch on pin 0x2E, and the FM radio pin 0x3D [M: `crates/nemu-family-rap/src/keypad.rs`]. Bank 0 carries the display's tearing signal on pin 0x19 [M: `docs/research/2026-12-27-rm561-camera.md`].

## The radios

### The DSP

The DSP is started by the CPU through a register at PA 0x20032D18 [M: `crates/nemu-family-rap/src/dsp.rs`] and then behaves like a co-processor with its own view of memory: it sees SDRAM addresses 0x10000000 lower than the CPU does [M: `crates/nemu-family-rap/src/dsp.rs`, DSP_OFFSET, 0xF0453C76]. The CPU and DSP exchange messages through rings in IRAM (chapter 05). The DSP has no public instruction-level documentation, and Nemu models it only by its messages [I].

### Bluetooth

The RM-561 uses a Broadcom BCM2048 chip [M: `docs/research/2026-12-27-rm561-bluetooth.md`], the RM-146 a CSR BlueCore4 [M: RM-146 bring-up notes, service schematics]. Both speak the H4 UART transport, and the firmware writes its Bluetooth address into the chip at start [M: boot log, Bluetooth negotiation].

### The cellular radio

The GSM radio lives on the DSP side. The ARM firmware only sends the DSP mode messages, resource 0xE6 (chapter 05) [M: boot log, flight mode entry]. A modem network model is Nemu work in progress [I].

## Power

The phone runs from a BL-5C battery, 1020 mAh [H: RM-561 service manual L1L2, link checked 2027-01-01, at https://www.mobilgyujtemeny.hu/letolt/Service%20manual/Nokia/nokia_2700_classic_servicemanaual_en.pdf, and the user guide]. The battery is measured by AVILMA's ADC: the boot needs at least 3300 mV, or 3400 mV with a charger [M: `crates/nemu-family-rap/src/cbus.rs`, address 0xF015F7C4]. The battery type comes from a resistor against 120 kOhm, read as a second ADC channel [M: `crates/nemu-family-rap/src/cbus.rs`, 0xF0167FD0]. Below those levels the phone refuses to start [M: `crates/nemu-family-rap/src/cbus.rs`, 0xF015F7C4].

USB does not charge the RM-561 [H: live probe of a real 2700 classic, `docs/hardware-bringup.md`]. Charging goes through the 2 mm charger connector, and BETTY reports its presence [M: `crates/nemu-family-rap/src/cbus.rs`].

## Sources and thanks

- Nemu's own bring-up records: [docs/bringup/rm561-boot-log.md](../../../docs/bringup/rm561-boot-log.md) and the research notes under `docs/research/`, the source of most facts in this chapter.
- LPCwiki, BB5 platform and Nokia 2700 classic pages, community wiki, https://lpcwiki.miraheze.org/wiki/BB5_platform, visited 2027-01-01: platform class, CPU rate, SDRAM figure. The CPU rate entry says ARM9 at 235 MHz for RAPGSM. Superseded on the counter rate by Nemu's own measurement.
- The Linux kernel's Retu and Tahvo drivers, original code by Juha Yrjölä, David Weinehall, Mikko Ylinen and others, copyright Nokia Corporation, rewritten by Aaro Koskinen, now at https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/mfd/retu-mfd.c and .../drivers/input/misc/retu-pwrbutton.c in the mainline tree, GPL-2.0, visited 2027-01-01: the register layout of the AVILMA and BETTY class. Only facts were used, no code or text.
- The Linux kernel's CFI driver for Intel-compatible NOR (cfi_cmdset_0001.c, authors credited in the file, copyright Red Hat), seen at https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/mtd/chips/cfi_cmdset_0001.c, GPL-2.0, visited 2027-01-01: the flash command names.
- The Taurus project, Thorsten Duval and contributors, full-system Series 40 emulator, GPL-3.0, https://github.com/thorstenduval/Taurus, visited 2027-01-01: cross-check of the boot-chain addresses in chapter 03 and 10.
- Texas Instruments LP5521 and TPA6130A2 public datasheets: identification of the I2C clients, read as cited in `docs/research/2026-12-26-2700-classic.md`. Texas Instruments grants no licence to its datasheets. Only the client identification was used as a fact.
- The RM-561 service manual L1L2, scan hosted by mobilgyujtemeny.hu at https://www.mobilgyujtemeny.hu/letolt/Service%20manual/Nokia/nokia_2700_classic_servicemanaual_en.pdf, link alive on 2027-01-01, underlying document copyright Nokia: battery, display part numbers, board chips. Only facts were used.
- The ATF flashing log of an RM-561 quoted in [docs/research/2026-12-26-2700-classic.md](../../../docs/research/2026-12-26-2700-classic.md): NOR device type, IDs and sizes.
