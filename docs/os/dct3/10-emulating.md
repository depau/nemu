# Emulating these phones

After this chapter you know what an emulator of a DCT3 phone must model, which shortcuts work, and the traps that cost real time. The facts come from this project's own bring-up of the 3310 and 3410, and from the open emulators listed at the end.

## What must be there

The minimum set that runs the retail firmware [M, this project and djr's emulator agree]:

| Part | What to model |
|---|---|
| ARM7TDMI | big-endian at 13 MHz, about 2.7 cycles per instruction on average |
| MAD2 registers | timers, interrupts, keypad, buzzer, display serial, SIM reader |
| CCONT | the serial-line registers, ADC, clock, watchdog, charger, power off |
| Flash | Intel command set, IDs, erase blocks |
| Settings area | a journal that satisfies the factory check |
| LCD controller | PCD8544 command set |
| DSP | answered, not run: the loader, self-test, packet rings, tone requests |

The DSP is the one part nobody runs from a dump, because no public ROM6 dump exists [M: djr's study of ROM6]. Every working emulator answers in its place instead [H: Nemu and the projects below]: it makes the key tones, runs the packet rings and answers the question "are you there?".

## The traps

Each of these has cost somebody hours. Where no source stands, it was seen while the 3310 and the 3410 were brought up in Nemu [M: the [implementation note](../../research/2026-12-27-3310-implementation-research.md)].

1. **The DSP must answer at boot.** No self-test answer, no logo, blank screen forever (chapter 3). What Nemu answers for the 3310: when the firmware clears the halfword at 0x0FE or 0x100 of the shared memory, it sets it to 1, and on the packet of kind 0x70 with the content 0x0D00 it sends one of kind 0x74 with the same content [H: `crates/nemu-family-dct3/src/dsp.rs`, and runs of 5.13 to 6.39].
2. **The network search must be answered.** If the phone's kind 0x55 request gets no 0x8B answer, the firmware gives up and restarts about every 31 seconds. This looks like a crash, but it is a missing answer [H: runs of 5.79 and 6.39].
3. **The watchdog runs from the first second.** CCONT turns the phone off after 32 seconds without a feed. A missing watchdog model shows up as a phone that dies after half a minute [H: Nokia's service manual and MADos, and seen in Nemu].
4. **The battery ADC has windows.** Firmware 5.79 switches itself off at the start unless the type channel reads in 0 to 140, 205 to 292 or 490 to 999 (its own check at 0x2E0B26) [H: runs of 5.79]. A random battery value boots a phone that immediately dies.
5. **The charger settings must be real.** Without the three values at 0x264, 0x266 and 0x268 of the settings, the phone calls every charger wrong and says "not charging" (chapter 6). The current table at 0x354 also matters: with it erased the phone reckoned its own load as 45 amperes and the bars only ever rose [H: runs of 5.79].
6. **The "acting dead" state is intended.** A charger plugged into a phone whose battery reads too low boots it into a charging-only mode with no screen (chapter 3). An emulator that starts its battery low and asserts the charger looks dead but is not.
7. **Sleep is not needed, but it saves work.** In Nemu the 3310 never goes to sleep (chapter 4), and its games still have the right speed, because they count with the timers. The idle loop then keeps the computer busy for nothing [M: runs of 5.79 and 6.39].
8. **The serial bytes vanish before AccIF is up.** The firmware drops wire bytes until the DSP's serial service is running. Connect the serial port to the host after boot, or start the service early [M: runs with Gammu, in the [serial note](../../research/2026-12-28-3310-serial-port.md)].
9. **The 491 and 190 byte caps.** The wire takes up to 491 bytes of body, but the DSP's rings only carry 190 to the firmware. A host that sends a long frame gets silence [H: measured with 5.79, in the [serial note](../../research/2026-12-28-3310-serial-port.md)].
10. **The keypad's busy wait on some firmwares.** A modified firmware (ShadoW 8.1) was found polling a register (0x7F) in a loop instead of letting the interrupt do its work, which an emulator with a wrong register model turns into a hang [M: a run of ShadoW 8.1]. Retail firmware does not do this.
11. **The 3410 jumps differently.** The DSP reset needs bit 2 of MAD2 register 2 written and bit 4 waited for, and only on the 3410, while the 3310 sequence writes 0x53 and then 0x04 [H: runs of 5.06c and 5.79]. Loading a 3310 profile with a 3410 image gives a blank screen with no error anywhere.
12. **Erasing sets bits, writing only clears them.** After an erase every bit of a block is 1. A write can turn a 1 into a 0 and never a 0 into a 1. An emulator whose writes simply replace the old bytes hides faults: the journal of the settings (chapter 6) depends on it [H: this is how NOR flash works. Nemu does it in `crates/nemu-family-dct3/src/flash.rs`, and the firmwares run with it].
13. **The erase blocks count.** The firmware erases by block, by count from the start of the chip, so a wrong block table writes over live settings [I: from how the firmware counts]. The 3410's inverted A21 (chapter 2) makes its chip layout look different only to a programmer, not to the CPU [H: the 3410's service manual and runs of 5.06c].
14. **The flash check is the DSP's work.** In a real phone the DSP computes it. Nemu's DSP does not, and 5.79 starts all the same, with a right value or a wrong one [H: run of 5.79]. So an emulator does not need it, but it cannot tell you either whether a real phone accepts your image. See [the flash check](06-storage.md#the-flash-check-and-the-faid).

## The 3410's Java store in the emulator

A host can write MIDlet records into the flash catalogue of a powered-off phone and the firmware's own file layer reads them back unchanged [H: `crates/nemu-family-dct3/tests/nhm2.rs`]. That is the shortest path to put an application on an emulated 3410. The WAP route works too, once the data call of chapter 9 answers, and the preinstall directory route mirrors what the factory did [M: read in 5.06c, in the [Java note](../../research/2026-12-31-3410-java.md)].

## Which open emulators to study

| Project | Licence | State |
|---|---|---|
| [djr-747/nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) | GPL-2.0 with an OpenSSL exception | runs both phones, calls, messages, FBUS, 3410 Java |
| [bitplane/nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) | licence "Other" | MAME overlay, register analysis, clean-room C54x work |
| [jmacato/Noks](https://github.com/jmacato/Noks) | MIT | 3310, own ARM core, peer-to-peer play |
| [MAME nokia_3310](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) | BSD-3-Clause | twelve DCT3 models, no DSP emulation, marked not working |
| [LakoMoor/OpenNokia3310](https://github.com/LakoMoor/OpenNokia3310) | GPL-3.0 | FPGA, 5.79 and 6.39 boot |
| [bialasik/nokia-3310-emulator](https://github.com/bialasik/nokia-3310-emulator) | none stated | Rust, reached the boot animation |

The rows are [H, the projects' own pages, visited 2026-12]. djr's and bitplane's licences allow citing and reading, and bitplane's documents may be read only as documents. Code from GPL-2 projects may not be copied into a project under anything else.

## Sources and thanks

- **djr-747**, [nokia-dct3-emulator](https://github.com/djr-747/nokia-dct3-emulator) (GPL-2.0 with OpenSSL exception, documentation and profiles read only, visited 2026-12): the 2.7 cycles per instruction, the DSP HLE shape, the 0x53-then-0x04 sequence of the 3310, the serial caps.
- **bitplane (Gareth Davidson)**, [nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) (licence "Other", documents only, visited 2026-12): the shared-memory contract behind the HLE answers.
- **Sandro Ronco / MAME team**, [nokia_3310.cpp](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) (BSD-3-Clause, visited 2026-12): the register models to compare against, the twelve models.
- **Jumar Macato**, [Noks](https://github.com/jmacato/Noks) (MIT, visited 2026-12): an independent ARM7 core and GSM stack to compare with.
- **LakoMoor**, [OpenNokia3310](https://github.com/LakoMoor/OpenNokia3310) (GPL-3.0, visited 2026-12): proof in hardware that firmware-first works.
- **Marcin Selerowski (bialasik)**, [nokia-3310-emulator](https://github.com/bialasik/nokia-3310-emulator) (no licence stated, visited 2026-12): the bring-up notes of another Rust attempt.
- **g3gg0 and contributors**, [MADos](https://github.com/g3gg0/mados) (LGPL-2.1, visited 2026-12): the watchdog rule, used as a test image.
- The traps, the battery windows of 5.79, the 45 amperes, the 3410 reset sequence and the ShadoW busy-wait were all found in this project's own bring-up of the two phones, and the research notes linked from earlier chapters hold each observation.
