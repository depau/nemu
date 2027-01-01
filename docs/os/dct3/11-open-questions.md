# Open questions

After this chapter you know what is still not known about these phones, why it is not known, and for most items a hint how one could find out. Anyone who brings evidence for one of these is welcome to.

## Hardware

| Question | Why it is open | How one could find out |
|---|---|---|
| Which ADC channels 0, 1 and 7 really carry | Blacksphere and MADos on one side, bitplane on the other [M each] | one probe with a real phone, reading all channels while inserting an accessory and charging |
| The FIQ 8 rate, 100 Hz or 1 kHz | bitplane says 100 Hz and MAME models 1 kHz, while the firmware's use supports 100 Hz [M: both sources] | measure the interrupt rate with an emulator that instruments FIQ 8 |
| The MAD2 version register, 0xA1 or 0x40 | djr read 0xA1 from a real 3310, MAME answers 0x40 | read the register on more real units, both phones |
| The 3310's buzzer type, piezo or dynamic | one source each way [M: see the [hardware note](../../research/2026-12-26-3310-hardware.md)] | open a phone and look |
| The vibration drive waveform per register value | no measurement found | a scope on the motor driver's pin, or a slow-motion camera on the motor for a rough duty cycle |
| COBBA's gain registers | nothing public, the DSP drives them | a DSP trace with the bench tool below |
| What production LCD modules really held, original or compatible | nobody has opened enough of them | a few modules under a microscope |

## Firmware and DSP

| Question | Why it is open | How one could find out |
|---|---|---|
| A ROM6 dump | nobody has published one, and djr's [preservation study](https://github.com/djr-747/nokia-rom6-decomp-preservation) says it must come from one's own handset [M: the study] | the DSP bench tool that single-steps a real phone's DSP could read it |
| What tasks 2, 20, 21, 22 and 23 of the 3310 are for | they run rarely or only at the start, chapter 4 | read the code behind their entry points, and drive what was not driven: MBUS, a headset, a car kit |
| What the 3410's tasks 24 and 26 are for | they ran only at the start, and 26 stayed silent in a data call, chapter 5 | read the code behind their entry points, and drive a whole WAP page |
| What the fields inside the messages mean | the numbers, the senders and the receivers are known, chapter 5 | compare the block of one number over two calls that differ in one thing |
| What each of the 273 timers and 23 semaphores is for | the tables are known, chapter 4, the meaning of a row is not | log which code uses which number |
| In which version the order of the tasks changed | 5.13 has another order than 5.79, 6.07 and 6.39, chapter 4 | search the versions between 5.13 and 5.79 for the creation table |
| Which of the idle loop's seven questions keeps the emulated phone awake | the path to sleep at 0x2E0EB6 was never reached in Nemu | hook the seven calls after 0x2E0E6A and log the first that returns 0 |
| What the table at 0x32E7FC, which starts with DUMFILE, is for | a check at 0x2D21F6 walks its rows of 36 bytes once per start [M: read in 5.79] | read the code that uses the result |
| The fchk constant's exact definition per version | the original source, fchk.c by Mr. Tek, was not found, and some versions use a "double" variant [M, the forum threads] | collect known-good images per version and XOR computed against stored, as the threads say |
| The FAID inputs beyond "identity and flash check" | the 2002 threads do not agree [M: the threads in chapter 6] | run the tool that writes it over MBUS on a real phone against a known image |
| What all the bits of the SIM reader's registers, 0x36 to 0x3F, and of CCONT's seconds-write really do | one source each, and MADos and bitplane disagree on what a write to the seconds does [M each] | a logic analyser on a real card's handshake, and a trace of the firmware's writes |
| What the "new" 3310 keypad wiring is, and which phones have it | MADos knows it, nothing shows which phones have it [M: MADos] | a survey of boards: the keypad traces of a few real units |
| The 0x15 information element in the 3410's call setup | not a standard element, perhaps one of Nokia's own [I: no standard has it] | compare setups from more networks, or find the code that makes it |

## Network and WAP

| Question | Why it is open | How one could find out |
|---|---|---|
| The DSP message kinds for a traffic channel (TCH) | the signalling kinds are known, those for data are not complete [M: runs of a data call] | assign a traffic channel to an emulated phone and watch what new kinds it speaks |
| The exact channel-description bytes the 3410 accepts in an RR assignment | we have no recording of a real assignment | try values for the small field: the phone either tunes or it does not |
| Whether the 3410's WAP stack asks for connection-mode WSP or WTLS | connectionless 9201 is the easy path, the phone may do more | trace the UDP ports it opens once the data call answers |

## Java on the 3410

| Question | Why it is open | How one could find out |
|---|---|---|
| What makes the preinstaller's entry appear in the list vs a MyApps suite | it is proven for MyApps only [H: `crates/nemu-family-dct3/tests/nhm2.rs`], the list's rule is not | try both routes with a real jar and compare the records |
| The full meaning of kind 0x8f table records | most of it is decoded [H: the [Java note](../../research/2026-12-31-3410-java.md)], a field or two is still guessed | compare a suite installed two ways and diff the pieces |

## Storage

| Question | Why it is open | How one could find out |
|---|---|---|
| The MCU checksum's exact end for versions at 5.57 and later | the old table's "end of program" stopped being a round number [M: nokia-tuning.net]. For 5.79 and 6.39 it is the start of the language pack, see chapter 12 | sum from 0x24 to each candidate and compare with the stored sums of the other versions |
| What LPCS and LDB in the pack really label | the chunks parse, the names are the community's guesses [M: NokiaPort] | compare packs where these chunks differ |

## Where to publish what you find

This handbook lives in the [nemu project](https://github.com/depau/nemu). What the marks [H], [M] and [I] mean is on [the first page](../README.md#evidence-marks). If you can move a row of this chapter into a chapter with an [H], the research notes are the place to write the measurement down first: one note per question, with the method and the raw numbers.

## Sources and thanks

- The rows of this chapter name their owners inline: wumpus's Blacksphere, bitplane's documents, MADos, MAME and djr's repos, the archived nokiafree threads, and the standards of 3GPP. Their full credits and licences are in the chapters where their facts belong.
- The questions themselves were collected in this project's research notes. The ones here that have no owner outside are the gaps our own runs left open.
